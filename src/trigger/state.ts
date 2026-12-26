import type { AsrEvent, TriggerStateEvent } from "../shared/api";

export type ButtonView = "idle" | "recording" | "transcribing" | "finishing" | "inserted" | "empty";

export interface ButtonState {
  visible: boolean;
  view: ButtonView;
  recordingStartedAt: number | null;
  growsLeft: boolean;
}

export type ButtonAction =
  | { type: "window"; payload: TriggerStateEvent }
  | { type: "asr"; event: AsrEvent }
  | { type: "result_shown" };

export const initialButtonState: ButtonState = {
  visible: false,
  view: "idle",
  recordingStartedAt: null,
  growsLeft: false,
};

// Кнопка показывает только диктовку, начатую ею самой: режим записи присылает бэкенд вместе с размером окна,
// а итог диктовки кнопка узнаёт из событий распознавания.
export function reduceButton(state: ButtonState, action: ButtonAction, now = Date.now()): ButtonState {
  if (action.type === "result_shown") {
    return state.view === "inserted" || state.view === "empty" ? { ...state, view: "idle" } : state;
  }

  if (action.type === "window") {
    const { visible, mode, grows_left: growsLeft } = action.payload;
    if (!visible) {
      return initialButtonState;
    }
    if (mode === "recording") {
      const recordingStartedAt = state.view === "recording" ? state.recordingStartedAt : now;
      return { visible, view: "recording", recordingStartedAt, growsLeft };
    }
    if (mode === "transcribing") {
      return { visible, view: "transcribing", recordingStartedAt: null, growsLeft };
    }
    const dictationEnded = state.view === "recording" || state.view === "transcribing";
    return { visible, view: dictationEnded ? "finishing" : state.view, recordingStartedAt: null, growsLeft };
  }

  if (state.view !== "finishing") {
    return state;
  }
  switch (action.event.event) {
    case "text_inserted":
      return { ...state, view: "inserted" };
    case "final_transcript":
      return (action.event.text ?? "").trim() ? state : { ...state, view: "empty" };
    case "job_cancelled":
    case "error":
      return { ...state, view: "idle" };
    default:
      return state;
  }
}
