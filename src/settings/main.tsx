import React from "react";
import ReactDOM from "react-dom/client";
import {
  applyAppearance,
  getPermissionsStatus,
  getRuntimeStatus,
  getSettings,
  listAudioDevices,
  readUrlParam,
  requestPermission,
  saveSettings,
  subscribeAsrEvents,
  subscribeSettingsUpdated,
  type AppearanceMode,
  type AppSettings,
  type AudioDevice,
  type LanguageMode,
  type ModelVariant,
  type PermissionsStatus,
  type QuantizationMode,
  type RuntimeStatus,
} from "../shared/api";
import { loadLanguage, tr } from "../shared/i18n";
import { Row, Section, Segment, Stepper, Switch } from "./controls";
import { HotkeyRecorder } from "./HotkeyRecorder";
import { needsPermissionOnboarding } from "./permissions";
import { PermissionsScreen } from "./PermissionsScreen";
import { UpdateRow } from "./UpdateRow";
import "./settings.css";

type SettingsTab = "general" | "voice" | "trigger";

const IS_MAC = navigator.platform.startsWith("Mac");

interface TabProps {
  settings: AppSettings;
  apply: (patch: Partial<AppSettings>) => void;
}

function GeneralTab({ settings, apply, permissions }: TabProps & { permissions: PermissionsStatus }) {
  const appearanceLabel = tr("Оформление", "Appearance");
  const autoLaunchLabel = tr("Запускать при входе", "Launch at login");
  const autoUpdateLabel = tr("Обновлять автоматически", "Update automatically");
  const errorTimeLabel = tr("Сколько показывать ошибки", "Keep errors on screen");
  return (
    <>
      <Section title={tr("Диктовка", "Dictation")}>
        {permissions.wayland ? (
          <Row
            label={tr("Сочетание клавиш", "Shortcut")}
            hint={tr(
              "Wayland не даёт приложениям своих сочетаний. В настройках рабочего стола назначьте сочетание для команды: sber-whisper --toggle",
              "Wayland gives apps no shortcuts of their own. In the desktop settings, bind a key to the command: sber-whisper --toggle",
            )}
          />
        ) : (
          <Row
            label={tr("Сочетание клавиш", "Shortcut")}
            hint={tr(
              "Первое нажатие начинает запись, второе вставляет текст, Esc отменяет",
              "Press to start, press again to insert, Esc cancels",
            )}
          >
            <HotkeyRecorder value={settings.hotkey} onChange={(hotkey) => apply({ hotkey })} isMac={IS_MAC} />
          </Row>
        )}
      </Section>

      <Section title={tr("Приложение", "App")}>
        <Row label={appearanceLabel}>
          <Segment<AppearanceMode>
            label={appearanceLabel}
            value={settings.appearance}
            options={[
              { value: "system", label: tr("Как в системе", "System") },
              { value: "light", label: tr("Светлое", "Light") },
              { value: "dark", label: tr("Тёмное", "Dark") },
            ]}
            onChange={(appearance) => apply({ appearance })}
          />
        </Row>
        <Row label={autoLaunchLabel}>
          <Switch
            label={autoLaunchLabel}
            checked={settings.auto_launch}
            onChange={(auto_launch) => apply({ auto_launch })}
          />
        </Row>
        <Row label={errorTimeLabel}>
          <Stepper
            label={errorTimeLabel}
            unit={tr("сек", "sec")}
            value={settings.popup_timeout_sec}
            min={1}
            max={120}
            onChange={(popup_timeout_sec) => apply({ popup_timeout_sec })}
          />
        </Row>
      </Section>

      <Section title={tr("Обновления", "Updates")}>
        <UpdateRow />
        <Row
          label={autoUpdateLabel}
          hint={tr("Ставятся сами, пока вы не диктуете", "Installed while you are not dictating")}
        >
          <Switch
            label={autoUpdateLabel}
            checked={settings.auto_update}
            onChange={(auto_update) => apply({ auto_update })}
          />
        </Row>
      </Section>
    </>
  );
}

