import { describe, expect, test } from "vitest";
import { initialButtonState, reduceButton, type ButtonAction, type ButtonState } from "./state";
import type { AsrEvent, TriggerMode } from "../shared/api";

const shown = (mode: TriggerMode): ButtonAction => ({ type: "window", payload: { visible: true, mode, grows_left: false } });
const hidden: ButtonAction = { type: "window", payload: { visible: false, mode: "idle", grows_left: false } };
const asr = (event: AsrEvent): ButtonAction => ({ type: "asr", event });

function views(actions: ButtonAction[], from: ButtonState = initialButtonState): string[] {
  let state = from;
  return actions.map((action) => {
    state = reduceButton(state, action, 1000);
    return state.view;
  });
}

describe("mic button", () => {
  test("shows the whole dictation it started, from recording to inserted text", () => {
    expect(
      views([
        shown("idle"),
        shown("recording"),
        asr({ event: "dictation_starting", session_id: 1 }),
        asr({ event: "recording_started", session_id: 1 }),
        shown("transcribing"),
        asr({ event: "recording_stopped", session_id: 1 }),
        shown("idle"),
        asr({ event: "final_transcript", session_id: 1, text: "Привет, мир." }),
        asr({ event: "text_inserted", session_id: 1 }),
        { type: "result_shown" },
      ]),
    ).toEqual([
      "idle",
      "recording",
      "recording",
      "recording",
      "transcribing",
      "transcribing",
      "finishing",
      "finishing",
      "inserted",
      "idle",
    ]);
  });

  test("tells that no speech was heard", () => {
    expect(
      views([
        shown("recording"),
        shown("transcribing"),
        shown("idle"),
        asr({ event: "final_transcript", session_id: 1, text: "" }),
        { type: "result_shown" },
      ]),
    ).toEqual(["recording", "transcribing", "finishing", "empty", "idle"]);
  });

  test("returns to the microphone after cancel and after a failed insert", () => {
    expect(
      views([shown("recording"), shown("idle"), asr({ event: "job_cancelled", session_id: 1 })]),
    ).toEqual(["recording", "finishing", "idle"]);
    expect(
      views([
        shown("transcribing"),
        shown("idle"),
        asr({ event: "final_transcript", session_id: 1, text: "Привет" }),
        asr({ event: "error", session_id: 1, message: "Text is on the clipboard" }),
      ]).pop(),
    ).toBe("idle");
  });

  test("stays quiet during a dictation started from the keyboard", () => {
    expect(
      views([
        shown("idle"),
        hidden,
        asr({ event: "dictation_starting", session_id: 1 }),
        asr({ event: "recording_started", session_id: 1 }),
        asr({ event: "final_transcript", session_id: 1, text: "Привет" }),
        asr({ event: "text_inserted", session_id: 1 }),
        shown("idle"),
      ]),
    ).toEqual(["idle", "idle", "idle", "idle", "idle", "idle", "idle"]);
  });

  test("timer keeps running when the window is resized during recording", () => {
    const started = reduceButton(initialButtonState, shown("recording"), 5000);
    expect(reduceButton(started, shown("recording"), 9000).recordingStartedAt).toBe(5000);
  });
});
