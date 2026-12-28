#!/usr/bin/env python3
"""Сервис распознавания речи Sber Whisper на базе GigaAM-v4 (ONNX Runtime).

Протокол IPC в формате JSON Lines:
- команды поступают через stdin;
- события отправляются через stdout.
"""

from __future__ import annotations

import gc
import json
import logging
import logging.handlers
import math
import os
import re
import sys
import threading
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

import numpy as np

try:
    import sounddevice as sd
except Exception as exc:  # pragma: no cover — ошибка сообщается во время выполнения
    sd = None
    SOUNDDEVICE_IMPORT_ERROR = exc
else:
    SOUNDDEVICE_IMPORT_ERROR = None

try:
    import onnxruntime as ort
except Exception as exc:  # pragma: no cover — ошибка сообщается во время выполнения
    ort = None
    ORT_IMPORT_ERROR = exc
else:
    ORT_IMPORT_ERROR = None

try:
    import onnx_asr
    from onnx_asr.model_specs import create_asr_resolver
except Exception as exc:  # pragma: no cover — ошибка сообщается во время выполнения
    onnx_asr = None
    ONNX_ASR_IMPORT_ERROR = exc
else:
    ONNX_ASR_IMPORT_ERROR = None

SAMPLE_RATE = 16_000
CHANNELS = 1
DEFAULT_MODEL = "gigaam-v4-e2e-rnnt"
VALID_MODELS = ("gigaam-v4-e2e-rnnt", "gigaam-v4-e2e-ctc")
DEFAULT_QUANTIZATION = "int8"
VALID_QUANTIZATIONS = ("int8", "fp32", "fp16")
VAD_MODEL_NAME = "gigaam-vad"
MAX_LOG_BYTES = 2 * 1024 * 1024
MIN_RECORDING_SEC = 0.35
# Одиночный проход GigaAM ограничен ~25 с, поэтому длинные записи режем с запасом.
CHUNK_MAX_SEC = 20.0
CHUNK_CUT_SEARCH_SEC = 8.0
CHUNK_CUT_FRAME_SEC = 0.02
LEVEL_EMIT_INTERVAL_SEC = 0.033
LIVE_INTERVAL_SEC = 0.5
WAVEFORM_BAND_EDGES_HZ = (60.0, 250.0, 600.0, 1400.0, 3200.0, 7500.0)
WAVEFORM_BANDS = len(WAVEFORM_BAND_EDGES_HZ) - 1

# Заминки RU («э», «эм», «мм», «хм», «а-а», «м-м») и EN («um», «uh», «umm», «uhh», «erm»).
# Одиночные русские «а», «у», «м» не трогаем: это союз, предлог и метры.
HESITATION_RE = re.compile(r"^(?:э+м*|м{2,}|хм+|[эмау]+(?:-[эмау]+)+|u+m+|u+h+|e+r+m+)$")
FILLER_PHRASES = ("ну", "типа", "как бы", "короче", "вот", "в общем", "это самое", "так сказать", "блин")
WORD_PUNCT = ".,!?;:…«»\"()-—–"
SENTENCE_END = ".!?…"


@dataclass
class RuntimeConfig:
    language_mode: str = "ru"
    popup_timeout_sec: int = 10
    model_keepalive_min: int = 5
    model_variant: str = DEFAULT_MODEL
    quantization: str = DEFAULT_QUANTIZATION
    input_device: str | None = None
    clean_fillers: bool = True
    live_transcript: bool = False


@dataclass
class SessionEntry:
    cancel_event: threading.Event = field(default_factory=threading.Event)
    cancel_notified: bool = False
    suppress_cancel: bool = False


@dataclass
class AppState:
    config: RuntimeConfig = field(default_factory=RuntimeConfig)
    initialized: bool = False

    model: Any | None = None
    vad: Any | None = None
    model_device: str = "cpu"
    model_name_used: str = DEFAULT_MODEL
    model_quantization_used: str = DEFAULT_QUANTIZATION
    model_providers: list[str] = field(default_factory=lambda: ["CPUExecutionProvider"])
    model_last_used_at: float = 0.0
    model_loading: bool = False
    active_inferences: int = 0
    model_state_lock: threading.Lock = field(default_factory=threading.Lock)
    model_load_lock: threading.Lock = field(default_factory=threading.Lock)
    vad_load_lock: threading.Lock = field(default_factory=threading.Lock)
    inference_lock: threading.Lock = field(default_factory=threading.Lock)

    audio_lock: threading.Lock = field(default_factory=threading.Lock)
    stream: Any | None = None
    frames: list[np.ndarray] = field(default_factory=list)
    recording: bool = False
    active_recording_session_id: int | None = None
    recording_started_at: float = 0.0
    level: float = 0.0
    bands: list[float] = field(default_factory=lambda: [0.0] * WAVEFORM_BANDS)

    session_lock: threading.Lock = field(default_factory=threading.Lock)
    session_counter: int = 0
    active_transcribe_session_id: int | None = None
    sessions: dict[int, SessionEntry] = field(default_factory=dict)

    shutdown_event: threading.Event = field(default_factory=threading.Event)


