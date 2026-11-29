use crate::devices::driver::DeviceDriver;
use crate::model::{Capabilities, ConnectionMode, DeviceError, DeviceKind, DevicePresence};
use crate::protocols::via::{self, MatrixKeyDef};
use crate::remap::keycodes::{action_to_qmk, qmk_to_action};
use crate::remap::types::{RemapAction, RemapCapabilities, RemapSlot, RemapState};
use hidapi::{DeviceInfo, HidApi};

const VID: u16 = 0x36b0;
const PID_WIRED: u16 = 0x3124;
const PID_24G: u16 = 0x3002;

const NOVA_KINE_ROWS: u8 = 5;
const NOVA_KINE_COLS: u8 = 12;

/// LK-KINE.JSON の layouts.keymap に定義された全 37 キーのマトリクス座標
const NOVA_KINE_KEYS: &[MatrixKeyDef] = &[
    // Group 0
    MatrixKeyDef {
        row: 0,
        col: 0,
        label: "R0C0",
    },
    MatrixKeyDef {
        row: 1,
        col: 0,
        label: "R1C0",
    },
    MatrixKeyDef {
        row: 2,
        col: 0,
        label: "R2C0",
    },
    MatrixKeyDef {
        row: 3,
        col: 0,
        label: "R3C0",
    },
    // Group 1
    MatrixKeyDef {
        row: 0,
        col: 1,
        label: "R0C1",
    },
    MatrixKeyDef {
        row: 1,
        col: 2,
        label: "R1C2",
    },
    MatrixKeyDef {
        row: 1,
        col: 1,
        label: "R1C1",
    },
    MatrixKeyDef {
        row: 2,
        col: 1,
        label: "R2C1",
    },
    MatrixKeyDef {
        row: 2,
        col: 2,
        label: "R2C2",
    },
    MatrixKeyDef {
        row: 3,
        col: 1,
        label: "R3C1",
    },
    // Group 2
    MatrixKeyDef {
        row: 0,
        col: 2,
        label: "R0C2",
    },
    MatrixKeyDef {
        row: 0,
        col: 3,
        label: "R0C3",
    },
    MatrixKeyDef {
        row: 1,
        col: 3,
        label: "R1C3",
    },
    MatrixKeyDef {
        row: 2,
        col: 3,
        label: "R2C3",
    },
    MatrixKeyDef {
        row: 3,
        col: 2,
        label: "R3C2",
    },
    MatrixKeyDef {
        row: 3,
        col: 3,
        label: "R3C3",
    },
    MatrixKeyDef {
        row: 4,
        col: 9,
        label: "R4C9",
    },
    // Group 3
    MatrixKeyDef {
        row: 0,
        col: 4,
        label: "R0C4",
    },
    MatrixKeyDef {
        row: 0,
        col: 5,
        label: "R0C5",
    },
    MatrixKeyDef {
        row: 1,
        col: 4,
        label: "R1C4",
    },
    MatrixKeyDef {
        row: 2,
        col: 4,
        label: "R2C4",
    },
    MatrixKeyDef {
        row: 3,
        col: 4,
        label: "R3C4",
    },
    MatrixKeyDef {
        row: 4,
        col: 10,
        label: "R4C10",
    },
    MatrixKeyDef {
        row: 3,
        col: 5,
        label: "R3C5",
    },
    // Group 4
    MatrixKeyDef {
        row: 0,
        col: 6,
        label: "R0C6",
    },
    MatrixKeyDef {
        row: 0,
        col: 7,
        label: "R0C7",
    },
    MatrixKeyDef {
        row: 1,
        col: 6,
        label: "R1C6",
    },
    MatrixKeyDef {
        row: 2,
        col: 6,
        label: "R2C6",
    },
    MatrixKeyDef {
        row: 3,
        col: 6,
        label: "R3C6",
    },
    MatrixKeyDef {
        row: 4,
        col: 11,
        label: "R4C11",
    },
    // Group 5
    MatrixKeyDef {
        row: 0,
        col: 8,
        label: "R0C8",
    },
    MatrixKeyDef {
        row: 1,
        col: 8,
        label: "R1C8",
    },
    MatrixKeyDef {
        row: 1,
        col: 7,
        label: "R1C7",
    },
    MatrixKeyDef {
        row: 2,
        col: 7,
        label: "R2C7",
    },
    MatrixKeyDef {
        row: 2,
        col: 8,
        label: "R2C8",
    },
    MatrixKeyDef {
        row: 3,
        col: 8,
        label: "R3C8",
    },
    MatrixKeyDef {
        row: 3,
        col: 7,
        label: "R3C7",
    },
];

fn parse_encoder_slot(slot_id: &str) -> Option<(u8, bool)> {
    match slot_id {
        "enc_0_ccw" => Some((0, false)),
        "enc_0_cw" => Some((0, true)),
        _ => None,
    }
}

