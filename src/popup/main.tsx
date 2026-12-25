import React from "react";
import ReactDOM from "react-dom/client";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  applyAppearance,
  cancelCurrent,
  getSettings,
  hidePopup,
  isTauriRuntime,
  openSettings,
  readUrlParam,
  subscribeAsrEvents,
  subscribeSettingsUpdated,
  toggleDictation,
  type AsrEvent,
} from "../shared/api";
import { errorText, loadLanguage, tr } from "../shared/i18n";
import { initialPopupState, reducePopup, type PopupState } from "./state";
import { Waveform } from "./Waveform";
import "./popup.css";

const CLOSE_ANIMATION_MS = 165;
const INSERTED_HIDE_MS = 920;
const EMPTY_HIDE_MS = 1150;

function formatElapsed(startedAt: number | null, now: number): string {
  if (startedAt === null) {
    return "0:00";
  }
  const totalSec = Math.max(0, Math.floor((now - startedAt) / 1000));
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${mins}:${secs.toString().padStart(2, "0")}`;
}

function buildDemoState(demo: string | null): PopupState | null {
  if (!demo) {
    return null;
  }
  const now = Date.now();
  switch (demo) {
    case "listening":
      return {
        ...initialPopupState,
        view: "listening",
        recording: true,
        recordingStartedAt: now - 4000,
      };
    case "loading":
      return {
        ...initialPopupState,
        view: "loading",
        recording: true,
        modelLoading: true,
        loadingStage: "loading",
      };
    case "downloading":
      return {
        ...initialPopupState,
        view: "loading",
        recording: true,
        modelLoading: true,
        loadingStage: "downloading",
      };
    case "transcribing":
      return {
        ...initialPopupState,
        view: "transcribing",
        recording: false,
      };
    case "inserted":
      return {
        ...initialPopupState,
        view: "inserted",
      };
    case "empty":
      return {
        ...initialPopupState,
        view: "empty",
      };
    case "error":
      return {
        ...initialPopupState,
        view: "error",
        message: errorText({ event: "error", code: "microphone" }),
      };
    default:
      return null;
  }
}

function PopupApp() {
  const demoMode = !isTauriRuntime() ? readUrlParam("demo") ?? "listening" : null;
  const demoState = React.useMemo(() => buildDemoState(demoMode), [demoMode]);

  const [state, setState] = React.useState<PopupState>(() => demoState ?? initialPopupState);
  const [audio, setAudio] = React.useState<{ level: number; bands?: number[] }>({ level: 0 });
  const [isVisible, setIsVisible] = React.useState(() => demoState !== null);
  const [isClosing, setIsClosing] = React.useState(false);
  const [showKey, setShowKey] = React.useState(0);
  const [now, setNow] = React.useState(() => Date.now());

  const visibleRef = React.useRef(demoState !== null);
  const hideTimer = React.useRef<number | null>(null);
  const closeTimer = React.useRef<number | null>(null);
  const errorTimeoutSec = React.useRef(10);
  const stateRef = React.useRef<PopupState>(state);
  stateRef.current = state;

  const cancelPendingHide = React.useCallback(() => {
    if (hideTimer.current !== null) {
      window.clearTimeout(hideTimer.current);
      hideTimer.current = null;
    }
    if (closeTimer.current !== null) {
      window.clearTimeout(closeTimer.current);
      closeTimer.current = null;
    }
    setIsClosing(false);
  }, []);

  const hideNow = React.useCallback(() => {
    if (!visibleRef.current || closeTimer.current !== null) {
      return;
    }
    setIsClosing(true);
    closeTimer.current = window.setTimeout(() => {
      closeTimer.current = null;
      visibleRef.current = false;
      setIsVisible(false);
      setIsClosing(false);
      void hidePopup();
    }, CLOSE_ANIMATION_MS);
  }, []);

  const scheduleHide = React.useCallback(
    (ms: number) => {
      if (hideTimer.current !== null) {
        window.clearTimeout(hideTimer.current);
      }
      hideTimer.current = window.setTimeout(hideNow, ms);
    },
    [hideNow],
  );

  // Живой таймер длительности записи тикает только в активном состоянии listening.
  React.useEffect(() => {
    if (!isVisible || state.view !== "listening" || state.recordingStartedAt === null) {
      return;
    }
    setNow(Date.now());
    const id = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(id);
  }, [isVisible, state.view, state.recordingStartedAt]);

  // Синтетические речевые полосы для предпросмотра пилюли в браузере (?demo=listening).
  React.useEffect(() => {
    if (demoMode !== "listening" || state.view !== "listening") {
      return;
    }
    let t = 0;
    const id = window.setInterval(() => {
      t += 0.14;
      const speechEnvelope = Math.max(0.08, 0.45 + 0.4 * Math.sin(t * 1.1) * Math.cos(t * 0.43));
      const bands = [
        Math.min(1, speechEnvelope * (0.85 + 0.15 * Math.sin(t * 2.1))),
        Math.min(1, speechEnvelope * (0.95 + 0.12 * Math.cos(t * 1.7))),
        Math.min(1, speechEnvelope * (0.78 + 0.2 * Math.sin(t * 2.7 + 1))),
        Math.min(1, speechEnvelope * (0.62 + 0.2 * Math.cos(t * 3.1))),
        Math.min(1, speechEnvelope * (0.42 + 0.18 * Math.sin(t * 3.8))),
      ];
      setAudio({ level: speechEnvelope, bands });
    }, 33);
    return () => window.clearInterval(id);
  }, [demoMode, state.view]);

  React.useEffect(() => {
    void getSettings().then((settings) => {
      errorTimeoutSec.current = settings.popup_timeout_sec;
      applyAppearance(settings.appearance);
    });

    const show = () => {
      cancelPendingHide();
      if (!visibleRef.current) {
        setShowKey((value) => value + 1);
      }
      visibleRef.current = true;
      setIsVisible(true);
    };

    const handleAsrEvent = (payload: AsrEvent) => {
      if (payload.event === "audio_level") {
        if (
          payload.session_id !== undefined &&
          stateRef.current.sessionId !== null &&
          payload.session_id !== stateRef.current.sessionId
        ) {
          return;
        }
        setAudio({ level: payload.level ?? 0, bands: payload.bands });
        return;
      }

      const prev = stateRef.current;
      const next = reducePopup(prev, payload);
      stateRef.current = next;
      setState(next);

      if (payload.event === "job_cancelled") {
        if (
          payload.session_id === undefined ||
          prev.sessionId === null ||
          payload.session_id === prev.sessionId
        ) {
          hideNow();
        }
        return;
      }

      // Игнорируем устаревшие события, если редьюсер не принял их для текущей сессии.
      if (
        payload.session_id !== undefined &&
        next.sessionId !== null &&
        payload.session_id !== next.sessionId
      ) {
        return;
      }

      switch (payload.event) {
        case "dictation_starting":
        case "recording_started":
          setAudio({ level: 0 });
          show();
          break;

        case "final_transcript":
          if (next.view === "empty") {
            scheduleHide(EMPTY_HIDE_MS);
          }
          break;

        case "text_inserted":
          scheduleHide(INSERTED_HIDE_MS);
          break;

        case "error":
          show();
          scheduleHide(errorTimeoutSec.current * 1000);
          break;
      }
    };

    let disposed = false;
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

    register(subscribeAsrEvents(handleAsrEvent));
    register(
      subscribeSettingsUpdated((settings) => {
        errorTimeoutSec.current = settings.popup_timeout_sec;
        applyAppearance(settings.appearance);
      }),
    );

    return () => {
      disposed = true;
      cancelPendingHide();
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, [cancelPendingHide, hideNow, scheduleHide]);

  const onStopListening = () => {
    if (!isTauriRuntime()) {
      setState((prev) => ({ ...prev, view: "transcribing", recording: false, recordingStartedAt: null }));
      window.setTimeout(() => {
        setState((prev) => ({ ...prev, view: "inserted" }));
      }, 950);
      return;
    }
    void toggleDictation();
  };

  const onClose = () => {
    const { view } = stateRef.current;
    if (view === "listening" || view === "loading" || view === "transcribing") {
      void cancelCurrent();
    }
    hideNow();
  };

  const { view, message, loadingStage, recordingStartedAt } = state;
  const loadingText =
    loadingStage === "downloading"
      ? tr("Скачиваем модель, один раз…", "Downloading the model, one time…")
      : tr("Загружаем модель…", "Loading the model…");

  const renderContent = () => {
    if (view === "listening") {
      return (
        <button
          type="button"
          className="pill-main"
          onClick={onStopListening}
          aria-label={tr("Завершить и вставить текст", "Stop and insert text")}
        >
          <span className="status-slot" aria-hidden="true">
            <span className="rec-dot" />
          </span>
          <Waveform mode="listening" level={audio.level} bands={audio.bands} active={isVisible} />
          <span className="elapsed tabular-nums">{formatElapsed(recordingStartedAt, now)}</span>
        </button>
      );
    }

    if (view === "transcribing") {
      return (
        <div className="pill-main">
          <Waveform mode="transcribing" level={0.35} active={isVisible} />
          <span className="pill-label is-secondary">{tr("Распознаём…", "Transcribing…")}</span>
        </div>
      );
    }

    if (view === "loading") {
      return (
        <div className="pill-main">
          <span className="status-slot" aria-hidden="true">
            <svg className="spinner" viewBox="0 0 16 16">
              <g stroke="currentColor" strokeWidth="1.6" strokeLinecap="round">
                <line x1="8" y1="1.8" x2="8" y2="4.2" opacity="1" />
                <line x1="12.38" y1="3.62" x2="10.68" y2="5.32" opacity="0.86" />
                <line x1="14.2" y1="8" x2="11.8" y2="8" opacity="0.72" />
                <line x1="12.38" y1="12.38" x2="10.68" y2="10.68" opacity="0.58" />
                <line x1="8" y1="14.2" x2="8" y2="11.8" opacity="0.44" />
                <line x1="3.62" y1="12.38" x2="5.32" y2="10.68" opacity="0.32" />
                <line x1="1.8" y1="8" x2="4.2" y2="8" opacity="0.22" />
                <line x1="3.62" y1="3.62" x2="5.32" y2="5.32" opacity="0.14" />
              </g>
            </svg>
          </span>
          <span className="pill-label">{loadingText}</span>
        </div>
      );
    }

    if (view === "inserted") {
      return (
        <div className="pill-main">
          <span className="status-slot" aria-hidden="true">
            <svg className="status-icon is-success" viewBox="0 0 16 16">
              <path d="M3.2 8.4 L6.6 11.8 L12.9 4.6" />
            </svg>
          </span>
          <span className="pill-label is-success">{tr("Вставлено", "Inserted")}</span>
        </div>
      );
    }

    if (view === "empty") {
      return (
        <div className="pill-main">
          <span className="status-slot" aria-hidden="true">
            <svg className="status-icon is-muted" viewBox="0 0 16 16">
              <path d="M8 2.5a2.1 2.1 0 0 1 2.1 2.1v2.6" />
              <path d="M5.9 5.9v1.5a2.1 2.1 0 0 0 3.3 1.7" />
              <path d="M4.2 7.5a3.8 3.8 0 0 0 6.5 2.7" />
              <path d="M8 11.4v2.1" />
              <path d="M2.5 2.5l11 11" />
            </svg>
          </span>
          <span className="pill-label is-secondary">{tr("Речь не слышна", "No speech detected")}</span>
        </div>
      );
    }

    return (
      <div className="pill-main">
        <span className="status-slot" aria-hidden="true">
          <svg className="status-icon is-error" viewBox="0 0 16 16">
            <circle cx="8" cy="8" r="6" />
            <path d="M8 5.2v3.3" />
            <circle cx="8" cy="11.1" r="0.6" fill="currentColor" stroke="none" />
          </svg>
        </span>
        <p className="pill-label is-error">{message}</p>
      </div>
    );
  };

  return (
    <main className={`shell ${isVisible ? "is-visible" : "is-hidden"} ${isClosing ? "is-closing" : ""}`}>
      <div className={`pill state-${view}`} key={showKey}>
        {renderContent()}

        <div className="actions">
          <button
            type="button"
            className="action-btn"
            onClick={() => void openSettings()}
            aria-label={tr("Настройки", "Settings")}
          >
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <circle cx="8" cy="8" r="2.2" />
              <path d="M8 1.9v1.5M8 12.6v1.5M3.7 3.7l1.05 1.05M11.25 11.25l1.05 1.05M1.9 8h1.5M12.6 8h1.5M3.7 12.3l1.05-1.05M11.25 4.75l1.05-1.05" />
            </svg>
          </button>
          <button type="button" className="action-btn" onClick={onClose} aria-label={tr("Отменить (Esc)", "Cancel (Esc)")}
            title={tr("Отменить (Esc)", "Cancel (Esc)")}>
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d="M4.5 4.5l7 7M11.5 4.5l-7 7" />
            </svg>
          </button>
        </div>
      </div>
    </main>
  );
}

void loadLanguage().then(() => {
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <PopupApp />
    </React.StrictMode>,
  );
});
