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

const VID: u16 = 0x388d;
const PID_WIRED: u16 = 0x0024;
const PID_24G: u16 = 0x0025;

/// `hyzen_AABBCC` 形式のスロット ID を 3 バイト位置座標へ変換する
fn parse_hyzen_slot(slot_id: &str) -> Result<[u8; 3], DeviceError> {
    let hex = slot_id.strip_prefix("hyzen_").ok_or_else(|| {
        DeviceError::Communication(format!("Hyzen の不正なスロット ID です: {slot_id}"))
    })?;
    if hex.len() != 6 {
        return Err(DeviceError::Communication(format!(
            "Hyzen スロット ID は hyzen_XXXXXX (6桁16進) で指定してください: {slot_id}"
        )));
    }
    let b0 = u8::from_str_radix(&hex[0..2], 16)
        .map_err(|_| DeviceError::Communication(format!("不正な16進値です: {slot_id}")))?;
    let b1 = u8::from_str_radix(&hex[2..4], 16)
        .map_err(|_| DeviceError::Communication(format!("不正な16進値です: {slot_id}")))?;
    let b2 = u8::from_str_radix(&hex[4..6], 16)
        .map_err(|_| DeviceError::Communication(format!("不正な16進値です: {slot_id}")))?;
    Ok([b0, b1, b2])
}

/// Hyzen の 3 バイトアクション [kind, mod_mask, hid] -> RemapAction
fn hyzen_bytes_to_action(kind: u8, mod_mask: u8, hid: u8) -> RemapAction {
    if kind == 0x20 {
        if hid == 0x00 && mod_mask == 0x00 {
            return RemapAction::Disabled;
        }
        if let Some(key_name) = hid_to_key_name(hid) {
            return RemapAction::Key {
                key: key_name.to_string(),
                modifiers: hid_mask_to_modifiers(mod_mask),
            };
        }
    }
    RemapAction::Raw {
        hex: format!("0x{kind:02X}{mod_mask:02X}{hid:02X}"),
    }
}

/// RemapAction -> Hyzen の 3 バイトアクション [kind, mod_mask, hid]
fn hyzen_action_to_bytes(action: &RemapAction) -> Result<[u8; 3], DeviceError> {
    match action {
        RemapAction::Default | RemapAction::Disabled => Ok([0x20, 0x00, 0x00]),
        RemapAction::Key { key, modifiers } => {
            let hid = key_name_to_hid(key)
                .ok_or_else(|| DeviceError::Communication(format!("未対応のキー名です: {key}")))?;
            let mod_mask = modifiers_to_hid_mask(modifiers);
            Ok([0x20, mod_mask, hid])
        }
        RemapAction::Raw { hex } => {
            let trimmed = hex.trim_start_matches("0x").trim_start_matches("0X");
            if trimmed.len() != 6 {
                return Err(DeviceError::Communication(format!(
                    "Hyzen の Raw コードは 6 桁 16 進 (例: 0x200106) で指定してください: {hex}"
                )));
            }
            let b0 = u8::from_str_radix(&trimmed[0..2], 16)
                .map_err(|_| DeviceError::Communication(format!("不正な Raw コード: {hex}")))?;
            let b1 = u8::from_str_radix(&trimmed[2..4], 16)
                .map_err(|_| DeviceError::Communication(format!("不正な Raw コード: {hex}")))?;
            let b2 = u8::from_str_radix(&trimmed[4..6], 16)
                .map_err(|_| DeviceError::Communication(format!("不正な Raw コード: {hex}")))?;
            Ok([b0, b1, b2])
        }
        other => Err(DeviceError::Communication(format!(
            "Lofree Hyzen はこのアクション種別に未対応です: {other:?}"
        ))),
    }
}

pub struct LofreeHyzen;

impl LofreeHyzen {
    fn is_control_col(d: &DeviceInfo) -> bool {
        d.usage_page() == 0xff1c
            && d.usage() == 0x0092
            && d.path()
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("col04")
    }

    fn find_info(api: &HidApi) -> Option<(&DeviceInfo, ConnectionMode)> {
        if let Some(wired) = api.device_list().find(|d| {
            d.vendor_id() == VID && d.product_id() == PID_WIRED && Self::is_control_col(d)
        }) {
            return Some((wired, ConnectionMode::Wired));
        }

        api.device_list()
            .find(|d| d.vendor_id() == VID && d.product_id() == PID_24G && Self::is_control_col(d))
            .map(|d| (d, ConnectionMode::Wireless24G))
    }

