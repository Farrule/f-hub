import { useEffect, useMemo, useState } from "react";
import {
  fetchRemapState,
  updateRemapSlot,
  type RemapAction,
  type RemapSlot,
  type RemapState,
} from "../api/remap";
import { ActionEditor } from "./ActionEditor";

const DEFAULT_DEVICES = [
  { id: "m6-8k", name: "Keychron M6 8K" },
  { id: "pulsar-f01", name: "Pulsar Feinmann F01" },
  { id: "luminkey", name: "LUMINKEY NOVA KINE" },
  { id: "nape-pro", name: "Keychron Nape Pro" },
  { id: "hyzen", name: "Lofree Hyzen" },
];

interface Props {
  devices?: { id: string; name: string }[];
}

function formatAction(action: RemapAction): string {
  switch (action.type) {
    case "key":
      return action.modifiers.length > 0
        ? `${action.modifiers.join("+")}+${action.key}`
        : action.key;
    case "mouse_button":
      return `Mouse:${action.button}`;
    case "media":
      return `Media:${action.command}`;
    case "special":
      return action.code.toUpperCase();
    case "disabled":
      return "無効";
    case "default":
      return "透過/既定";
    case "raw":
      return action.hex;
  }
}

export function RemapTab({ devices = DEFAULT_DEVICES }: Props) {
  const [deviceId, setDeviceId] = useState(devices[0]?.id ?? "luminkey");
  const [profile, setProfile] = useState(0); // 0-indexed (表示は Profile 1〜)
  const [layer, setLayer] = useState(0);
  const [reloadTick, setReloadTick] = useState(0);

  const [state, setState] = useState<RemapState | null>(null);
  const [fetchedKey, setFetchedKey] = useState<string | null>(null);
  const [selectedSlotId, setSelectedSlotId] = useState<string | null>(null);
  const [filter, setFilter] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // マウス系はプロファイル切替をバックエンドの layer パラメータへマッピング
  const isMouseProfileMode = state?.capabilities.kind === "mouse_buttons";
  const activeApiLayer = isMouseProfileMode ? profile : layer;

  const requestKey = `${deviceId}:${profile}:${layer}:${reloadTick}`;
  const loading = fetchedKey !== requestKey;

  useEffect(() => {
    let cancelled = false;

    fetchRemapState(deviceId, activeApiLayer)
      .then((data) => {
        if (cancelled) return;
        setState(data);
        setError(null);
        setSelectedSlotId((prev) =>
          data.slots.some((s) => s.slot_id === prev)
            ? prev
            : (data.slots[0]?.slot_id ?? null),
        );
        setFetchedKey(requestKey);
      })
      .catch((e) => {
        if (cancelled) return;
        setError(e instanceof Error ? e.message : "読み込みエラー");
        setState(null);
        setFetchedKey(requestKey);
      });

    return () => {
      cancelled = true;
    };
  }, [deviceId, activeApiLayer, requestKey]);

  const handleDeviceChange = (nextId: string) => {
    setDeviceId(nextId);
    setProfile(0);
    setLayer(0);
    setSelectedSlotId(null);
    setFilter("");
  };

  const handleSave = async (slotId: string, action: RemapAction) => {
    setSaving(true);
    setError(null);
    try {
      const updated = await updateRemapSlot(deviceId, {
        layer: activeApiLayer,
        slot_id: slotId,
        action,
      });
      setState(updated);
    } catch (e) {
      setError(e instanceof Error ? e.message : "書き込みエラー");
    } finally {
      setSaving(false);
    }
  };

  const filteredSlots = useMemo(() => {
    if (!state) return [];
    const q = filter.trim().toLowerCase();
    if (!q) return state.slots;
    return state.slots.filter(
      (s) =>
        s.label.toLowerCase().includes(q) ||
        s.slot_id.toLowerCase().includes(q) ||
        formatAction(s.action).toLowerCase().includes(q),
    );
  }, [state, filter]);

  const selectedSlot: RemapSlot | null =
    state?.slots.find((s) => s.slot_id === selectedSlotId) ?? null;

  return (
    <div className="space-y-4">
      {/* ヘッダ：デバイス選択 + 再読込 */}
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-slate-800 bg-slate-900/70 p-4">
        <div className="flex flex-wrap gap-2">
          {devices.map((d) => (
            <button
              key={d.id}
              type="button"
              onClick={() => handleDeviceChange(d.id)}
              className={`rounded-lg px-3 py-1.5 text-sm font-medium transition ${
                deviceId === d.id
                  ? "bg-indigo-600 text-white shadow"
                  : "bg-slate-800 text-slate-300 hover:bg-slate-700"
              }`}
            >
              {d.name}
            </button>
          ))}
        </div>
        <button
          type="button"
          onClick={() => setReloadTick((t) => t + 1)}
          disabled={loading}
          className="rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700 disabled:opacity-50"
        >
          {loading ? "読込中..." : "再読込"}
        </button>
      </div>

      {/* レイヤー切替 & 検索 */}
      {state && (
        <div className="flex flex-wrap items-end justify-between gap-3">
          <div className="space-y-2">
            {/* プロファイル行 */}
            <div className="flex items-center gap-1.5">
              <span className="w-14 text-xs text-slate-400">Profile:</span>
              {isMouseProfileMode ? (
                Array.from(
                  { length: state.capabilities.layer_count },
                  (_, i) => (
                    <button
                      key={i}
                      type="button"
                      onClick={() => setProfile(i)}
                      className={`h-7 min-w-7 rounded-md px-2 text-xs font-semibold transition ${
                        profile === i
                          ? "bg-indigo-600 text-white"
                          : "bg-slate-800 text-slate-300 hover:bg-slate-700"
                      }`}
                    >
                      {i + 1}
                    </button>
                  ),
                )
              ) : (
                <span className="inline-flex h-7 items-center rounded-md border border-slate-800 bg-slate-900 px-2.5 text-xs font-medium text-slate-300">
                  1（既定）
                </span>
              )}
            </div>

            {/* レイヤー行（キーボード系かつ複数レイヤー対応時のみ表示） */}
            {!isMouseProfileMode && state.capabilities.layer_count > 1 && (
              <div className="flex items-center gap-1.5">
                <span className="w-14 text-xs text-slate-400">Layer:</span>
                {Array.from(
                  { length: state.capabilities.layer_count },
                  (_, i) => (
                    <button
                      key={i}
                      type="button"
                      onClick={() => setLayer(i)}
                      className={`h-7 w-7 rounded-md text-xs font-semibold transition ${
                        layer === i
                          ? "bg-indigo-600 text-white"
                          : "bg-slate-800 text-slate-300 hover:bg-slate-700"
                      }`}
                    >
                      {i}
                    </button>
                  ),
                )}
              </div>
            )}
          </div>

          {state.slots.length > 12 && (
            <input
              type="text"
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder="キー名・スロットIDで絞り込み..."
              className="w-56 rounded-lg border border-slate-700 bg-slate-900 px-3 py-1.5 text-xs text-slate-100 placeholder:text-slate-500 focus:border-indigo-500 focus:outline-none"
            />
          )}
        </div>
      )}

      {/* 案内バナー / エラー */}
      {state?.capabilities.notice && (
        <div
          className={`rounded-lg border px-4 py-2.5 text-xs ${
            state.capabilities.writable
              ? "border-slate-800 bg-slate-900/60 text-slate-300"
              : "border-amber-500/40 bg-amber-500/10 text-amber-200"
          }`}
        >
          {state.capabilities.notice}
        </div>
      )}
      {error && (
        <div className="rounded-lg border border-rose-500/40 bg-rose-500/10 px-4 py-2.5 text-xs text-rose-200">
          {error}
        </div>
      )}

      {/* メイン：スロット一覧 + 右編集パネル */}
      {state && (
        <div className="grid grid-cols-1 lg:grid-cols-3 gap-4 items-start">
          <div className="lg:col-span-2 grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 gap-2.5">
            {filteredSlots.map((slot) => {
              const selected = slot.slot_id === selectedSlotId;
              return (
                <button
                  key={slot.slot_id}
                  type="button"
                  onClick={() => setSelectedSlotId(slot.slot_id)}
                  className={`flex flex-col items-start rounded-xl border p-3 text-left transition ${
                    selected
                      ? "border-indigo-500 bg-indigo-500/15 ring-1 ring-indigo-500"
                      : "border-slate-800 bg-slate-900/70 hover:border-slate-700 hover:bg-slate-800/70"
                  }`}
                >
                  <span className="text-[11px] text-slate-400 font-mono truncate w-full">
                    {slot.label}
                  </span>
                  <span className="mt-1 text-sm font-semibold text-slate-100 truncate w-full">
                    {formatAction(slot.action)}
                  </span>
                </button>
              );
            })}
            {filteredSlots.length === 0 && (
              <div className="col-span-full rounded-xl border border-slate-800 bg-slate-900/40 p-8 text-center text-xs text-slate-400">
                表示できるスロットがありません
              </div>
            )}
          </div>

          <div className="lg:sticky lg:top-4">
            <ActionEditor
              key={
                selectedSlot
                  ? `${deviceId}-${layer}-${selectedSlot.slot_id}-${JSON.stringify(selectedSlot.action)}`
                  : "none"
              }
              slot={selectedSlot}
              capabilities={state.capabilities}
              saving={saving}
              onSave={handleSave}
            />
          </div>
        </div>
      )}
    </div>
  );
}
