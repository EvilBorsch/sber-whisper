#!/usr/bin/env bash
# Собирает sber-whisper-asr: только распознаватель, без окна, с моделями внутри, для программ,
# которые запускают его сами. Пакет один на все архитектуры: onnxruntime и PortAudio берутся
# из репозитория Ubuntu 26.04 или Debian 14.
#   scripts/build-asr-deb.sh [КУДА]        (по умолчанию artifacts/)
set -euo pipefail

REPO_DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUT_DIR="$(realpath -m "${1:-${REPO_DIR}/artifacts}")"
CACHE_DIR="${XDG_CACHE_HOME:-${HOME}/.cache}/sber-whisper-asr-deb"
PACKAGING="${REPO_DIR}/packaging/linux-asr"

HF=https://huggingface.co/istupakov
ASR=gigaam-v4-onnx/resolve/8dc5855a691fb7f77081a46bf74c33980647c137
VAD=gigaam-vad-onnx/resolve/17f30d12288ec3d3ab8daa698b8d79d6b5eabfbb
WHEEL=onnx_asr-0.13.0-py3-none-any.whl

VERSION="$(sed -n 's/^  "version": "\(.*\)",$/\1/p' "${REPO_DIR}/package.json")"
VERSION+="+git$(git -C "${REPO_DIR}" log -1 --date=format:%Y%m%d.%H%M%S --format=%cd.%h)"

mkdir -p "${CACHE_DIR}" "${OUT_DIR}"
cd "${CACHE_DIR}"
if ! sha256sum --check --status "${PACKAGING}/SHA256SUMS" 2>/dev/null; then
  mkdir -p gigaam-v4-e2e-rnnt gigaam-vad
  for file in LICENSE.txt config.json v4_rnnt_encoder.int8.onnx v4_rnnt_e2e_decoder.int8.onnx \
    v4_rnnt_e2e_joint.int8.onnx v4_rnnt_e2e_vocab.txt; do
    curl -fL --retry 3 -o "gigaam-v4-e2e-rnnt/${file}" "${HF}/${ASR}/${file}"
  done
  for file in LICENSE config.json vad.onnx; do
    curl -fL --retry 3 -o "gigaam-vad/${file}" "${HF}/${VAD}/${file}"
  done
  curl -fL --retry 3 -o "${WHEEL}" "https://files.pythonhosted.org/packages/b4/80/ae4dee0244d9053631764e3ee52493432c54e181fd37d777951329f39c30/onnx_asr-0.13.0-py3-none-any.whl"
  sha256sum --check "${PACKAGING}/SHA256SUMS"
fi

ROOT="$(mktemp -d)"
trap 'rm -rf "${ROOT}"' EXIT
chmod 755 "${ROOT}"
install -Dm755 "${PACKAGING}/sber-whisper-asr" "${ROOT}/usr/bin/sber-whisper-asr"
install -Dm644 "${REPO_DIR}/python/asr_service.py" "${ROOT}/usr/lib/sber-whisper/asr_service.py"
python3 -m zipfile -e "${WHEEL}" "${ROOT}/usr/lib/sber-whisper"
mkdir -p "${ROOT}/usr/share/sber-whisper/models"
cp -r gigaam-v4-e2e-rnnt gigaam-vad "${ROOT}/usr/share/sber-whisper/models/"

install -d "${ROOT}/DEBIAN"
install -m755 "${PACKAGING}/postinst" "${PACKAGING}/prerm" "${ROOT}/DEBIAN/"
cat > "${ROOT}/DEBIAN/control" <<CONTROL
Package: sber-whisper-asr
Version: ${VERSION}
Architecture: all
Maintainer: EvilBorsch <44337169+EvilBorsch@users.noreply.github.com>
Depends: python3, python3-numpy, python3-onnxruntime (>= 1.18), python3-sounddevice
Recommends: pipewire-alsa
Section: sound
Priority: optional
Homepage: https://github.com/EvilBorsch/sber-whisper
Description: offline Russian and English speech recognition with GigaAM-v4
 The speech recognizer of Sber Whisper without its window: records the
 microphone and turns speech into punctuated text on the CPU. Other programs
 start sber-whisper-asr and talk to it with JSON lines. The models are inside,
 nothing is downloaded.
CONTROL

dpkg-deb --root-owner-group -Zxz -z1 --build "${ROOT}" "${OUT_DIR}/sber-whisper-asr_${VERSION}_all.deb"