def setup_logger() -> logging.Logger:
    log_dir = Path(os.environ.get("SBER_WHISPER_LOG_DIR", "./logs"))
    log_dir.mkdir(parents=True, exist_ok=True)

    logger = logging.getLogger("asr_sidecar")
    logger.setLevel(logging.INFO)
    if not logger.handlers:
        handler = logging.handlers.RotatingFileHandler(
            log_dir / "asr.log",
            maxBytes=MAX_LOG_BYTES,
            backupCount=2,
            encoding="utf-8",
        )
        formatter = logging.Formatter("%(asctime)s %(levelname)s %(message)s")
        handler.setFormatter(formatter)
        logger.addHandler(handler)
    return logger


LOGGER = setup_logger()
STATE = AppState()
EMIT_LOCK = threading.Lock()


def emit(event: str, **payload: Any) -> None:
    data = {"event": event, **payload}
    try:
        # ASCII-совместимый JSON не зависит от кодировки stdout в каналах Windows.
        line = json.dumps(data, ensure_ascii=True) + "\n"
        with EMIT_LOCK:
            sys.stdout.write(line)
            sys.stdout.flush()
    except Exception as exc:  # pragma: no cover — ошибка ввода-вывода
        LOGGER.error("failed to emit event: %s", exc)


def choose_providers(quantization: str = DEFAULT_QUANTIZATION) -> list[str]:
    """Выбирает ONNX Execution Providers: int8 всегда быстрее и стабильнее на CPU."""
    if ort is None or quantization == "int8":
        return ["CPUExecutionProvider"]

    available = ort.get_available_providers()
    if sys.platform in {"linux", "win32"} and "CUDAExecutionProvider" in available:
        return ["CUDAExecutionProvider", "CPUExecutionProvider"]
    return ["CPUExecutionProvider"]


def device_label(providers: list[str]) -> str:
    return "cuda" if "CUDAExecutionProvider" in providers else "cpu"


def load_options(name: str) -> dict[str, Any]:
    """Модели из папки пакета и число потоков, если их задал тот, кто запустил сервис."""
    options: dict[str, Any] = {}
    if models_dir := os.environ.get("SBER_WHISPER_MODELS_DIR"):
        options["path"] = Path(models_dir) / name
    if threads := os.environ.get("SBER_WHISPER_THREADS"):
        session = ort.SessionOptions()
        session.intra_op_num_threads = int(threads)
        # Без этого потоки между кусками записи крутятся вхолостую и тратят батарею.
        session.add_session_config_entry("session.intra_op.allow_spinning", "0")
        options["sess_options"] = session
    return options


def _onnx_quantization_arg(quantization: str) -> str | None:
    return None if quantization == "fp32" else quantization


def _model_matches_config() -> bool:
    return (
        STATE.model is not None
        and STATE.model_name_used == STATE.config.model_variant
        and STATE.model_quantization_used == STATE.config.quantization
    )


def _loading_stage(variant: str, quantization: str) -> str:
    """Первый запуск скачивает сотни мегабайт, и пользователь должен видеть именно скачивание."""
    if onnx_asr is None or "SBER_WHISPER_MODELS_DIR" in os.environ:
        return "loading"
    try:
        create_asr_resolver(variant, offline=True).resolve_model(quantization=_onnx_quantization_arg(quantization))
    except FileNotFoundError:
        return "downloading"
    return "loading"


