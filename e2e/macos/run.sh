#!/usr/bin/env bash
# Живая проверка диктовки в чужих приложениях. Описание и подготовка: e2e/README.md
#   e2e/macos/run.sh [chrome] [textedit] [vscode] [carets]
#   E2E_INSTALLED=1 e2e/macos/run.sh ...   проверить установленное приложение через динамики и микрофон
set -euo pipefail

E2E_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_DIR="$(cd "${E2E_DIR}/../.." && pwd)"
# Короткий путь: VS Code не запускается, если путь к его сокету длиннее 103 символов.
WORK_DIR="$(mktemp -d /private/tmp/swe2e.XXXX)"
PIDS=()

cleanup() {
  for pid in ${PIDS[@]+"${PIDS[@]}"}; do kill -9 "${pid}" 2>/dev/null || true; done
  pkill -9 -f "${WORK_DIR}" 2>/dev/null || true
  sleep 0.5
  rm -rf "${WORK_DIR}"
}
trap cleanup EXIT

say -v Milena -o "${WORK_DIR}/speech.wav" --data-format=LEI16@16000 "Привет, это проверка диктовки"
swiftc -O "${E2E_DIR}/driver.swift" -o "${WORK_DIR}/driver"

if [[ -n "${E2E_INSTALLED:-}" ]]; then
  WHISPER_PID="$(pgrep -f '/Applications/Sber Whisper.app/Contents/MacOS/sber-whisper' | head -1)"
  HOTKEY="cmd+g"
  SPEECH="${WORK_DIR}/speech.wav"
else
  # Отдельная копия со своими настройками, чтобы не задеть установленное приложение.
  CONFIG_DIR="${HOME}/Library/Application Support/com.pingv.sberwhisper.dev"
  mkdir -p "${CONFIG_DIR}" "${WORK_DIR}/python/dist/sber-whisper-sidecar"
  echo '{"hotkey": "Ctrl+Alt+Cmd+G", "auto_launch": false, "auto_update": false}' > "${CONFIG_DIR}/app_settings.json"
  cat > "${WORK_DIR}/python/dist/sber-whisper-sidecar/sber-whisper-sidecar" <<SIDECAR
#!/bin/bash
export E2E_SPEECH_WAV="${WORK_DIR}/speech.wav"
exec "${REPO_DIR}/python/.venv-sidecar/bin/python" "${E2E_DIR}/fake_mic_sidecar.py"
SIDECAR
  chmod +x "${WORK_DIR}/python/dist/sber-whisper-sidecar/sber-whisper-sidecar"
  APP="${REPO_DIR}/src-tauri/target/debug/bundle/macos/Sber Whisper Dev.app"
  [[ -d "${APP}" ]] || { echo "Сначала соберите: npm run e2e:build"; exit 2; }
  (cd "${WORK_DIR}" && exec "${APP}/Contents/MacOS/sber-whisper" --silent) &
  WHISPER_PID=$!
  PIDS+=("${WHISPER_PID}")
  HOTKEY="ctrl+alt+cmd+g"
  SPEECH=""
fi

wait_for_pid() {
  for _ in $(seq 60); do
    pgrep -f "$1" | head -1 && return
    sleep 0.25
  done
}

STATUS=0
for target in "${@:-chrome}"; do
  DOCUMENT="${WORK_DIR}/${target}.txt"
  : > "${DOCUMENT}"
  case "${target}" in
    chrome | carets)
      PAGE="fields.html"
      [[ "${target}" == "carets" ]] && PAGE="carets.html"
      open -n -a "Google Chrome" --args --user-data-dir="${WORK_DIR}/${target}" --no-first-run \
        --no-default-browser-check --window-size=800,500 "--app=file://${E2E_DIR}/${PAGE}"
      TARGET_PID="$(wait_for_pid "MacOS/Google Chrome --user-data-dir=${WORK_DIR}/${target}")"
      ;;
    textedit)
      # Своя копия TextEdit: открытые документы пользователя не трогаем.
      EXISTING="$(pgrep -x TextEdit || true)"
      open -n -F -a TextEdit "${DOCUMENT}"
      sleep 1
      TARGET_PID="$(pgrep -x TextEdit | grep -vxF "${EXISTING:-none}")"
      ;;
    vscode)
      open -n -a "Visual Studio Code" --args --user-data-dir "${WORK_DIR}/code" \
        --extensions-dir "${WORK_DIR}/ext" --skip-welcome --disable-workspace-trust "${DOCUMENT}"
      TARGET_PID="$(wait_for_pid "MacOS/(Code|Electron) --user-data-dir ${WORK_DIR}")"
      ;;
  esac
  PIDS+=("${TARGET_PID}")
  sleep 4
  "${WORK_DIR}/driver" "${WHISPER_PID}" "${TARGET_PID}" "${target}" "${HOTKEY}" "${DOCUMENT}" "${SPEECH}" || STATUS=1
  kill -9 "${TARGET_PID}" 2>/dev/null || true
done
exit "${STATUS}"
