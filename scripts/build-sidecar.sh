#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "$0")/.." && pwd)"
VENV_DIR="${REPO_DIR}/python/.venv-sidecar"
DIST_ROOT="${REPO_DIR}/python/dist"
DIST_DIR="${DIST_ROOT}/sber-whisper-sidecar"
BUILD_DIR="${REPO_DIR}/python/build"
SCRIPT_PATH="${REPO_DIR}/python/asr_service.py"

if [[ -n "${PYTHON_BIN:-}" ]]; then
  RESOLVED_PYTHON="${PYTHON_BIN}"
else
  RESOLVED_PYTHON=""
  for candidate in python3.12 python3.11 python3.10 python3; do
    if command -v "${candidate}" >/dev/null 2>&1; then
      RESOLVED_PYTHON="${candidate}"
      break
    fi
  done
fi

if [[ ! -f "${SCRIPT_PATH}" ]]; then
  echo "Missing sidecar source: ${SCRIPT_PATH}" >&2
  exit 1
fi

if [[ -z "${RESOLVED_PYTHON}" ]] || ! command -v "${RESOLVED_PYTHON}" >/dev/null 2>&1; then
  echo "Python executable not found (set PYTHON_BIN or install python3 >= 3.10)" >&2
  exit 1
fi

OS_NAME="$(uname -s)"
ARCH_NAME="$(uname -m)"
echo "Building Sber Whisper sidecar on ${OS_NAME}/${ARCH_NAME} using ${RESOLVED_PYTHON}"

if [[ ! -d "${VENV_DIR}" ]]; then
  "${RESOLVED_PYTHON}" -m venv "${VENV_DIR}"
fi

PY="${VENV_DIR}/bin/python"
"${PY}" -m pip install --upgrade pip wheel setuptools
"${PY}" -m pip install -r "${REPO_DIR}/python/requirements.txt" pyinstaller

"${PY}" -c "import onnx_asr, onnxruntime, sounddevice, numpy; print('onnx-asr:', onnx_asr.__version__, 'ort:', onnxruntime.__version__)"

rm -rf "${DIST_DIR}" "${BUILD_DIR}"
mkdir -p "${DIST_ROOT}"

"${PY}" -m PyInstaller \
  --noconfirm \
  --clean \
  --onedir \
  --name sber-whisper-sidecar \
  --distpath "${DIST_ROOT}" \
  --workpath "${BUILD_DIR}" \
  --specpath "${BUILD_DIR}" \
  --collect-all onnx_asr \
  --collect-all onnxruntime \
  --collect-all huggingface_hub \
  --collect-data sounddevice \
  --collect-binaries sounddevice \
  --collect-data soundfile \
  --collect-binaries soundfile \
  "${SCRIPT_PATH}"

if [[ ! -f "${DIST_DIR}/sber-whisper-sidecar" ]]; then
  echo "Sidecar binary was not created: ${DIST_DIR}/sber-whisper-sidecar" >&2
  exit 1
fi

echo "Built sidecar: ${DIST_DIR}/sber-whisper-sidecar (${OS_NAME}/${ARCH_NAME}, GigaAM-v4 ONNX)"
