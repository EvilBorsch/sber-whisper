import React from "react";
import ReactDOM from "react-dom/client";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  applyAppearance,
  cancelCurrent,
  dismissInputTrigger,
  getSettings,
  isTauriRuntime,
  readUrlParam,
  startDictationFromTrigger,
  subscribeAsrEvents,
  subscribeSettingsUpdated,
  subscribeTriggerState,
  toggleDictation,
  type AsrEvent,
  type TriggerMode,
} from "../shared/api";
import "./trigger.css";

function initialDemoMode(isBrowserPreview: boolean): TriggerMode {
  if (!isBrowserPreview) {
    return "idle";
  }
  const demo = readUrlParam("demo");
  if (demo === "recording" || demo === "stop") {
    return "recording";
  }
  if (demo === "transcribing") {
    return "transcribing";
  }
  return "idle";
}

function TriggerApp() {
  const isBrowserPreview = !isTauriRuntime();
  const [visible, setVisible] = React.useState(
    () => isBrowserPreview && readUrlParam("demo") !== "hidden",
  );
  const [mode, setMode] = React.useState<TriggerMode>(() => initialDemoMode(isBrowserPreview));
  const [pressed, setPressed] = React.useState(false);
  const [hotkey, setHotkey] = React.useState(() =>
    navigator.platform.startsWith("Mac") ? "Cmd+G" : "Ctrl+G",
  );
  const [appearKey, setAppearKey] = React.useState(0);

  React.useEffect(() => {
    void getSettings().then((settings) => {
      applyAppearance(settings.appearance);
      setHotkey(settings.hotkey);
    });

    let disposed = false;
    let prevVisible = visible;
    const unlisteners: UnlistenFn[] = [];
    const register = (promise: Promise<UnlistenFn>) => {
      void promise.then((fn) => {
        if (disposed) {
          fn();
        } else {
          unlisteners.push(fn);
        }
      });
    };

    register(
      subscribeTriggerState((payload) => {
        setVisible(payload.visible);
        if (payload.mode) {
          setMode(payload.mode);
        } else if (!payload.visible) {
          setMode("idle");
        }
        if (!prevVisible && payload.visible) {
          setAppearKey((k) => k + 1);
        }
        prevVisible = payload.visible;
      }),
    );

    // Прямая подписка на asr_event переводит иконку Микрофон <-> Stop мгновенно, без ожидания опроса.
    register(
      subscribeAsrEvents((event: AsrEvent) => {
        switch (event.event) {
          case "dictation_starting":
          case "recording_started":
            setMode("recording");
            break;
          case "recording_stopped":
            setMode("transcribing");
            break;
          case "text_inserted":
          case "job_cancelled":
          case "error":
            setMode("idle");
            break;
          case "final_transcript":
            if (!(event.text ?? "").trim()) {
              setMode("idle");
            }
            break;
        }
      }),
    );

    register(
      subscribeSettingsUpdated((settings) => {
        applyAppearance(settings.appearance);
        setHotkey(settings.hotkey);
      }),
    );

    return () => {
      disposed = true;
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, []);

  const handleClick = () => {
    setPressed(true);
    window.setTimeout(() => setPressed(false), 160);

    if (isBrowserPreview) {
      setMode((cur) => (cur === "idle" ? "recording" : cur === "recording" ? "transcribing" : "idle"));
      return;
    }

    if (mode === "recording") {
      setMode("transcribing");
      void toggleDictation();
    } else if (mode === "transcribing") {
      setMode("idle");
      void cancelCurrent();
    } else {
      setMode("recording");
      void startDictationFromTrigger();
    }
  };

  const handleContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    if (mode !== "idle") {
      setMode("idle");
      if (!isBrowserPreview) {
        void cancelCurrent();
      }
      return;
    }
    void dismissInputTrigger();
    if (isBrowserPreview) {
      setVisible(false);
    }
  };

  const label =
    mode === "recording"
      ? `Stop dictation and insert (${hotkey})`
      : mode === "transcribing"
        ? "Transcribing — click to cancel"
        : `Dictate into text field (${hotkey})`;

  const title =
    mode === "recording"
      ? `Stop & insert (${hotkey}) · Right-click to cancel`
      : mode === "transcribing"
        ? "Transcribing… · Click to cancel"
        : `Dictate (${hotkey}) · Right-click to hide`;

  return (
    <main className="trigger-stage">
      <button
        type="button"
        className={`trigger-hit ${visible ? "is-visible" : ""} ${pressed ? "is-pressed" : ""} mode-${mode}`}
        aria-label={label}
        aria-pressed={mode === "recording"}
        title={title}
        onClick={handleClick}
        onContextMenu={handleContextMenu}
      >
        <span key={appearKey} className="trigger-disc" aria-hidden="true">
          {mode === "recording" ? (
            <svg className="trigger-stop" viewBox="0 0 20 20">
              <rect x="5.5" y="5.5" width="9" height="9" rx="2.4" />
            </svg>
          ) : mode === "transcribing" ? (
            <svg className="trigger-spinner" viewBox="0 0 20 20">
              <g>
                <line x1="10" y1="3" x2="10" y2="5.6" opacity="1" />
                <line x1="10" y1="3" x2="10" y2="5.6" opacity="0.82" transform="rotate(45 10 10)" />
                <line x1="10" y1="3" x2="10" y2="5.6" opacity="0.65" transform="rotate(90 10 10)" />
                <line x1="10" y1="3" x2="10" y2="5.6" opacity="0.5" transform="rotate(135 10 10)" />
                <line x1="10" y1="3" x2="10" y2="5.6" opacity="0.38" transform="rotate(180 10 10)" />
                <line x1="10" y1="3" x2="10" y2="5.6" opacity="0.28" transform="rotate(225 10 10)" />
                <line x1="10" y1="3" x2="10" y2="5.6" opacity="0.2" transform="rotate(270 10 10)" />
                <line x1="10" y1="3" x2="10" y2="5.6" opacity="0.14" transform="rotate(315 10 10)" />
              </g>
            </svg>
          ) : (
            <svg className="trigger-mic" viewBox="0 0 20 20">
              <rect x="7" y="2.8" width="6" height="9.4" rx="3" />
              <path d="M4.6 9.6a5.4 5.4 0 0 0 10.8 0" />
              <path d="M10 15v2.4" />
              <path d="M7.5 17.4h5" />
            </svg>
          )}
        </span>
      </button>
    </main>
  );
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <TriggerApp />
  </React.StrictMode>,
);
