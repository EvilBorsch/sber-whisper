export interface KeyLikeEvent {
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  code: string;
  key: string;
}

const MODIFIER_CODES = new Set([
  "ControlLeft",
  "ControlRight",
  "ShiftLeft",
  "ShiftRight",
  "AltLeft",
  "AltRight",
  "MetaLeft",
  "MetaRight",
  "OSLeft",
  "OSRight",
]);

const SPECIAL_CODE_MAP: Record<string, string> = {
  Space: "Space",
  Tab: "Tab",
  Enter: "Enter",
  Backspace: "Backspace",
  Backquote: "`",
  Minus: "-",
  Equal: "=",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Semicolon: ";",
  Quote: "'",
  Comma: ",",
  Period: ".",
  Slash: "/",
  ArrowUp: "Up",
  ArrowDown: "Down",
  ArrowLeft: "Left",
  ArrowRight: "Right",
};

function keyTokenFromCode(code: string, key: string): { token: string; isFunctionKey: boolean } | null {
  if (MODIFIER_CODES.has(code)) {
    return null;
  }
  if (/^Key[A-Z]$/.test(code)) {
    return { token: code.slice(3), isFunctionKey: false };
  }
  if (/^Digit[0-9]$/.test(code)) {
    return { token: code.slice(5), isFunctionKey: false };
  }
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) {
    return { token: code, isFunctionKey: true };
  }
  if (code in SPECIAL_CODE_MAP) {
    return { token: SPECIAL_CODE_MAP[code], isFunctionKey: false };
  }
  if (key.length === 1 && key.trim()) {
    return { token: key.toUpperCase(), isFunctionKey: false };
  }
  return null;
}

export function hotkeyFromKeyboardEvent(event: KeyLikeEvent, isMac: boolean): string | null {
  const parsed = keyTokenFromCode(event.code, event.key);
  if (!parsed) {
    return null;
  }

  const parts: string[] = [];
  if (event.metaKey) {
    parts.push(isMac ? "Cmd" : "Super");
  }
  if (event.ctrlKey) {
    parts.push("Ctrl");
  }
  if (event.altKey) {
    parts.push("Alt");
  }
  if (event.shiftKey) {
    parts.push("Shift");
  }

  // Обычная клавиша без модификатора перехватила бы ввод текста — разрешаем только F-клавиши.
  if (parts.length === 0 && !parsed.isFunctionKey) {
    return null;
  }

  parts.push(parsed.token);
  return parts.join("+");
}

export function formatHotkeyDisplay(hotkey: string, isMac: boolean): string[] {
  const raw = hotkey
    .split("+")
    .map((part) => part.trim())
    .filter(Boolean);

  if (raw.length === 0) {
    return [];
  }

  return raw.map((token) => {
    const lower = token.toLowerCase();
    if (isMac) {
      if (lower === "cmd" || lower === "command" || lower === "meta" || lower === "super") return "⌘";
      if (lower === "ctrl" || lower === "control") return "⌃";
      if (lower === "alt" || lower === "option") return "⌥";
      if (lower === "shift") return "⇧";
    } else {
      if (lower === "cmd" || lower === "command" || lower === "super" || lower === "meta") return "Super";
      if (lower === "ctrl" || lower === "control") return "Ctrl";
      if (lower === "alt" || lower === "option") return "Alt";
      if (lower === "shift") return "Shift";
    }
    return token.length === 1 ? token.toUpperCase() : token;
  });
}