    fn send_step(dev: &HidDevice, payload: &[u8]) -> Result<[u8; 64], DeviceError> {
        let mut pkt = [0u8; 64];
        pkt[0] = 0x04;
        pkt[1..1 + payload.len()].copy_from_slice(payload);

        dev.write(&pkt)
            .map_err(|e| DeviceError::Communication(format!("write失敗: {e}")))?;

        let mut resp = [0u8; 64];
        let n = dev
            .read_timeout(&mut resp, 500)
            .map_err(|e| DeviceError::Communication(format!("read失敗: {e}")))?;
        if n == 0 {
            return Err(DeviceError::Communication("無応答".to_string()));
        }
        Ok(resp)
    }
}

impl DeviceDriver for LofreeHyzen {
    fn id(&self) -> &'static str {
        "hyzen"
    }

    fn name(&self) -> &'static str {
        "Lofree Hyzen"
    }

    fn kind(&self) -> DeviceKind {
        DeviceKind::Keyboard
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            battery: true,
            profile: true,
            profile_slots: Some((1, 7)),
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
        let (info, mode) = Self::find_info(api).ok_or(DeviceError::Disconnected)?;
        let dev = info
            .open_device(api)
            .map_err(|e| DeviceError::Communication(format!("オープン失敗: {e}")))?;

        // Report 0x04 トランザクション: START -> (2.4Gのみ ONLINE) -> BATTERY -> END
        Self::send_step(&dev, &[0x00, 0x00, 0x01])?;

        let result = (|| {
            if mode == ConnectionMode::Wireless24G {
                let online = Self::send_step(&dev, &[0x00, 0x00, 0xaa])?;
                if online[8] == 0x00 {
                    return Err(DeviceError::Communication(
                        "オフライン/スリープ中".to_string(),
                    ));
                }
            }
            let bat = Self::send_step(&dev, &[0x00, 0x00, 0x1a])?;
            let percent = bat[8];
            let charging = if mode == ConnectionMode::Wired {
                Some(ChargingState::Charging)
            } else {
                None
            };
            Ok(BatteryInfo {
                percent: Some(percent),
                charging,
                note: None,
            })
        })();

        // 成否にかかわらず END を送ってトランザクションを閉じる
        let _ = Self::send_step(&dev, &[0x00, 0x00, 0x02]);
        result
    }

    fn switch_profile(&self, api: &HidApi, slot: u8) -> Result<ProfileResult, DeviceError> {
        if !(1..=7).contains(&slot) {
            return Err(DeviceError::Communication(
                "Lofree Hyzen のプロファイル番号は 1〜7 を指定してください".to_string(),
            ));
        }
        let hw_slot = slot - 1; // 実機プロトコル用 0..=6
        let (info, _) = Self::find_info(api).ok_or(DeviceError::Disconnected)?;
        let dev = info
            .open_device(api)
            .map_err(|e| DeviceError::Communication(format!("オープン失敗: {e}")))?;

        Self::send_step(&dev, &[0x00, 0x00, 0x01])?;
        let res = Self::send_step(&dev, &[0x00, 0x00, 0x06, 0x01, 0x00, 0x00, 0x00, hw_slot]);
        let _ = Self::send_step(&dev, &[0x00, 0x00, 0x02]);

        let resp = res?;
        Ok(ProfileResult {
            slot,
            message: format!("プロファイル {slot} へ切替完了 (resp={:02x?})", &resp[..10]),
        })
    }

    fn remap_capabilities(&self) -> Option<RemapCapabilities> {
        Some(RemapCapabilities {
            kind: RemapKind::KeyMatrix,
            profile_count: 7, // 設定 #01〜#07
            layer_count: 1,
            rows: None,
            cols: None,
            writable: true,
            notice: Some(
                "Lofree Hyzen 独自プロトコル (0x08 読出 / 0x09 書込) で読み書きします。"
                    .to_string(),
            ),
            supported_categories: vec![ActionCategory::Key, ActionCategory::Shortcut],
        })
    }

    fn read_remap(&self, api: &HidApi, profile: u8, _layer: u8) -> Result<RemapState, DeviceError> {
        const CHUNK_LEN: u8 = 0x36;
        const CHUNK_COUNT: u32 = 7;

        let target_profile = profile.min(6);
        // 独立トランザクション (0x01 -> 0x06 -> 0x02) で確実に切り替えてから少し待つ
        self.switch_profile(api, target_profile + 1)?;
        thread::sleep(Duration::from_millis(100));

        let (info, mode) = Self::find_info(api).ok_or(DeviceError::Disconnected)?;
        let dev = info
            .open_device(api)
            .map_err(|e| DeviceError::Communication(format!("オープン失敗: {e}")))?;

        Self::send_step(&dev, &[0x00, 0x00, 0x01])?;

        let result = (|| {
            if mode == ConnectionMode::Wireless24G {
                let online = Self::send_step(&dev, &[0x00, 0x00, 0xaa])?;
                if online[8] == 0x00 {
                    return Err(DeviceError::Communication(
                        "オフライン/スリープ中".to_string(),
                    ));
                }
            }

            // 既存の switch_profile と同じ 0x06 形式で対象プロファイルへ切替
            // Self::send_step(
            //     &dev,
            //     &[0x00, 0x00, 0x06, 0x01, 0x00, 0x00, 0x00, target_profile],
            // )?;

            let mut slots = Vec::new();
            for chunk_idx in 0..CHUNK_COUNT {
                let base_addr = chunk_idx * (CHUNK_LEN as u32);
                let [a0, a1, a2, _] = base_addr.to_le_bytes();
                let resp = Self::send_step(&dev, &[0x00, 0x00, 0x08, CHUNK_LEN, a0, a1, a2])?;
                let data = &resp[8..8 + (CHUNK_LEN as usize)];

                for (i, &entry) in data.as_chunks::<3>().0.iter().enumerate() {
                    if entry == [0x00, 0x00, 0x00] || entry == [0xFF, 0xFF, 0xFF] {
                        continue;
                    }
                    let addr = base_addr + (i as u32) * 3;
                    let [p0, p1, p2, _] = addr.to_le_bytes();
                    let action = hyzen_bytes_to_action(entry[0], entry[1], entry[2]);
                    let key_idx = (addr / 3) as usize;

                    slots.push(RemapSlot {
                        slot_id: format!("hyzen_{p0:02x}{p1:02x}{p2:02x}"),
                        label: format!("Key #{key_idx:03}"),
                        row: None,
                        col: None,
                        action,
                    });
                }
            }

            Ok(RemapState {
                device_id: self.id().to_string(),
                profile: target_profile,
                layer: 0,
                capabilities: self.remap_capabilities().unwrap(),
                slots,
            })
        })();

        let _ = Self::send_step(&dev, &[0x00, 0x00, 0x02]);
        result
    }

    fn write_remap(
        &self,
        api: &HidApi,
        profile: u8,
        _layer: u8,
        slot_id: &str,
        action: &RemapAction,
    ) -> Result<(), DeviceError> {
        let target_profile = profile.min(6);
        let [p0, p1, p2] = parse_hyzen_slot(slot_id)?;
        let [kind, mod_mask, hid] = hyzen_action_to_bytes(action)?;
        let (info, mode) = Self::find_info(api).ok_or(DeviceError::Disconnected)?;
        let dev = info
            .open_device(api)
            .map_err(|e| DeviceError::Communication(format!("オープン失敗: {e}")))?;

        Self::send_step(&dev, &[0x00, 0x00, 0x01])?;

        let res = (|| {
            if mode == ConnectionMode::Wireless24G {
                let online = Self::send_step(&dev, &[0x00, 0x00, 0xaa])?;
                if online[8] == 0x00 {
                    return Err(DeviceError::Communication(
                        "オフライン/スリープ中".to_string(),
                    ));
                }
            }

            Self::send_step(
                &dev,
                &[0x00, 0x00, 0x06, 0x01, 0x00, 0x00, 0x00, target_profile],
            )?;
            Self::send_step(
                &dev,
                &[0x00, 0x00, 0x09, 0x03, p0, p1, p2, kind, mod_mask, hid],
            )
        })();

        let _ = Self::send_step(&dev, &[0x00, 0x00, 0x02]);

        let resp = res?;
        tracing::debug!(
            profile = target_profile,
            slot = slot_id,
            raw = %format!("{:02X?}", &resp[..16]),
            "Hyzen リマップ書込応答"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyzen_slot_and_action_roundtrip() {
        assert_eq!(
            parse_hyzen_slot("hyzen_000102").unwrap(),
            [0x00, 0x01, 0x02]
        );
        assert!(parse_hyzen_slot("r0_c0").is_err());

        let act = RemapAction::Key {
            key: "C".to_string(),
            modifiers: vec!["Ctrl".to_string()],
        };
        let bytes = hyzen_action_to_bytes(&act).unwrap();
        assert_eq!(bytes, [0x20, 0x01, 0x06]);
        assert_eq!(hyzen_bytes_to_action(bytes[0], bytes[1], bytes[2]), act);
    }
}
