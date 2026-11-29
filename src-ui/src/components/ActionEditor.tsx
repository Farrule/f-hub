import { useState } from "react";
import type { RemapAction, RemapCapabilities, RemapSlot } from "../api/remap";

const MODIFIERS = [
  { id: "LCtrl", label: "Ctrl" },
  { id: "LShift", label: "Shift" },
  { id: "LAlt", label: "Alt" },
  { id: "LGui", label: "Win/Cmd" },
];

const KEY_OPTIONS = [
  // アルファベット
  ..."ABCDEFGHIJKLMNOPQRSTUVWXYZ".split(""),
  // 数字
  ..."1234567890".split(""),
  // 制御・編集
  "Enter",
  "Escape",
  "Backspace",
  "Tab",
  "Space",
  "Delete",
  "Insert",
  "Home",
  "End",
  "PageUp",
  "PageDown",
  "CapsLock",
  "PrintScreen",
  "Pause",
  // 矢印
  "Up",
  "Down",
  "Left",
  "Right",
  // ファンクション
  "F1",
  "F2",
  "F3",
  "F4",
  "F5",
  "F6",
  "F7",
  "F8",
  "F9",
  "F10",
  "F11",
  "F12",
  // 記号
  "Minus",
  "Equal",
  "LBracket",
  "RBracket",
  "Backslash",
  "Semicolon",
  "Quote",
  "Grave",
  "Comma",
  "Period",
  "Slash",
  "Yen",
  "Ro",
  "Muhenkan",
  "Henkan",
  "Kana",
  // テンキー
  "NumLock",
  "NumSlash",
  "NumAsterisk",
  "NumMinus",
  "NumPlus",
  "NumEnter",
  "Num0",
  "Num1",
  "Num2",
  "Num3",
  "Num4",
  "Num5",
  "Num6",
  "Num7",
  "Num8",
  "Num9",
  "NumDot",
];

const MOUSE_BUTTONS = [
  { id: "left", label: "左クリック" },
  { id: "right", label: "右クリック" },
  { id: "middle", label: "中クリック" },
  { id: "back", label: "戻る (Side 1)" },
  { id: "forward", label: "進む (Side 2)" },
];

const MEDIA_COMMANDS = [
  { id: "play_pause", label: "再生 / 一時停止" },
  { id: "next", label: "次のトラック" },
  { id: "prev", label: "前のトラック" },
  { id: "vol_up", label: "音量アップ" },
  { id: "vol_down", label: "音量ダウン" },
  { id: "mute", label: "ミュート" },
];

const SPECIAL_CODES = [
  { id: "to_0", label: "TO(0) レイヤー0へ切替" },
  { id: "to_1", label: "TO(1) レイヤー1へ切替" },
  { id: "to_2", label: "TO(2) レイヤー2へ切替" },
  { id: "to_3", label: "TO(3) レイヤー3へ切替" },
  { id: "mo_1", label: "MO(1) 押下中レイヤー1" },
  { id: "mo_2", label: "MO(2) 押下中レイヤー2" },
  { id: "tg_1", label: "TG(1) レイヤー1 トグル" },
];

type EditorTab = "key" | "mouse" | "media" | "special" | "other";

interface Props {
  slot: RemapSlot | null;
  capabilities: RemapCapabilities;
  saving: boolean;
  onSave: (slotId: string, action: RemapAction) => Promise<void>;
  onReset: (slotId: string) => Promise<void>;
}

function getInitialTab(action?: RemapAction): EditorTab {
  if (!action) return "key";
  switch (action.type) {
    case "key":
      return "key";
    case "mouse_button":
      return "mouse";
    case "media":
      return "media";
    case "special":
      return "special";
    case "disabled":
    case "default":
      return "other";
    case "raw":
      return "key";
  }
}

