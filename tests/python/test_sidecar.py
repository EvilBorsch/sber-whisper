from __future__ import annotations

import importlib.util
import sys
import tempfile
import threading
import time
import unittest
from collections.abc import Callable
from pathlib import Path
from unittest.mock import patch

import numpy as np

MODULE_PATH = Path(__file__).resolve().parents[2] / "python" / "asr_service.py"
spec = importlib.util.spec_from_file_location("asr_service", MODULE_PATH)
if spec is None or spec.loader is None:
    raise RuntimeError("failed to load asr_service module")

asr_service = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = asr_service
spec.loader.exec_module(asr_service)

SR = asr_service.SAMPLE_RATE
MODEL_LIMIT_SEC = 25.0


class FakeModel:
    """Модель-заглушка под интерфейс onnx_asr.TextResultsAsrAdapter."""

    def __init__(self) -> None:
        self.chunk_durations: list[float] = []
        self.received_arrays: list[np.ndarray] = []
        self.on_recognize: Callable[[], None] = lambda: None
        self.text: str | None = None

    def recognize(self, waveform: np.ndarray, *, sample_rate: int = SR, **_kwargs) -> str:
        self.on_recognize()
        if not isinstance(waveform, np.ndarray):
            raise TypeError(f"expected np.ndarray, got {type(waveform).__name__}")
        if waveform.dtype != np.float32:
            raise TypeError(f"expected float32 waveform, got {waveform.dtype}")
        if waveform.ndim != 1:
            raise ValueError(f"expected mono 1D waveform, got shape {waveform.shape}")
        duration = len(waveform) / sample_rate
        if duration > MODEL_LIMIT_SEC:
            raise ValueError("Too long audio chunk for single-pass recognition.")
        self.received_arrays.append(waveform)
        self.chunk_durations.append(duration)
        return self.text if self.text is not None else f"chunk{len(self.chunk_durations)}"


class FakeVad:
    """VAD-заглушка под интерфейс onnx_asr.VadAdapter."""

    def __init__(self, segments: list[tuple[float, float]] | None = None, error: Exception | None = None) -> None:
        self.segments = segments
        self.error = error
        self.calls: int = 0

    def segment(self, waveform: np.ndarray, *, sample_rate: int = SR, **_kwargs):
        self.calls += 1
        if self.error is not None:
            raise self.error
        if self.segments is not None:
            return iter(self.segments)
        total_sec = len(waveform) / sample_rate
        result = []
        pos = 0.0
        while pos < total_sec:
            end = min(total_sec, pos + 15.0)
            result.append((pos, end))
            pos = end
        return iter(result)


class FakeStream:
    def __init__(self, **kwargs) -> None:
        self.kwargs = kwargs
        self.started = False
        self.stopped = False

    def start(self) -> None:
        self.started = True

    def stop(self) -> None:
        self.stopped = True

    def close(self) -> None:
        pass


def speech_with_pauses(total_sec: float, pause_every_sec: float, pause_sec: float) -> np.ndarray:
    """Синтетическая «речь»: шум с периодическими паузами тишины."""
    rng = np.random.default_rng(0)
    audio = rng.uniform(-0.3, 0.3, int(total_sec * SR)).astype(np.float32)
    period = int(pause_every_sec * SR)
    pause = int(pause_sec * SR)
    for start in range(period, len(audio), period):
        audio[start : start + pause] = 0.0
    return audio


