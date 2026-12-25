import React from "react";
import { tr } from "../shared/i18n";
import { formatHotkeyDisplay, hotkeyFromKeyboardEvent } from "./hotkey";

interface HotkeyRecorderProps {
  value: string;
  onChange: (next: string) => void;
  isMac: boolean;
}

export function HotkeyRecorder({ value, onChange, isMac }: HotkeyRecorderProps) {
  const [recording, setRecording] = React.useState(false);
  const [draft, setDraft] = React.useState<string | null>(null);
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

  const isEditing = draft !== null;
  React.useEffect(() => {
    if (isEditing) {
      inputRef.current?.focus();
      inputRef.current?.select();
    }
  }, [isEditing]);

  if (draft !== null) {
    const commitDraft = () => {
      const typed = draft.trim();
      setDraft(null);
      if (typed && typed !== value) {
        onChange(typed);
      }
    };
    return (
      <div className="hotkey-wrap">
        <input
          ref={inputRef}
          type="text"
          className="text-input hotkey-raw-input"
          spellCheck={false}
          value={draft}
          aria-label={tr("Сочетание клавиш текстом", "Shortcut as text")}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={commitDraft}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              commitDraft();
            } else if (e.key === "Escape") {
              setDraft(null);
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
        aria-label={
          recording
            ? tr("Нажмите новое сочетание или Esc", "Press the new shortcut or Esc")
            : tr(`Изменить сочетание ${value}`, `Change shortcut ${value}`)
        }
      >
        {recording ? (
          <span className="hotkey-prompt">{tr("Нажмите сочетание…", "Press shortcut…")}</span>
        ) : tokens.length > 0 ? (
          <span className="keycaps" aria-hidden="true">
            {tokens.map((token, idx) => (
              <kbd key={`${token}-${idx}`} className="keycap">
                {token}
              </kbd>
            ))}
          </span>
        ) : (
          <span className="hotkey-prompt">{tr("Задать", "Set shortcut")}</span>
        )}
      </button>
      <button
        type="button"
        className="icon-subtle-btn"
        onClick={() => {
          setRecording(false);
          setDraft(value);
        }}
        aria-label={tr("Ввести сочетание текстом", "Type the shortcut")}
        title={tr("Ввести сочетание текстом", "Type the shortcut")}
      >
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path d="M11.4 2.6l2 2L5.5 12.5 3 13l.5-2.5z" />
        </svg>
      </button>
    </div>
  );
}
