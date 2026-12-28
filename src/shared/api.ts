import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type AppearanceMode = "system" | "light" | "dark";
export type LanguageMode = "auto" | "ru" | "en";
export type ModelVariant = "gigaam-v4-e2e-rnnt" | "gigaam-v4-e2e-ctc";
export type QuantizationMode = "int8" | "fp32" | "fp16";

export interface AppSettings {
  hotkey: string;
  popup_timeout_sec: number;
  model_keepalive_min: number;
  auto_launch: boolean;
  auto_update: boolean;
  language_mode: LanguageMode;
  model_variant: ModelVariant;
  quantization: QuantizationMode;
  clean_fillers: boolean;
  input_trigger_enabled: boolean;
  input_trigger_ignored_apps: string[];
  input_device: string | null;
  appearance: AppearanceMode;
  theme?: string;
}

export interface AudioDevice {
  id: string;
  name: string;
  is_default: boolean;
}

export type Permission = "accessibility" | "microphone";

export interface PermissionsStatus {
  platform: string;
  accessibility: boolean;
  accessibility_problem: string | null;
  microphone: boolean;
  wayland: boolean;
}

export interface RuntimeStatus {
  phase: string;
  model_ready: boolean;
  model_loading: boolean;
  model: string | null;
  device: string | null;
  last_latency_ms: number | null;
  sidecar_running: boolean;
}

export type TriggerMode = "idle" | "recording" | "transcribing";

export interface TriggerStateEvent {
  visible: boolean;
  mode: TriggerMode;
  grows_left: boolean;
}

export type UpdatePhase =
  | "idle"
  | "checking"
  | "up_to_date"
  | "manual"
  | "available"
  | "downloading"
  | "ready"
  | "installing"
  | "failed";

export interface UpdateStatus {
  phase: UpdatePhase;
  current_version: string;
  new_version: string | null;
  message: string | null;
}

export type AsrEventKind =
  | "ready"
  | "dictation_starting"
  | "recording_started"
  | "recording_stopped"
  | "model_loading"
  | "model_loaded"
  | "model_load_failed"
  | "model_unloaded"
  | "audio_level"
  | "final_transcript"
  | "text_inserted"
  | "job_cancelled"
  | "error"
  | "metrics";

export interface AsrEvent {
  event: AsrEventKind;
  session_id?: number;
  stage?: "downloading" | "loading" | string;
  text?: string;
  code?: string;
  message?: string;
  level?: number;
  bands?: number[];
  device?: string;
  model?: string;
  latency_ms?: number;
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function readUrlParam(key: string): string | null {
  if (typeof window === "undefined") {
    return null;
  }
  return new URLSearchParams(window.location.search).get(key);
}

export function applyAppearance(appearance: AppearanceMode): void {
  if (typeof document === "undefined") {
    return;
  }
  const override = readUrlParam("appearance");
  const resolved =
    override === "light" || override === "dark" || override === "system" ? override : appearance;
  document.documentElement.dataset.appearance = resolved;
}

// Состояние мока для предпросмотра и визуального тестирования поверхностей в обычном браузере.
let mockSettings: AppSettings = {
  hotkey: typeof navigator !== "undefined" && navigator.platform.startsWith("Mac") ? "Cmd+G" : "Ctrl+G",
  popup_timeout_sec: 10,
  model_keepalive_min: 5,
  auto_launch: true,
  auto_update: true,
  language_mode: "auto",
  model_variant: "gigaam-v4-e2e-rnnt",
  quantization: "int8",
  clean_fillers: true,
  input_trigger_enabled: true,
  input_trigger_ignored_apps: ["1password.exe", "keepassxc.exe"],
  input_device: null,
  appearance: "system",
};

const mockDevices: AudioDevice[] = [
  { id: "default", name: "MacBook Pro Microphone", is_default: true },
  { id: "usb-mic-1", name: "Shure MV7 USB Podcast Microphone", is_default: false },
  { id: "airpods-1", name: "AirPods Pro Hands-Free", is_default: false },
];

export async function getSettings(): Promise<AppSettings> {
  if (!isTauriRuntime()) {
    return { ...mockSettings, input_trigger_ignored_apps: [...mockSettings.input_trigger_ignored_apps] };
  }
  return invoke<AppSettings>("get_settings");
}

export async function saveSettings(settings: AppSettings): Promise<AppSettings> {
  if (!isTauriRuntime()) {
    mockSettings = {
      ...settings,
      input_trigger_ignored_apps: [...settings.input_trigger_ignored_apps],
    };
    applyAppearance(mockSettings.appearance);
    return { ...mockSettings, input_trigger_ignored_apps: [...mockSettings.input_trigger_ignored_apps] };
  }
  return invoke<AppSettings>("save_settings", { settings });
}

export async function hidePopup(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return invoke("hide_popup");
}

export async function cancelCurrent(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return invoke("cancel_current");
}

export async function openSettings(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return invoke("open_settings_window");
}

export async function hideSettings(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return invoke("hide_settings_window");
}

export async function toggleDictation(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return invoke("toggle_dictation");
}

export async function pressMicButton(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return invoke("press_mic_button");
}

export async function dismissInputTrigger(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return invoke("dismiss_input_trigger");
}

export async function listAudioDevices(): Promise<AudioDevice[]> {
  if (!isTauriRuntime()) {
    return mockDevices;
  }
  return invoke<AudioDevice[]>("list_audio_devices");
}

export async function getPermissionsStatus(): Promise<PermissionsStatus> {
  if (!isTauriRuntime()) {
    const demo = readUrlParam("permissions");
    return {
      platform: readUrlParam("platform") ?? "macos",
      accessibility: !demo,
      accessibility_problem: demo ? "Установите python3-gi и gir1.2-atspi-2.0." : null,
      microphone: demo !== "all-missing",
      wayland: false,
    };
  }
  return invoke<PermissionsStatus>("get_permissions_status");
}

export async function requestPermission(permission: Permission): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return invoke("request_permission", { permission });
}

