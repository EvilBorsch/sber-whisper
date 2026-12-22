import { describe, expect, it } from "vitest";
import { needsPermissionOnboarding } from "./permissions";

describe("needsPermissionOnboarding", () => {
  it("opens onboarding on macOS when any permission is missing", () => {
    expect(
      needsPermissionOnboarding({ platform: "macos", accessibility: false, microphone: true }),
    ).toBe(true);
    expect(
      needsPermissionOnboarding({ platform: "macos", accessibility: true, microphone: false }),
    ).toBe(true);
    expect(
      needsPermissionOnboarding({ platform: "macos", accessibility: false, microphone: false }),
    ).toBe(true);
  });

  it("shows regular settings once macOS permissions are granted", () => {
    expect(
      needsPermissionOnboarding({ platform: "macos", accessibility: true, microphone: true }),
    ).toBe(false);
  });

  it("never gates Windows or Linux", () => {
    expect(
      needsPermissionOnboarding({ platform: "windows", accessibility: false, microphone: false }),
    ).toBe(false);
    expect(
      needsPermissionOnboarding({ platform: "linux", accessibility: false, microphone: false }),
    ).toBe(false);
    expect(needsPermissionOnboarding(null)).toBe(false);
  });
});
