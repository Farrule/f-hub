use crate::devices::driver::DeviceDriver;
use crate::model::{
    BatteryInfo, Capabilities, ChargingState, ConnectionMode, DeviceError, DeviceKind,
    DevicePresence, ProfileResult,
};
use crate::remap::types::{
    ActionCategory, RemapAction, RemapCapabilities, RemapKind, RemapSlot, RemapState,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::thread;
use std::time::Duration;

const VID: u16 = 0x3710;
const PID_DONGLE: u16 = 0x5404;

/// Feinmann F01 の対象ボタン (slot_id, btn_id, 表示ラベル, デフォルト機能コード)
const PULSAR_BUTTONS: &[(&str, u8, &str, u8)] = &[
    ("btn_01", 0x01, "左クリック", 0x01),
    ("btn_02", 0x02, "右クリック", 0x02),
    ("btn_03", 0x03, "中クリック", 0x03),
    ("btn_04", 0x04, "サイド戻る", 0x04),
    ("btn_05", 0x05, "サイド進む", 0x05),
    ("btn_0b", 0x0b, "DPI ボタン", 0x0b),
];

fn pulsar_slot_info(slot_id: &str) -> Result<(u8, u8), DeviceError> {
    PULSAR_BUTTONS
        .iter()
        .find(|(id, _, _, _)| *id == slot_id)
        .map(|(_, btn_id, _, def_func)| (*btn_id, *def_func))
        .ok_or_else(|| {
            DeviceError::Communication(format!(
                "Pulsar Feinmann F01 の未知のボタン ID です: {slot_id}"
            ))
        })
}

fn pulsar_func_to_action(func_code: u8) -> RemapAction {
    match func_code {
        0x00 => RemapAction::Disabled,
        0x01 => RemapAction::MouseButton {
            button: "left".to_string(),
        },
        0x02 => RemapAction::MouseButton {
            button: "right".to_string(),
        },
        0x03 => RemapAction::MouseButton {
            button: "middle".to_string(),
        },
        0x04 => RemapAction::MouseButton {
            button: "back".to_string(),
        },
        0x05 => RemapAction::MouseButton {
            button: "forward".to_string(),
        },
        0x0b => RemapAction::Special {
            code: "dpi_cycle".to_string(),
        },
        other => RemapAction::Raw {
            hex: format!("0x{other:02X}"),
        },
    }
}

fn pulsar_action_to_func(action: &RemapAction, default_func: u8) -> Result<u8, DeviceError> {
    match action {
        RemapAction::Default => Ok(default_func),
        RemapAction::Disabled => Ok(0x00),
        RemapAction::MouseButton { button } => match button.as_str() {
            "left" => Ok(0x01),
            "right" => Ok(0x02),
            "middle" => Ok(0x03),
            "back" => Ok(0x04),
            "forward" => Ok(0x05),
            other => Err(DeviceError::Communication(format!(
                "Pulsar で未対応のマウスボタンです: {other}"
            ))),
        },
        RemapAction::Special { code } => match code.as_str() {
            "dpi_cycle" => Ok(0x0b),
            other => Err(DeviceError::Communication(format!(
                "Pulsar で未対応の特殊機能です: {other}"
            ))),
        },
        RemapAction::Raw { hex } => {
            let trimmed = hex.trim_start_matches("0x").trim_start_matches("0X");
            u8::from_str_radix(trimmed, 16).map_err(|_| {
                DeviceError::Communication(format!("不正な 8bit Raw コードです: {hex}"))
            })
        }
        other => Err(DeviceError::Communication(format!(
            "Pulsar Feinmann F01 はこのアクション種別に未対応です: {other:?}"
        ))),
    }
}

pub struct PulsarFeinmannF01;

impl PulsarFeinmannF01 {
    fn find_info(api: &HidApi) -> Option<&DeviceInfo> {
        api.device_list().find(|d| {
            d.vendor_id() == VID
                && d.product_id() == PID_DONGLE
                && d.interface_number() == 3
                && d.usage_page() == 0xffff
        })
    }

    fn open_hid(api: &HidApi) -> Result<HidDevice, DeviceError> {
        let info = Self::find_info(api).ok_or(DeviceError::Disconnected)?;
        info.open_device(api)
            .map_err(|e| DeviceError::Communication(format!("オープン失敗: {e}")))
    }

    fn build_packet(header: &[u8]) -> [u8; 65] {
        let mut buf = [0u8; 65];
        buf[0] = 0x00;
        for (i, &b) in header.iter().enumerate() {
            buf[1 + i] = b;
        }
        let sum: u16 = buf[1..63].iter().map(|&b| b as u16).sum();
        let cs = sum.to_le_bytes();
        buf[63] = cs[0];
        buf[64] = cs[1];
        buf
    }

    fn query(dev: &HidDevice, cmd: &[u8]) -> Result<[u8; 65], DeviceError> {
        let req = Self::build_packet(cmd);
        dev.send_feature_report(&req)
            .map_err(|e| DeviceError::Communication(format!("SET_REPORT失敗: {e}")))?;

        for _ in 0..15 {
            thread::sleep(Duration::from_millis(35));
            let mut resp = [0u8; 65];
            resp[0] = 0x00;
            match dev.get_feature_report(&mut resp) {
                Ok(_) if resp[1] == 0x01 && resp[2..5] == cmd[1..4] => return Ok(resp),
                Ok(_) => continue,
                Err(e) => {
                    return Err(DeviceError::Communication(format!("GET_REPORT失敗: {e}")));
                }
            }
        }
        Err(DeviceError::Communication(
            "タイムアウト（スリープ中または未接続）".to_string(),
        ))
    }
}

impl DeviceDriver for PulsarFeinmannF01 {
    fn id(&self) -> &'static str {
        "pulsar"
    }

    fn name(&self) -> &'static str {
        "Pulsar Feinmann F01"
    }

    fn kind(&self) -> DeviceKind {
        DeviceKind::Mouse
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            battery: true,
            profile: true,
            profile_slots: Some((1, 6)),
            remap: true,
            wired_only_control: false,
        }
    }

    fn probe(&self, api: &HidApi) -> DevicePresence {
        match Self::find_info(api) {
            Some(info) => DevicePresence {
                mode: ConnectionMode::Wireless24G,
                vid: Some(info.vendor_id()),
                pid: Some(info.product_id()),
                product_name: info.product_string().map(ToOwned::to_owned),
            },
            None => DevicePresence::disconnected(),
        }
    }

    fn read_battery(&self, api: &HidApi) -> Result<BatteryInfo, DeviceError> {
        let dev = Self::open_hid(api)?;

        let bat_resp = Self::query(&dev, &[0x00, 0x08, 0x81, 0x01])?;
        let percent = bat_resp[7];

        let (charging, note) = match Self::query(&dev, &[0x00, 0x08, 0x83, 0x01]) {
            Ok(chg_resp) => match chg_resp[7] {
                0x00 => (Some(ChargingState::Discharging), None),
                0x01 => (Some(ChargingState::Charging), None),
                0x02 => (
                    Some(ChargingState::FullOrIdle),
                    Some("raw=0x02".to_string()),
                ),
                other => (Some(ChargingState::Unknown(other)), None),
            },
            Err(_) => (None, Some("充電状態取得スキップ".to_string())),
        };

        Ok(BatteryInfo {
            percent: Some(percent),
            charging,
            note,
        })
    }

    fn switch_profile(&self, api: &HidApi, slot: u8) -> Result<ProfileResult, DeviceError> {
        if !(1..=6).contains(&slot) {
            return Err(DeviceError::Communication(
                "Pulsar のプロファイル番号は 1〜6 を指定してください".to_string(),
            ));
        }
        let dev = Self::open_hid(api)?;

        let resp = Self::query(&dev, &[0x00, 0x02, 0x06, 0x01, 0x00, 0x00, slot])?;
        Ok(ProfileResult {
            slot,
            message: format!("プロファイル {slot} へ切替完了 (resp={:02x?})", &resp[..8]),
        })
    }

    fn remap_capabilities(&self) -> Option<RemapCapabilities> {
        Some(RemapCapabilities {
            kind: RemapKind::MouseButtons,
            profile_count: 6,
            layer_count: 1,
            rows: None,
            cols: None,
            writable: true,
            notice: Some(
                "オンボードプロファイル 1〜6 を切り替えてボタン割当を読み書きします。".to_string(),
            ),
            supported_categories: vec![ActionCategory::Mouse, ActionCategory::Special],
        })
    }

    fn read_remap(&self, api: &HidApi, profile: u8, _layer: u8) -> Result<RemapState, DeviceError> {
        let target_profile = profile.min(5); // 0..=5
        let hw_profile = target_profile + 1; // 実機パケット用 1..=6
        let dev = Self::open_hid(api)?;
        let mut slots = Vec::with_capacity(PULSAR_BUTTONS.len());

        for (slot_id, btn_id, label, def_func) in PULSAR_BUTTONS {
            // 書込 [00, 04, 01, 06, ...] に対応する読出クエリ (bit7=読出フラグ 0x81)
            let req = [0x00, 0x04, 0x81, 0x06, 0x00, 0x00, hw_profile, *btn_id];
            let action = match Self::query(&dev, &req) {
                Ok(resp) => {
                    tracing::debug!(
                        slot = slot_id,
                        profile = hw_profile,
                        raw = %format!("{:02X?}", &resp[..16]),
                        "Pulsar リマップ読出応答"
                    );
                    // buf[0]=ReportID, buf[1..7]=ヘッダ, buf[7]=profile, buf[8]=btn_id, buf[9]=0x01, buf[10]=func_code
                    let func = resp.get(10).copied().unwrap_or(*def_func);
                    pulsar_func_to_action(func)
                }
                Err(e) => {
                    tracing::warn!(
                        slot = slot_id,
                        profile = hw_profile,
                        error = %e,
                        "Pulsar リマップ読出フォールバック"
                    );
                    pulsar_func_to_action(*def_func)
                }
            };

            slots.push(RemapSlot {
                slot_id: (*slot_id).to_string(),
                label: (*label).to_string(),
                row: None,
                col: None,
                action,
            });
        }

        Ok(RemapState {
            device_id: self.id().to_string(),
            profile: target_profile,
            layer: 0,
            capabilities: self.remap_capabilities().unwrap(),
            slots,
        })
    }

    fn write_remap(
        &self,
        api: &HidApi,
        profile: u8,
        _layer: u8,
        slot_id: &str,
        action: &RemapAction,
    ) -> Result<(), DeviceError> {
        let hw_profile = profile.min(5) + 1;
        let (btn_id, def_func) = pulsar_slot_info(slot_id)?;
        let func_code = pulsar_action_to_func(action, def_func)?;
        let dev = Self::open_hid(api)?;

        let req = [
            0x00, 0x04, 0x01, 0x06, 0x00, 0x00, hw_profile, btn_id, 0x01, func_code,
        ];
        let resp = Self::query(&dev, &req)?;
        tracing::debug!(
            slot = slot_id,
            profile = hw_profile,
            func = format!("0x{func_code:02X}"),
            raw = %format!("{:02X?}", &resp[..16]),
            "Pulsar リマップ書込応答"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulsar_action_roundtrip() {
        let back = RemapAction::MouseButton {
            button: "back".to_string(),
        };
        let code = pulsar_action_to_func(&back, 0x04).unwrap();
        assert_eq!(code, 0x04);
        assert_eq!(pulsar_func_to_action(code), back);

        let dpi = RemapAction::Special {
            code: "dpi_cycle".to_string(),
        };
        let dpi_code = pulsar_action_to_func(&dpi, 0x0b).unwrap();
        assert_eq!(dpi_code, 0x0b);
        assert_eq!(pulsar_func_to_action(dpi_code), dpi);
    }
}
