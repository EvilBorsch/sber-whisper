import type { PermissionsStatus } from "../shared/api";

// Онбординг с разрешениями нужен только на macOS: Windows и Linux работают без него.
export function needsPermissionOnboarding(status: PermissionsStatus | null): boolean {
  if (!status || status.platform !== "macos") {
    return false;
  }
  return !status.accessibility || !status.microphone;
}