def load_model_if_needed(already_flagged: bool = False) -> None:
    with STATE.model_load_lock:
        try:
            while True:
                with STATE.model_state_lock:
                    if _model_matches_config():
                        STATE.model_last_used_at = time.monotonic()
                        return
                    variant = STATE.config.model_variant
                    quantization = STATE.config.quantization
                    should_emit_loading = not already_flagged and not STATE.model_loading
                    STATE.model_loading = True

                if should_emit_loading:
                    emit("model_loading", model=variant, stage=_loading_stage(variant, quantization))
                    already_flagged = True

                if onnx_asr is None:
                    raise RuntimeError(f"onnx_asr import failed: {ONNX_ASR_IMPORT_ERROR}")

                providers = choose_providers(quantization)
                onnx_quant = _onnx_quantization_arg(quantization)
                options = load_options(variant)
                started_at = time.perf_counter()
                LOGGER.info("loading model '%s' (quant=%s, providers=%s)", variant, quantization, providers)

                try:
                    loaded = onnx_asr.load_model(variant, quantization=onnx_quant, providers=providers, **options)
                    used_providers = providers
                except Exception as exc:
                    if providers == ["CPUExecutionProvider"]:
                        raise RuntimeError(f"Unable to load ASR model '{variant}': {exc}") from exc
                    LOGGER.warning("failed to load '%s' on %s (%s), falling back to CPU", variant, providers, exc)
                    used_providers = ["CPUExecutionProvider"]
                    try:
                        loaded = onnx_asr.load_model(variant, quantization=onnx_quant, providers=used_providers, **options)
                    except Exception as cpu_exc:
                        raise RuntimeError(f"Unable to load ASR model '{variant}': {cpu_exc}") from cpu_exc

                load_ms = int((time.perf_counter() - started_at) * 1000)
                used_device = device_label(used_providers)

                with STATE.model_state_lock:
                    # Если настройки модели изменились прямо во время загрузки — повторяем цикл под новый вариант.
                    if STATE.config.model_variant != variant or STATE.config.quantization != quantization:
                        continue
                    STATE.model = loaded
                    STATE.model_device = used_device
                    STATE.model_name_used = variant
                    STATE.model_quantization_used = quantization
                    STATE.model_providers = used_providers
                    STATE.model_last_used_at = time.monotonic()

                LOGGER.info(
                    "loaded model '%s' (quant=%s, device=%s) in %dms",
                    variant,
                    quantization,
                    used_device,
                    load_ms,
                )
                emit(
                    "model_loaded",
                    device=used_device,
                    model=variant,
                    quantization=quantization,
                    load_ms=load_ms,
                )
                with STATE.model_state_lock:
                    # Повторно проверяем перед выходом: конфиг мог смениться во время emit.
                    if not _model_matches_config():
                        continue
                    STATE.model_loading = False
                return
        finally:
            with STATE.model_state_lock:
                STATE.model_loading = False


def preload_model_in_background() -> None:
    """Греет модель в фоне с защитой от двойного запуска; запись стартует без ожидания."""
    with STATE.model_state_lock:
        if _model_matches_config() or STATE.model_loading:
            return
        STATE.model_loading = True
        variant = STATE.config.model_variant
        quantization = STATE.config.quantization

    def worker() -> None:
        try:
            emit("model_loading", model=variant, stage=_loading_stage(variant, quantization))
            load_model_if_needed(already_flagged=True)
        except Exception as exc:
            LOGGER.exception("background model load failed")
            emit("model_load_failed", model=variant, message=str(exc))

    threading.Thread(target=worker, daemon=True).start()


def acquire_model() -> tuple[Any, str, str]:
    """Возвращает локальную ссылку на модель и защищает её от фоновой выгрузки до release_model."""
    while True:
        with STATE.model_state_lock:
            if _model_matches_config():
                STATE.active_inferences += 1
                STATE.model_last_used_at = time.monotonic()
                return STATE.model, STATE.model_device, STATE.model_name_used
        load_model_if_needed()


def release_model() -> None:
    with STATE.model_state_lock:
        STATE.active_inferences = max(0, STATE.active_inferences - 1)
        if STATE.model is not None:
            STATE.model_last_used_at = time.monotonic()


def load_vad_if_needed() -> Any | None:
    with STATE.model_state_lock:
        if STATE.vad is not None:
            return STATE.vad

    with STATE.vad_load_lock:
        with STATE.model_state_lock:
            if STATE.vad is not None:
                return STATE.vad

        if onnx_asr is None:
            return None

        try:
            vad = onnx_asr.load_vad(
                VAD_MODEL_NAME, providers=["CPUExecutionProvider"], **load_options(VAD_MODEL_NAME)
            )
        except Exception as exc:
            LOGGER.warning("failed to load VAD '%s' (%s), using energy split fallback", VAD_MODEL_NAME, exc)
            return None

        with STATE.model_state_lock:
            STATE.vad = vad
        return vad


def unload_model_if_idle(now: float) -> None:
    with STATE.model_state_lock:
        keepalive_min = STATE.config.model_keepalive_min
        keepalive_sec = max(1, keepalive_min) * 60

        if (
            STATE.model is None
            or STATE.model_loading
            or STATE.active_inferences > 0
            or STATE.model_last_used_at <= 0
        ):
            return

        idle_sec = now - STATE.model_last_used_at
        if idle_sec < keepalive_sec:
            return

        STATE.model = None
        STATE.vad = None
        STATE.model_last_used_at = 0.0

    gc.collect()
    emit("model_unloaded")
    LOGGER.info("idle timeout reached after %.1fs (keepalive=%s min), model unloaded", idle_sec, keepalive_min)


def model_idle_reaper() -> None:
    while not STATE.shutdown_event.wait(timeout=5.0):
        unload_model_if_idle(time.monotonic())


def rms_to_level(rms: float) -> float:
    # Корень сглаживает динамику: тихая речь заметна, громкая не упирается в потолок.
    return round(min(1.0, math.sqrt(max(0.0, rms)) * 3.0), 3)