function VoiceTab({
  settings,
  apply,
  devices,
  runtime,
}: TabProps & { devices: AudioDevice[]; runtime: RuntimeStatus | null }) {
  const microphoneLabel = tr("Микрофон", "Microphone");
  const modelLabel = tr("Модель", "Model");
  const precisionLabel = tr("Точность вычислений", "Precision");
  const languageLabel = tr("Язык", "Language");
  const fillersLabel = tr("Убирать слова-паразиты", "Remove filler words");
  const keepaliveLabel = tr("Держать модель в памяти", "Keep the model in memory");
  const isDisconnected =
    settings.input_device !== null && !devices.some((device) => device.id === settings.input_device);

  let engineState = tr("Загрузится при первой диктовке", "Loads with the next dictation");
  let engineClass = "";
  if (runtime?.model_loading) {
    engineState = tr("Загружается…", "Loading…");
    engineClass = "is-loading";
  } else if (runtime?.model_ready) {
    engineState = tr("Готова", "Ready");
    engineClass = "is-ready";
  }

  return (
    <>
      <div className="engine-bar" aria-live="polite">
        <span className={`engine-dot ${engineClass}`} aria-hidden="true" />
        <div className="engine-info">
          <span className="engine-title">GigaAM v4</span>
          <span className="engine-meta">
            {engineState}
            {runtime?.device ? ` · ${runtime.device}` : ""}
          </span>
        </div>
        {runtime?.last_latency_ms != null && (
          <span className="latency-pill tabular-nums">
            {tr(
              `Последняя диктовка: ${runtime.last_latency_ms} мс`,
              `Last dictation: ${runtime.last_latency_ms} ms`,
            )}
          </span>
        )}
      </div>

      <Section title={tr("Звук", "Audio")}>
        <Row label={microphoneLabel}>
          <select
            className="select-input"
            aria-label={microphoneLabel}
            value={settings.input_device ?? ""}
            onChange={(e) => apply({ input_device: e.target.value || null })}
          >
            <option value="">{tr("Системный", "System default")}</option>
            {isDisconnected && (
              <option value={settings.input_device ?? ""}>
                {settings.input_device} ({tr("отключён", "disconnected")})
              </option>
            )}
            {devices.map((device) => (
              <option key={device.id} value={device.id}>
                {device.name}
              </option>
            ))}
          </select>
        </Row>
      </Section>

      <Section title={tr("Распознавание", "Recognition")}>
        <Row label={languageLabel}>
          <Segment<LanguageMode>
            label={languageLabel}
            value={settings.language_mode}
            options={[
              { value: "auto", label: tr("Русский и английский", "Russian and English") },
              { value: "ru", label: tr("Русский", "Russian") },
              { value: "en", label: tr("Английский", "English") },
            ]}
            onChange={(language_mode) => apply({ language_mode })}
          />
        </Row>
        <Row label={fillersLabel} hint={tr("«Эээ», «ну», «как бы»", "“Um”, “uh”, “you know”")}>
          <Switch
            label={fillersLabel}
            checked={settings.clean_fillers}
            onChange={(clean_fillers) => apply({ clean_fillers })}
          />
        </Row>
        <Row label={modelLabel} hint={tr("Новая модель скачается один раз", "A new model downloads once")}>
          <select
            className="select-input"
            aria-label={modelLabel}
            value={settings.model_variant}
            onChange={(e) => apply({ model_variant: e.target.value as ModelVariant })}
          >
            <option value="gigaam-v4-e2e-rnnt">{tr("RNN-T, точнее", "RNN-T, more accurate")}</option>
            <option value="gigaam-v4-e2e-ctc">{tr("CTC, быстрее", "CTC, faster")}</option>
          </select>
        </Row>
        <Row label={precisionLabel} hint={tr("INT8 быстрее на процессоре", "INT8 is faster on a CPU")}>
          <Segment<QuantizationMode>
            label={precisionLabel}
            value={settings.quantization}
            options={[
              { value: "int8", label: "INT8" },
              { value: "fp32", label: "FP32" },
              ...(settings.quantization === "fp16" ? [{ value: "fp16" as const, label: "FP16" }] : []),
            ]}
            onChange={(quantization) => apply({ quantization })}
          />
        </Row>
        <Row
          label={keepaliveLabel}
          hint={tr("Потом выгрузится, чтобы освободить память", "Then it unloads to free memory")}
        >
          <Stepper
            label={keepaliveLabel}
            unit={tr("мин", "min")}
            value={settings.model_keepalive_min}
            min={1}
            max={240}
            onChange={(model_keepalive_min) => apply({ model_keepalive_min })}
          />
        </Row>
      </Section>
    </>
  );
}

