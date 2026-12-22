import React from "react";
import ReactDOM from "react-dom/client";
import {
  applyAppearance,
  getAccessibilityStatus,
  getPermissionsStatus,
  getRuntimeStatus,
  getSettings,
  hideSettings,
  listAudioDevices,
  openAccessibilitySettings,
  openMicrophoneSettings,
  readUrlParam,
  saveSettings,
  type AccessibilityStatus,
  type AppearanceMode,
  type AppSettings,
  type AudioDevice,
  type LanguageMode,
  type ModelVariant,
  type PermissionsStatus,
  type QuantizationMode,
  type RuntimeStatus,
} from "../shared/api";
import { HotkeyRecorder } from "./HotkeyRecorder";
import { needsPermissionOnboarding } from "./permissions";
import "./settings.css";

type SettingsTab = "general" | "voice" | "trigger";

const TABS: { id: SettingsTab; label: string }[] = [
  { id: "general", label: "General" },
  { id: "voice", label: "Voice & Model" },
  { id: "trigger", label: "Input Trigger" },
];

const IS_MAC = typeof navigator !== "undefined" && navigator.platform.startsWith("Mac");

function clampInt(value: number, min: number, max: number, fallback: number): number {
  if (!Number.isFinite(value)) {
    return fallback;
  }
  return Math.max(min, Math.min(max, Math.round(value)));
}

function initialTabFromUrl(): SettingsTab {
  const param = readUrlParam("tab");
  if (param === "voice" || param === "trigger" || param === "general") {
    return param;
  }
  return "general";
}

function PermissionCard({
  icon,
  title,
  description,
  granted,
  steps,
  actionLabel,
  onAction,
}: {
  icon: React.ReactNode;
  title: string;
  description: string;
  granted: boolean;
  steps: React.ReactNode[];
  actionLabel: string;
  onAction: () => void;
}) {
  return (
    <section className={`permission-card ${granted ? "is-granted" : ""}`}>
      <div className="permission-head">
        <span className="permission-glyph" aria-hidden="true">
          {icon}
        </span>
        <div className="permission-meta">
          <span className="permission-title">{title}</span>
          <span className="permission-desc">{description}</span>
        </div>
        <span className={`a11y-status ${granted ? "is-granted" : "is-needed"}`}>
          {granted ? (
            <>
              <svg viewBox="0 0 16 16" aria-hidden="true">
                <path d="M3.2 8.4 L6.6 11.8 L12.9 4.6" />
              </svg>
              Granted
            </>
          ) : (
            <>
              <svg viewBox="0 0 16 16" aria-hidden="true">
                <path d="M8 3.2v5.4" />
                <circle cx="8" cy="11.8" r="0.7" fill="currentColor" stroke="none" />
              </svg>
              Needed
            </>
          )}
        </span>
      </div>
      {!granted && (
        <>
          <ol className="permission-steps">
            {steps.map((step, index) => (
              <li key={index}>{step}</li>
            ))}
          </ol>
          <button type="button" className="btn btn-primary permission-action" onClick={onAction}>
            {actionLabel}
          </button>
        </>
      )}
    </section>
  );
}