export async function resetPermission(permission: Permission): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return invoke("reset_permission", { permission });
}

export async function revealApp(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return invoke("reveal_app");
}

export async function getLanguage(): Promise<string> {
  const fallback = typeof navigator !== "undefined" ? navigator.language : "en";
  if (!isTauriRuntime()) {
    return readUrlParam("lang") ?? fallback;
  }
  return invoke<string>("get_language").catch(() => fallback);
}

export async function getUpdateStatus(): Promise<UpdateStatus> {
  if (!isTauriRuntime()) {
    const phase = (readUrlParam("update") ?? "up_to_date") as UpdatePhase;
    const hasUpdate = ["available", "downloading", "ready", "installing"].includes(phase);
    return {
      phase,
      current_version: "0.5.0",
      new_version: hasUpdate ? "0.5.1" : null,
      message: phase === "failed" ? "Не удалось связаться с GitHub. Проверьте интернет." : null,
    };
  }
  return invoke<UpdateStatus>("get_update_status");
}

export async function checkForUpdates(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return invoke("check_for_updates");
}

export async function installUpdate(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  return invoke("install_update");
}

export async function getRuntimeStatus(): Promise<RuntimeStatus> {
  if (!isTauriRuntime()) {
    return {
      phase: "idle",
      model_ready: true,
      model_loading: false,
      model: mockSettings.model_variant,
      device: "CPU (ONNX INT8)",
      last_latency_ms: 238,
      sidecar_running: true,
    };
  }
  return invoke<RuntimeStatus>("get_runtime_status");
}

export async function subscribeAsrEvents(handler: (payload: AsrEvent) => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  return listen<AsrEvent>("asr_event", (event) => handler(event.payload));
}

export async function getTriggerState(): Promise<TriggerStateEvent> {
  return invoke<TriggerStateEvent>("get_trigger_state");
}

export async function subscribeTriggerState(
  handler: (payload: TriggerStateEvent) => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  return listen<TriggerStateEvent>("trigger_state", (event) => handler(event.payload));
}

export async function subscribeSettingsUpdated(
  handler: (payload: AppSettings) => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  return listen<AppSettings>("settings_updated", (event) => handler(event.payload));
}

export async function subscribeUpdateStatus(
  handler: (payload: UpdateStatus) => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  return listen<UpdateStatus>("update_status", (event) => handler(event.payload));
}
