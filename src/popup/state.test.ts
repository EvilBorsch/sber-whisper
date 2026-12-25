import { describe, expect, test } from "vitest";
import { initialPopupState, reducePopup, type PopupState } from "./state";
import type { AsrEvent } from "../shared/api";

function replay(events: AsrEvent[], from: PopupState = initialPopupState, now = 1000): PopupState[] {
  const states: PopupState[] = [];
  let state = from;
  let tick = now;
  for (const event of events) {
    tick += 100;
    state = reducePopup(state, event, tick);
    states.push(state);
  }
  return states;
}

describe("popup state machine", () => {
  test("cold dictation shows model loading, then listening, then transcribing and inserted", () => {
    const views = replay([
      { event: "dictation_starting", session_id: 1 },
      { event: "model_loading", stage: "loading" },
      { event: "recording_started", session_id: 1 },
      { event: "model_loaded" },
      { event: "recording_stopped", session_id: 1 },
      { event: "text_inserted", session_id: 1 },
    ]).map((s) => s.view);

    expect(views).toEqual(["listening", "loading", "loading", "listening", "transcribing", "inserted"]);
  });

  test("stopping while model still loads keeps loading view until model is ready", () => {
    const views = replay([
      { event: "dictation_starting", session_id: 1 },
      { event: "model_loading", stage: "downloading" },
      { event: "recording_stopped", session_id: 1 },
      { event: "model_loaded" },
      { event: "final_transcript", session_id: 1, text: "привет" },
      { event: "text_inserted", session_id: 1 },
    ]).map((s) => s.view);

    expect(views).toEqual(["listening", "loading", "loading", "transcribing", "transcribing", "inserted"]);
  });

  test("tracks downloading vs loading stage for model_loading", () => {
    const states = replay([
      { event: "dictation_starting", session_id: 1 },
      { event: "model_loading", stage: "downloading" },
      { event: "model_loading", stage: "loading" },
      { event: "model_loaded" },
    ]);

    expect(states[1].loadingStage).toBe("downloading");
    expect(states[2].loadingStage).toBe("loading");
    expect(states[3].loadingStage).toBe("loading");
    expect(states[3].modelLoading).toBe(false);
  });

  test("model preloaded at app start makes next dictation listen immediately", () => {
    const states = replay([
      { event: "model_loading" },
      { event: "model_loaded" },
      { event: "dictation_starting", session_id: 1 },
      { event: "recording_started", session_id: 1 },
    ]);

    expect(states[states.length - 1].view).toBe("listening");
  });

  test("preload at app start does not change the resting view", () => {
    const states = replay([{ event: "model_loading" }]);
    expect(states[0]).toMatchObject({ view: "listening", modelLoading: true });
  });

  test("dictation started while preload still in progress shows loading", () => {
    const states = replay([{ event: "model_loading" }, { event: "dictation_starting", session_id: 1 }]);
    expect(states[states.length - 1].view).toBe("loading");
  });

  test("warm dictation never shows loading and tracks recordingStartedAt", () => {
    const states = replay([
      { event: "dictation_starting", session_id: 1 },
      { event: "recording_started", session_id: 1 },
      { event: "recording_stopped", session_id: 1 },
      { event: "text_inserted", session_id: 1 },
    ]);

    expect(states.map((s) => s.view)).toEqual(["listening", "listening", "transcribing", "inserted"]);
    expect(states[0].recordingStartedAt).toBe(1100);
    // recording_started в той же сессии не сбрасывает таймер начала записи.
    expect(states[1].recordingStartedAt).toBe(1100);
    expect(states[2].recordingStartedAt).toBeNull();
  });

  test("empty transcript shows empty view", () => {
    const states = replay([
      { event: "dictation_starting", session_id: 1 },
      { event: "recording_stopped", session_id: 1 },
      { event: "final_transcript", session_id: 1, text: "   " },
    ]);
    expect(states[states.length - 1].view).toBe("empty");
  });

  test("ignores stale session events after a newer session starts", () => {
    const states = replay([
      { event: "dictation_starting", session_id: 1 },
      { event: "dictation_starting", session_id: 2 },
      { event: "recording_stopped", session_id: 1 },
      { event: "final_transcript", session_id: 1, text: "   " },
      { event: "text_inserted", session_id: 1 },
      { event: "error", session_id: 1, message: "Old session timed out" },
    ]);

    const last = states[states.length - 1];
    expect(last.sessionId).toBe(2);
    expect(last.view).toBe("listening");
    expect(last.recording).toBe(true);
    expect(last.message).toBe("");
  });

  test("metrics updates lastLatencyMs without disturbing current view", () => {
    const states = replay([
      { event: "dictation_starting", session_id: 1 },
      { event: "recording_stopped", session_id: 1 },
      { event: "metrics", latency_ms: 245 },
      { event: "text_inserted", session_id: 1 },
    ]);

    expect(states[2].view).toBe("transcribing");
    expect(states[2].lastLatencyMs).toBe(245);
    expect(states[3].lastLatencyMs).toBe(245);
  });

  test("job_cancelled clears recording state for active session and ignores stale session", () => {
    const states = replay([
      { event: "dictation_starting", session_id: 3 },
      { event: "job_cancelled", session_id: 2 },
      { event: "job_cancelled", session_id: 3 },
    ]);

    expect(states[1].recording).toBe(true);
    expect(states[2].recording).toBe(false);
    expect(states[2].recordingStartedAt).toBeNull();
  });

  test("known failure is explained in plain words instead of the raw exception", () => {
    const states = replay([
      { event: "dictation_starting", session_id: 1 },
      {
        event: "error",
        session_id: 1,
        code: "microphone",
        message: "Microphone error: Error opening InputStream: Internal PortAudio error [PaErrorCode -9986]",
      },
    ]);
    expect(states[1].message).toBe("The microphone is unavailable. Check its access and selection in Settings.");
  });

  test("error shows message and clears loading flag so next dictation is not stuck", () => {
    const states = replay([
      { event: "dictation_starting", session_id: 1 },
      { event: "model_loading" },
      { event: "error", session_id: 1, message: "Transcription failed" },
      { event: "dictation_starting", session_id: 2 },
    ]);

    expect(states[2]).toMatchObject({
      view: "error",
      message: "Transcription failed",
      modelLoading: false,
      recordingStartedAt: null,
    });
    expect(states[states.length - 1]).toMatchObject({
      view: "listening",
      sessionId: 2,
      message: "",
    });
  });
});