class ProviderSelectionTests(unittest.TestCase):
    def test_int8_always_uses_cpu_even_when_cuda_is_available(self) -> None:
        for platform in ("win32", "linux", "darwin"):
            with self.subTest(platform=platform), patch.object(asr_service.sys, "platform", platform), patch.object(
                asr_service.ort, "get_available_providers", return_value=["CUDAExecutionProvider", "CPUExecutionProvider"]
            ):
                self.assertEqual(asr_service.choose_providers("int8"), ["CPUExecutionProvider"])

    def test_fp16_uses_cuda_on_linux_and_windows_when_available(self) -> None:
        for platform in ("win32", "linux"):
            with self.subTest(platform=platform), patch.object(asr_service.sys, "platform", platform), patch.object(
                asr_service.ort, "get_available_providers", return_value=["CUDAExecutionProvider", "CPUExecutionProvider"]
            ):
                self.assertEqual(
                    asr_service.choose_providers("fp16"),
                    ["CUDAExecutionProvider", "CPUExecutionProvider"],
                )

    def test_fp16_falls_back_to_cpu_on_macos_or_without_cuda(self) -> None:
        with patch.object(asr_service.sys, "platform", "darwin"), patch.object(
            asr_service.ort, "get_available_providers", return_value=["CUDAExecutionProvider", "CPUExecutionProvider"]
        ):
            self.assertEqual(asr_service.choose_providers("fp16"), ["CPUExecutionProvider"])

        with patch.object(asr_service.sys, "platform", "win32"), patch.object(
            asr_service.ort, "get_available_providers", return_value=["CPUExecutionProvider"]
        ):
            self.assertEqual(asr_service.choose_providers("fp16"), ["CPUExecutionProvider"])

    def test_fp32_uses_cuda_when_available_on_linux_and_windows(self) -> None:
        with patch.object(asr_service.sys, "platform", "linux"), patch.object(
            asr_service.ort, "get_available_providers", return_value=["CUDAExecutionProvider", "CPUExecutionProvider"]
        ):
            self.assertEqual(
                asr_service.choose_providers("fp32"),
                ["CUDAExecutionProvider", "CPUExecutionProvider"],
            )


