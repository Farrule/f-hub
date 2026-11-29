use crate::model::DeviceError;
use crate::remap::keycodes::{action_to_qmk, qmk_to_action};
use crate::remap::types::{
    ActionCategory, RemapAction, RemapCapabilities, RemapKind, RemapSlot, RemapState,
};
use hidapi::HidDevice;
use std::thread;
use std::time::Duration;

const CMD_GET_KEYCODE: u8 = 0x04;
const CMD_SET_KEYCODE: u8 = 0x05;
const CMD_GET_LAYER_COUNT: u8 = 0x11;
const CMD_GET_KEYMAP_BUFFER: u8 = 0x12;
const CMD_GET_ENCODER_VALUE: u8 = 0x14;
const CMD_SET_ENCODER_VALUE: u8 = 0x15;

/// 1 パケットで取得できるキーマップバッファ上限（32B - ヘッダ4B = 28B = 14キー）
const BUFFER_CHUNK_BYTES: usize = 28;

/// キーボードの物理マトリクス上の 1 キー定義
#[derive(Debug, Clone, Copy)]
pub struct MatrixKeyDef {
    pub row: u8,
    pub col: u8,
    pub label: &'static str,
}

/// VIA 標準 32B Raw HID パケット送受信（Windows hidapi 向けに 33B 送信 / 64B 受信）
#[allow(clippy::too_many_arguments)]
pub fn send_raw_32(dev: &HidDevice, payload: &[u8], timeout_ms: i32) -> Result<Vec<u8>, String> {
    let mut pkt = [0u8; 33];
    pkt[0] = 0x00; // Report ID 0
    let len = payload.len().min(32);
    pkt[1..1 + len].copy_from_slice(&payload[..len]);

    dev.write(&pkt).map_err(|e| format!("write失敗: {e}"))?;

    let mut buf = [0u8; 64];
    let n = dev
        .read_timeout(&mut buf, timeout_ms)
        .map_err(|e| format!("read失敗: {e}"))?;
    Ok(buf[..n].to_vec())
}

/// VIA プロトコルバージョン取得 (0x01)
#[allow(dead_code)]
pub fn get_protocol_version(dev: &HidDevice) -> Result<u16, String> {
    let resp = send_raw_32(dev, &[0x01], 500)?;
    if resp.len() >= 3 && resp[0] == 0x01 {
        Ok(u16::from_be_bytes([resp[1], resp[2]]))
    } else if resp.is_empty() {
        Err("無応答（スリープ中または非対応）".to_string())
    } else {
        Err(format!("想定外応答: {:02x?}", &resp[..resp.len().min(8)]))
    }
}

/// `r{row}_c{col}` 形式のスロット ID を `(row, col)` へ分解する
#[allow(clippy::too_many_arguments)]
pub fn parse_matrix_slot(slot_id: &str) -> Result<(u8, u8), DeviceError> {
    let rest = slot_id.strip_prefix('r').ok_or_else(|| {
        DeviceError::Communication(format!("不正なマトリクススロット ID です: {slot_id}"))
    })?;
    let (r_str, c_str) = rest.split_once("_c").ok_or_else(|| {
        DeviceError::Communication(format!("不正なマトリクススロット ID です: {slot_id}"))
    })?;
    let row = r_str
        .parse::<u8>()
        .map_err(|_| DeviceError::Communication(format!("行番号が不正です: {slot_id}")))?;
    let col = c_str
        .parse::<u8>()
        .map_err(|_| DeviceError::Communication(format!("列番号が不正です: {slot_id}")))?;
    Ok((row, col))
}

/// `(row, col)` から標準スロット ID を生成する
#[allow(clippy::too_many_arguments)]
pub fn format_matrix_slot(row: u8, col: u8) -> String {
    format!("r{row}_c{col}")
}

/// hidapi 応答から先頭 Report ID (0x00) の有無を吸収して 32B ペイロードを取り出す
#[allow(clippy::too_many_arguments)]
fn extract_payload(buf: &[u8], expected_cmd: u8) -> Option<[u8; 32]> {
    if buf.is_empty() {
        return None;
    }
    let payload = if buf[0] == expected_cmd {
        buf
    } else if buf.len() > 1 && buf[0] == 0x00 && buf[1] == expected_cmd {
        &buf[1..]
    } else {
        return None;
    };

    let mut out = [0u8; 32];
    let copy_len = payload.len().min(32);
    out[..copy_len].copy_from_slice(&payload[..copy_len]);
    Some(out)
}

