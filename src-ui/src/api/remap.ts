export type RemapCategory = "key" | "shortcut" | "mouse" | "media" | "special";

export interface RemapCapabilities {
  kind: "mouse_buttons" | "key_matrix";
  layer_count: number;
  rows: number | null;
  cols: number | null;
  writable: boolean;
  notice?: string | null;
  supported_categories: RemapCategory[];
}

export type RemapAction =
  | { type: "key"; key: string; modifiers: string[] }
  | { type: "mouse_button"; button: string }
  | { type: "media"; command: string }
  | { type: "special"; code: string }
  | { type: "disabled" }
  | { type: "default" }
  | { type: "raw"; hex: string };

export interface RemapSlot {
  slot_id: string;
  label: string;
  row?: number | null;
  col?: number | null;
  action: RemapAction;
}

export interface RemapState {
  device_id: string;
  layer: number;
  capabilities: RemapCapabilities;
  slots: RemapSlot[];
}

export interface RemapUpdateRequest {
  layer: number;
  slot_id: string;
  action: RemapAction;
}

const API_BASE = "http://127.0.0.1:17890";

export async function fetchRemapState(
  deviceId: string,
  layer = 0,
): Promise<RemapState> {
  const res = await fetch(
    `${API_BASE}/api/devices/${encodeURIComponent(deviceId)}/remap?layer=${layer}`,
  );
  if (!res.ok) {
    const err = await res.json().catch(() => ({}));
    throw new Error(err.errors?.[0] ?? `読出失敗 (${res.status})`);
  }
  return res.json();
}

export async function updateRemapSlot(
  deviceId: string,
  req: RemapUpdateRequest,
): Promise<RemapState> {
  const res = await fetch(
    `${API_BASE}/api/devices/${encodeURIComponent(deviceId)}/remap`,
    {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(req),
    },
  );
  if (!res.ok) {
    const err = await res.json().catch(() => ({}));
    throw new Error(err.errors?.[0] ?? `書込失敗 (${res.status})`);
  }
  return res.json();
}
