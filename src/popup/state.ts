import type { AsrEvent } from "../shared/api";
import { errorText } from "../shared/i18n";

export type PopupView = "listening" | "loading" | "transcribing" | "inserted" | "empty" | "error";
export type LoadingStage = "loading" | "downloading";

export interface PopupState {
  view: PopupView;
  message: string;
  recording: boolean;
  modelLoading: boolean;
  loadingStage: LoadingStage;
  sessionId: number | null;
  lastLatencyMs: number | null;
  recordingStartedAt: number | null;
}

export const initialPopupState: PopupState = {
  view: "listening",
  message: "",
  recording: false,
  modelLoading: false,
  loadingStage: "loading",
  sessionId: null,
  lastLatencyMs: null,
  recordingStartedAt: null,
};

function isStaleEvent(state: PopupState, event: AsrEvent, allowNewerSession: boolean): boolean {
  if (event.session_id === undefined || state.sessionId === null) {
    return false;
  }
  if (allowNewerSession) {
    return event.session_id < state.sessionId;
  }
  return event.session_id !== state.sessionId;
}

// Чистая state-машина пилюли: изолирует сессии по session_id и переводит пилюлю между состояниями.
// Пока модель грузится, запись уже идёт, поэтому «loading» лишь подменяет волну индикатором загрузки.
export function reducePopup(state: PopupState, event: AsrEvent, now = Date.now()): PopupState {
  switch (event.event) {
    case "dictation_starting":
    case "recording_started": {
      if (isStaleEvent(state, event, true)) {
        return state;
      }
      const nextSessionId = event.session_id ?? state.sessionId;
      const sameActiveSession =
        state.recording &&
        state.recordingStartedAt !== null &&
        nextSessionId === state.sessionId;
      return {
        ...state,
        sessionId: nextSessionId,
        recording: true,
        message: "",
        recordingStartedAt: sameActiveSession ? state.recordingStartedAt : now,
        view: state.modelLoading ? "loading" : "listening",
      };
    }

    case "model_loading": {
      const stage: LoadingStage = event.stage === "downloading" ? "downloading" : "loading";
      // Прогрев модели вне диктовки (при старте приложения) вид не меняет.
      return {
        ...state,
        modelLoading: true,
        loadingStage: stage,
        view: state.recording || state.view === "transcribing" ? "loading" : state.view,
      };
    }

    case "model_loaded":
    case "model_load_failed":
    case "model_unloaded":
      return {
        ...state,
        modelLoading: false,
        loadingStage: "loading",
        view: state.view === "loading" ? (state.recording ? "listening" : "transcribing") : state.view,
      };

    case "recording_stopped":
      if (isStaleEvent(state, event, false)) {
        return state;
      }
      return {
        ...state,
        recording: false,
        recordingStartedAt: null,
        view: state.modelLoading ? "loading" : "transcribing",
      };

    case "final_transcript":
      if (isStaleEvent(state, event, false)) {
        return state;
      }
      // Пустой результат ничего не вставляет — показываем это вместо «Inserted».
      return (event.text ?? "").trim() ? state : { ...state, view: "empty" };

    case "text_inserted":
      if (isStaleEvent(state, event, false)) {
        return state;
      }
      return { ...state, view: "inserted" };

    case "job_cancelled":
      if (isStaleEvent(state, event, false)) {
        return state;
      }
      return {
        ...state,
        recording: false,
        recordingStartedAt: null,
      };

    case "metrics":
      return typeof event.latency_ms === "number"
        ? { ...state, lastLatencyMs: event.latency_ms }
        : state;

    case "error":
      if (isStaleEvent(state, event, false)) {
        return state;
      }
      return {
        ...state,
        recording: false,
        modelLoading: false,
        loadingStage: "loading",
        recordingStartedAt: null,
        view: "error",
        message: errorText(event),
      };

    default:
      return state;
  }
}