/// VIA Raw HID 32B コマンドを 1 往復実行する（最大 3 回リトライ）
#[allow(clippy::too_many_arguments)]
pub fn exchange_via(dev: &HidDevice, payload: &[u8]) -> Result<[u8; 32], DeviceError> {
    if payload.is_empty() || payload.len() > 32 {
        return Err(DeviceError::Communication(
            "VIA ペイロード長は 1〜32 バイトである必要があります".to_string(),
        ));
    }

    let expected_cmd = payload[0];
    let mut pkt = [0u8; 33];
    pkt[0] = 0x00;
    pkt[1..1 + payload.len()].copy_from_slice(payload);

    let mut last_err = None;
    for attempt in 0..3 {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(25));
        }

        if let Err(e) = dev.write(&pkt) {
            last_err = Some(DeviceError::Communication(format!("VIA write失敗: {e}")));
            continue;
        }

        for _ in 0..4 {
            let mut buf = [0u8; 64];
            match dev.read_timeout(&mut buf, 400) {
                Ok(n) if n > 0 => {
                    if let Some(resp) = extract_payload(&buf[..n], expected_cmd) {
                        return Ok(resp);
                    }
                }
                Ok(_) => {
                    last_err = Some(DeviceError::Communication(
                        "VIA 応答タイムアウト（スリープ中または非対応）".to_string(),
                    ));
                    break;
                }
                Err(e) => {
                    last_err = Some(DeviceError::Communication(format!("VIA read失敗: {e}")));
                    break;
                }
            }
        }
    }

    Err(last_err.unwrap_or_else(|| {
        DeviceError::Communication(format!("VIA コマンド 0x{expected_cmd:02X} が無応答でした"))
    }))
}

/// 実機がサポートするレイヤー数を取得する (0x11)
#[allow(clippy::too_many_arguments)]
pub fn get_layer_count(dev: &HidDevice) -> Result<u8, DeviceError> {
    let resp = exchange_via(dev, &[CMD_GET_LAYER_COUNT])?;
    Ok(resp[1].max(1))
}

/// 単一キーの QMK 16bit キーコードを読み出す (0x04)
#[allow(clippy::too_many_arguments)]
pub fn get_keycode(dev: &HidDevice, layer: u8, row: u8, col: u8) -> Result<u16, DeviceError> {
    let resp = exchange_via(dev, &[CMD_GET_KEYCODE, layer, row, col])?;
    Ok(u16::from_be_bytes([resp[4], resp[5]]))
}

/// 単一キーの QMK 16bit キーコードを書き込む (0x05)
#[allow(clippy::too_many_arguments)]
pub fn set_keycode(
    dev: &HidDevice,
    layer: u8,
    row: u8,
    col: u8,
    keycode: u16,
) -> Result<(), DeviceError> {
    let [hi, lo] = keycode.to_be_bytes();
    let resp = exchange_via(dev, &[CMD_SET_KEYCODE, layer, row, col, hi, lo])?;
    tracing::debug!(
        layer,
        row,
        col,
        keycode = format!("0x{keycode:04X}"),
        resp = %format!("{:02X?}", &resp[..8]),
        "VIA キーコード書込応答"
    );
    Ok(())
}

/// ロータリーエンコーダーのキーコードを読み出す (0x14)
#[allow(clippy::too_many_arguments)]
pub fn get_encoder_keycode(
    dev: &HidDevice,
    layer: u8,
    encoder_id: u8,
    clockwise: bool,
) -> Result<u16, DeviceError> {
    let resp = exchange_via(
        dev,
        &[
            CMD_GET_ENCODER_VALUE,
            layer,
            encoder_id,
            u8::from(clockwise),
        ],
    )?;
    Ok(u16::from_be_bytes([resp[4], resp[5]]))
}

/// ロータリーエンコーダーのキーコードを書き込む (0x15)
#[allow(clippy::too_many_arguments)]
pub fn set_encoder_keycode(
    dev: &HidDevice,
    layer: u8,
    encoder_id: u8,
    clockwise: bool,
    keycode: u16,
) -> Result<(), DeviceError> {
    let [hi, lo] = keycode.to_be_bytes();
    let resp = exchange_via(
        dev,
        &[
            CMD_SET_ENCODER_VALUE,
            layer,
            encoder_id,
            u8::from(clockwise),
            hi,
            lo,
        ],
    )?;
    tracing::debug!(
        layer,
        encoder_id,
        clockwise,
        keycode = format!("0x{keycode:04X}"),
        resp = %format!("{:02X?}", &resp[..8]),
        "VIA エンコーダー書込応答"
    );
    Ok(())
}

