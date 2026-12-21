import { describe, expect, test } from "vitest";
import { formatHotkeyDisplay, hotkeyFromKeyboardEvent } from "./hotkey";

describe("hotkey capture and formatting", () => {
  test("builds canonical hotkey from modifier + letter code", () => {
    const result = hotkeyFromKeyboardEvent(
      {
        ctrlKey: true,
        metaKey: false,
        altKey: false,
        shiftKey: false,
        code: "KeyG",
        key: "g",
      },
      false,
    );

    expect(result).toBe("Ctrl+G");
  });

  test("uses Cmd on macOS when metaKey is pressed with shift and space", () => {
    const result = hotkeyFromKeyboardEvent(
      {
        ctrlKey: false,
        metaKey: true,
        altKey: false,
        shiftKey: true,
        code: "Space",
        key: " ",
      },
      true,
    );

    expect(result).toBe("Cmd+Shift+Space");
  });

  test("ignores modifier-only keypresses", () => {
    const result = hotkeyFromKeyboardEvent(
      {
        ctrlKey: true,
        metaKey: false,
        altKey: false,
        shiftKey: false,
        code: "ControlLeft",
        key: "Control",
      },
      false,
    );

    expect(result).toBeNull();
  });

  test("allows function keys without modifiers", () => {
    const result = hotkeyFromKeyboardEvent(
      {
        ctrlKey: false,
        metaKey: false,
        altKey: false,
        shiftKey: false,
        code: "F8",
        key: "F8",
      },
      false,
    );

    expect(result).toBe("F8");
  });

  test("rejects bare non-function keys without any modifier", () => {
    const result = hotkeyFromKeyboardEvent(
      {
        ctrlKey: false,
        metaKey: false,
        altKey: false,
        shiftKey: false,
        code: "KeyG",
        key: "g",
      },
      false,
    );

    expect(result).toBeNull();
  });

  test("splits hotkey tokens cleanly for display badges", () => {
    expect(formatHotkeyDisplay("Cmd+Shift+Space", true)).toEqual(["⌘", "⇧", "Space"]);
    expect(formatHotkeyDisplay("Ctrl+Alt+G", false)).toEqual(["Ctrl", "Alt", "G"]);
  });
});