export function ActionEditor({
  slot,
  capabilities,
  saving,
  onSave,
  onReset,
}: Props) {
  const a = slot?.action;

  const [tab, setTab] = useState<EditorTab>(() => getInitialTab(a));
  const [keyName, setKeyName] = useState(() =>
    a?.type === "key" ? a.key : "A",
  );
  const [modifiers, setModifiers] = useState<string[]>(() =>
    a?.type === "key" ? (a.modifiers ?? []) : [],
  );
  const [mouseBtn, setMouseBtn] = useState(() =>
    a?.type === "mouse_button" ? a.button : "left",
  );
  const [mediaCmd, setMediaCmd] = useState(() =>
    a?.type === "media" ? a.command : "play_pause",
  );
  const [specialCode, setSpecialCode] = useState(() =>
    a?.type === "special" ? a.code : "to_0",
  );
  const [otherType, setOtherType] = useState<"disabled" | "default">(() =>
    a?.type === "disabled" || a?.type === "default" ? a.type : "disabled",
  );

  if (!slot) {
    return (
      <div className="rounded-xl border border-slate-800 bg-slate-900/60 p-6 text-sm text-slate-400">
        左のスロットをクリックすると、割り当てを編集できます。
      </div>
    );
  }

  const cats = capabilities.supported_categories;
  const allowShortcut = cats.includes("shortcut");

  const toggleMod = (mod: string) => {
    setModifiers((prev) =>
      prev.includes(mod) ? prev.filter((m) => m !== mod) : [...prev, mod],
    );
  };

  const buildAction = (): RemapAction => {
    switch (tab) {
      case "key":
        return {
          type: "key",
          key: keyName,
          modifiers: allowShortcut ? modifiers : [],
        };
      case "mouse":
        return { type: "mouse_button", button: mouseBtn };
      case "media":
        return { type: "media", command: mediaCmd };
      case "special":
        return { type: "special", code: specialCode };
      case "other":
        return { type: otherType };
    }
  };

  const disabled = !capabilities.writable || saving;

  return (
    <div className="rounded-xl border border-slate-800 bg-slate-900/80 p-5 space-y-4">
      <div className="flex items-center justify-between border-b border-slate-800 pb-3">
        <div>
          <p className="text-xs text-slate-400 font-mono">{slot.slot_id}</p>
          <h3 className="text-base font-semibold text-slate-100">
            {slot.label}
          </h3>
        </div>
        {slot.action.type === "raw" && (
          <span className="rounded bg-amber-500/15 px-2 py-1 text-xs font-mono text-amber-300 border border-amber-500/30">
            RAW {slot.action.hex}
          </span>
        )}
      </div>

      {/* カテゴリタブ */}
      <div className="flex flex-wrap gap-1.5">
        {(cats.includes("key") || allowShortcut) && (
          <TabBtn active={tab === "key"} onClick={() => setTab("key")}>
            キー
          </TabBtn>
        )}
        {cats.includes("mouse") && (
          <TabBtn active={tab === "mouse"} onClick={() => setTab("mouse")}>
            マウス
          </TabBtn>
        )}
        {cats.includes("media") && (
          <TabBtn active={tab === "media"} onClick={() => setTab("media")}>
            メディア
          </TabBtn>
        )}
        {cats.includes("special") && (
          <TabBtn active={tab === "special"} onClick={() => setTab("special")}>
            特殊
          </TabBtn>
        )}
        <TabBtn active={tab === "other"} onClick={() => setTab("other")}>
          無効/既定
        </TabBtn>
      </div>

      {/* カテゴリ別入力 */}
      <div className="space-y-3 pt-1">
        {tab === "key" && (
          <>
            <div>
              <label className="block text-xs text-slate-400 mb-1">キー</label>
              <select
                value={keyName}
                onChange={(e) => setKeyName(e.target.value)}
                disabled={disabled}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 focus:border-indigo-500 focus:outline-none"
              >
                {!KEY_OPTIONS.includes(keyName) && (
                  <option value={keyName}>{keyName}</option>
                )}
                {KEY_OPTIONS.map((k) => (
                  <option key={k} value={k}>
                    {k}
                  </option>
                ))}
              </select>
            </div>
            {allowShortcut && (
              <div>
                <label className="block text-xs text-slate-400 mb-1.5">
                  修飾キー
                </label>
                <div className="flex flex-wrap gap-2">
                  {MODIFIERS.map((m) => {
                    const active = modifiers.includes(m.id);
                    return (
                      <button
                        key={m.id}
                        type="button"
                        disabled={disabled}
                        onClick={() => toggleMod(m.id)}
                        className={`rounded-md px-2.5 py-1 text-xs font-medium border transition ${
                          active
                            ? "border-indigo-500 bg-indigo-500/20 text-indigo-200"
                            : "border-slate-700 bg-slate-950 text-slate-400 hover:text-slate-200"
                        }`}
                      >
                        {m.label}
                      </button>
                    );
                  })}
                </div>
              </div>
            )}
          </>
        )}

        {tab === "mouse" && (
          <div>
            <label className="block text-xs text-slate-400 mb-1">
              マウスボタン
            </label>
            <select
              value={mouseBtn}
              onChange={(e) => setMouseBtn(e.target.value)}
              disabled={disabled}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100"
            >
              {MOUSE_BUTTONS.map((b) => (
                <option key={b.id} value={b.id}>
                  {b.label}
                </option>
              ))}
            </select>
          </div>
        )}

        {tab === "media" && (
          <div>
            <label className="block text-xs text-slate-400 mb-1">
              メディア操作
            </label>
            <select
              value={mediaCmd}
              onChange={(e) => setMediaCmd(e.target.value)}
              disabled={disabled}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100"
            >
              {MEDIA_COMMANDS.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.label}
                </option>
              ))}
            </select>
          </div>
        )}

        {tab === "special" && (
          <div>
            <label className="block text-xs text-slate-400 mb-1">
              特殊 / レイヤー切替
            </label>
            <select
              value={specialCode}
              onChange={(e) => setSpecialCode(e.target.value)}
              disabled={disabled}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100"
            >
              {!SPECIAL_CODES.some((s) => s.id === specialCode) && (
                <option value={specialCode}>{specialCode}</option>
              )}
              {SPECIAL_CODES.map((s) => (
                <option key={s.id} value={s.id}>
                  {s.label}
                </option>
              ))}
            </select>
          </div>
        )}

        {tab === "other" && (
          <div className="flex gap-2">
            {(["disabled", "default"] as const).map((t) => (
              <button
                key={t}
                type="button"
                disabled={disabled}
                onClick={() => setOtherType(t)}
                className={`flex-1 rounded-lg border px-3 py-2 text-xs font-medium ${
                  otherType === t
                    ? "border-indigo-500 bg-indigo-500/20 text-indigo-200"
                    : "border-slate-700 bg-slate-950 text-slate-400"
                }`}
              >
                {t === "disabled" ? "無効 (None)" : "透過 / 既定 (Default)"}
              </button>
            ))}
          </div>
        )}
      </div>

      <div className="flex gap-2">
        <button
          type="button"
          disabled={disabled}
          onClick={() => onSave(slot.slot_id, buildAction())}
          className="flex-1 rounded-lg bg-indigo-600 px-4 py-2.5 text-sm font-semibold text-white hover:bg-indigo-500 disabled:opacity-40 disabled:cursor-not-allowed transition"
        >
          {saving ? "書き込み中..." : "デバイスへ書き込む"}
        </button>
        <button
          type="button"
          disabled={disabled}
          onClick={() => onReset(slot.slot_id)}
          className="rounded-lg border border-slate-700 bg-slate-800 px-3 py-2.5 text-xs font-medium text-slate-300 hover:border-rose-500/50 hover:text-rose-300 disabled:opacity-40 disabled:cursor-not-allowed transition"
        >
          初期化
        </button>
      </div>
    </div>
  );
}

function TabBtn({
  active,
  onClick,
  children,
}: {
  active: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={`rounded-md px-2.5 py-1 text-xs font-medium transition ${
        active
          ? "bg-indigo-600 text-white"
          : "bg-slate-800 text-slate-300 hover:bg-slate-700"
      }`}
    >
      {children}
    </button>
  );
}