def compute_audio_features(indata: np.ndarray) -> tuple[float, list[float]]:
    """Считает общий уровень RMS и 5 спектральных полос речи (0..1) для анимации волны."""
    samples = np.asarray(indata, dtype=np.float32).reshape(-1)
    if samples.size == 0:
        return 0.0, [0.0] * WAVEFORM_BANDS

    rms = float(np.sqrt(np.mean(np.square(samples))))
    level = rms_to_level(rms)

    if samples.size < 16:
        return level, [level] * WAVEFORM_BANDS

    windowed = samples * np.hanning(samples.size).astype(np.float32)
    spectrum = np.abs(np.fft.rfft(windowed)) / samples.size
    freqs = np.fft.rfftfreq(samples.size, d=1.0 / SAMPLE_RATE)

    bands: list[float] = []
    for idx in range(WAVEFORM_BANDS):
        low_hz = WAVEFORM_BAND_EDGES_HZ[idx]
        high_hz = WAVEFORM_BAND_EDGES_HZ[idx + 1]
        mask = (freqs >= low_hz) & (freqs < high_hz)
        if not np.any(mask):
            bands.append(0.0)
            continue
        # Сумма квадратов по полосе по теореме Парсеваля не зависит от ширины полосы в бинах.
        band_rms = math.sqrt(float(np.sum(np.square(spectrum[mask]))) * 2.0)
        bands.append(rms_to_level(band_rms * 2.2))
    return level, bands


def _smooth_value(prev: float, current: float) -> float:
    alpha = 0.65 if current >= prev else 0.35
    return round(alpha * current + (1.0 - alpha) * prev, 3)


def audio_callback(indata: np.ndarray, _frames: int, _time_info: Any, status: Any) -> None:
    if status:
        LOGGER.warning("audio callback status: %s", status)

    raw_level, raw_bands = compute_audio_features(indata)
    with STATE.audio_lock:
        if not STATE.recording:
            return
        STATE.frames.append(indata.copy())
        STATE.level = _smooth_value(STATE.level, raw_level)
        STATE.bands = [_smooth_value(prev, cur) for prev, cur in zip(STATE.bands, raw_bands)]


def level_emitter(session_id: int) -> None:
    while not STATE.shutdown_event.is_set():
        with STATE.audio_lock:
            if not STATE.recording or STATE.active_recording_session_id != session_id:
                return
            level = STATE.level
            bands = list(STATE.bands)
        emit("audio_level", session_id=session_id, level=level, bands=bands)
        time.sleep(LEVEL_EMIT_INTERVAL_SEC)


def live_transcriber(session_id: int) -> None:
    """Пока человек говорит, показывает распознанное.

    Куски записи, до которых речь уже не вернётся, распознаются один раз, последний — заново
    каждый раз. Итоговый текст всё равно считается по всей записи в transcribe_worker.
    """
    done_texts: list[str] = []
    done_samples = 0
    shown = ""
    pause = LIVE_INTERVAL_SEC
    while not STATE.shutdown_event.wait(timeout=pause):
        with STATE.audio_lock:
            if not STATE.recording or STATE.active_recording_session_id != session_id:
                return
            frames = STATE.frames[:]
        if not frames:
            continue

        audio = np.concatenate(frames, axis=0).reshape(-1)[done_samples:]
        chunks = split_audio(audio, SAMPLE_RATE)
        try:
            model, _, _ = acquire_model()
        except Exception as exc:
            # Пользователь узнаёт об этом из model_load_failed и из ошибки распознавания.
            LOGGER.warning("live transcript is off, model is not available: %s", exc)
            return
        started_at = time.perf_counter()
        try:
            texts = []
            for chunk in chunks:
                with STATE.inference_lock:
                    texts.append(str(model.recognize(np.ascontiguousarray(chunk), sample_rate=SAMPLE_RATE)).strip())
        except Exception:
            LOGGER.exception("live transcript failed")
            return
        finally:
            release_model()

        done_texts += texts[:-1]
        done_samples += sum(len(chunk) for chunk in chunks[:-1])
        text = " ".join(filter(None, [*done_texts, texts[-1]]))
        if STATE.config.clean_fillers:
            text = clean_transcript(text)

        with STATE.audio_lock:
            if not STATE.recording or STATE.active_recording_session_id != session_id:
                return
        if text != shown:
            shown = text
            emit("partial_transcript", session_id=session_id, text=text)
        # Длинный кусок распознаётся дольше: процессор должен отдыхать хотя бы две трети времени.
        pause = max(LIVE_INTERVAL_SEC, 2 * (time.perf_counter() - started_at))


def _next_session_id(requested: Any) -> int:
    with STATE.session_lock:
        if isinstance(requested, int) and not isinstance(requested, bool):
            STATE.session_counter = max(STATE.session_counter, requested)
            return requested
        STATE.session_counter += 1
        return STATE.session_counter


def _emit_cancelled_once(session_id: int) -> None:
    with STATE.session_lock:
        entry = STATE.sessions.get(session_id)
        if entry is not None:
            if entry.cancel_notified or entry.suppress_cancel:
                return
            entry.cancel_notified = True
    emit("job_cancelled", session_id=session_id)