pub struct LuminkeyNovaKine;

impl LuminkeyNovaKine {
    fn find_info(api: &HidApi) -> Option<(&DeviceInfo, ConnectionMode)> {
        // VIA 通信可能な有線接続を優先検出
        if let Some(wired) = api.device_list().find(|d| {
            d.vendor_id() == VID
                && d.product_id() == PID_WIRED
                && d.usage_page() == 0xff60
                && d.usage() == 0x0061
        }) {
            return Some((wired, ConnectionMode::Wired));
        }

        api.device_list()
            .find(|d| {
                d.vendor_id() == VID
                    && d.product_id() == PID_24G
                    && d.usage_page() == 0xff60
                    && d.usage() == 0x0061
            })
            .map(|d| (d, ConnectionMode::Wireless24G))
    }
}

impl DeviceDriver for LuminkeyNovaKine {
    fn id(&self) -> &'static str {
        "luminkey"
    }

    fn name(&self) -> &'static str {
        "LUMINKEY NOVA KINE"
    }

    fn kind(&self) -> DeviceKind {
        DeviceKind::Keyboard
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            battery: false,
            profile: false,
            profile_slots: None,
            remap: true,
            wired_only_control: true,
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

    fn remap_capabilities(&self) -> Option<RemapCapabilities> {
        Some(via::build_via_capabilities(
            NOVA_KINE_ROWS,
            NOVA_KINE_COLS,
            4,
            true,
            Some("有線 (USB) 接続時のみ VIA リマップの読み書きに対応しています。".to_string()),
        ))
    }

    fn read_remap(&self, api: &HidApi, _profile: u8, layer: u8) -> Result<RemapState, DeviceError> {
        let (info, mode) = Self::find_info(api).ok_or(DeviceError::Disconnected)?;
        if mode != ConnectionMode::Wired {
            return Ok(RemapState {
                device_id: self.id().to_string(),
                profile: 0, // 追加
                layer,
                capabilities: via::build_via_capabilities(
                    NOVA_KINE_ROWS,
                    NOVA_KINE_COLS,
                    4,
                    false,
                    Some(
                        "現在 2.4G 接続中です。LUMINKEY NOVA KINE のリマップ読み書きには有線 (USB) 接続が必要です。"
                            .to_string(),
                    ),
                ),
                slots: Vec::new(),
            });
        }

        let dev = info
            .open_device(api)
            .map_err(|e| DeviceError::Communication(format!("オープン失敗: {e}")))?;

        let layer_count = via::get_layer_count(&dev).unwrap_or(4);
        let target_layer = layer.min(layer_count.saturating_sub(1));
        let matrix = via::read_layer_matrix(&dev, target_layer, NOVA_KINE_ROWS, NOVA_KINE_COLS)?;

        let mut state = via::build_via_remap_state(
            self.id(),
            target_layer,
            NOVA_KINE_ROWS,
            NOVA_KINE_COLS,
            layer_count,
            &matrix,
            NOVA_KINE_KEYS,
            Some("有線接続中 (VIA v12 準拠 / 37キー + エンコーダー e0)".to_string()),
        );

        // ロータリーエンコーダー e0 (CCW / CW) の読み出し
        if let Ok(ccw) = via::get_encoder_keycode(&dev, target_layer, 0, false) {
            state.slots.push(RemapSlot {
                slot_id: "enc_0_ccw".to_string(),
                label: "Encoder 反時計回り".to_string(),
                row: None,
                col: None,
                action: qmk_to_action(ccw),
            });
        }
        if let Ok(cw) = via::get_encoder_keycode(&dev, target_layer, 0, true) {
            state.slots.push(RemapSlot {
                slot_id: "enc_0_cw".to_string(),
                label: "Encoder 時計回り".to_string(),
                row: None,
                col: None,
                action: qmk_to_action(cw),
            });
        }

        Ok(state)
    }

    fn write_remap(
        &self,
        api: &HidApi,
        _profile: u8,
        layer: u8,
        slot_id: &str,
        action: &RemapAction,
    ) -> Result<(), DeviceError> {
        let (info, mode) = Self::find_info(api).ok_or(DeviceError::Disconnected)?;
        if mode != ConnectionMode::Wired {
            return Err(DeviceError::Communication(
                "LUMINKEY NOVA KINE のリマップ書き込みは有線 (USB) 接続時のみ対応しています"
                    .to_string(),
            ));
        }

        let dev = info
            .open_device(api)
            .map_err(|e| DeviceError::Communication(format!("オープン失敗: {e}")))?;

        if let Some((enc_id, cw)) = parse_encoder_slot(slot_id) {
            let qmk = action_to_qmk(action).map_err(DeviceError::Communication)?;
            via::set_encoder_keycode(&dev, layer, enc_id, cw, qmk)
        } else {
            via::write_via_slot(&dev, layer, slot_id, action)
        }
    }
}