/// 1 レイヤー分の全キーコード (rows * cols) を一括読み出しする (0x12 → 失敗時 0x04)
#[allow(clippy::too_many_arguments)]
pub fn read_layer_matrix(
    dev: &HidDevice,
    layer: u8,
    rows: u8,
    cols: u8,
) -> Result<Vec<u16>, DeviceError> {
    let total_keys = (rows as usize) * (cols as usize);
    let total_bytes = total_keys * 2;
    let base_offset = (layer as usize) * total_bytes;

    let mut raw = Vec::with_capacity(total_bytes);
    let mut bulk_ok = true;

    let mut pos = 0usize;
    while pos < total_bytes {
        let chunk = (total_bytes - pos).min(BUFFER_CHUNK_BYTES);
        let offset = (base_offset + pos) as u16;
        let [off_hi, off_lo] = offset.to_be_bytes();

        match exchange_via(dev, &[CMD_GET_KEYMAP_BUFFER, off_hi, off_lo, chunk as u8]) {
            Ok(resp) => {
                raw.extend_from_slice(&resp[4..4 + chunk]);
                pos += chunk;
            }
            Err(e) => {
                tracing::debug!(
                    error = %e,
                    "VIA 一括読出 (0x12) 失敗、個別読出 (0x04) へフォールバック"
                );
                bulk_ok = false;
                break;
            }
        }
    }

    if bulk_ok && raw.len() == total_bytes {
        let mut codes = Vec::with_capacity(total_keys);
        for pair in raw.as_chunks::<2>().0 {
            codes.push(u16::from_be_bytes([pair[0], pair[1]]));
        }
        return Ok(codes);
    }

    let mut codes = Vec::with_capacity(total_keys);
    for r in 0..rows {
        for c in 0..cols {
            codes.push(get_keycode(dev, layer, r, c)?);
        }
    }
    Ok(codes)
}

/// VIA 対応デバイス共通の RemapCapabilities を組み立てる
#[allow(clippy::too_many_arguments)]
pub fn build_via_capabilities(
    rows: u8,
    cols: u8,
    layer_count: u8,
    writable: bool,
    notice: Option<String>,
) -> RemapCapabilities {
    RemapCapabilities {
        kind: RemapKind::KeyMatrix,
        profile_count: 1,
        layer_count,
        rows: Some(rows),
        cols: Some(cols),
        writable,
        notice,
        supported_categories: vec![
            ActionCategory::Key,
            ActionCategory::Shortcut,
            ActionCategory::Mouse,
            ActionCategory::Media,
            ActionCategory::Special,
        ],
    }
}

/// 読み出した QMK マトリクスから RemapState を組み立てる
#[allow(clippy::too_many_arguments)]
pub fn build_via_remap_state(
    device_id: &str,
    layer: u8,
    rows: u8,
    cols: u8,
    layer_count: u8,
    matrix: &[u16],
    key_defs: &[MatrixKeyDef],
    notice: Option<String>,
) -> RemapState {
    let mut slots = Vec::with_capacity(key_defs.len());

    for def in key_defs {
        let idx = (def.row as usize) * (cols as usize) + (def.col as usize);
        let code = matrix.get(idx).copied().unwrap_or(0);
        slots.push(RemapSlot {
            slot_id: format_matrix_slot(def.row, def.col),
            label: def.label.to_string(),
            row: Some(def.row),
            col: Some(def.col),
            action: qmk_to_action(code),
        });
    }

    RemapState {
        device_id: device_id.to_string(),
        profile: 0,
        layer,
        capabilities: build_via_capabilities(rows, cols, layer_count, true, notice),
        slots,
    }
}

/// RemapAction を QMK キーコードへ変換し、指定マトリクススロットへ書き込む
#[allow(clippy::too_many_arguments)]
pub fn write_via_slot(
    dev: &HidDevice,
    layer: u8,
    slot_id: &str,
    action: &RemapAction,
) -> Result<(), DeviceError> {
    let (row, col) = parse_matrix_slot(slot_id)?;
    let qmk = action_to_qmk(action).map_err(DeviceError::Communication)?;
    set_keycode(dev, layer, row, col, qmk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_slot() {
        assert_eq!(parse_matrix_slot("r0_c0").unwrap(), (0, 0));
        assert_eq!(parse_matrix_slot("r4_c11").unwrap(), (4, 11));
        assert!(parse_matrix_slot("btn_01").is_err());
        assert_eq!(format_matrix_slot(2, 11), "r2_c11");
    }

    #[test]
    fn extract_payload_handles_report_id() {
        let mut raw_no_id = [0u8; 32];
        raw_no_id[0] = 0x04;
        raw_no_id[5] = 0x04;
        let p1 = extract_payload(&raw_no_id, 0x04).unwrap();
        assert_eq!(p1[5], 0x04);

        let mut raw_with_id = [0u8; 33];
        raw_with_id[0] = 0x00;
        raw_with_id[1] = 0x04;
        raw_with_id[6] = 0x04;
        let p2 = extract_payload(&raw_with_id, 0x04).unwrap();
        assert_eq!(p2[5], 0x04);
    }
}
