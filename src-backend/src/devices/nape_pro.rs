use crate::devices::driver::DeviceDriver;
use crate::model::{
    BatteryInfo, Capabilities, ConnectionMode, DeviceError, DeviceKind, DevicePresence,
};
use crate::protocols::via;
use crate::remap::keycodes::qmk_to_action;
use crate::remap::types::{RemapAction, RemapCapabilities, RemapSlot, RemapState};
use hidapi::{DeviceInfo, HidApi};

const VID: u16 = 0x3434;
const PID_24G: u16 = 0xd026;

/// JSON 未所持のため 0x04 個別読出で自動検出するプローブ範囲
const PROBE_ROWS: u8 = 4;
const PROBE_COLS: u8 = 8;

/// Layer 0 ~ 7
const NAPE_PRO_LAYERS: u8 = 8;

pub struct KeychronNapePro;

impl KeychronNapePro {
    fn find_info(api: &HidApi) -> Option<&DeviceInfo> {
        api.device_list().find(|d| {
            d.vendor_id() == VID
                && d.product_id() == PID_24G
                && d.interface_number() == 3
                && d.usage_page() == 0xff60
                && d.usage() == 0x0061
        })
    }
}

impl DeviceDriver for KeychronNapePro {
    fn id(&self) -> &'static str {
        "nape-pro"
    }

    fn name(&self) -> &'static str {
        "Keychron Nape Pro"
    }

    fn kind(&self) -> DeviceKind {
        DeviceKind::Trackball
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            battery: true,
            profile: false,
            profile_slots: None,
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
        let info = Self::find_info(api).ok_or(DeviceError::Disconnected)?;
        let dev = info
            .open_device(api)
            .map_err(|e| DeviceError::Communication(format!("オープン失敗: {e}")))?;

        let resp =
            via::send_raw_32(&dev, &[0xa7, 0x31], 500).map_err(DeviceError::Communication)?;

        if resp.is_empty() {
            return Err(DeviceError::Communication(
                "無応答（スリープ中の可能性）".to_string(),
            ));
        }
        if resp.len() >= 3 && resp[0] == 0xa7 && resp[1] == 0x31 {
            Ok(BatteryInfo {
                percent: Some(resp[2]),
                charging: None,
                note: None,
            })
        } else {
            Err(DeviceError::Communication(format!(
                "想定外応答: {:02x?}",
                &resp[..resp.len().min(8)]
            )))
        }
    }

    fn remap_capabilities(&self) -> Option<RemapCapabilities> {
        Some(via::build_via_capabilities(
            PROBE_ROWS,
            PROBE_COLS,
            4,
            true,
            Some("2.4G 接続のまま VIA v12 互換リマップの読み書きに対応しています。".to_string()),
        ))
    }

    fn read_remap(&self, api: &HidApi, _profile: u8, layer: u8) -> Result<RemapState, DeviceError> {
        let info = Self::find_info(api).ok_or(DeviceError::Disconnected)?;
        let dev = info
            .open_device(api)
            .map_err(|e| DeviceError::Communication(format!("オープン失敗: {e}")))?;

        let layer_count = via::get_layer_count(&dev)
            .map(|c| c.clamp(1, NAPE_PRO_LAYERS))
            .unwrap_or(NAPE_PRO_LAYERS);
        let target_layer = layer.min(layer_count.saturating_sub(1));

        // まず Layer 0 を 0x04 で走査し、実キーが存在する (row, col) を自動検出
        let mut active_coords: Vec<(u8, u8, u16)> = Vec::new();
        for r in 0..PROBE_ROWS {
            for c in 0..PROBE_COLS {
                let code = match via::get_keycode(&dev, 0, r, c) {
                    Ok(v) => v,
                    Err(e) if r == 0 && c == 0 => return Err(e),
                    Err(_) => continue,
                };
                if code != 0x0000 {
                    tracing::debug!(
                        row = r,
                        col = c,
                        code = format!("0x{code:04X}"),
                        "Nape Pro 有効キー検出"
                    );
                    active_coords.push((r, c, code));
                }
            }
        }

        let mut max_row = 0u8;
        let mut max_col = 0u8;
        let mut slots = Vec::with_capacity(active_coords.len());

        for (r, c, l0_code) in active_coords {
            max_row = max_row.max(r);
            max_col = max_col.max(c);
            let code = if target_layer == 0 {
                l0_code
            } else {
                via::get_keycode(&dev, target_layer, r, c).unwrap_or(0)
            };
            slots.push(RemapSlot {
                slot_id: via::format_matrix_slot(r, c),
                label: format!("Key R{r}C{c}"),
                row: Some(r),
                col: Some(c),
                action: qmk_to_action(code),
            });
        }

        let rows = if slots.is_empty() { 1 } else { max_row + 1 };
        let cols = if slots.is_empty() { 1 } else { max_col + 1 };

        Ok(RemapState {
            device_id: self.id().to_string(),
            profile: 0, // 追加
            layer: target_layer,
            capabilities: via::build_via_capabilities(
                rows,
                cols,
                layer_count,
                true,
                Some("2.4G 接続中 (VIA v12 互換 / 有効キー自動検出)".to_string()),
            ),
            slots,
        })
    }

    fn write_remap(
        &self,
        api: &HidApi,
        _profile: u8,
        layer: u8,
        slot_id: &str,
        action: &RemapAction,
    ) -> Result<(), DeviceError> {
        let info = Self::find_info(api).ok_or(DeviceError::Disconnected)?;
        let dev = info
            .open_device(api)
            .map_err(|e| DeviceError::Communication(format!("オープン失敗: {e}")))?;

        via::write_via_slot(&dev, layer, slot_id, action)
    }
}
