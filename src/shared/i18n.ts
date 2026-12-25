import { getLanguage, type AsrEvent } from "./api";

let russian = false;

export async function loadLanguage(): Promise<void> {
  russian = (await getLanguage()).toLowerCase().startsWith("ru");
  document.documentElement.lang = russian ? "ru" : "en";
}

export function tr(ru: string, en: string): string {
  return russian ? ru : en;
}

export function errorText(event: AsrEvent): string {
  switch (event.code) {
    case "microphone":
      return tr(
        "Микрофон недоступен. Проверьте доступ и выбор микрофона в настройках.",
        "The microphone is unavailable. Check its access and selection in Settings.",
      );
    case "no_audio":
      return tr(
        "Микрофон не передал звук. Проверьте доступ в настройках.",
        "The microphone sent no audio. Check its access in Settings.",
      );
    case "model":
      return tr(
        "Модель распознавания не загрузилась. Первый раз она скачивается, нужен интернет.",
        "The speech model did not load. It downloads on first use, so check your connection.",
      );
    case "transcription":
      return tr("Не удалось распознать речь. Попробуйте ещё раз.", "Could not transcribe the speech. Try again.");
    case "service":
      return tr(
        "Служба распознавания остановилась. Она перезапустится при следующей диктовке.",
        "The speech service stopped. It restarts with the next dictation.",
      );
    default:
      return event.message ?? tr("Что-то пошло не так", "Something went wrong");
  }
}
