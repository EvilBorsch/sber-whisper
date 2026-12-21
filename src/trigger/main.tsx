import React from "react";
import ReactDOM from "react-dom/client";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  applyAppearance,
  dismissInputTrigger,
  getSettings,
  isTauriRuntime,
  readUrlParam,
  startDictationFromTrigger,
  subscribeSettingsUpdated,
  subscribeTriggerState,
} from "../shared/api";
import "./trigger.css";

function TriggerApp() {
  const isBrowserPreview = !isTauriRuntime();
  const [visible, setVisible] = React.useState(
    () => isBrowserPreview && readUrlParam("demo") !== "hidden",
  );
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
        if (!prevVisible && payload.visible) {
          setAppearKey((k) => k + 1);
        }
        prevVisible = payload.visible;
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
    void startDictationFromTrigger();
  };

  const handleContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    void dismissInputTrigger();
    if (isBrowserPreview) {
      setVisible(false);
    }
  };

  return (
    <main className="trigger-stage">
      <button
        type="button"
        className={`trigger-hit ${visible ? "is-visible" : ""} ${pressed ? "is-pressed" : ""}`}
        aria-label={`Dictate into text field (${hotkey})`}
        title={`Dictate (${hotkey}) · Right-click to hide`}
        onClick={handleClick}
        onContextMenu={handleContextMenu}
      >
        <span key={appearKey} className="trigger-disc" aria-hidden="true">
          <svg className="trigger-mic" viewBox="0 0 20 20">
            <rect x="7" y="2.8" width="6" height="9.4" rx="3" />
            <path d="M4.6 9.6a5.4 5.4 0 0 0 10.8 0" />
            <path d="M10 15v2.4" />
            <path d="M7.5 17.4h5" />
          </svg>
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
