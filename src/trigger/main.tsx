import React from "react";
import ReactDOM from "react-dom/client";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  applyAppearance,
  cancelCurrent,
  dismissInputTrigger,
  getSettings,
  getTriggerState,
  isTauriRuntime,
  pressMicButton,
  readUrlParam,
  subscribeAsrEvents,
  subscribeSettingsUpdated,
  subscribeTriggerState,
} from "../shared/api";
import { loadLanguage, tr } from "../shared/i18n";
import { initialButtonState, reduceButton, type ButtonState, type ButtonView } from "./state";
import "./trigger.css";

const RESULT_VISIBLE_MS = 900;
const SILENT_BANDS = [0, 0, 0, 0, 0];

function demoState(): ButtonState {
  const view = (readUrlParam("demo") ?? "idle") as ButtonView;
  return { visible: true, view, recordingStartedAt: Date.now() - 6000, growsLeft: readUrlParam("side") === "left" };
}

function Elapsed({ since }: { since: number }) {
  const [now, setNow] = React.useState(Date.now);
  React.useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(id);
  }, []);
  const seconds = Math.max(0, Math.floor((now - since) / 1000));
  return (
    <span className="elapsed">
      {Math.floor(seconds / 60)}:{(seconds % 60).toString().padStart(2, "0")}
    </span>
  );
}

function ButtonContent({ state, bands }: { state: ButtonState; bands: number[] }) {
  switch (state.view) {
    case "recording":
      return (
        <>
          <span className="stop" />
          <span className="bars">
            {bands.map((band, index) => (
              <i key={index} style={{ transform: `scaleY(${0.2 + 0.8 * Math.min(1, band)})` }} />
            ))}
          </span>
          <Elapsed since={state.recordingStartedAt ?? Date.now()} />
        </>
      );
    case "transcribing":
    case "finishing":
      return (
        <span className="dots">
          <i />
          <i />
          <i />
        </span>
      );
    case "inserted":
      return (
        <svg viewBox="0 0 16 16">
          <path d="M3.6 8.4l3 3 5.8-6.4" />
        </svg>
      );
    case "empty":
      return (
        <svg viewBox="0 0 20 20">
          <path d="M7 5.6a3 3 0 0 1 6 0v3.6M7 8.4v.8a3 3 0 0 0 4 2.8M4.4 9.8a5.6 5.6 0 0 0 8.8 4.6M10 15.4v2M4 3l12 13" />
        </svg>
      );
    default:
      return (
        <svg viewBox="0 0 20 20">
          <rect x="7" y="2.6" width="6" height="9.6" rx="3" />
          <path d="M4.4 9.8a5.6 5.6 0 0 0 11.2 0M10 15.4v2" />
        </svg>
      );
  }
}

function buttonLabel(view: ButtonView, hotkey: string): string {
  switch (view) {
    case "recording":
      return tr("Завершить и вставить текст. Esc отменяет", "Stop and insert text. Esc cancels");
    case "transcribing":
    case "finishing":
      return tr("Распознаём. Нажмите, чтобы отменить", "Transcribing. Click to cancel");
    case "inserted":
      return tr("Вставлено", "Inserted");
    case "empty":
      return tr("Речь не слышна", "No speech detected");
    default:
      return tr(
        `Диктовать (${hotkey}). Правый клик скрывает кнопку`,
        `Dictate (${hotkey}). Right-click hides the button`,
      );
  }
}

function MicButton() {
  const [state, dispatch] = React.useReducer(
    (current: ButtonState, action: Parameters<typeof reduceButton>[1]) => reduceButton(current, action),
    undefined,
    () => (isTauriRuntime() ? initialButtonState : demoState()),
  );
  const [bands, setBands] = React.useState(() =>
    isTauriRuntime() ? SILENT_BANDS : [0.35, 0.8, 1, 0.55, 0.3],
  );
  const [hotkey, setHotkey] = React.useState("");

  React.useEffect(() => {
    void getSettings().then((settings) => {
      applyAppearance(settings.appearance);
      setHotkey(settings.hotkey);
    });

    const buttonState = subscribeTriggerState((payload) => dispatch({ type: "window", payload }));
    if (isTauriRuntime()) {
      // Кнопку могли показать раньше, чем страница загрузилась и подписалась.
      void buttonState.then(getTriggerState).then((payload) => dispatch({ type: "window", payload }));
    }
    const subscriptions: Promise<UnlistenFn>[] = [
      buttonState,
      subscribeAsrEvents((event) => {
        if (event.event === "audio_level") {
          setBands(event.bands ?? SILENT_BANDS);
        } else {
          dispatch({ type: "asr", event });
        }
      }),
      subscribeSettingsUpdated((settings) => {
        applyAppearance(settings.appearance);
        setHotkey(settings.hotkey);
      }),
    ];
    return () => {
      for (const subscription of subscriptions) {
        void subscription.then((unlisten) => unlisten());
      }
    };
  }, []);

  const { view, visible } = state;
  React.useEffect(() => {
    if (view === "recording") {
      setBands((current) => (isTauriRuntime() ? SILENT_BANDS : current));
    }
    if (isTauriRuntime() && (view === "inserted" || view === "empty")) {
      const id = window.setTimeout(() => dispatch({ type: "result_shown" }), RESULT_VISIBLE_MS);
      return () => window.clearTimeout(id);
    }
  }, [view]);

  const onClick = () => {
    if (view === "transcribing" || view === "finishing") {
      void cancelCurrent();
    } else {
      void pressMicButton();
    }
  };

  const onContextMenu = (event: React.MouseEvent) => {
    event.preventDefault();
    void (view === "idle" ? dismissInputTrigger() : cancelCurrent());
  };

  const label = buttonLabel(view, hotkey);
  return (
    <button
      type="button"
      className={`mic is-${view} ${visible ? "is-visible" : ""} ${state.growsLeft ? "grows-left" : ""}`}
      aria-label={label}
      title={label}
      onClick={onClick}
      onContextMenu={onContextMenu}
    >
      <ButtonContent state={state} bands={bands} />
    </button>
  );
}

void loadLanguage().then(() => {
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <MicButton />
    </React.StrictMode>,
  );
});
