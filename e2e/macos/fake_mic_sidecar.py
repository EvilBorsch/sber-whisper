"""Настоящая служба распознавания, у которой вместо микрофона WAV-файл из E2E_SPEECH_WAV."""

import os
import sys
import threading
import time
import wave
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "python"))
import asr_service  # noqa: E402


class WavInputStream:
    def __init__(self, *, samplerate, blocksize, callback, **_kwargs):
        with wave.open(os.environ["E2E_SPEECH_WAV"]) as source:
            assert source.getframerate() == samplerate
            pcm = np.frombuffer(source.readframes(source.getnframes()), dtype=np.int16)
        self.samples = pcm.astype(np.float32) / 32768
        self.period = blocksize / samplerate
        self.blocksize = blocksize
        self.callback = callback
        self.stopped = threading.Event()

    def start(self):
        threading.Thread(target=self._feed, daemon=True).start()

    def _feed(self):
        position = 0
        while not self.stopped.is_set():
            block = np.zeros(self.blocksize, dtype=np.float32)
            chunk = self.samples[position : position + self.blocksize]
            block[: len(chunk)] = chunk
            self.callback(block.reshape(-1, 1), self.blocksize, None, None)
            position += self.blocksize
            time.sleep(self.period)

    def stop(self):
        self.stopped.set()

    close = stop


asr_service.sd.InputStream = WavInputStream
raise SystemExit(asr_service.run())