def _resolve_input_device(device: Any) -> int | str | None:
    if device is None:
        return None
    if isinstance(device, int) and not isinstance(device, bool):
        return device
    if isinstance(device, str):
        cleaned = device.strip()
        if not cleaned or cleaned.lower() == "default":
            return None
        return int(cleaned) if cleaned.isdigit() else cleaned
    return None


def _refresh_portaudio_if_idle() -> None:
    """Переинициализирует кэш устройств PortAudio после сна или переподключения микрофона."""
    if sd is None:
        return
    with STATE.audio_lock:
        if STATE.recording or STATE.stream is not None:
            return
    terminate = getattr(sd, "_terminate", None)
    initialize = getattr(sd, "_initialize", None)
    if callable(terminate) and callable(initialize):
        try:
            terminate()
            initialize()
        except Exception as exc:
            LOGGER.warning("PortAudio refresh failed: %s", exc)


def list_audio_devices() -> list[dict[str, Any]]:
    if sd is None:
        return []

    _refresh_portaudio_if_idle()
    try:
        raw_devices = sd.query_devices()
    except Exception as exc:
        LOGGER.warning("failed to query audio devices: %s", exc)
        return []
    default_input: int | None = None
    default_dev = getattr(getattr(sd, "default", None), "device", None)
    if isinstance(default_dev, int):
        default_input = default_dev
    elif default_dev is not None:
        try:
            candidate = default_dev[0]
            if isinstance(candidate, int) and candidate >= 0:
                default_input = candidate
        except Exception:
            default_input = None

    by_name: dict[str, dict[str, Any]] = {}
    order: list[str] = []
    for idx, dev in enumerate(raw_devices):
        if int(dev.get("max_input_channels", 0)) <= 0:
            continue
        name = str(dev.get("name", "")).strip()
        if not name:
            continue
        is_default = idx == default_input
        if name not in by_name:
            by_name[name] = {"id": name, "name": name, "is_default": is_default}
            order.append(name)
        elif is_default:
            by_name[name]["is_default"] = True

    return [by_name[name] for name in order]


def _open_input_stream(device: int | str | None) -> Any:
    kwargs: dict[str, Any] = {
        "samplerate": SAMPLE_RATE,
        "channels": CHANNELS,
        "dtype": "float32",
        "callback": audio_callback,
        "blocksize": 512,
    }
    if device is not None:
        kwargs["device"] = device
    stream = sd.InputStream(**kwargs)
    stream.start()
    return stream


def start_recording(session_id: int | None = None, device: str | int | None = None) -> None:
    sid = _next_session_id(session_id)
    if sd is None:
        emit("error", session_id=sid, code="microphone", message=f"Audio capture dependency missing: {SOUNDDEVICE_IMPORT_ERROR}")
        return

    with STATE.audio_lock:
        if STATE.recording and (session_id is None or session_id == STATE.active_recording_session_id):
            return

    cancel_current(silent=True)

    with STATE.session_lock:
        STATE.sessions[sid] = SessionEntry()

    with STATE.audio_lock:
        STATE.frames = []
        STATE.recording = True
        STATE.active_recording_session_id = sid
        STATE.recording_started_at = time.monotonic()
        STATE.level = 0.0
        STATE.bands = [0.0] * WAVEFORM_BANDS

    selected_device = _resolve_input_device(device if device is not None else STATE.config.input_device)
    try:
        try:
            stream = _open_input_stream(selected_device)
        except Exception as exc:
            LOGGER.warning("failed to open input device %r (%s), refreshing PortAudio and retrying default", selected_device, exc)
            # После сна или отключения Bluetooth-гарнитуры PortAudio держит устаревший кэш устройств.
            terminate = getattr(sd, "_terminate", None)
            initialize = getattr(sd, "_initialize", None)
            if callable(terminate) and callable(initialize):
                try:
                    terminate()
                    initialize()
                except Exception as refresh_exc:
                    LOGGER.warning("PortAudio reinit failed during recovery: %s", refresh_exc)
            if selected_device is not None:
                try:
                    stream = _open_input_stream(selected_device)
                except Exception:
                    stream = _open_input_stream(None)
            else:
                stream = _open_input_stream(None)

        STATE.stream = stream
        preload_model_in_background()
        emit("recording_started", session_id=sid)
        threading.Thread(target=level_emitter, args=(sid,), daemon=True).start()
        if STATE.config.live_transcript:
            threading.Thread(target=live_transcriber, args=(sid,), daemon=True).start()
        LOGGER.info("recording started (session_id=%s, device=%r)", sid, selected_device)
    except Exception as exc:
        with STATE.audio_lock:
            STATE.recording = False
            STATE.active_recording_session_id = None
            STATE.frames = []
        with STATE.session_lock:
            STATE.sessions.pop(sid, None)
        emit("error", session_id=sid, code="microphone", message=f"Microphone error: {exc}")
        LOGGER.exception("failed to start recording")


