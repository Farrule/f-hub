use crate::devices::driver::DeviceDriver;
use crate::model::{
    BatteryInfo, Capabilities, ChargingState, ConnectionMode, DeviceError, DeviceKind,
    DevicePresence, ProfileResult,
};
use crate::remap::keycodes::{
    hid_mask_to_modifiers, hid_to_key_name, key_name_to_hid, modifiers_to_hid_mask,
};
use crate::remap::types::{
    ActionCategory, RemapAction, RemapCapabilities, RemapKind, RemapSlot, RemapState,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::thread;
use std::time::Duration;

const VID: u16 = 0x3434;
const PID_WIRED: u16 = 0xd049;
const PID_24G: u16 = 0xd028;

/// M6 8K の主要ボタン定義 (slot_id, btn_idx, 表示ラベル)
const M6_BUTTONS: &[(&str, u8, &str)] = &[
    ("btn_00", 0x00, "左クリック"),
    ("btn_01", 0x01, "右クリック"),
    ("btn_02", 0x02, "中クリック (ホイール)"),
    ("btn_03", 0x03, "サイド戻る"),
    ("btn_04", 0x04, "サイド進む"),
    ("btn_05", 0x05, "DPI / 拡張ボタン 1"),
    ("btn_06", 0x06, "チルト左 / 拡張 2"),
    ("btn_07", 0x07, "チルト右 / 拡張 3"),
    ("btn_08", 0x08, "サムホイール上 / 拡張 4"),
    ("btn_09", 0x09, "サムホイール下 / 拡張 5"),
];

fn m6_slot_to_index(slot_id: &str) -> Result<u8, DeviceError> {
    if let Some((_, idx, _)) = M6_BUTTONS.iter().find(|(id, _, _)| *id == slot_id) {
        return Ok(*idx);
    }
    if let Some(hex) = slot_id.strip_prefix("btn_")
        && let Ok(idx) = u8::from_str_radix(hex, 16)
    {
        return Ok(idx);
    }
    Err(DeviceError::Communication(format!(
        "M6 8K の未知のボタン ID です: {slot_id}"
    )))
}

/// M6 8K の 4 バイトアクション (type, d0, d1, d2) -> RemapAction
fn m6_bytes_to_action(action_type: u8, d0: u8, d1: u8, d2: u8) -> RemapAction {
    match action_type {
        0x00 => RemapAction::Default,
        0x01 => {
            let btn = match d0 {
                0x01 => Some("left"),
                0x02 => Some("right"),
                0x04 => Some("middle"),
                0x08 => Some("back"),
                0x10 => Some("forward"),
                _ => None,
            };
            match btn {
                Some(b) => RemapAction::MouseButton {
                    button: b.to_string(),
                },
                None => RemapAction::Raw {
                    hex: format!("0x{action_type:02X}{d0:02X}{d1:02X}{d2:02X}"),
                },
            }
        }
        0x02 => {
            if let Some(key_name) = hid_to_key_name(d1) {
                RemapAction::Key {
                    key: key_name.to_string(),
                    modifiers: hid_mask_to_modifiers(d0),
                }
            } else {
                RemapAction::Raw {
                    hex: format!("0x{action_type:02X}{d0:02X}{d1:02X}{d2:02X}"),
                }
            }
        }
        0x08 if d0 == 0x07 => {
            if let Some(key_name) = hid_to_key_name(d2) {
                RemapAction::Key {
                    key: key_name.to_string(),
                    modifiers: hid_mask_to_modifiers(d1),
                }
            } else {
                RemapAction::Raw {
                    hex: format!("0x{action_type:02X}{d0:02X}{d1:02X}{d2:02X}"),
                }
            }
        }
        _ => RemapAction::Raw {
            hex: format!("0x{action_type:02X}{d0:02X}{d1:02X}{d2:02X}"),
        },
    }
}

/// RemapAction -> M6 8K の 4 バイトアクション (type, d0, d1, d2)
fn m6_action_to_bytes(action: &RemapAction) -> Result<[u8; 4], DeviceError> {
    match action {
        RemapAction::Default | RemapAction::Disabled => Ok([0x00, 0x00, 0x00, 0x00]),
        RemapAction::MouseButton { button } => {
            let code = match button.as_str() {
                "left" => 0x01,
                "right" => 0x02,
                "middle" => 0x04,
                "back" => 0x08,
                "forward" => 0x10,
                other => {
                    return Err(DeviceError::Communication(format!(
                        "M6 8K で未対応のマウスボタンです: {other}"
                    )));
                }
            };
            Ok([0x01, code, 0x00, 0x00])
        }
        RemapAction::Key { key, modifiers } => {
            let hid = key_name_to_hid(key)
                .ok_or_else(|| DeviceError::Communication(format!("未対応のキー名です: {key}")))?;
            let mod_mask = modifiers_to_hid_mask(modifiers);
            Ok([0x02, mod_mask, hid, 0x00])
        }
        RemapAction::Raw { hex } => {
            let trimmed = hex.trim_start_matches("0x").trim_start_matches("0X");
            let val = u32::from_str_radix(trimmed, 16).map_err(|_| {
                DeviceError::Communication(format!("不正な 32bit Raw コードです: {hex}"))
            })?;
            Ok(val.to_be_bytes())
        }
        other => Err(DeviceError::Communication(format!(
            "M6 8K はこのアクション種別に未対応です: {other:?}"
        ))),
    }
}

pub struct KeychronM68k;

impl KeychronM68k {
    fn find_info(api: &HidApi) -> Option<(&DeviceInfo, ConnectionMode)> {
        // 有線接続中はドングル側が応答しないため有線 PID を優先
        if let Some(wired) = api.device_list().find(|d| {
            d.vendor_id() == VID
                && d.product_id() == PID_WIRED
                && d.interface_number() == 4
                && d.usage_page() == 0xffc1
        }) {
            return Some((wired, ConnectionMode::Wired));
        }

        api.device_list()
            .find(|d| {
                d.vendor_id() == VID
                    && d.product_id() == PID_24G
                    && d.interface_number() == 4
                    && d.usage_page() == 0xffc1
            })
            .map(|d| (d, ConnectionMode::Wireless24G))
    }

    fn open_hid(api: &HidApi) -> Result<HidDevice, DeviceError> {
        let (info, _) = Self::find_info(api).ok_or(DeviceError::Disconnected)?;
        info.open_device(api)
            .map_err(|e| DeviceError::Communication(format!("オープン失敗: {e}")))
    }

    fn exchange_b3(dev: &HidDevice, req: &[u8; 64]) -> Result<([u8; 64], usize), DeviceError> {
        dev.write(req)
            .map_err(|e| DeviceError::Communication(format!("write失敗: {e}")))?;

        let mut buf = [0u8; 64];
        let n = dev
            .read_timeout(&mut buf, 500)
            .map_err(|e| DeviceError::Communication(format!("read失敗: {e}")))?;

        if n == 0 {
            return Err(DeviceError::Communication(
                "無応答（スリープ中または未接続）".to_string(),
            ));
        }
        Ok((buf, n))
    }
}

impl DeviceDriver for KeychronM68k {
    fn id(&self) -> &'static str {
        "m6-8k"
    }

    fn name(&self) -> &'static str {
        "Keychron M6 8K"
    }

    fn kind(&self) -> DeviceKind {
        DeviceKind::Mouse
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            battery: true,
            profile: true,
            profile_slots: Some((1, 5)),
            remap: true,
            wired_only_control: false,
        }
    }

    fn probe(&self, api: &HidApi) -> DevicePresence {
        match Self::find_info(api) {
            Some((info, mode)) => DevicePresence {
                mode,
                vid: Some(info.vendor_id()),
                pid: Some(info.product_id()),
                product_name: info.product_string().map(ToOwned::to_owned),
            },
            None => DevicePresence::disconnected(),
        }
    }

    fn read_battery(&self, api: &HidApi) -> Result<BatteryInfo, DeviceError> {
        let dev = Self::open_hid(api)?;

        let mut pkt = [0u8; 64];
        pkt[0] = 0xb3; // Report ID 179
        pkt[1] = 0x06;
        pkt[2] = 0x00;

        let (buf, n) = Self::exchange_b3(&dev, &pkt)?;

        if n >= 21 && buf[0] == 0xb4 && buf[1] == 0x06 {
            let raw = buf[20];
            let charging = if (raw & 0x80) != 0 {
                ChargingState::Charging
            } else {
                ChargingState::Discharging
            };
            let percent = raw & 0x7f;
            Ok(BatteryInfo {
                percent: Some(percent),
                charging: Some(charging),
                note: None,
            })
        } else {
            Err(DeviceError::Communication(format!(
                "想定外応答 ({n}B): {:02x?}",
                &buf[..n.min(8)]
            )))
        }
    }

    fn switch_profile(&self, api: &HidApi, slot: u8) -> Result<ProfileResult, DeviceError> {
        if !(1..=5).contains(&slot) {
            return Err(DeviceError::Communication(
                "M6 8K のプロファイル番号は 1〜5 を指定してください".to_string(),
            ));
        }
        let dev = Self::open_hid(api)?;

        let mut pkt = [0u8; 64];
        pkt[0] = 0xb5; // Report ID 181
        pkt[1] = 0x0e;
        pkt[2] = 0x01;
        pkt[3] = slot;

        dev.write(&pkt)
            .map_err(|e| DeviceError::Communication(format!("write失敗: {e}")))?;

        let mut buf = [0u8; 64];
        let resp_info = match dev.read_timeout(&mut buf, 500) {
            Ok(n) if n > 0 => format!("resp({n}B)={:02x?}", &buf[..n.min(8)]),
            Ok(_) => "応答なし(送信完了)".to_string(),
            Err(e) => format!("readスキップ({e})"),
        };

        Ok(ProfileResult {
            slot,
            message: format!("プロファイル {slot} へ切替送信 ({resp_info})"),
        })
    }

    fn remap_capabilities(&self) -> Option<RemapCapabilities> {
        Some(RemapCapabilities {
            kind: RemapKind::MouseButtons,
            profile_count: 5,
            layer_count: 1,
            rows: None,
            cols: None,
            writable: true,
            notice: Some(
                "オンボードプロファイル 1〜5 を切り替えてボタン割当を読み書きします。".to_string(),
            ),
            supported_categories: vec![
                ActionCategory::Mouse,
                ActionCategory::Key,
                ActionCategory::Shortcut,
            ],
        })
    }

    fn read_remap(&self, api: &HidApi, profile: u8, _layer: u8) -> Result<RemapState, DeviceError> {
        let target_profile = profile.min(4); // 0..=4 -> プロファイル 1..=5
        self.switch_profile(api, target_profile + 1)?;
        thread::sleep(Duration::from_millis(80));

        let dev = Self::open_hid(api)?;
        let mut slots = Vec::with_capacity(M6_BUTTONS.len());

        for (slot_id, btn_idx, label) in M6_BUTTONS {
            let mut req = [0u8; 64];
            req[0] = 0xb3;
            req[1] = 0x62;
            req[2] = *btn_idx;
            req[3] = 0x00;

            let mut matched = None;
            for attempt in 0..3 {
                if attempt > 0 {
                    thread::sleep(Duration::from_millis(50));
                }
                if let Ok((buf, n)) = Self::exchange_b3(&dev, &req)
                    && n >= 8
                    && buf[0] == 0xb4
                    && buf[1] == 0x62
                {
                    matched = Some((buf, n));
                    break;
                }
            }

            let (buf, n) = matched.ok_or_else(|| {
                DeviceError::Communication(format!(
                    "M6 8K ボタン {slot_id} (0x{btn_idx:02X}) の読出応答がありません"
                ))
            })?;

            tracing::debug!(
                slot = slot_id,
                raw = %format!("{:02X?}", &buf[..n.min(12)]),
                "M6 8K リマップ読出応答"
            );

            // 応答ペイロード [4..8] = [type, d0, d1, d2]
            let action = m6_bytes_to_action(buf[4], buf[5], buf[6], buf[7]);
            slots.push(RemapSlot {
                slot_id: (*slot_id).to_string(),
                label: (*label).to_string(),
                row: None,
                col: None,
                action,
            });

            // 2.4G 連続読出でのパケット落ち防止
            thread::sleep(Duration::from_millis(45));
        }

        Ok(RemapState {
            device_id: self.id().to_string(),
            profile: target_profile, // 追加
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
        let target_profile = profile.min(4);
        self.switch_profile(api, target_profile + 1)?;
        thread::sleep(Duration::from_millis(80));

        let btn_idx = m6_slot_to_index(slot_id)?;
        let [act_type, d0, d1, d2] = m6_action_to_bytes(action)?;
        let dev = Self::open_hid(api)?;

        let mut req = [0u8; 64];
        req[0] = 0xb3;
        req[1] = 0x52;
        req[2] = btn_idx;
        req[3] = 0x00;
        req[4] = act_type;
        req[5] = d0;
        req[6] = d1;
        req[7] = d2;

        let mut last_err = None;
        for attempt in 0..3 {
            if attempt > 0 {
                thread::sleep(Duration::from_millis(50));
            }
            match Self::exchange_b3(&dev, &req) {
                Ok((buf, n)) => {
                    tracing::debug!(
                        slot = slot_id,
                        raw = %format!("{:02X?}", &buf[..n.min(12)]),
                        "M6 8K リマップ書込応答"
                    );
                    thread::sleep(Duration::from_millis(50));
                    return Ok(());
                }
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.unwrap_or_else(|| {
            DeviceError::Communication("M6 8K リマップ書込の応答がありません".to_string())
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m6_action_roundtrip() {
        let back = RemapAction::MouseButton {
            button: "back".to_string(),
        };
        let bytes = m6_action_to_bytes(&back).unwrap();
        assert_eq!(bytes, [0x01, 0x08, 0x00, 0x00]);
        assert_eq!(
            m6_bytes_to_action(bytes[0], bytes[1], bytes[2], bytes[3]),
            back
        );

        let shortcut = RemapAction::Key {
            key: "C".to_string(),
            modifiers: vec!["Ctrl".to_string()],
        };
        let kb = m6_action_to_bytes(&shortcut).unwrap();
        assert_eq!(kb, [0x02, 0x01, 0x06, 0x00]);
        assert_eq!(m6_bytes_to_action(kb[0], kb[1], kb[2], kb[3]), shortcut);
    }
}
