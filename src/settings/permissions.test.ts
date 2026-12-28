import { describe, expect, it } from "vitest";
import type { PermissionsStatus } from "../shared/api";
import { needsPermissionOnboarding } from "./permissions";

function status(platform: string, accessibility: boolean, microphone: boolean): PermissionsStatus {
  return { platform, accessibility, accessibility_problem: accessibility ? null : "Нет доступа", microphone, wayland: false };
}

describe("needsPermissionOnboarding", () => {
  it("opens onboarding on macOS when any permission is missing", () => {
    expect(
      needsPermissionOnboarding(status("macos", false, true)),
    ).toBe(true);
    expect(
      needsPermissionOnboarding(status("macos", true, false)),
    ).toBe(true);
    expect(
      needsPermissionOnboarding(status("macos", false, false)),
    ).toBe(true);
  });

  it("shows regular settings once macOS permissions are granted", () => {
    expect(
      needsPermissionOnboarding(status("macos", true, true)),
    ).toBe(false);
  });

  it("never gates Windows or Linux", () => {
    expect(
      needsPermissionOnboarding(status("windows", false, false)),
    ).toBe(false);
    expect(
      needsPermissionOnboarding(status("linux", false, false)),
    ).toBe(false);
    expect(needsPermissionOnboarding(null)).toBe(false);
  });
});