def stop_stream_if_needed(expected_session_id: int | None = None) -> list[np.ndarray]:
    with STATE.audio_lock:
        if expected_session_id is not None and STATE.active_recording_session_id not in (None, expected_session_id):
            return []
        frames = STATE.frames[:]
        STATE.frames = []
        STATE.recording = False
        STATE.active_recording_session_id = None

    stream = STATE.stream
    STATE.stream = None
    if stream is not None:
        try:
            stream.stop()
            stream.close()
        except Exception:
            LOGGER.exception("failed to stop stream")

    return frames


def stop_and_transcribe(session_id: int | None = None) -> None:
    with STATE.audio_lock:
        active_sid = STATE.active_recording_session_id
        is_recording = STATE.recording
        started_at = STATE.recording_started_at

    if session_id is not None and active_sid is not None and session_id != active_sid:
        LOGGER.info("ignoring stale stop_and_transcribe for session_id=%s (active=%s)", session_id, active_sid)
        return

    sid = session_id if session_id is not None else (active_sid if active_sid is not None else _next_session_id(None))

    with STATE.session_lock:
        entry = STATE.sessions.setdefault(sid, SessionEntry())

    if is_recording and started_at > 0:
        elapsed = time.monotonic() - started_at
        if elapsed < MIN_RECORDING_SEC:
            entry.cancel_event.wait(timeout=MIN_RECORDING_SEC - elapsed)

    if entry.cancel_event.is_set():
        stop_stream_if_needed(expected_session_id=sid)
        _emit_cancelled_once(sid)
        with STATE.session_lock:
            STATE.sessions.pop(sid, None)
        return

    frames = stop_stream_if_needed(expected_session_id=sid)
    emit("recording_stopped", session_id=sid)

    if not frames:
        emit("error", session_id=sid, code="no_audio", message="No audio captured. Check microphone permission.")
        with STATE.session_lock:
            STATE.sessions.pop(sid, None)
        return

    with STATE.session_lock:
        STATE.active_transcribe_session_id = sid

    threading.Thread(
        target=transcribe_worker,
        args=(frames, entry.cancel_event, sid),
        daemon=True,
    ).start()


def split_audio(audio: np.ndarray, sample_rate: int) -> list[np.ndarray]:
    """Режет запись на куски не длиннее CHUNK_MAX_SEC.

    Разрез ставится в самом тихом 20-мс кадре последних CHUNK_CUT_SEARCH_SEC секунд окна,
    чтобы не резать слово посередине.
    """
    max_len = int(CHUNK_MAX_SEC * sample_rate)
    search_len = int(CHUNK_CUT_SEARCH_SEC * sample_rate)
    frame_len = int(CHUNK_CUT_FRAME_SEC * sample_rate)

    chunks: list[np.ndarray] = []
    start = 0
    while len(audio) - start > max_len:
        search_start = start + max_len - search_len
        frames = audio[search_start : start + max_len].reshape(-1, frame_len)
        quietest = int(np.argmin(np.mean(np.square(frames), axis=1)))
        cut = search_start + quietest * frame_len + frame_len // 2
        chunks.append(audio[start:cut])
        start = cut

    # Хвост короче минимальной записи модель не распознает — приклеиваем к предыдущему куску.
    tail = audio[start:]
    if chunks and len(tail) < MIN_RECORDING_SEC * sample_rate:
        chunks[-1] = np.concatenate([chunks[-1], tail])
    else:
        chunks.append(tail)
    return chunks


def _segment_audio(audio: np.ndarray) -> list[np.ndarray]:
    if len(audio) / SAMPLE_RATE <= CHUNK_MAX_SEC:
        return [audio]

    vad = load_vad_if_needed()
    if vad is not None:
        try:
            intervals = list(
                vad.segment(
                    audio,
                    sample_rate=SAMPLE_RATE,
                    max_speech_duration_s=CHUNK_MAX_SEC,
                )
            )
            # Соседние интервалы склеиваем: по обрывку фразы модель хуже расставляет знаки и теряет слова.
            spans: list[list[int]] = []
            for start_sec, end_sec in intervals:
                start_idx = max(0, int(round(start_sec * SAMPLE_RATE)))
                end_idx = min(len(audio), int(round(end_sec * SAMPLE_RATE)))
                if spans and end_idx - spans[-1][0] <= CHUNK_MAX_SEC * SAMPLE_RATE:
                    spans[-1][1] = end_idx
                elif end_idx > start_idx:
                    spans.append([start_idx, end_idx])
            return [audio[start_idx:end_idx] for start_idx, end_idx in spans]
        except Exception as exc:
            LOGGER.warning("VAD segmentation failed (%s), falling back to energy split", exc)

    return split_audio(audio, SAMPLE_RATE)


def transcribe_audio(model: Any, audio: np.ndarray, cancel_event: threading.Event) -> str | None:
    """Распознаёт float32-буфер в памяти без временных файлов; None — если задачу отменили."""
    mono = np.ascontiguousarray(audio, dtype=np.float32)
    chunks = _segment_audio(mono)

    texts: list[str] = []
    for chunk in chunks:
        if cancel_event.is_set():
            return None
        with STATE.inference_lock:
            if cancel_event.is_set():
                return None
            raw = model.recognize(chunk, sample_rate=SAMPLE_RATE)
        text = raw.strip() if isinstance(raw, str) else str(raw).strip()
        if text:
            texts.append(text)

    if cancel_event.is_set():
        return None
    joined = " ".join(texts).strip()
    return clean_transcript(joined) if STATE.config.clean_fillers else joined