class SidecarTests(unittest.TestCase):
    def setUp(self) -> None:
        self.events: list[dict] = []
        self.events_lock = threading.Lock()
        self._old_emit = asr_service.emit

        def record_emit(event: str, **payload) -> None:
            with self.events_lock:
                self.events.append({"event": event, **payload})

        asr_service.emit = record_emit
        asr_service.STATE = asr_service.AppState()
        self.fake_model = FakeModel()
        self.fake_vad = FakeVad()
        self.load_model_calls: list[dict] = []
        self.load_vad_calls: list[dict] = []

        self._old_onnx_asr = asr_service.onnx_asr

        class FakeOnnxAsr:
            @staticmethod
            def load_model(model: str, **kwargs):
                self.load_model_calls.append({"model": model, **kwargs})
                return self.fake_model

            @staticmethod
            def load_vad(model: str, **kwargs):
                self.load_vad_calls.append({"model": model, **kwargs})
                return self.fake_vad

        asr_service.onnx_asr = FakeOnnxAsr
        self._old_stream = asr_service.sd.InputStream
        asr_service.sd.InputStream = FakeStream

    def tearDown(self) -> None:
        asr_service.cancel_current(silent=True)
        asr_service.STATE.shutdown_event.set()
        asr_service.emit = self._old_emit
        asr_service.onnx_asr = self._old_onnx_asr
        asr_service.sd.InputStream = self._old_stream

    def snapshot_events(self) -> list[dict]:
        with self.events_lock:
            return list(self.events)

    def event_names(self) -> list[str]:
        return [e["event"] for e in self.snapshot_events() if e["event"] != "audio_level"]

    def wait_for_event(self, name: str, timeout_sec: float = 5.0, predicate: Callable[[dict], bool] | None = None) -> dict:
        deadline = time.monotonic() + timeout_sec
        while True:
            for item in self.snapshot_events():
                if item["event"] == name and (predicate is None or predicate(item)):
                    return item
            if time.monotonic() > deadline:
                self.fail(f"event '{name}' was not emitted, got {self.snapshot_events()}")
            time.sleep(0.01)

    def test_init_emits_gigaam_v4_ready_and_preloads_model(self) -> None:
        asr_service.handle_command({"command": "init"})

        ready = self.wait_for_event("ready")
        self.assertEqual(ready["model"], "gigaam-v4-e2e-rnnt")
        self.assertEqual(ready["quantization"], "int8")
        self.assertIn("providers", ready)
        self.assertIn("device", ready)

        loading = self.wait_for_event("model_loading")
        self.assertEqual(loading["model"], "gigaam-v4-e2e-rnnt")
        self.assertIn("stage", loading)

        loaded = self.wait_for_event("model_loaded")
        self.assertEqual(loaded["model"], "gigaam-v4-e2e-rnnt")
        self.assertEqual(loaded["quantization"], "int8")
        self.assertIsInstance(loaded["load_ms"], int)
        self.assertIs(asr_service.STATE.model, self.fake_model)
        self.assertEqual(self.load_model_calls[0]["model"], "gigaam-v4-e2e-rnnt")
        self.assertEqual(self.load_model_calls[0]["quantization"], "int8")
        self.assertNotIn("error", self.event_names())

    def test_first_launch_reports_model_download_instead_of_loading(self) -> None:
        with tempfile.TemporaryDirectory() as empty_cache, patch("huggingface_hub.constants.HF_HUB_CACHE", empty_cache):
            asr_service.handle_command({"command": "init"})
            loading = self.wait_for_event("model_loading")
            self.wait_for_event("model_loaded")

        self.assertEqual(loading["stage"], "downloading")

    def test_set_config_updates_runtime_and_reloads_model_on_variant_or_quant_change(self) -> None:
        asr_service.handle_command({"command": "init"})
        self.wait_for_event("model_loaded")
        self.load_model_calls.clear()

        asr_service.handle_command(
            {
                "command": "set_config",
                "config": {
                    "language_mode": "ru",
                    "popup_timeout_sec": 22,
                    "model_keepalive_min": 12,
                    "model_variant": "gigaam-v4-e2e-ctc",
                    "quantization": "fp32",
                    "input_device": "Studio Mic",
                    "clean_fillers": False,
                },
            }
        )

        self.assertEqual(asr_service.STATE.config.popup_timeout_sec, 22)
        self.assertEqual(asr_service.STATE.config.model_keepalive_min, 12)
        self.assertEqual(asr_service.STATE.config.model_variant, "gigaam-v4-e2e-ctc")
        self.assertEqual(asr_service.STATE.config.quantization, "fp32")
        self.assertEqual(asr_service.STATE.config.input_device, "Studio Mic")
        self.assertFalse(asr_service.STATE.config.clean_fillers)

        loaded = self.wait_for_event("model_loaded", predicate=lambda e: e.get("model") == "gigaam-v4-e2e-ctc")
        self.assertEqual(loaded["quantization"], "fp32")
        self.assertEqual(self.load_model_calls[-1]["model"], "gigaam-v4-e2e-ctc")
        # fp32 передаётся в onnx-asr как quantization=None.
        self.assertIsNone(self.load_model_calls[-1]["quantization"])

    def test_single_flight_model_load_avoids_duplicate_loads_and_events(self) -> None:
        started_load = threading.Event()
        release_load = threading.Event()
        load_count = 0

        def slow_load(model: str, **kwargs):
            nonlocal load_count
            load_count += 1
            started_load.set()
            release_load.wait(timeout=3.0)
            return self.fake_model

        asr_service.onnx_asr.load_model = slow_load

        asr_service.handle_command({"command": "init"})
        self.assertTrue(started_load.wait(timeout=2.0))

        # Запись стартует, пока модель ещё грузится из init — повторной загрузки быть не должно.
        asr_service.handle_command({"command": "start_recording", "session_id": 1})
        self.wait_for_event("recording_started")

        release_load.set()
        self.wait_for_event("model_loaded")

        self.assertEqual(load_count, 1)
        loading_events = [e for e in self.snapshot_events() if e["event"] == "model_loading"]
        self.assertEqual(len(loading_events), 1)

    def test_unknown_command_emits_error(self) -> None:
        asr_service.handle_command({"command": "unknown"})
        self.assertTrue(any(e["event"] == "error" for e in self.snapshot_events()))

    def test_rms_to_level_normalization(self) -> None:
        self.assertEqual(asr_service.rms_to_level(0.0), 0.0)
        self.assertAlmostEqual(asr_service.rms_to_level(0.01), 0.3, places=3)
        self.assertEqual(asr_service.rms_to_level(0.5), 1.0)

    def test_short_dictation_passes_float32_numpy_directly_and_emits_metrics(self) -> None:
        asr_service.STATE.model = self.fake_model
        audio = speech_with_pauses(total_sec=4.0, pause_every_sec=1.0, pause_sec=0.2)

        asr_service.transcribe_worker([audio], threading.Event(), session_id=7)

        self.assertEqual(self.fake_model.chunk_durations, [4.0])
        self.assertEqual(len(self.load_vad_calls), 0)
        final = self.wait_for_event("final_transcript")
        self.assertEqual(final["session_id"], 7)
        self.assertEqual(final["text"], "chunk1")

        metrics = self.wait_for_event("metrics")
        self.assertEqual(metrics["session_id"], 7)
        self.assertAlmostEqual(metrics["audio_sec"], 4.0, places=2)
        self.assertIn("rtf", metrics)
        self.assertIn("latency_ms", metrics)

    def test_long_dictation_uses_gigaam_vad_for_segmentation(self) -> None:
        asr_service.STATE.model = self.fake_model
        self.fake_vad.segments = [(0.5, 14.5), (16.0, 29.0), (31.0, 44.0)]
        audio = speech_with_pauses(total_sec=45.0, pause_every_sec=15.0, pause_sec=1.0)

        asr_service.transcribe_worker([audio], threading.Event(), session_id=12)

        self.assertEqual(len(self.load_vad_calls), 1)
        self.assertEqual(self.load_vad_calls[0]["model"], "gigaam-vad")
        self.assertEqual(self.fake_vad.calls, 1)
        self.assertEqual(self.fake_model.chunk_durations, [14.0, 13.0, 13.0])
        final = self.wait_for_event("final_transcript")
        self.assertEqual(final["session_id"], 12)
        self.assertEqual(final["text"], "chunk1 chunk2 chunk3")
        self.assertNotIn("error", self.event_names())

    def test_long_dictation_falls_back_to_split_audio_when_vad_unavailable(self) -> None:
        asr_service.STATE.model = self.fake_model
        asr_service.onnx_asr.load_vad = lambda *_a, **_kw: (_ for _ in ()).throw(RuntimeError("vad offline"))
        audio = speech_with_pauses(total_sec=70.0, pause_every_sec=7.0, pause_sec=0.5)
        frames = [audio[i : i + 512] for i in range(0, len(audio), 512)]

        asr_service.transcribe_worker(frames, threading.Event(), session_id=15)

        final = self.wait_for_event("final_transcript")
        self.assertEqual(final["session_id"], 15)
        self.assertEqual(final["text"], " ".join(f"chunk{i + 1}" for i in range(len(self.fake_model.chunk_durations))))
        self.assertGreater(len(self.fake_model.chunk_durations), 1)
        self.assertTrue(all(d <= MODEL_LIMIT_SEC for d in self.fake_model.chunk_durations))
        self.assertAlmostEqual(sum(self.fake_model.chunk_durations), 70.0, places=2)
        self.assertNotIn("error", self.event_names())

    def test_chunks_are_cut_on_quietest_moment(self) -> None:
        audio = speech_with_pauses(total_sec=30.0, pause_every_sec=18.0, pause_sec=1.0)

        chunks = asr_service.split_audio(audio, SR)

        self.assertEqual(len(chunks), 2)
        # Разрез попадает внутрь паузы 18.0–19.0 с, а не в середину слова.
        self.assertTrue(18.0 * SR <= len(chunks[0]) <= 19.0 * SR, len(chunks[0]) / SR)

    def test_recording_slightly_longer_than_chunk_keeps_tail_in_previous_chunk(self) -> None:
        audio = speech_with_pauses(total_sec=20.3, pause_every_sec=19.95, pause_sec=0.1)

        chunks = asr_service.split_audio(audio, SR)

        self.assertEqual([len(c) for c in chunks], [len(audio)])

    def test_final_transcript_filler_cleanup_and_toggle(self) -> None:
        asr_service.STATE.model = self.fake_model
        raw_text = (
            "У меня тут где-то есть мой проект, а-а, нужно его доработать, чтобы убирались всякие м-м ну и "
            "другие слова-паразиты, типа там всё остальное. Ну, то есть а-а, он текст считывает, "
            "а копирует уже чистый текст. Э-э, вот."
        )
        self.fake_model.text = raw_text

        asr_service.transcribe_worker([speech_with_pauses(3.0, 1.0, 0.1)], threading.Event(), session_id=1)
        self.assertEqual(
            [e["text"] for e in self.snapshot_events() if e["event"] == "final_transcript"],
            [
                "У меня тут где-то есть мой проект, нужно его доработать, чтобы убирались всякие и "
                "другие слова-паразиты, там всё остальное. То есть он текст считывает, "
                "а копирует уже чистый текст."
            ],
        )

        # Выключаем очистку паразитов — исходный текст должен сохраниться без изменений.
        asr_service.handle_command({"command": "set_config", "config": {"clean_fillers": False}})
        asr_service.transcribe_worker([speech_with_pauses(3.0, 1.0, 0.1)], threading.Event(), session_id=2)
        finals = [e for e in self.snapshot_events() if e["event"] == "final_transcript"]
        self.assertEqual(finals[-1]["text"], raw_text)

    def test_clean_transcript_business_cases_ru_and_en(self) -> None:
        cases = {
            "Ммм, поехали дальше.": "Поехали дальше.",
            "Э-э, привет. Эм, как дела?": "Привет. Как дела?",
            "Сделаем так, короче.": "Сделаем так.",
            "Это как бы понятно, да?": "Это понятно, да?",
            "Я пошёл, а он остался у дома в 5 м от входа.": "Я пошёл, а он остался у дома в 5 м от входа.",
            "Нужно вотировать и типизировать блинчики.": "Нужно вотировать и типизировать блинчики.",
            "Скажи как. Бы ты решил?": "Скажи как. Бы ты решил?",
            "Ну, э-э, м-м.": "",
            # Английские заминки не ломают обычные слова.
            "Um, hello there! Uh, how are you?": "Hello there! How are you?",
            "Let's deploy, umm, erm, right now, uhh.": "Let's deploy, right now.",
            "Keep the umbrella and sum intact.": "Keep the umbrella and sum intact.",
            "": "",
        }
        for raw, expected in cases.items():
            with self.subTest(raw=raw):
                self.assertEqual(asr_service.clean_transcript(raw), expected)

    def test_cancel_while_model_is_busy_drops_result_with_session_id(self) -> None:
        asr_service.STATE.model = self.fake_model
        cancel_event = threading.Event()
        self.fake_model.on_recognize = cancel_event.set

        asr_service.transcribe_worker([speech_with_pauses(3.0, 1.0, 0.1)], cancel_event, session_id=9)

        self.assertEqual(self.event_names(), ["job_cancelled"])
        self.assertEqual(self.snapshot_events()[0]["session_id"], 9)

    def test_session_id_isolation_cancelling_old_session_does_not_affect_new_session(self) -> None:
        asr_service.STATE.model = self.fake_model
        session1_in_model = threading.Event()
        release_session1 = threading.Event()
        call_index = 0

        def recognize_stub(waveform: np.ndarray, *, sample_rate: int = SR, **_kwargs) -> str:
            nonlocal call_index
            call_index += 1
            if call_index == 1:
                session1_in_model.set()
                release_session1.wait(timeout=3.0)
                return "stale session text"
            return "fresh session text"

        self.fake_model.recognize = recognize_stub

        asr_service.handle_command({"command": "start_recording", "session_id": 10})
        asr_service.STATE.recording_started_at = time.monotonic() - 1.0
        asr_service.STATE.frames = [speech_with_pauses(1.0, 0.5, 0.1)]
        asr_service.handle_command({"command": "stop_and_transcribe", "session_id": 10})
        self.assertTrue(session1_in_model.wait(timeout=2.0))

        # Начинается новая сессия 11; старая сессия 10 тихо отменяется и не должна выдать final_transcript.
        asr_service.handle_command({"command": "start_recording", "session_id": 11})
        asr_service.STATE.recording_started_at = time.monotonic() - 1.0
        asr_service.STATE.frames = [speech_with_pauses(1.0, 0.5, 0.1)]

        # Запоздалый cancel/stop для сессии 10 не должен затронуть активную запись сессии 11.
        asr_service.handle_command({"command": "cancel_current", "session_id": 10})
        asr_service.handle_command({"command": "stop_and_transcribe", "session_id": 10})
        self.assertTrue(asr_service.STATE.recording)

        release_session1.set()
        asr_service.handle_command({"command": "stop_and_transcribe", "session_id": 11})

        final = self.wait_for_event("final_transcript")
        self.assertEqual(final["session_id"], 11)
        self.assertEqual(final["text"], "fresh session text")
        finals = [e for e in self.snapshot_events() if e["event"] == "final_transcript"]
        self.assertEqual(len(finals), 1)

    def test_audio_level_emits_rms_and_five_bands_with_session_id(self) -> None:
        asr_service.STATE.model = self.fake_model
        asr_service.handle_command({"command": "start_recording", "session_id": 42})
        self.wait_for_event("recording_started")

        t = np.arange(512, dtype=np.float32) / SR
        tone = (0.2 * np.sin(2.0 * np.pi * 440.0 * t) + 0.15 * np.sin(2.0 * np.pi * 2000.0 * t)).astype(np.float32)
        asr_service.audio_callback(tone.reshape(-1, 1), 512, None, None)

        level_event = self.wait_for_event("audio_level", predicate=lambda e: e.get("level", 0.0) > 0.0)
        self.assertEqual(level_event["session_id"], 42)
        self.assertGreater(level_event["level"], 0.0)
        self.assertLessEqual(level_event["level"], 1.0)
        self.assertEqual(len(level_event["bands"]), 5)
        self.assertTrue(all(0.0 <= b <= 1.0 for b in level_event["bands"]))
        self.assertGreater(max(level_event["bands"]), 0.0)

    def test_live_transcript_shows_text_while_speaking_and_final_covers_whole_recording(self) -> None:
        asr_service.STATE.model = self.fake_model
        self.fake_model.text = "Ну, привет"
        asr_service.handle_command({"command": "set_config", "config": {"live_transcript": True}})
        with patch.object(asr_service, "LIVE_INTERVAL_SEC", 0.02):
            asr_service.handle_command({"command": "start_recording", "session_id": 50})
            speech = speech_with_pauses(50.0, 5.0, 0.4)
            asr_service.audio_callback(speech[: 3 * SR].reshape(-1, 1), 3 * SR, None, None)
            partial = self.wait_for_event("partial_transcript")
            self.assertEqual((partial["session_id"], partial["text"]), (50, "Привет"))

            # Речь длиннее одного прохода модели: законченные куски второй раз не распознаются.
            asr_service.audio_callback(speech[3 * SR :].reshape(-1, 1), 47 * SR, None, None)
            self.wait_for_event("partial_transcript", predicate=lambda e: e["text"] == "Привет привет привет")
            self.fake_model.chunk_durations.clear()
            deadline = time.monotonic() + 2.0
            while len(self.fake_model.chunk_durations) < 2 and time.monotonic() < deadline:
                time.sleep(0.01)
            self.assertGreaterEqual(len(self.fake_model.chunk_durations), 2)
            self.assertLess(max(self.fake_model.chunk_durations), 20.0)

            asr_service.handle_command({"command": "stop_and_transcribe", "session_id": 50})
            final = self.wait_for_event("final_transcript")
        self.assertEqual(final["text"], "Привет привет привет привет")
        self.assertNotIn("error", self.event_names())

    def test_live_transcript_is_off_by_default_and_silent_after_cancel(self) -> None:
        asr_service.STATE.model = self.fake_model
        with patch.object(asr_service, "LIVE_INTERVAL_SEC", 0.02):
            asr_service.handle_command({"command": "start_recording", "session_id": 51})
            asr_service.audio_callback(speech_with_pauses(1.0, 0.5, 0.1).reshape(-1, 1), SR, None, None)
            time.sleep(0.1)
            asr_service.handle_command({"command": "cancel_current", "session_id": 51})
            self.assertNotIn("partial_transcript", self.event_names())

            asr_service.handle_command({"command": "set_config", "config": {"live_transcript": True}})
            in_model = threading.Event()
            release_model = threading.Event()

            def cancelled_while_recognizing() -> None:
                in_model.set()
                release_model.wait(timeout=3.0)

            self.fake_model.on_recognize = cancelled_while_recognizing
            asr_service.handle_command({"command": "start_recording", "session_id": 52})
            asr_service.audio_callback(speech_with_pauses(1.0, 0.5, 0.1).reshape(-1, 1), SR, None, None)
            self.assertTrue(in_model.wait(timeout=2.0))
            asr_service.handle_command({"command": "cancel_current", "session_id": 52})
            release_model.set()
            time.sleep(0.1)
        self.assertNotIn("partial_transcript", self.event_names())

    def test_packaged_models_load_from_their_folder_with_limited_threads(self) -> None:
        packaged = {"SBER_WHISPER_MODELS_DIR": "/usr/share/sber-whisper/models", "SBER_WHISPER_THREADS": "2"}
        with patch.dict(asr_service.os.environ, packaged):
            asr_service.handle_command({"command": "init"})
            self.wait_for_event("model_loaded")
            asr_service.load_vad_if_needed()

        self.assertEqual(self.wait_for_event("model_loading")["stage"], "loading")
        models = Path("/usr/share/sber-whisper/models")
        self.assertEqual(self.load_model_calls[0]["path"], models / "gigaam-v4-e2e-rnnt")
        self.assertEqual(self.load_model_calls[0]["sess_options"].intra_op_num_threads, 2)
        self.assertEqual(self.load_vad_calls[0]["path"], models / "gigaam-vad")

    def test_list_devices_filters_inputs_and_marks_default(self) -> None:
        fake_devices = [
            {"name": "Built-in Mic", "max_input_channels": 2, "hostapi": 0},
            {"name": "Speakers", "max_input_channels": 0, "hostapi": 0},
            {"name": "USB Headset", "max_input_channels": 1, "hostapi": 0},
            {"name": "USB Headset", "max_input_channels": 1, "hostapi": 1},
        ]
        with patch.object(asr_service.sd, "query_devices", return_value=fake_devices), patch.object(
            asr_service.sd.default, "device", (2, 1)
        ):
            asr_service.handle_command({"command": "list_devices"})

        evt = self.wait_for_event("devices_list")
        devices = evt["devices"]
        self.assertEqual([d["name"] for d in devices], ["Built-in Mic", "USB Headset"])
        self.assertEqual([d["is_default"] for d in devices], [False, True])
        self.assertTrue(all(isinstance(d["id"], str) and d["id"] for d in devices))

    def test_selected_input_device_falls_back_to_default_on_open_error(self) -> None:
        asr_service.STATE.model = self.fake_model
        attempted_devices: list = []

        class FallbackStream(FakeStream):
            def __init__(self, **kwargs) -> None:
                attempted_devices.append(kwargs.get("device"))
                if kwargs.get("device") == "Disconnected Bluetooth":
                    raise RuntimeError("PortAudioError: Invalid device")
                super().__init__(**kwargs)

        asr_service.sd.InputStream = FallbackStream
        asr_service.handle_command({"command": "set_config", "config": {"input_device": "Disconnected Bluetooth"}})
        asr_service.handle_command({"command": "start_recording", "session_id": 5})

        started = self.wait_for_event("recording_started")
        self.assertEqual(started["session_id"], 5)
        self.assertEqual(attempted_devices, ["Disconnected Bluetooth", "Disconnected Bluetooth", None])
        self.assertNotIn("error", self.event_names())

    def test_dictation_failures_carry_codes_for_localized_messages(self) -> None:
        asr_service.STATE.model = self.fake_model

        def denied_stream(**_kwargs):
            raise RuntimeError("Error opening InputStream: Internal PortAudio error [PaErrorCode -9986]")

        with patch.object(asr_service.sd, "InputStream", denied_stream):
            asr_service.handle_command({"command": "start_recording", "session_id": 1})
        self.assertEqual(self.wait_for_event("error")["code"], "microphone")

        with asr_service.STATE.audio_lock:
            asr_service.STATE.recording = True
            asr_service.STATE.active_recording_session_id = 2
        self.events.clear()
        asr_service.handle_command({"command": "stop_and_transcribe", "session_id": 2})
        self.assertEqual(self.wait_for_event("error")["code"], "no_audio")

        def broken_model(*_args, **_kwargs):
            raise RuntimeError("[ONNXRuntimeError] : 1 : FAIL : Non-zero status code returned")

        self.events.clear()
        with patch.object(self.fake_model, "recognize", broken_model):
            asr_service.transcribe_worker([np.full(SR, 0.2, dtype=np.float32)], threading.Event(), session_id=3)
        self.assertEqual(self.wait_for_event("error")["code"], "transcription")

        def offline_download(*_args, **_kwargs):
            raise ConnectionError("Cannot reach https://huggingface.co")

        self.events.clear()
        asr_service.STATE.model = None
        with patch.object(asr_service.onnx_asr, "load_model", offline_download):
            asr_service.transcribe_worker([np.full(SR, 0.2, dtype=np.float32)], threading.Event(), session_id=4)
        self.assertEqual(self.wait_for_event("error")["code"], "model")

    def test_start_recording_device_override_takes_precedence(self) -> None:
        asr_service.STATE.model = self.fake_model
        attempted_devices: list = []

        class RecordingStream(FakeStream):
            def __init__(self, **kwargs) -> None:
                attempted_devices.append(kwargs.get("device"))
                super().__init__(**kwargs)

        asr_service.sd.InputStream = RecordingStream
        asr_service.handle_command({"command": "set_config", "config": {"input_device": "Config Mic"}})
        asr_service.handle_command({"command": "start_recording", "session_id": 6, "device": "Override Mic"})

        self.wait_for_event("recording_started")
        self.assertEqual(attempted_devices, ["Override Mic"])

    def test_idle_unload_never_unloads_during_active_inference(self) -> None:
        asr_service.STATE.model = self.fake_model
        asr_service.STATE.config.model_keepalive_min = 1
        in_inference = threading.Event()
        release_inference = threading.Event()

        def blocking_recognize(waveform: np.ndarray, *, sample_rate: int = SR, **_kwargs) -> str:
            in_inference.set()
            release_inference.wait(timeout=3.0)
            return "safe result"

        self.fake_model.recognize = blocking_recognize

        worker = threading.Thread(
            target=asr_service.transcribe_worker,
            args=([speech_with_pauses(2.0, 1.0, 0.1)], threading.Event(), 21),
            daemon=True,
        )
        worker.start()
        self.assertTrue(in_inference.wait(timeout=2.0))

        # Даже если модель выглядит просроченной, выгрузка не должна сработать во время активного инференса.
        asr_service.STATE.model_last_used_at = time.monotonic() - 3600
        asr_service.unload_model_if_idle(time.monotonic())
        self.assertIs(asr_service.STATE.model, self.fake_model)

        release_inference.set()
        worker.join(timeout=3.0)
        final = self.wait_for_event("final_transcript")
        self.assertEqual(final["text"], "safe result")

    def test_idle_timeout_unloads_model_and_vad_and_reloads_on_next_dictation(self) -> None:
        asr_service.STATE.model = self.fake_model
        asr_service.STATE.vad = self.fake_vad
        asr_service.STATE.model_last_used_at = time.monotonic() - 60 * 60

        asr_service.unload_model_if_idle(time.monotonic())
        self.assertIsNone(asr_service.STATE.model)
        self.assertIsNone(asr_service.STATE.vad)
        self.assertIn("model_unloaded", self.event_names())

        asr_service.handle_command({"command": "start_recording", "session_id": 30})
        self.wait_for_event("model_loaded")
        asr_service.STATE.recording_started_at = time.monotonic() - 1.0
        asr_service.STATE.frames = [speech_with_pauses(2.0, 1.0, 0.1)]
        asr_service.handle_command({"command": "stop_and_transcribe", "session_id": 30})
        final = self.wait_for_event("final_transcript")
        self.assertEqual(final["session_id"], 30)
        self.assertEqual(self.fake_model.chunk_durations, [2.0])

    def test_cuda_load_failure_falls_back_to_cpu_provider(self) -> None:
        attempted_providers: list[list[str]] = []

        def flaky_load(model: str, **kwargs):
            providers = list(kwargs.get("providers") or [])
            attempted_providers.append(providers)
            if "CUDAExecutionProvider" in providers:
                raise RuntimeError("CUDA driver unavailable")
            return self.fake_model

        asr_service.onnx_asr.load_model = flaky_load
        asr_service.handle_command({"command": "set_config", "config": {"quantization": "fp16"}})
        with patch.object(asr_service.sys, "platform", "linux"), patch.object(
            asr_service.ort, "get_available_providers", return_value=["CUDAExecutionProvider", "CPUExecutionProvider"]
        ):
            asr_service.load_model_if_needed()

        self.assertEqual(
            attempted_providers,
            [["CUDAExecutionProvider", "CPUExecutionProvider"], ["CPUExecutionProvider"]],
        )
        self.assertEqual(asr_service.STATE.model_device, "cpu")
        loaded = self.wait_for_event("model_loaded")
        self.assertEqual(loaded["device"], "cpu")

    def test_background_model_load_failure_emits_model_load_failed(self) -> None:
        def failing_load(_model: str, **_kwargs):
            raise RuntimeError("offline hub failure")

        asr_service.onnx_asr.load_model = failing_load
        asr_service.preload_model_in_background()

        failed = self.wait_for_event("model_load_failed")
        self.assertIn("offline hub failure", failed["message"])
        self.assertFalse(asr_service.STATE.model_loading)


if __name__ == "__main__":
    unittest.main()