function TriggerTab({
  settings,
  apply,
  permissions,
}: TabProps & { permissions: PermissionsStatus | null }) {
  const [newApp, setNewApp] = React.useState("");
  const showLabel = tr("Показывать кнопку у полей ввода", "Show the button in text fields");
  const ignored = settings.input_trigger_ignored_apps;

  const addApp = (event: React.FormEvent) => {
    event.preventDefault();
    const name = newApp.trim();
    if (name && !ignored.some((app) => app.toLowerCase() === name.toLowerCase())) {
      apply({ input_trigger_ignored_apps: [...ignored, name] });
    }
    setNewApp("");
  };

  return (
    <>
      <Section title={tr("Кнопка с микрофоном", "Mic button")}>
        <Row
          label={showLabel}
          hint={tr(
            "Стоит рядом с текстовым курсором и прячется, пока вы печатаете",
            "Sits next to the text cursor and hides while you type",
          )}
        >
          <Switch
            label={showLabel}
            checked={settings.input_trigger_enabled}
            onChange={(input_trigger_enabled) => apply({ input_trigger_enabled })}
          />
        </Row>
        {permissions?.accessibility_problem && (
          <Row label={tr("Кнопка пока не появится", "The button cannot appear yet")} hint={permissions.accessibility_problem}>
            <button
              type="button"
              className="btn btn-secondary"
              onClick={() => void requestPermission("accessibility")}
            >
              {tr("Открыть настройки", "Open settings")}
            </button>
          </Row>
        )}
      </Section>

      <Section title={tr("Где не показывать", "Hidden in")}>
        <div className="setting-row is-stacked">
          <span className="setting-hint">
            {tr(
              "В полях с паролями кнопки нет никогда. Добавить текущее приложение можно и из меню у часов.",
              "The button never appears in password fields. You can also add the current app from the tray menu.",
            )}
          </span>
          {ignored.length > 0 && (
            <div className="chip-list">
              {ignored.map((app) => (
                <span key={app} className="chip">
                  {app}
                  <button
                    type="button"
                    className="chip-remove"
                    aria-label={tr(`Убрать ${app}`, `Remove ${app}`)}
                    onClick={() =>
                      apply({ input_trigger_ignored_apps: ignored.filter((item) => item !== app) })
                    }
                  >
                    <svg viewBox="0 0 12 12" aria-hidden="true">
                      <path d="M3 3l6 6M9 3l-6 6" />
                    </svg>
                  </button>
                </span>
              ))}
            </div>
          )}
          <form className="add-app-row" onSubmit={addApp}>
            <input
              type="text"
              className="text-input"
              placeholder={tr("Название приложения", "App name")}
              aria-label={tr("Название приложения", "App name")}
              value={newApp}
              onChange={(e) => setNewApp(e.target.value)}
            />
            <button type="submit" className="btn btn-secondary" disabled={!newApp.trim()}>
              {tr("Добавить", "Add")}
            </button>
          </form>
        </div>
      </Section>
    </>
  );
}