function SettingsApp() {
  const [tab, setTab] = React.useState<SettingsTab>(initialTabFromUrl);
  const [settings, setSettings] = React.useState<AppSettings | null>(null);
  const [devices, setDevices] = React.useState<AudioDevice[]>([]);
  const [a11y, setA11y] = React.useState<AccessibilityStatus | null>(null);
  const [permissions, setPermissions] = React.useState<PermissionsStatus | null>(null);
  const [permissionsChecked, setPermissionsChecked] = React.useState(false);
  const [runtime, setRuntime] = React.useState<RuntimeStatus | null>(null);
  const [newIgnoredApp, setNewIgnoredApp] = React.useState("");
  const [saving, setSaving] = React.useState(false);
  const [refreshingDevices, setRefreshingDevices] = React.useState(false);
  const [status, setStatus] = React.useState<{ text: string; failed: boolean } | null>(null);
  const onboardingRequired = needsPermissionOnboarding(permissions);

  const loadDiagnostics = React.useCallback(async () => {
    const [deviceList, a11yStatus, runtimeStatus, permissionsStatus] = await Promise.all([
      listAudioDevices().catch(() => []),
      getAccessibilityStatus().catch(() => null),
      getRuntimeStatus().catch(() => null),
      getPermissionsStatus().catch(() => null),
    ]);
    setDevices(deviceList);
    setA11y(a11yStatus);
    setRuntime(runtimeStatus);
    setPermissions(permissionsStatus);
    setPermissionsChecked(true);
  }, []);

  React.useEffect(() => {
    void getSettings().then((loaded) => {
      setSettings(loaded);
      applyAppearance(loaded.appearance);
    });
    void loadDiagnostics();
  }, [loadDiagnostics]);

  const refreshPermissions = React.useCallback(async () => {
    const [permissionsStatus, a11yStatus] = await Promise.all([
      getPermissionsStatus().catch(() => null),
      getAccessibilityStatus().catch(() => null),
    ]);
    if (permissionsStatus) {
      setPermissions(permissionsStatus);
    }
    if (a11yStatus) {
      setA11y(a11yStatus);
    }
  }, []);

  React.useEffect(() => {
    const refresh = () => {
      void refreshPermissions();
    };
    window.addEventListener("focus", refresh);
    if (!onboardingRequired) {
      return () => {
        window.removeEventListener("focus", refresh);
      };
    }
    const timer = window.setInterval(refresh, 1000);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", refresh);
    };
  }, [onboardingRequired, refreshPermissions]);

  const wasOnboarding = React.useRef(false);
  React.useEffect(() => {
    if (wasOnboarding.current && !onboardingRequired) {
      setStatus({ text: "All permissions granted", failed: false });
    }
    wasOnboarding.current = onboardingRequired;
  }, [onboardingRequired]);

  const handleSave = React.useCallback(async () => {
    if (!settings || saving) {
      return;
    }
    setSaving(true);
    setStatus(null);
    try {
      const saved = await saveSettings(settings);
      setSettings(saved);
      applyAppearance(saved.appearance);
      setStatus({ text: "Saved", failed: false });
      void getRuntimeStatus()
        .then((next) => setRuntime(next))
        .catch(() => {});
    } catch (error) {
      setStatus({ text: String(error), failed: true });
    } finally {
      setSaving(false);
    }
  }, [settings, saving]);

  React.useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        void handleSave();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [handleSave]);

  if (!settings || !permissionsChecked) {
    return (
      <main className="settings-window">
        <p className="loading-state">Loading settings…</p>
      </main>
    );
  }

  if (onboardingRequired && permissions) {
    return (
      <main className="settings-window">
        <header className="settings-header" data-tauri-drag-region>
          <div className="title-row" data-tauri-drag-region>
            <span className="app-glyph" aria-hidden="true" data-tauri-drag-region>
              <svg viewBox="0 0 20 20">
                <rect x="7.2" y="3.2" width="5.6" height="8.6" rx="2.8" />
                <path d="M4.8 9.6a5.2 5.2 0 0 0 10.4 0" />
                <path d="M10 14.8v2.2" />
              </svg>
            </span>
            <div className="title-text" data-tauri-drag-region>
              <h1 data-tauri-drag-region>Sber Whisper</h1>
              <span className="title-sub" data-tauri-drag-region>
                Permissions
              </span>
            </div>
          </div>
        </header>

        <div className="settings-body permissions-body">
          <section className="permissions-intro">
            <h2>Permissions needed</h2>
            <p>
              macOS requires your approval before Sber Whisper can detect text fields and record
              your voice.
            </p>
          </section>

          <PermissionCard
            icon={
              <svg viewBox="0 0 20 20">
                <circle cx="10" cy="4.2" r="1.7" />
                <path d="M4.5 7.4h11" />
                <path d="M10 7.4v4.4" />
                <path d="M10 11.8l-2.6 4.4" />
                <path d="M10 11.8l2.6 4.4" />
              </svg>
            }
            title="Accessibility access"
            description="Detects the active text field and inserts text at your cursor."
            granted={permissions.accessibility}
            steps={[
              <>
                Click <strong>Open System Settings</strong>.
              </>,
              <>
                Turn on <strong>Sber Whisper</strong> under Privacy &amp; Security → Accessibility.
              </>,
              <>Come back to this window — access is detected automatically.</>,
            ]}
            actionLabel="Open System Settings"
            onAction={() => void openAccessibilitySettings().catch(() => {})}
          />

          <PermissionCard
            icon={
              <svg viewBox="0 0 20 20">
                <rect x="7.2" y="3.2" width="5.6" height="8.6" rx="2.8" />
                <path d="M4.8 9.6a5.2 5.2 0 0 0 10.4 0" />
                <path d="M10 14.8v2.2" />
              </svg>
            }
            title="Microphone access"
            description="Records your voice locally for on-device transcription."
            granted={permissions.microphone}
            steps={[
              <>
                Click <strong>Allow Microphone</strong>.
              </>,
              <>
                Choose <strong>Allow</strong> in the macOS prompt, or enable Sber Whisper under
                Privacy &amp; Security → Microphone.
              </>,
              <>Come back to this window — access is detected automatically.</>,
            ]}
            actionLabel="Allow Microphone"
            onAction={() => void openMicrophoneSettings().catch(() => {})}
          />
        </div>

        <footer className="settings-footer">
          <p className="save-status" role="status" aria-live="polite">
            {status?.text ?? "Waiting for permissions…"}
          </p>
          <div className="footer-actions">
            <button
              type="button"
              className="btn btn-secondary"
              onClick={() => void refreshPermissions()}
            >
              Check again
            </button>
            <button type="button" className="btn btn-secondary" onClick={() => void hideSettings()}>
              Close
            </button>
          </div>
        </footer>
      </main>
    );
  }

  const updateSettings = (patch: Partial<AppSettings>) => {
    setStatus(null);
    setSettings((prev) => {
      if (!prev) return prev;
      const next = { ...prev, ...patch };
      if (patch.appearance) {
        applyAppearance(patch.appearance);
      }
      return next;
    });
  };

  const refreshDevices = async () => {
    setRefreshingDevices(true);
    try {
      const list = await listAudioDevices();
      setDevices(list);
    } finally {
      setRefreshingDevices(false);
    }
  };

  const refreshA11y = async () => {
    const next = await getAccessibilityStatus().catch(() => null);
    setA11y(next);
  };

  const addIgnoredApp = () => {
    const cleaned = newIgnoredApp.trim();
    if (!cleaned) {
      return;
    }
    const exists = settings.input_trigger_ignored_apps.some(
      (app) => app.toLowerCase() === cleaned.toLowerCase(),
    );
    if (!exists) {
      updateSettings({
        input_trigger_ignored_apps: [...settings.input_trigger_ignored_apps, cleaned],
      });
    }
    setNewIgnoredApp("");
  };

  const removeIgnoredApp = (appName: string) => {
    updateSettings({
      input_trigger_ignored_apps: settings.input_trigger_ignored_apps.filter((item) => item !== appName),
    });
  };

  const tabIndex = TABS.findIndex((item) => item.id === tab);

  const engineStatusLabel = runtime?.model_loading
    ? "Loading"
    : runtime?.model_ready
      ? "Ready"
      : "Idle";
  const engineDotClass = runtime?.model_loading
    ? "is-loading"
    : runtime?.model_ready
      ? "is-ready"
      : "";

  return (
    <main className="settings-window">
      <header className="settings-header" data-tauri-drag-region>
        <div className="title-row" data-tauri-drag-region>
          <span className="app-glyph" aria-hidden="true" data-tauri-drag-region>
            <svg viewBox="0 0 20 20">
              <rect x="7.2" y="3.2" width="5.6" height="8.6" rx="2.8" />
              <path d="M4.8 9.6a5.2 5.2 0 0 0 10.4 0" />
              <path d="M10 14.8v2.2" />
            </svg>
          </span>
          <div className="title-text" data-tauri-drag-region>
            <h1 data-tauri-drag-region>Sber Whisper</h1>
          </div>
        </div>

        <nav className="segmented-tabs" role="tablist" aria-label="Settings sections">
          <span
            className="segmented-thumb"
            style={{ "--tab-index": tabIndex } as React.CSSProperties}
            aria-hidden="true"
          />
          {TABS.map((item) => (
            <button
              key={item.id}
              type="button"
              role="tab"
              aria-selected={tab === item.id}
              className={`tab-btn ${tab === item.id ? "is-active" : ""}`}
              onClick={() => setTab(item.id)}
            >
              {item.label}
            </button>
          ))}
        </nav>
      </header>

      <form
        className="settings-form"
        onSubmit={(e) => {
          e.preventDefault();
          void handleSave();
        }}
      >
        <div className="settings-body">
          {tab === "general" && (
            <section className="section-block">
              <h2 className="section-title">Dictation & Appearance</h2>
              <div className="settings-group">
                <div className="setting-row">
                  <div className="setting-meta">
                    <span className="setting-label">Dictation shortcut</span>
                    <span className="setting-hint">Press once to start, again to insert</span>
                  </div>
                  <HotkeyRecorder
                    value={settings.hotkey}
                    onChange={(hotkey) => updateSettings({ hotkey })}
                    isMac={IS_MAC}
                  />
                </div>

                <div className="setting-row">
                  <div className="setting-meta">
                    <span className="setting-label">Appearance</span>
                    <span className="setting-hint">Match desktop theme or override</span>
                  </div>
                  <div className="segment-control" role="radiogroup" aria-label="Appearance">
                    {(
                      [
                        { value: "system", label: "System" },
                        { value: "light", label: "Light" },
                        { value: "dark", label: "Dark" },
                      ] as { value: AppearanceMode; label: string }[]
                    ).map((option) => (
                      <button
                        key={option.value}
                        type="button"
                        role="radio"
                        aria-checked={settings.appearance === option.value}
                        className={`segment-option ${settings.appearance === option.value ? "is-selected" : ""}`}
                        onClick={() => updateSettings({ appearance: option.value })}
                      >
                        {option.label}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="setting-row">
                  <div className="setting-meta">
                    <span className="setting-label">Launch at login</span>
                    <span className="setting-hint">Start silently in the menu bar / tray</span>
                  </div>
                  <label className="switch">
                    <input
                      type="checkbox"
                      checked={settings.auto_launch}
                      onChange={(e) => updateSettings({ auto_launch: e.target.checked })}
                    />
                    <span className="switch-track" aria-hidden="true" />
                  </label>
                </div>

                <div className="setting-row">
                  <div className="setting-meta">
                    <span className="setting-label">Error banner duration</span>
                    <span className="setting-hint">Auto-hide error notices after 1–120 sec</span>
                  </div>
                  <div className="stepper-wrap">
                    <div className="stepper">
                      <button
                        type="button"
                        className="stepper-btn"
                        aria-label="Decrease error banner duration"
                        disabled={settings.popup_timeout_sec <= 1}
                        onClick={() =>
                          updateSettings({
                            popup_timeout_sec: clampInt(settings.popup_timeout_sec - 1, 1, 120, 10),
                          })
                        }
                      >
                        −
                      </button>
                      <input
                        type="number"
                        className="stepper-input tabular-nums"
                        min={1}
                        max={120}
                        aria-label="Error banner duration in seconds"
                        value={settings.popup_timeout_sec}
                        onChange={(e) =>
                          updateSettings({
                            popup_timeout_sec: clampInt(Number.parseInt(e.target.value, 10), 1, 120, 10),
                          })
                        }
                      />
                      <button
                        type="button"
                        className="stepper-btn"
                        aria-label="Increase error banner duration"
                        disabled={settings.popup_timeout_sec >= 120}
                        onClick={() =>
                          updateSettings({
                            popup_timeout_sec: clampInt(settings.popup_timeout_sec + 1, 1, 120, 10),
                          })
                        }
                      >
                        +
                      </button>
                    </div>
                    <span className="stepper-unit">sec</span>
                  </div>
                </div>
              </div>
            </section>
          )}

          {tab === "voice" && (
            <>
              <div className="engine-bar" aria-live="polite">
                <div className="engine-left">
                  <span className={`engine-dot ${engineDotClass}`} aria-hidden="true" />
                  <div className="engine-info">
                    <span className="engine-title">GigaAM v4 · {engineStatusLabel}</span>
                    <span className="engine-meta">
                      {runtime?.model || settings.model_variant}
                      {runtime?.device ? ` · ${runtime.device}` : ""}
                    </span>
                  </div>
                </div>
                <div className="engine-right">
                  {runtime?.last_latency_ms !== null && runtime?.last_latency_ms !== undefined && (
                    <span className="latency-pill tabular-nums">{runtime.last_latency_ms} ms</span>
                  )}
                  <button
                    type="button"
                    className="icon-subtle-btn"
                    onClick={() => void loadDiagnostics()}
                    aria-label="Refresh engine status"
                    title="Refresh status"
                  >
                    <svg viewBox="0 0 16 16" aria-hidden="true">
                      <path d="M13 8a5 5 0 1 1-1.35-3.4" />
                      <path d="M13 2.8v2.7h-2.7" />
                    </svg>
                  </button>
                </div>
              </div>

              <section className="section-block">
                <h2 className="section-title">Audio & Recognition</h2>
                <div className="settings-group">
                  <div className="setting-row">
                    <div className="setting-meta">
                      <span className="setting-label">Microphone</span>
                      <span className="setting-hint">Input used for voice capture</span>
                    </div>
                    <div className="select-wrap">
                      <select
                        className="select-input"
                        aria-label="Microphone"
                        value={settings.input_device ?? ""}
                        onChange={(e) =>
                          updateSettings({ input_device: e.target.value ? e.target.value : null })
                        }
                      >
                        <option value="">System Default</option>
                        {settings.input_device &&
                          !devices.some((device) => device.id === settings.input_device) && (
                            <option value={settings.input_device}>
                              {settings.input_device} (Disconnected)
                            </option>
                          )}
                        {devices.map((device) => (
                          <option key={device.id} value={device.id}>
                            {device.name}
                            {device.is_default ? " (Default)" : ""}
                          </option>
                        ))}
                      </select>
                      <button
                        type="button"
                        className="icon-subtle-btn"
                        disabled={refreshingDevices}
                        onClick={() => void refreshDevices()}
                        aria-label="Refresh microphones"
                        title="Refresh devices"
                      >
                        <svg viewBox="0 0 16 16" aria-hidden="true">
                          <path d="M13 8a5 5 0 1 1-1.35-3.4" />
                          <path d="M13 2.8v2.7h-2.7" />
                        </svg>
                      </button>
                    </div>
                  </div>

                  <div className="setting-row">
                    <div className="setting-meta">
                      <span className="setting-label">Model</span>
                      <span className="setting-hint">RNN-T for accuracy, CTC for minimum latency</span>
                    </div>
                    <select
                      className="select-input"
                      aria-label="Recognition model"
                      value={settings.model_variant}
                      onChange={(e) =>
                        updateSettings({ model_variant: e.target.value as ModelVariant })
                      }
                    >
                      <option value="gigaam-v4-e2e-rnnt">GigaAM v4 RNN-T · Best</option>
                      <option value="gigaam-v4-e2e-ctc">GigaAM v4 CTC · Fastest</option>
                    </select>
                  </div>

                  <div className="setting-row">
                    <div className="setting-meta">
                      <span className="setting-label">Precision</span>
                      <span className="setting-hint">INT8 runs fastest on CPU</span>
                    </div>
                    <div className="segment-control" role="radiogroup" aria-label="Model precision">
                      {(
                        [
                          { value: "int8", label: "INT8 · Fast CPU" },
                          { value: "fp32", label: "FP32 · Full" },
                          ...(settings.quantization === "fp16"
                            ? [{ value: "fp16" as QuantizationMode, label: "FP16" }]
                            : []),
                        ] as { value: QuantizationMode; label: string }[]
                      ).map((option) => (
                        <button
                          key={option.value}
                          type="button"
                          role="radio"
                          aria-checked={settings.quantization === option.value}
                          className={`segment-option ${settings.quantization === option.value ? "is-selected" : ""}`}
                          onClick={() => updateSettings({ quantization: option.value })}
                        >
                          {option.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="setting-row">
                    <div className="setting-meta">
                      <span className="setting-label">Language</span>
                      <span className="setting-hint">Spoken language hint</span>
                    </div>
                    <div className="segment-control" role="radiogroup" aria-label="Language">
                      {(
                        [
                          { value: "auto", label: "Auto RU + EN" },
                          { value: "ru", label: "Russian" },
                          { value: "en", label: "English" },
                        ] as { value: LanguageMode; label: string }[]
                      ).map((option) => (
                        <button
                          key={option.value}
                          type="button"
                          role="radio"
                          aria-checked={settings.language_mode === option.value}
                          className={`segment-option ${settings.language_mode === option.value ? "is-selected" : ""}`}
                          onClick={() => updateSettings({ language_mode: option.value })}
                        >
                          {option.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="setting-row">
                    <div className="setting-meta">
                      <span className="setting-label">Remove filler words</span>
                      <span className="setting-hint">Strip hesitation sounds and verbal fillers</span>
                    </div>
                    <label className="switch">
                      <input
                        type="checkbox"
                        checked={settings.clean_fillers}
                        onChange={(e) => updateSettings({ clean_fillers: e.target.checked })}
                      />
                      <span className="switch-track" aria-hidden="true" />
                    </label>
                  </div>

                  <div className="setting-row">
                    <div className="setting-meta">
                      <span className="setting-label">Keep model in memory</span>
                      <span className="setting-hint">Unload after idle minutes (1–240)</span>
                    </div>
                    <div className="stepper-wrap">
                      <div className="stepper">
                        <button
                          type="button"
                          className="stepper-btn"
                          aria-label="Decrease keepalive minutes"
                          disabled={settings.model_keepalive_min <= 1}
                          onClick={() =>
                            updateSettings({
                              model_keepalive_min: clampInt(settings.model_keepalive_min - 1, 1, 240, 5),
                            })
                          }
                        >
                          −
                        </button>
                        <input
                          type="number"
                          className="stepper-input tabular-nums"
                          min={1}
                          max={240}
                          aria-label="Keep model in memory minutes"
                          value={settings.model_keepalive_min}
                          onChange={(e) =>
                            updateSettings({
                              model_keepalive_min: clampInt(Number.parseInt(e.target.value, 10), 1, 240, 5),
                            })
                          }
                        />
                        <button
                          type="button"
                          className="stepper-btn"
                          aria-label="Increase keepalive minutes"
                          disabled={settings.model_keepalive_min >= 240}
                          onClick={() =>
                            updateSettings({
                              model_keepalive_min: clampInt(settings.model_keepalive_min + 1, 1, 240, 5),
                            })
                          }
                        >
                          +
                        </button>
                      </div>
                      <span className="stepper-unit">min</span>
                    </div>
                  </div>
                </div>
              </section>
            </>
          )}

          {tab === "trigger" && (
            <>
              <section className="section-block">
                <h2 className="section-title">Floating Mic Button</h2>
                <div className="settings-group">
                  <div className="setting-row">
                    <div className="setting-meta">
                      <span className="setting-label">Suggest dictation near text inputs</span>
                      <span className="setting-hint">
                        Show a subtle frosted mic icon beside focused fields without stealing focus
                      </span>
                    </div>
                    <label className="switch">
                      <input
                        type="checkbox"
                        checked={settings.input_trigger_enabled}
                        onChange={(e) => updateSettings({ input_trigger_enabled: e.target.checked })}
                      />
                      <span className="switch-track" aria-hidden="true" />
                    </label>
                  </div>

                  <div className="setting-row is-stacked">
                    <div className="title-row" style={{ justifyContent: "space-between", width: "100%" }}>
                      <div className="setting-meta">
                        <span className="setting-label">Accessibility permission</span>
                        <span className="setting-hint">
                          {a11y?.detail ?? "Checks OS focus events to anchor the mic trigger."}
                        </span>
                      </div>
                      <span className={`a11y-status ${a11y?.granted ? "is-granted" : "is-needed"}`}>
                        {a11y?.granted ? (
                          <>
                            <svg viewBox="0 0 16 16" aria-hidden="true">
                              <path d="M3.2 8.4 L6.6 11.8 L12.9 4.6" />
                            </svg>
                            Granted
                          </>
                        ) : (
                          <>
                            <svg viewBox="0 0 16 16" aria-hidden="true">
                              <path d="M8 3.2v5.4" />
                              <circle cx="8" cy="11.8" r="0.7" fill="currentColor" stroke="none" />
                            </svg>
                            Needed
                          </>
                        )}
                      </span>
                    </div>

                    {a11y && !a11y.granted && (
                      <div className="a11y-actions">
                        <button
                          type="button"
                          className="btn btn-secondary"
                          onClick={() => void openAccessibilitySettings()}
                        >
                          Open System Settings
                        </button>
                        <button
                          type="button"
                          className="btn btn-secondary"
                          onClick={() => void refreshA11y()}
                        >
                          Recheck
                        </button>
                      </div>
                    )}
                  </div>
                </div>
              </section>

              <section className="section-block">
                <h2 className="section-title">Ignored Apps</h2>
                <div className="settings-group">
                  <div className="setting-row is-stacked">
                    <div className="setting-meta">
                      <span className="setting-label">Hide mic trigger in these apps</span>
                      <span className="setting-hint">
                        Password fields are always suppressed automatically
                      </span>
                    </div>

                    {settings.input_trigger_ignored_apps.length > 0 ? (
                      <div className="chip-list">
                        {settings.input_trigger_ignored_apps.map((app) => (
                          <span key={app} className="chip">
                            {app}
                            <button
                              type="button"
                              className="chip-remove"
                              aria-label={`Remove ${app}`}
                              onClick={() => removeIgnoredApp(app)}
                            >
                              <svg viewBox="0 0 12 12" aria-hidden="true">
                                <path d="M3 3l6 6M9 3l-6 6" />
                              </svg>
                            </button>
                          </span>
                        ))}
                      </div>
                    ) : (
                      <p className="empty-chips">No ignored apps yet. Add process names like keepass.exe or 1password.</p>
                    )}

                    <div className="add-app-row">
                      <input
                        type="text"
                        className="text-input"
                        placeholder="e.g. keepass.exe, 1password"
                        value={newIgnoredApp}
                        onChange={(e) => setNewIgnoredApp(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            e.preventDefault();
                            addIgnoredApp();
                          }
                        }}
                      />
                      <button
                        type="button"
                        className="btn btn-secondary"
                        disabled={!newIgnoredApp.trim()}
                        onClick={addIgnoredApp}
                      >
                        Add
                      </button>
                    </div>
                  </div>
                </div>
              </section>
            </>
          )}
        </div>

        <footer className="settings-footer">
          <p
            className={`save-status ${status ? (status.failed ? "is-error" : "is-ok") : ""}`}
            role="status"
            aria-live="polite"
          >
            {status && !status.failed && (
              <svg viewBox="0 0 16 16" aria-hidden="true">
                <path d="M3.2 8.4 L6.6 11.8 L12.9 4.6" />
              </svg>
            )}
            {status?.text ?? ""}
          </p>
          <div className="footer-actions">
            <button type="button" className="btn btn-secondary" onClick={() => void hideSettings()}>
              Close
            </button>
            <button type="submit" className="btn btn-primary" disabled={saving}>
              {saving ? "Saving…" : "Save Changes"}
            </button>
          </div>
        </footer>
      </form>
    </main>
  );
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <SettingsApp />
  </React.StrictMode>,
);