def clean_transcript(text: str) -> str:
    """Убирает заминки и слова-паразиты, сохраняя пунктуацию и заглавные буквы предложений."""
    fillers = sorted((phrase.split() for phrase in FILLER_PHRASES), key=len, reverse=True)
    tokens = text.split()
    words = [token.strip(WORD_PUNCT).lower() for token in tokens]

    kept: list[str] = []
    capitalize_next = False
    i = 0
    while i < len(tokens):
        span = 0
        if HESITATION_RE.match(words[i]):
            span = 1
        else:
            for phrase in fillers:
                crosses_sentence = any(token[-1] in SENTENCE_END for token in tokens[i : i + len(phrase) - 1])
                if words[i : i + len(phrase)] == phrase and not crosses_sentence:
                    span = len(phrase)
                    break

        if span == 0:
            token = tokens[i]
            if capitalize_next:
                token = token[:1].upper() + token[1:]
                capitalize_next = False
            kept.append(token)
            i += 1
            continue

        # Удалили начало предложения — заглавную букву получит следующее оставленное слово.
        if not kept or kept[-1][-1] in SENTENCE_END:
            capitalize_next = True

        last = tokens[i + span - 1]
        sentence_end = [c for c in last[len(last.rstrip(WORD_PUNCT)) :] if c in SENTENCE_END]
        if sentence_end and kept and kept[-1][-1] not in SENTENCE_END:
            kept[-1] = kept[-1].rstrip(",;:") + sentence_end[0]
        i += span

    return " ".join(kept)


def transcribe_worker(frames: list[np.ndarray], cancel_event: threading.Event, session_id: int = 0) -> None:
    started_at = time.perf_counter()
    model_acquired = False

    try:
        audio = np.concatenate(frames, axis=0)
        if audio.ndim > 1:
            audio = audio[:, 0]
        audio = np.ascontiguousarray(audio, dtype=np.float32)

        if cancel_event.is_set():
            _emit_cancelled_once(session_id)
            return

        model, device_name, model_name = acquire_model()
        model_acquired = True

        text = transcribe_audio(model, audio, cancel_event)
        if text is None or cancel_event.is_set():
            _emit_cancelled_once(session_id)
            return

        emit("final_transcript", session_id=session_id, text=text)

        latency_ms = int((time.perf_counter() - started_at) * 1000)
        audio_sec = round(len(audio) / SAMPLE_RATE, 3)
        rtf = round((latency_ms / 1000.0) / audio_sec, 3) if audio_sec > 0 else 0.0
        emit(
            "metrics",
            session_id=session_id,
            latency_ms=latency_ms,
            audio_sec=audio_sec,
            rtf=rtf,
            device=device_name,
            model=model_name,
        )
        LOGGER.info(
            "transcription of %.1fs audio done in %dms (rtf=%.3f, session_id=%s)",
            audio_sec,
            latency_ms,
            rtf,
            session_id,
        )
    except Exception as exc:
        if cancel_event.is_set():
            _emit_cancelled_once(session_id)
            return
        emit(
            "error",
            session_id=session_id,
            code="transcription" if model_acquired else "model",
            message=f"Transcription failed: {exc}",
        )
        LOGGER.exception("transcription failed")
    finally:
        if model_acquired:
            release_model()
        with STATE.session_lock:
            STATE.sessions.pop(session_id, None)
            if STATE.active_transcribe_session_id == session_id:
                STATE.active_transcribe_session_id = None


def cancel_current(session_id: int | None = None, silent: bool = False) -> None:
    if session_id is not None:
        was_recording = False
        with STATE.audio_lock:
            if STATE.recording and STATE.active_recording_session_id == session_id:
                was_recording = True
        if was_recording:
            stop_stream_if_needed(expected_session_id=session_id)

        was_tracked = False
        with STATE.session_lock:
            entry = STATE.sessions.get(session_id)
            if entry is not None:
                entry.cancel_event.set()
                if silent:
                    entry.suppress_cancel = True
                was_tracked = True

        if (was_recording or was_tracked) and not silent:
            _emit_cancelled_once(session_id)
        return

    with STATE.audio_lock:
        rec_sid = STATE.active_recording_session_id if STATE.recording else None
    if rec_sid is not None:
        stop_stream_if_needed()

    to_notify: list[int] = []
    with STATE.session_lock:
        for sid, entry in list(STATE.sessions.items()):
            already_set = entry.cancel_event.is_set()
            entry.cancel_event.set()
            if silent:
                entry.suppress_cancel = True
            elif not already_set or sid == rec_sid:
                to_notify.append(sid)

    if not silent:
        for sid in to_notify:
            _emit_cancelled_once(sid)


