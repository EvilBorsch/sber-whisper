import React from "react";
import { formatHotkeyDisplay, hotkeyFromKeyboardEvent } from "./hotkey";

interface HotkeyRecorderProps {
  value: string;
  onChange: (next: string) => void;
  isMac: boolean;
}

export function HotkeyRecorder({ value, onChange, isMac }: HotkeyRecorderProps) {
  const [recording, setRecording] = React.useState(false);
  const [editingRaw, setEditingRaw] = React.useState(false);
  const inputRef = React.useRef<HTMLInputElement | null>(null);

  React.useEffect(() => {
    if (!recording) {
      return;
    }

    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();

      if (e.key === "Escape") {
        setRecording(false);
        return;
      }

      const captured = hotkeyFromKeyboardEvent(e, isMac);
      if (captured) {
        onChange(captured);
        setRecording(false);
      }
    };

    const onBlur = () => setRecording(false);

    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("blur", onBlur);
    };
  }, [recording, onChange, isMac]);

  React.useEffect(() => {
    if (editingRaw) {
      inputRef.current?.focus();
      inputRef.current?.select();
    }
  }, [editingRaw]);

  if (editingRaw) {
    return (
      <div className="hotkey-wrap">
        <input
          ref={inputRef}
          type="text"
          className="text-input hotkey-raw-input"
          spellCheck={false}
          value={value}
          aria-label="Dictation hotkey"
          onChange={(e) => onChange(e.target.value)}
          onBlur={() => setEditingRaw(false)}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === "Escape") {
              e.preventDefault();
              setEditingRaw(false);
            }
          }}
        />
      </div>
    );
  }

  const tokens = formatHotkeyDisplay(value, isMac);

  return (
    <div className="hotkey-wrap">
      <button
        type="button"
        className={`hotkey-recorder ${recording ? "is-recording" : ""}`}
        onClick={() => setRecording((prev) => !prev)}
        aria-label={recording ? "Press new shortcut, or Escape to cancel" : `Change hotkey (${value})`}
      >
        {recording ? (
          <span className="hotkey-prompt">Press shortcut…</span>
        ) : tokens.length > 0 ? (
          <span className="keycaps" aria-hidden="true">
            {tokens.map((token, idx) => (
              <kbd key={`${token}-${idx}`} className="keycap">
                {token}
              </kbd>
            ))}
          </span>
        ) : (
          <span className="hotkey-prompt">Set shortcut</span>
        )}
      </button>
      <button
        type="button"
        className="icon-subtle-btn"
        onClick={() => {
          setRecording(false);
          setEditingRaw(true);
        }}
        aria-label="Edit hotkey as text"
        title="Type shortcut manually"
      >
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path d="M11.4 2.6l2 2L5.5 12.5 3 13l.5-2.5z" />
        </svg>
      </button>
    </div>
  );
}