function SettingsApp() {
  const tabs: { id: SettingsTab; label: string }[] = [
    { id: "general", label: tr("Основное", "General") },
    { id: "voice", label: tr("Распознавание", "Recognition") },
    { id: "trigger", label: tr("Кнопка", "Button") },
  ];
  const [tab, setTab] = React.useState<SettingsTab>(
    () => tabs.find((item) => item.id === readUrlParam("tab"))?.id ?? "general",
  );
  const [settings, setSettings] = React.useState<AppSettings | null>(null);
  const [devices, setDevices] = React.useState<AudioDevice[]>([]);
  const [permissions, setPermissions] = React.useState<PermissionsStatus | null>(null);
  const [runtime, setRuntime] = React.useState<RuntimeStatus | null>(null);
  const [error, setError] = React.useState<string | null>(null);
  const latest = React.useRef<AppSettings | null>(null);
  const pendingSaves = React.useRef(0);

  const show = React.useCallback((next: AppSettings) => {
    latest.current = next;
    setSettings(next);
    applyAppearance(next.appearance);
  }, []);

  // Настройки применяются сразу. Если бэкенд отказал, например сочетание клавиш занято, возвращаем сохранённые.
  const apply = React.useCallback(
    (patch: Partial<AppSettings>) => {
      if (!latest.current) {
        return;
      }
      const next = { ...latest.current, ...patch };
      show(next);
      setError(null);
      pendingSaves.current += 1;
      saveSettings(next)
        .catch(async (e) => {
          setError(String(e));
          show(await getSettings());
        })
        .finally(() => {
          pendingSaves.current -= 1;
        });
    },
    [show],
  );

  const refreshPermissions = React.useCallback(() => {
    void getPermissionsStatus().then(setPermissions);
  }, []);

  React.useEffect(() => {
    void getSettings().then(show);
    const refresh = () => {
      refreshPermissions();
      void listAudioDevices().then(setDevices).catch(() => {});
      void getRuntimeStatus().then(setRuntime);
    };
    refresh();
    window.addEventListener("focus", refresh);

    const subscriptions = [
      // Кнопку можно скрыть в приложении и из меню, пока это окно открыто.
      subscribeSettingsUpdated((next) => {
        if (pendingSaves.current === 0) {
          show(next);
        }
      }),
      subscribeAsrEvents((event) => {
        if (event.event.startsWith("model_") || event.event === "metrics") {
          void getRuntimeStatus().then(setRuntime);
        }
      }),
    ];
    return () => {
      window.removeEventListener("focus", refresh);
      for (const subscription of subscriptions) {
        void subscription.then((unlisten) => unlisten());
      }
    };
  }, [refreshPermissions, show]);

  const needsPermissions = needsPermissionOnboarding(permissions);
  React.useEffect(() => {
    if (!needsPermissions) {
      return;
    }
    // macOS не сообщает о выданном доступе, поэтому опрашиваем.
    const timer = window.setInterval(refreshPermissions, 1000);
    return () => window.clearInterval(timer);
  }, [needsPermissions, refreshPermissions]);

  if (!settings || !permissions) {
    return <main className="settings-window" />;
  }

  return (
    <main className="settings-window">
      <header className={`settings-header ${IS_MAC ? "is-mac" : ""}`} data-tauri-drag-region>
        <h1 data-tauri-drag-region>Sber Whisper</h1>
        {!needsPermissions && (
          <nav className="segmented-tabs" role="tablist" aria-label={tr("Разделы настроек", "Settings sections")}>
            <span
              className="segmented-thumb"
              style={{ "--tab-index": tabs.findIndex((item) => item.id === tab) } as React.CSSProperties}
              aria-hidden="true"
            />
            {tabs.map((item) => (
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
        )}
      </header>

      {needsPermissions ? (
        <PermissionsScreen permissions={permissions} />
      ) : (
        <div className="settings-body">
          {error && (
            <p className="save-error" role="alert">
              {error}
            </p>
          )}
          {tab === "general" && <GeneralTab settings={settings} apply={apply} permissions={permissions} />}
          {tab === "voice" && (
            <VoiceTab settings={settings} apply={apply} devices={devices} runtime={runtime} />
          )}
          {tab === "trigger" && <TriggerTab settings={settings} apply={apply} permissions={permissions} />}
        </div>
      )}
    </main>
  );
}

void loadLanguage().then(() => {
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <SettingsApp />
    </React.StrictMode>,
  );
});