def set_config(config: dict[str, Any]) -> None:
    lang = config.get("language_mode")
    timeout_sec = config.get("popup_timeout_sec")
    keepalive_min = config.get("model_keepalive_min")
    model_variant = config.get("model_variant")
    quantization = config.get("quantization")
    clean_fillers = config.get("clean_fillers")
    live_transcript = config.get("live_transcript")

    model_changed = False
    with STATE.model_state_lock:
        if isinstance(lang, str) and lang:
            STATE.config.language_mode = lang

        if isinstance(timeout_sec, int) and not isinstance(timeout_sec, bool) and timeout_sec > 0:
            STATE.config.popup_timeout_sec = timeout_sec

        if isinstance(keepalive_min, int) and not isinstance(keepalive_min, bool) and 1 <= keepalive_min <= 240:
            STATE.config.model_keepalive_min = keepalive_min

        if isinstance(model_variant, str) and model_variant in VALID_MODELS:
            if STATE.config.model_variant != model_variant:
                STATE.config.model_variant = model_variant
                model_changed = True

        if isinstance(quantization, str) and quantization in VALID_QUANTIZATIONS:
            if STATE.config.quantization != quantization:
                STATE.config.quantization = quantization
                model_changed = True

        if "input_device" in config:
            raw_device = config.get("input_device")
            if raw_device is None or raw_device == "":
                STATE.config.input_device = None
            elif isinstance(raw_device, str):
                STATE.config.input_device = raw_device.strip() or None

        if isinstance(clean_fillers, bool):
            STATE.config.clean_fillers = clean_fillers

        if isinstance(live_transcript, bool):
            STATE.config.live_transcript = live_transcript

        should_reload = False
        if model_changed:
            should_reload = STATE.model is not None or STATE.model_loading or STATE.initialized
            STATE.model = None
            STATE.model_last_used_at = 0.0

    if model_changed and should_reload:
        preload_model_in_background()


def healthcheck() -> None:
    emit(
        "metrics",
        device=STATE.model_device,
        model=STATE.model_name_used,
        latency_ms=0,
        audio_sec=0.0,
        rtf=0.0,
    )


def handle_command(cmd: dict[str, Any]) -> None:
    name = cmd.get("command")

    if name == "init":
        with STATE.model_state_lock:
            STATE.initialized = True
            variant = STATE.config.model_variant
            quantization = STATE.config.quantization
        providers = choose_providers(quantization)
        emit(
            "ready",
            device=device_label(providers),
            model=variant,
            quantization=quantization,
            providers=providers,
        )
        preload_model_in_background()
        return

    if name == "start_recording":
        raw_sid = cmd.get("session_id")
        sid = raw_sid if isinstance(raw_sid, int) and not isinstance(raw_sid, bool) else None
        start_recording(session_id=sid, device=cmd.get("device"))
        return

    if name == "stop_and_transcribe":
        raw_sid = cmd.get("session_id")
        sid = raw_sid if isinstance(raw_sid, int) and not isinstance(raw_sid, bool) else None
        stop_and_transcribe(session_id=sid)
        return

    if name == "cancel_current":
        raw_sid = cmd.get("session_id")
        sid = raw_sid if isinstance(raw_sid, int) and not isinstance(raw_sid, bool) else None
        cancel_current(session_id=sid)
        return

    if name == "set_config":
        config = cmd.get("config")
        if isinstance(config, dict):
            set_config(config)
        return

    if name == "list_devices":
        emit("devices_list", devices=list_audio_devices())
        return

    if name == "healthcheck":
        healthcheck()
        return

    if name == "shutdown":
        cancel_current(silent=True)
        STATE.shutdown_event.set()
        return

    emit("error", message=f"Unknown command: {name}")


def run() -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if hasattr(sys.stderr, "reconfigure"):
        sys.stderr.reconfigure(encoding="utf-8", errors="replace")

    ort_version = getattr(ort, "__version__", "missing") if ort is not None else "missing"
    ort_providers = ort.get_available_providers() if ort is not None else []
    LOGGER.info(
        "onnxruntime=%s providers=%s onnx_asr=%s",
        ort_version,
        ort_providers,
        getattr(onnx_asr, "__version__", "missing") if onnx_asr is not None else "missing",
    )
    threading.Thread(target=model_idle_reaper, daemon=True).start()
    LOGGER.info("ASR sidecar started")

    for line in sys.stdin:
        if STATE.shutdown_event.is_set():
            break

        raw = line.strip()
        if not raw:
            continue

        try:
            cmd = json.loads(raw)
        except json.JSONDecodeError:
            emit("error", message="Invalid JSON command")
            continue

        if not isinstance(cmd, dict):
            emit("error", message="Command must be an object")
            continue

        handle_command(cmd)

    LOGGER.info("ASR sidecar stopped")
    return 0


if __name__ == "__main__":
    raise SystemExit(run())
