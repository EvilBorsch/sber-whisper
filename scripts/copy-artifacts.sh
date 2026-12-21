#!/usr/bin/env bash
set -euo pipefail

PLATFORM="${1:-}"
if [[ -z "${PLATFORM}" ]]; then
  echo "Usage: $0 <windows|macos|linux>"
  exit 1
fi

REPO_DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUT_DIR="${REPO_DIR}/artifacts/releases"
mkdir -p "${OUT_DIR}"

if [[ "${PLATFORM}" == "windows" ]]; then
  SRC="${REPO_DIR}/src-tauri/target/release/bundle/nsis"
  cp -f "${SRC}"/*.exe "${OUT_DIR}"/
elif [[ "${PLATFORM}" == "macos" ]]; then
  SRC="${REPO_DIR}/src-tauri/target/release/bundle/dmg"
  cp -f "${SRC}"/*.dmg "${OUT_DIR}"/
elif [[ "${PLATFORM}" == "linux" ]]; then
  for dir in appimage deb rpm; do
    SRC="${REPO_DIR}/src-tauri/target/release/bundle/${dir}"
    if [[ -d "${SRC}" ]]; then
      cp -f "${SRC}"/* "${OUT_DIR}"/ 2>/dev/null || true
    fi
  done
else
  echo "Unsupported platform: ${PLATFORM}"
  exit 1
fi

echo "Artifacts copied to ${OUT_DIR}"
