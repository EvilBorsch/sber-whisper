import React from "react";
import {
  requestPermission,
  resetPermission,
  revealApp,
  type Permission,
  type PermissionsStatus,
} from "../shared/api";
import { tr } from "../shared/i18n";
import { Row } from "./controls";

export function PermissionsScreen({ permissions }: { permissions: PermissionsStatus }) {
  const [error, setError] = React.useState<string | null>(null);

  const run = (action: Promise<void>) => {
    setError(null);
    action.catch((e) => setError(String(e)));
  };

  const access = (permission: Permission) =>
    permissions[permission] ? (
      <span className="access-granted">{tr("Разрешён", "Allowed")}</span>
    ) : (
      <button type="button" className="btn btn-primary" onClick={() => run(requestPermission(permission))}>
        {tr("Разрешить", "Allow")}
      </button>
    );

  return (
    <div className="settings-body permissions-body">
      <div className="permissions-intro">
        <h2>{tr("Два доступа, и можно диктовать", "Two permissions and you can dictate")}</h2>
        <p>{tr("Звук и текст не покидают этот Mac.", "Audio and text never leave this Mac.")}</p>
      </div>

      <div className="settings-group">
        <Row label={tr("Микрофон", "Microphone")} hint={tr("Записывает вашу речь", "Records your speech")}>
          {access("microphone")}
        </Row>
        <Row
          label={tr("Универсальный доступ", "Accessibility")}
          hint={tr("Находит поле ввода и вставляет текст", "Finds the text field and inserts text")}
        >
          {access("accessibility")}
        </Row>
      </div>

      {!permissions.accessibility && (
        <div className="permissions-help">
          <p>
            {tr(
              "Нет Sber Whisper в списке? Нажмите «+» под списком или перетащите туда приложение из Finder.",
              "Sber Whisper is not in the list? Click “+” below the list or drag the app there from Finder.",
            )}{" "}
            <button type="button" className="link-btn" onClick={() => run(revealApp())}>
              {tr("Показать приложение", "Show the app")}
            </button>
          </p>
          <p>
            {tr(
              "Переключатель включён, а доступа всё равно нет? macOS запомнила старую версию.",
              "The switch is on but access is still missing? macOS remembers an older version.",
            )}{" "}
            <button type="button" className="link-btn" onClick={() => run(resetPermission("accessibility"))}>
              {tr("Запросить заново", "Request again")}
            </button>
          </p>
        </div>
      )}
      {permissions.accessibility && !permissions.microphone && (
        <div className="permissions-help">
          <p>
            {tr("Запрос не появляется?", "No prompt?")}{" "}
            <button type="button" className="link-btn" onClick={() => run(resetPermission("microphone"))}>
              {tr("Запросить заново", "Request again")}
            </button>
          </p>
        </div>
      )}
      {error && (
        <p className="save-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
