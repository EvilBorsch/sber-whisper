import React from "react";
import {
  checkForUpdates,
  getUpdateStatus,
  installUpdate,
  subscribeUpdateStatus,
  type UpdateStatus,
} from "../shared/api";
import { tr } from "../shared/i18n";
import { Row } from "./controls";

function describe({ phase, new_version, message }: UpdateStatus): string {
  switch (phase) {
    case "checking":
      return tr("Проверяем обновления…", "Checking for updates…");
    case "up_to_date":
      return tr("Новых версий нет", "No new versions");
    case "manual":
      return tr(
        "Эта установка сама не обновляется. Новые версии: github.com/EvilBorsch/sber-whisper/releases",
        "This installation does not update itself. New versions: github.com/EvilBorsch/sber-whisper/releases",
      );
    case "available":
      return tr(`Вышла версия ${new_version}`, `Version ${new_version} is available`);
    case "downloading":
      return tr(`Скачиваем ${new_version}…`, `Downloading ${new_version}…`);
    case "ready":
      return tr(
        `Версия ${new_version} скачана и установится, пока вы не диктуете`,
        `Version ${new_version} is downloaded and installs while you are not dictating`,
      );
    case "installing":
      return tr("Устанавливаем и перезапускаемся…", "Installing and restarting…");
    case "failed":
      return message ?? "";
    default:
      return "";
  }
}

export function UpdateRow() {
  const [status, setStatus] = React.useState<UpdateStatus | null>(null);

  React.useEffect(() => {
    void getUpdateStatus().then(setStatus);
    const subscription = subscribeUpdateStatus(setStatus);
    return () => {
      void subscription.then((unlisten) => unlisten());
    };
  }, []);

  if (!status) {
    return null;
  }

  const busy = ["checking", "downloading", "installing"].includes(status.phase);
  const hasUpdate = status.phase === "available" || status.phase === "ready";
  return (
    <Row label={`Sber Whisper ${status.current_version}`} hint={describe(status)}>
      {hasUpdate ? (
        <button type="button" className="btn btn-primary" onClick={() => void installUpdate()}>
          {tr("Обновить", "Update")}
        </button>
      ) : (
        <button
          type="button"
          className="btn btn-secondary"
          disabled={busy}
          onClick={() => void checkForUpdates()}
        >
          {tr("Проверить", "Check")}
        </button>
      )}
    </Row>
  );
}
