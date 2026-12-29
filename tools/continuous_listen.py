"""Local voice segmentation -> DeepSeek ASR -> Auralis's UTF-8 stdin."""
from __future__ import annotations

import argparse
import audioop
from collections import deque
from dataclasses import dataclass
import http.client
import io
import json
import math
import os
from pathlib import Path
import queue
import re
import struct
import subprocess
import sys
import threading
import time
from typing import Optional
import unicodedata
from urllib.parse import urlsplit
import wave

ROOT = Path(os.environ.get('AURALIS_ROOT') or Path(__file__).resolve().parents[1])
RUNTIME = Path(
    os.environ.get('AURALIS_RUNTIME_DIR')
    or (ROOT / 'runtime' / 'auralis-0.2.0-windows-x64')
)
ENGINE = Path(os.environ.get('AURALIS_ENGINE') or (RUNTIME / 'auralis.exe'))
LISTENER_LOG = Path(
    os.environ.get('AURALIS_LISTENER_LOG')
    or (RUNTIME / 'continuous.listener.log')
)
STATUS_FILE = Path(
    os.environ.get('AURALIS_STATUS_FILE')
    or (RUNTIME / 'continuous.status.json')
)
STOP = RUNTIME / 'continuous.stop'

ASR_URL = 'https://api.deepseek.com/v1/tools/asr'
ASR_TIMEOUT_SECONDS = 40.0
ASR_BOUNDARY = 'auralis-local-audio-47dc'
FATAL_ASR_STATUSES = frozenset({401, 402, 403, 404})
STOP_PHRASES = frozenset({'停止监听', '关闭监听', '退出监听'})
STOP_PUNCTUATION = ' 　。，、！？!?,.;；:：'


def log(message):
    print(time.strftime('%H:%M:%S'), message, flush=True)


def now_iso():
    offset = time.strftime('%z') or '+0000'
    if len(offset) == 5:
        offset = offset[:3] + ':' + offset[3:]
    return time.strftime('%Y-%m-%dT%H:%M:%S', time.localtime()) + (
        f'.{int((time.time() % 1) * 1000):03d}{offset}'
    )


_STATUS_LOCK = threading.Lock()
_STATUS = {}


def write_status(**updates):
    """Publish a small, secret-free snapshot for the desktop console."""
    with _STATUS_LOCK:
        _STATUS.update(updates)
        if 'last_event' in updates:
            _STATUS['last_event_at'] = now_iso()
        _STATUS.setdefault('last_event_at', now_iso())
        try:
            RUNTIME.mkdir(parents=True, exist_ok=True)
            temp = STATUS_FILE.with_suffix('.tmp')
            temp.write_text(
                json.dumps(_STATUS, ensure_ascii=False, indent=2),
                encoding='utf-8',
            )
            temp.replace(STATUS_FILE)
        except OSError:
            # The console is an observer; failing to write its snapshot must
            # never stop the microphone or the agent.
            pass


def read_env_key(path):
    if not path.is_file():
        return None
    for line in path.read_text(encoding='utf-8-sig').splitlines():
        name, separator, value = line.partition('=')
        if separator and name.strip() == 'DEEPSEEK_API_KEY':
            return value.strip().strip('"\'') or None
    return None


def key():
    # Prefer an explicit process environment value, then local runtime .env files.
    value = os.environ.get('DEEPSEEK_API_KEY', '').strip()
    if value:
        return value
    for path in (RUNTIME / '.env', ROOT / '.env'):
        value = read_env_key(path)
        if value:
            return value
    raise RuntimeError('Missing DEEPSEEK_API_KEY in the environment or .env')


@dataclass(frozen=True)
class Utterance:
    """One bounded speech segment plus metadata that is safe to log."""

    pcm: bytes
    captured_at: float
    ended_at: float
    reason: str
    speech_ms: float = 0.0
    voiced_blocks: int = 0
    last_voiced_at: float = 0.0
    sample_rate: int = 24000

    @property
    def segmented_at(self):
        return self.ended_at

    @property
    def duration_ms(self):
        return len(self.pcm) * 1000.0 / (self.sample_rate * 2)

    @property
    def capture_to_segment_ms(self):
        return max(0.0, (self.ended_at - self.captured_at) * 1000.0)

    @property
    def speech_end_to_segment_ms(self):
        return max(0.0, (self.ended_at - self.last_voiced_at) * 1000.0)


class AdaptiveSegmenter:
    """Segment speech using a room-noise floor and a short trailing endpoint."""

    NOISE_FLOOR_ALPHA = 0.03
    NOISE_FLOOR_LIMIT = 3.0
    NOISE_THRESHOLD_MULTIPLIER = 1.6
    STEADY_NOISE_CV_LIMIT = 0.12
    STEADY_NOISE_RANGE_LIMIT = 0.30

    def __init__(
        self,
        threshold=400,
        *,
        endpoint_ms=600,
        pre_roll_ms=300,
        minimum_speech_ms=240,
        max_utterance_ms=20000,
        steady_noise_ms=1800,
        sample_rate=24000,
        on_speech_start=None,
        on_speech_end=None,
    ):
        if threshold <= 0:
            raise ValueError('threshold must be positive')
        if endpoint_ms <= 0:
            raise ValueError('endpoint_ms must be positive')
        if pre_roll_ms < 0:
            raise ValueError('pre_roll_ms cannot be negative')
        if minimum_speech_ms <= 0:
            raise ValueError('minimum_speech_ms must be positive')
        if max_utterance_ms <= 0:
            raise ValueError('max_utterance_ms must be positive')
        if steady_noise_ms <= 0:
            raise ValueError('steady_noise_ms must be positive')
        if sample_rate <= 0:
            raise ValueError('sample_rate must be positive')

        self.minimum_threshold = float(threshold)
        self.endpoint_ms = float(endpoint_ms)
        self.pre_roll_ms = float(pre_roll_ms)
        self.minimum_speech_ms = float(minimum_speech_ms)
        self.max_utterance_ms = float(max_utterance_ms)
        self.steady_noise_ms = float(steady_noise_ms)
        self.sample_rate = int(sample_rate)

        self._pre_roll_samples = int(round(self.sample_rate * self.pre_roll_ms / 1000))
        self._endpoint_samples = int(math.ceil(self.sample_rate * self.endpoint_ms / 1000))
        self._minimum_speech_samples = int(
            math.ceil(self.sample_rate * self.minimum_speech_ms / 1000)
        )
        self._max_utterance_samples = int(
            round(self.sample_rate * self.max_utterance_ms / 1000)
        )
        self._steady_noise_samples = int(
            math.ceil(self.sample_rate * self.steady_noise_ms / 1000)
        )

        self._noise_floor = 0.0
        self._threshold = self.minimum_threshold
        self._pre = deque()
        self._pre_samples = 0
        self._active = []
        self._active_samples = 0
        self._voiced_samples = 0
        self._voiced_blocks = 0
        self._quiet_samples = 0
        self._consecutive_voiced_samples = 0
        self._voiced_rms = []
        self._captured_at = 0.0
        self._last_voiced_at = 0.0

        self.steady_noise_drops = 0
        self.short_noise_drops = 0
        self.last_reason = 'silence'
        self.on_speech_start = on_speech_start
        self.on_speech_end = on_speech_end

    @property
    def threshold(self):
        return self._threshold

    @threshold.setter
    def threshold(self, value):
        value = float(value)
        if value <= 0:
            raise ValueError('threshold must be positive')
        self.minimum_threshold = value
        self._refresh_threshold()

    @property
    def noise_floor(self):
        return self._noise_floor

    def _refresh_threshold(self):
        self._threshold = max(
            self.minimum_threshold,
            self._noise_floor * self.NOISE_THRESHOLD_MULTIPLIER,
        )

    def _observe_quiet_noise(self, rms):
        limit = self.minimum_threshold * self.NOISE_FLOOR_LIMIT
        sample = min(max(float(rms), 0.0), limit)
        self._noise_floor += self.NOISE_FLOOR_ALPHA * (sample - self._noise_floor)
        self._noise_floor = min(max(self._noise_floor, 0.0), limit)
        self._refresh_threshold()

    def _remember_pre_roll(self, pcm, rms, captured_at):
        if self._pre_roll_samples == 0:
            return
        samples = len(pcm) // 2
        self._pre.append((pcm, rms, captured_at))
        self._pre_samples += samples
        while self._pre and self._pre_samples > self._pre_roll_samples:
            dropped, _, _ = self._pre.popleft()
            self._pre_samples -= len(dropped) // 2

    def _clear_pre_roll(self):
        self._pre.clear()
        self._pre_samples = 0

    def _start_active_from_pre_roll(self, captured_at):
        items = list(self._pre)
        if self.on_speech_start is not None:
            self.on_speech_start()
        self._active = items
        self._active_samples = self._pre_samples
        self._captured_at = items[0][2] if items else captured_at
        self._clear_pre_roll()
        self._voiced_samples = 0
        self._voiced_blocks = 0
        self._quiet_samples = 0
        self._consecutive_voiced_samples = 0
        self._voiced_rms = []
        self._last_voiced_at = captured_at

    def _clear_active(self):
        self._active = []
        self._active_samples = 0
        self._voiced_samples = 0
        self._voiced_blocks = 0
        self._quiet_samples = 0
        self._consecutive_voiced_samples = 0
        self._voiced_rms = []
        self._captured_at = 0.0
        self._last_voiced_at = 0.0

    def _is_steady_noise(self):
        # Short pauses are common within speech. Only an uninterrupted run
        # can be classified as steady background noise.
        if self._consecutive_voiced_samples < self._steady_noise_samples:
            return False
        if len(self._voiced_rms) < 8:
            return False
        mean = sum(self._voiced_rms) / len(self._voiced_rms)
        if mean <= 0:
            return True
        variance = sum((value - mean) ** 2 for value in self._voiced_rms) / len(
            self._voiced_rms
        )
        coefficient = math.sqrt(variance) / mean
        spread = (max(self._voiced_rms) - min(self._voiced_rms)) / mean
        return (
            coefficient <= self.STEADY_NOISE_CV_LIMIT
            and spread <= self.STEADY_NOISE_RANGE_LIMIT
        )

    def _absorb_steady_noise(self):
        if self.on_speech_end is not None:
            self.on_speech_end(False)
        mean = sum(self._voiced_rms) / len(self._voiced_rms)
        limit = self.minimum_threshold * self.NOISE_FLOOR_LIMIT
        self._noise_floor = min(max(self._noise_floor, mean), limit)
        self._refresh_threshold()
        self.steady_noise_drops += 1
        self.last_reason = 'steady-noise'
        self._clear_active()

    def _finish_active(self, reason, ended_at):
        pcm = b''.join(item[0] for item in self._active)
        max_bytes = self._max_utterance_samples * 2
        if len(pcm) > max_bytes:
            pcm = pcm[:max_bytes]
        voiced_samples = min(self._voiced_samples, len(pcm) // 2)
        speech_ms = voiced_samples * 1000.0 / self.sample_rate
        utterance = Utterance(
            pcm=pcm,
            captured_at=self._captured_at,
            ended_at=ended_at,
            reason=reason,
            speech_ms=speech_ms,
            voiced_blocks=self._voiced_blocks,
            last_voiced_at=self._last_voiced_at,
            sample_rate=self.sample_rate,
        )
        enough_speech = voiced_samples >= self._minimum_speech_samples
        if self.on_speech_end is not None:
            self.on_speech_end(bool(enough_speech))
        self._clear_active()
        if enough_speech:
            self.last_reason = reason
            return utterance
        self.short_noise_drops += 1
        self.last_reason = 'too-short'
        return None

    def feed(self, block, captured_at=None):
        pcm = bytes(block)
        if not pcm or len(pcm) % 2:
            raise ValueError('audio blocks must contain non-empty 16-bit PCM')
        timestamp = time.monotonic() if captured_at is None else float(captured_at)
        rms = audioop.rms(pcm, 2)
        samples = len(pcm) // 2

        if not self._active:
            if rms < self._threshold:
                self._observe_quiet_noise(rms)
                self._remember_pre_roll(pcm, rms, timestamp)
                return None
            self._start_active_from_pre_roll(timestamp)

        self._active.append((pcm, rms, timestamp))
        self._active_samples += samples
        if rms >= self._threshold:
            self._voiced_blocks += 1
            self._voiced_samples += samples
            self._consecutive_voiced_samples += samples
            self._quiet_samples = 0
            self._voiced_rms.append(rms)
            self._last_voiced_at = timestamp
        else:
            self._quiet_samples += samples
            self._consecutive_voiced_samples = 0

        if self._is_steady_noise():
            self._absorb_steady_noise()
            return None
        if self._quiet_samples >= self._endpoint_samples:
            return self._finish_active('endpoint', timestamp)
        if self._active_samples >= self._max_utterance_samples:
            return self._finish_active('max-utterance', timestamp)
        return None


class Segmenter:
    """Backward-compatible byte-returning wrapper around AdaptiveSegmenter."""

    def __init__(
        self,
        threshold=400,
        *,
        endpoint_ms=600,
        pre_roll_ms=300,
        minimum_speech_ms=240,
        max_utterance_ms=20000,
        steady_noise_ms=1800,
        sample_rate=24000,
        on_speech_start=None,
        on_speech_end=None,
    ):
        self.adaptive = AdaptiveSegmenter(
            threshold,
            endpoint_ms=endpoint_ms,
            pre_roll_ms=pre_roll_ms,
            minimum_speech_ms=minimum_speech_ms,
            max_utterance_ms=max_utterance_ms,
            steady_noise_ms=steady_noise_ms,
            sample_rate=sample_rate,
            on_speech_start=on_speech_start,
            on_speech_end=on_speech_end,
        )

    @property
    def threshold(self):
        return self.adaptive.threshold

    @threshold.setter
    def threshold(self, value):
        self.adaptive.threshold = value

    @property
    def noise_floor(self):
        return self.adaptive.noise_floor

    @property
    def steady_noise_drops(self):
        return self.adaptive.steady_noise_drops

    @property
    def short_noise_drops(self):
        return self.adaptive.short_noise_drops

    @property
    def last_reason(self):
        return self.adaptive.last_reason

    def feed(self, block, captured_at=None):
        utterance = self.adaptive.feed(block, captured_at=captured_at)
        return utterance.pcm if utterance is not None else None


class ASRError(RuntimeError):
    """A sanitized ASR failure suitable for metadata-only logging."""

    def __init__(self, message, status=None):
        self.status = status
        super().__init__(message)


@dataclass(frozen=True)
class _Task:
    sequence: int
    utterance: Utterance
    submitted_at: float


@dataclass(frozen=True)
class _PendingResult:
    sequence: int
    utterance: Utterance
    text: str
    error: Optional[Exception]
    error_type: Optional[str]
    status: Optional[int]
    submitted_at: float
    started_at: float
    finished_at: float


@dataclass(frozen=True)
class TranscriptionResult:
    sequence: int
    utterance: Utterance
    text: str
    error: Optional[Exception]
    error_type: Optional[str]
    status: Optional[int]
    submitted_at: float
    started_at: float
    finished_at: float
    delivered_at: float
    queue_wait_ms: float
    asr_ms: float
    delivery_delay_ms: float
    total_ms: float


class VoiceActivity:
    """Serialize recording, pending ASR and its busy notification together."""

    def __init__(self, notify):
        self._notify = notify
        self._lock = threading.Lock()
        self._recording = False
        self._pending = 0
        self._sent = False

    def _publish_locked(self):
        busy = self._recording or self._pending > 0
        if busy != self._sent:
            # Notify under the same lock as the state change. An older idle
            # notification can never be sent after a newer recording starts.
            self._notify(busy)
            self._sent = busy

    def speech_started(self):
        with self._lock:
            self._recording = True
            self._publish_locked()

    def speech_ended(self, accepted):
        with self._lock:
            self._recording = False
            if accepted:
                # Reserve before pipeline.submit(), including the gap between
                # the segmenter's callback and handing the utterance to ASR.
                self._pending += 1
            self._publish_locked()

    def transcription_finished(self):
        with self._lock:
            self._pending = max(0, self._pending - 1)
            self._publish_locked()


class TranscriptionPipeline:
    """Run bounded ASR work concurrently and deliver results in input order."""

    def __init__(
        self,
        transcribe,
        on_delivered,
        stop=None,
        *,
        workers=2,
        capacity=3,
        on_idle=None,
    ):
        if workers < 1:
            raise ValueError('workers must be at least 1')
        if capacity < 1:
            raise ValueError('capacity must be at least 1')
        if not callable(transcribe) or not callable(on_delivered):
            raise TypeError('transcribe and on_delivered must be callable')

        self._transcribe = transcribe
        self._on_delivered = on_delivered
        self._on_idle = on_idle
        self._stop = stop
        self.workers = int(workers)
        self.capacity = int(capacity)

        self._work = queue.Queue(maxsize=self.capacity)
        self._condition = threading.Condition()
        self._delivery_gate = threading.Lock()
        self._closed = False
        self._started = False
        self._next_sequence = 1
        self._next_delivery = 1
        self._in_flight = 0
        self._pending = {}
        self._threads = []
        self._delivery_thread = None
        self.delivered_count = 0
        self.dropped_count = 0
        self.callback_errors = 0

    @property
    def in_flight(self):
        with self._condition:
            return self._in_flight

    @property
    def queue_depth(self):
        return self.in_flight

    def _is_stopped(self):
        if self._closed:
            return True
        if self._stop is None:
            return False
        try:
            if hasattr(self._stop, 'is_set'):
                return bool(self._stop.is_set())
            return bool(self._stop())
        except Exception:
            return True

    def start(self):
        with self._condition:
            if self._closed:
                raise RuntimeError('transcription pipeline is closed')
            if self._started:
                return self
            self._started = True
            self._delivery_thread = threading.Thread(
                name='auralis-ordered-delivery',
                target=self._delivery_loop,
                daemon=True,
            )
            self._threads.append(self._delivery_thread)
            for index in range(self.workers):
                thread = threading.Thread(
                    name=f'auralis-asr-{index + 1}',
                    target=self._worker_loop,
                    daemon=True,
                )
                self._threads.append(thread)
            for thread in self._threads:
                thread.start()
        return self

    def submit(self, utterance):
        if not isinstance(utterance, Utterance):
            raise TypeError('submit expects an Utterance')
        if not self._started:
            try:
                self.start()
            except RuntimeError:
                return None
        with self._condition:
            if self._closed or self._is_stopped():
                return None
            if self._in_flight >= self.capacity:
                return None
            sequence = self._next_sequence
            self._next_sequence += 1
            self._in_flight += 1
            task = _Task(sequence, utterance, time.monotonic())
            try:
                self._work.put_nowait(task)
            except queue.Full:
                self._in_flight -= 1
                self._next_sequence -= 1
                return None
            return self._in_flight

    def _worker_loop(self):
        while True:
            if self._is_stopped():
                return
            try:
                task = self._work.get(timeout=0.05)
            except queue.Empty:
                continue

            if self._is_stopped():
                self._dropped(task.sequence)
                self._work.task_done()
                continue

            started_at = time.monotonic()
            text = ''
            error = None
            error_type = None
            status = None
            try:
                text = self._transcribe(task.utterance.pcm)
                if not isinstance(text, str):
                    raise TypeError('transcription callback must return str')
            except Exception as exc:
                error = exc
                error_type = type(exc).__name__
                status = getattr(exc, 'status', None)
            finished_at = time.monotonic()

            with self._condition:
                if self._closed or self._is_stopped():
                    self._dropped_locked(task.sequence)
                else:
                    self._pending[task.sequence] = _PendingResult(
                        sequence=task.sequence,
                        utterance=task.utterance,
                        text='' if error is not None else text.strip(),
                        error=error,
                        error_type=error_type,
                        status=status,
                        submitted_at=task.submitted_at,
                        started_at=started_at,
                        finished_at=finished_at,
                    )
                    self._condition.notify_all()
            self._work.task_done()

    def _dropped(self, sequence):
        with self._condition:
            self._dropped_locked(sequence)

    def _dropped_locked(self, sequence):
        if self._closed:
            return
        self.dropped_count += 1
        self._in_flight = max(0, self._in_flight - 1)
        if sequence == self._next_delivery:
            self._next_delivery += 1
        self._condition.notify_all()

    def _cancel_pending_locked(self):
        if self._pending:
            dropped = len(self._pending)
            self.dropped_count += dropped
            self._in_flight = max(0, self._in_flight - dropped)
            self._pending.clear()

    def _delivery_loop(self):
        while True:
            with self._condition:
                while True:
                    if self._closed or self._is_stopped():
                        self._cancel_pending_locked()
                        return
                    pending = self._pending.pop(self._next_delivery, None)
                    if pending is not None:
                        break
                    self._condition.wait(timeout=0.05)

            delivery_started = time.monotonic()
            asr_ms = max(0.0, (pending.finished_at - pending.started_at) * 1000.0)
            queue_wait_ms = max(
                0.0, (pending.started_at - pending.submitted_at) * 1000.0
            )
            delivery_delay_ms = max(
                0.0, (delivery_started - pending.finished_at) * 1000.0
            )
            total_ms = max(
                0.0, (delivery_started - pending.utterance.ended_at) * 1000.0
            )

            with self._delivery_gate:
                if self._closed or self._is_stopped():
                    with self._condition:
                        self.dropped_count += 1
                        self._in_flight = max(0, self._in_flight - 1)
                        self._condition.notify_all()
                    return
                result = TranscriptionResult(
                    sequence=pending.sequence,
                    utterance=pending.utterance,
                    text=pending.text,
                    error=pending.error,
                    error_type=pending.error_type,
                    status=pending.status,
                    submitted_at=pending.submitted_at,
                    started_at=pending.started_at,
                    finished_at=pending.finished_at,
                    delivered_at=delivery_started,
                    queue_wait_ms=queue_wait_ms,
                    asr_ms=asr_ms,
                    delivery_delay_ms=delivery_delay_ms,
                    total_ms=total_ms,
                )
                try:
                    self._on_delivered(result)
                except Exception:
                    self.callback_errors += 1

            with self._condition:
                self.delivered_count += 1
                went_idle = self._in_flight == 1
                self._in_flight = max(0, self._in_flight - 1)
                self._next_delivery += 1
                self._condition.notify_all()
            if went_idle and self._on_idle is not None:
                self._on_idle()

    def close(self, timeout=0.3):
        # A callback must signal stop and let another thread close. Returning
        # from close inside that callback cannot guarantee its side effects end.
        if threading.current_thread() is self._delivery_thread:
            raise RuntimeError('close cannot be called from the delivery callback')
        if self._stop is not None and hasattr(self._stop, 'set'):
            self._stop.set()
        with self._condition:
            if not self._closed:
                self._closed = True
                self._cancel_pending_locked()
                self._in_flight = 0
                self._condition.notify_all()
        # ASR network work never holds this lock. An already-started delivery,
        # however, must finish before close returns and the child is stopped.
        with self._delivery_gate:
            pass
        while True:
            try:
                self._work.get_nowait()
            except queue.Empty:
                break
            else:
                self._work.task_done()

        deadline = time.monotonic() + max(0.0, float(timeout))
        for thread in self._threads:
            if thread is threading.current_thread():
                continue
            remaining = max(0.0, deadline - time.monotonic())
            thread.join(timeout=remaining)


class ASRClient:
    """DeepSeek ASR over reusable, reconnectable HTTP connections."""

    _RETRYABLE = (
        http.client.RemoteDisconnected,
        http.client.BadStatusLine,
        http.client.IncompleteRead,
        ConnectionResetError,
        ConnectionAbortedError,
        BrokenPipeError,
    )

    def __init__(
        self,
        secret,
        *,
        url=ASR_URL,
        timeout=ASR_TIMEOUT_SECONDS,
        connection_factory=None,
        ssl_context=None,
    ):
        if not secret:
            raise ValueError('DeepSeek API key is required')
        parsed = urlsplit(url)
        if parsed.scheme != 'https' or not parsed.hostname:
            raise ValueError('ASR url must be an https URL')

        self._secret = secret
        self.host = parsed.hostname
        self.port = parsed.port or 443
        self.path = parsed.path or '/'
        if parsed.query:
            self.path += '?' + parsed.query
        self.timeout = float(timeout)
        self._connection_factory = connection_factory
        self._ssl_context = ssl_context
        self._local = threading.local()
        self._connections = set()
        self._connections_lock = threading.Lock()
        self._closed = False

    @staticmethod
    def build_multipart(pcm, rate):
        wav = io.BytesIO()
        with wave.open(wav, 'wb') as output:
            output.setnchannels(1)
            output.setsampwidth(2)
            output.setframerate(int(rate))
            output.writeframes(bytes(pcm))
        prefix = (
            f'--{ASR_BOUNDARY}\r\n'
            'Content-Disposition: form-data; name="file"; '
            'filename="speech.wav"\r\n'
            'Content-Type: audio/wav\r\n\r\n'
        ).encode('ascii')
        suffix = f'\r\n--{ASR_BOUNDARY}--\r\n'.encode('ascii')
        return prefix + wav.getvalue() + suffix

    def _safe_error(self, error):
        # Exception text from lower layers may contain request bytes or response
        # fragments. Keep only the stable exception class in diagnostics.
        return f'ASR connection failed ({type(error).__name__})'

    def _open_connection(self):
        with self._connections_lock:
            if self._closed:
                raise ASRError('ASR client is closed')
        if self._connection_factory is not None:
            connection = self._connection_factory(self.host, self.port, self.timeout)
        else:
            connection = http.client.HTTPSConnection(
                self.host,
                self.port,
                timeout=self.timeout,
                context=self._ssl_context,
            )
        with self._connections_lock:
            if self._closed:
                connection.close()
                raise ASRError('ASR client is closed')
            self._connections.add(connection)
        return connection

    def _ensure_open(self):
        with self._connections_lock:
            if self._closed:
                raise ASRError('ASR client is closed')

    def _get_connection(self):
        # Thread-local references outlive a close() performed by another
        # thread, so a cached connection must pass the same check as a new one.
        self._ensure_open()
        connection = getattr(self._local, 'connection', None)
        if connection is None:
            connection = self._open_connection()
            self._local.connection = connection
        return connection

    def _drop_connection(self, connection):
        if getattr(self._local, 'connection', None) is connection:
            self._local.connection = None
        if connection is not None:
            try:
                connection.close()
            except Exception:
                pass
        with self._connections_lock:
            self._connections.discard(connection)

    def transcribe(self, pcm, rate):
        body = self.build_multipart(pcm, rate)
        headers = {
            'Authorization': 'Bearer ' + self._secret,
            'Content-Type': f'multipart/form-data; boundary={ASR_BOUNDARY}',
            'Content-Length': str(len(body)),
            'Connection': 'keep-alive',
        }

        for attempt in range(2):
            connection = None
            try:
                connection = self._get_connection()
                # close() may have run while a connection was being obtained.
                self._ensure_open()
                connection.request('POST', self.path, body=body, headers=headers)
                response = connection.getresponse()
                status = int(response.status)
                raw = response.read()
                self._ensure_open()
                will_close = bool(getattr(response, 'will_close', False))
                if will_close:
                    self._drop_connection(connection)
                if status < 200 or status >= 300:
                    raise ASRError(f'ASR HTTP {status}', status=status)
                try:
                    payload = json.loads(raw.decode('utf-8'))
                except (UnicodeDecodeError, json.JSONDecodeError):
                    raise ASRError(
                        'Invalid JSON response from ASR', status=status
                    ) from None
                if not isinstance(payload, dict):
                    raise ASRError(
                        'Invalid JSON response from ASR', status=status
                    )
                text = payload.get('text', '')
                if text is None:
                    text = ''
                if not isinstance(text, str):
                    raise ASRError('ASR response text is invalid', status=status)
                return text.strip()
            except ASRError:
                raise
            except self._RETRYABLE as error:
                self._drop_connection(connection)
                self._ensure_open()
                if attempt == 0:
                    continue
                raise ASRError(self._safe_error(error)) from None
            except (OSError, http.client.HTTPException) as error:
                self._drop_connection(connection)
                self._ensure_open()
                raise ASRError(self._safe_error(error)) from None
        raise ASRError('ASR request failed')

    def close(self):
        with self._connections_lock:
            self._closed = True
            connections = list(self._connections)
            self._connections.clear()
            # HTTPConnection.request() otherwise silently reconnects when a
            # worker races with close after obtaining a thread-local reference.
            for connection in connections:
                if hasattr(connection, 'auto_open'):
                    connection.auto_open = False
        for connection in connections:
            try:
                connection.close()
            except Exception:
                pass
        self._local.connection = None


def transcribe(pcm, rate, secret):
    """Compatibility helper for one standalone transcription."""

    client = ASRClient(secret)
    try:
        return client.transcribe(pcm, rate)
    finally:
        client.close()


def is_stop_phrase(text):
    normalized = ''.join(text.split()).strip(STOP_PUNCTUATION)
    return normalized in STOP_PHRASES


def build_parser():
    parser = argparse.ArgumentParser(
        description='Continuous microphone -> DeepSeek ASR -> Auralis stdin'
    )
    parser.add_argument('--probe', action='store_true', help='test DeepSeek ASR once')
    parser.add_argument(
        '--benchmark',
        action='store_true',
        help='run the offline synthetic 30-second segmentation benchmark',
    )
    parser.add_argument(
        '--benchmark-seconds',
        type=float,
        default=30.0,
        help='synthetic benchmark duration (default: 30)',
    )
    parser.add_argument(
        '--endpoint-ms',
        type=int,
        default=600,
        help='trailing quiet needed to submit speech (default: 600)',
    )
    parser.add_argument(
        '--threshold',
        type=int,
        default=400,
        help='minimum PCM RMS speech threshold (default: 400)',
    )
    parser.add_argument(
        '--pre-roll-ms',
        type=int,
        default=300,
        help='audio kept before detected speech (default: 300)',
    )
    parser.add_argument(
        '--steady-noise-ms',
        type=int,
        default=1800,
        help='sustained stationary noise absorbed after this duration (default: 1800)',
    )
    parser.add_argument(
        '--workers',
        type=int,
        default=2,
        help='concurrent ASR workers (default: 2)',
    )
    parser.add_argument(
        '--queue-size',
        type=int,
        default=3,
        help='maximum queued, running, or awaiting-delivery utterances (default: 3)',
    )
    return parser


def _alternating_block(samples, amplitude):
    value = max(-32768, min(32767, int(round(amplitude))))
    half = samples // 2
    pattern = struct.pack('<hh', value, -value)
    block = pattern * half
    if samples % 2:
        block += struct.pack('<h', value)
    return block


def run_synthetic_benchmark(seconds=30.0, rate=24000):
    """Exercise endpointing and steady-noise escape without network or audio I/O."""

    seconds = float(seconds)
    rate = int(rate)
    if seconds <= 0 or seconds > 300:
        raise ValueError('benchmark seconds must be between 0 and 300')
    frame_samples = max(1, int(rate * 0.03))
    frame_seconds = frame_samples / rate
    total_blocks = int(round(seconds / frame_seconds))
    segmenter = AdaptiveSegmenter(sample_rate=rate)
    silence = bytes(frame_samples * 2)
    peak_threshold = segmenter.threshold

    voice_windows = (
        (30, 50),
        (234, 254),
        (434, 460),
        (700, 720),
    )
    fan_window = (133, 233)
    short_noise_window = (300, 303)
    utterances = []

    for index in range(total_blocks):
        timestamp = index * frame_seconds
        amplitude = 0.0
        if fan_window[0] <= index < fan_window[1]:
            amplitude = 536.0 + 16.0 * math.sin(2.0 * math.pi * index / 17.0)
        elif short_noise_window[0] <= index < short_noise_window[1]:
            amplitude = 1200.0
        for start, end in voice_windows:
            if start <= index < end:
                amplitude = 1500.0 + 350.0 * math.sin(
                    2.0 * math.pi * index / 8.0
                )
                break
        block = silence if amplitude == 0 else _alternating_block(frame_samples, amplitude)
        utterance = segmenter.feed(block, captured_at=timestamp)
        peak_threshold = max(peak_threshold, segmenter.threshold)
        if utterance is not None:
            utterances.append(
                {
                    'submitted_at_s': round(utterance.ended_at, 3),
                    'reason': utterance.reason,
                    'audio_ms': round(utterance.duration_ms, 1),
                    'speech_ms': round(utterance.speech_ms, 1),
                    'speech_end_to_segment_ms': round(
                        utterance.speech_end_to_segment_ms, 1
                    ),
                    'capture_to_segment_ms': round(
                        utterance.capture_to_segment_ms, 1
                    ),
                }
            )

    return {
        'duration_s': round(total_blocks * frame_seconds, 3),
        'sample_rate': rate,
        'blocks': total_blocks,
        'utterances': utterances,
        'steady_noise_drops': segmenter.steady_noise_drops,
        'short_noise_drops': segmenter.short_noise_drops,
        'peak_threshold': round(peak_threshold, 1),
        'final_threshold': round(segmenter.threshold, 1),
        'final_noise_floor': round(segmenter.noise_floor, 1),
    }


def _validate_args(parser, args):
    if args.endpoint_ms <= 0:
        parser.error('--endpoint-ms must be positive')
    if args.threshold <= 0:
        parser.error('--threshold must be positive')
    if args.pre_roll_ms < 0:
        parser.error('--pre-roll-ms cannot be negative')
    if args.steady_noise_ms <= 0:
        parser.error('--steady-noise-ms must be positive')
    if args.workers < 1 or args.workers > 8:
        parser.error('--workers must be between 1 and 8')
    if args.queue_size < 1:
        parser.error('--queue-size must be positive')
    if args.benchmark_seconds <= 0 or args.benchmark_seconds > 300:
        parser.error('--benchmark-seconds must be between 0 and 300')


def _acquire_instance_lock(msvcrt):
    instance_lock = (RUNTIME / 'continuous.lock').open('a+b')
    instance_lock.seek(0)
    instance_lock.write(b'0')
    instance_lock.flush()
    instance_lock.seek(0)
    try:
        msvcrt.locking(instance_lock.fileno(), msvcrt.LK_NBLCK, 1)
    except OSError:
        instance_lock.close()
        raise RuntimeError('A continuous listener is already running') from None
    return instance_lock


def _release_instance_lock(msvcrt, instance_lock):
    try:
        instance_lock.seek(0)
        msvcrt.locking(instance_lock.fileno(), msvcrt.LK_UNLCK, 1)
    except OSError:
        pass
    finally:
        instance_lock.close()


def _terminate_child(child):
    if child is None or child.poll() is not None:
        return
    child.terminate()
    try:
        child.wait(timeout=10)
    except subprocess.TimeoutExpired:
        child.kill()
        child.wait(timeout=5)


_PROVIDER_ID = re.compile(r'^[a-z0-9][a-z0-9_-]{0,31}$')
_ENV_NAME = re.compile(r'^[A-Za-z_][A-Za-z0-9_]*$')
_DEFAULT_PROVIDER_URLS = {
    'openai': 'https://api.openai.com/v1',
    'deepseek': 'https://api.deepseek.com',
}
_DEFAULT_PROVIDER_MODELS = {
    'openai': 'gpt-6.1-terra',
    'deepseek': 'deepseek-flash',
}
_DEFAULT_PROVIDER_KEYS = {
    'openai': 'OPENAI_API_KEY',
    'deepseek': 'DEEPSEEK_API_KEY',
}
_OPENAI_URL = 'https://api.openai.com/v1'
_OPTIMIZATION_ENV_KEYS = (
    'AURALIS_ENGINE_PROXY_MODE',
    'AURALIS_ENGINE_PROXY_URL',
    'AURALIS_ENGINE_GO_ON_S',
    'AURALIS_ENGINE_FILM',
    'AURALIS_ENGINE_EFFORT',
    'AURALIS_ENGINE_TWICE',
    'AURALIS_ENGINE_PLAIN_AFTER_MS',
)


def _engine_profile_from_env():
    """Read and validate one secret-free provider profile from the desktop."""
    env = os.environ
    provider = env.get('AURALIS_ENGINE_PROVIDER', 'deepseek')
    new_keys = (
        'AURALIS_ENGINE_PROVIDER',
        'AURALIS_ENGINE_MODEL',
        'AURALIS_ENGINE_PROTOCOL',
        'AURALIS_ENGINE_AUTH',
        'AURALIS_ENGINE_URL',
        'AURALIS_ENGINE_KEY_ENV',
        'AURALIS_ENGINE_NAME',
    )
    model_value = env.get('AURALIS_ENGINE_MODEL')
    if not any(key in env for key in new_keys):
        return None
    if not _PROVIDER_ID.fullmatch(provider) or provider == 'live':
        raise ValueError('AURALIS_ENGINE_PROVIDER must be a safe provider id')

    protocol = (
        env.get(
            'AURALIS_ENGINE_PROTOCOL',
            provider if provider in _DEFAULT_PROVIDER_URLS else '',
        )
    )
    if protocol not in _DEFAULT_PROVIDER_URLS:
        raise ValueError(
            'AURALIS_ENGINE_PROTOCOL must be "openai" or "deepseek"'
        )

    if model_value is None:
        model = _DEFAULT_PROVIDER_MODELS[protocol]
    else:
        model = model_value
        if (
            not model
            or len(model) > 160
            or any(
                character.isspace() or _unsafe_text_character(character)
                for character in model
            )
        ):
            raise ValueError('AURALIS_ENGINE_MODEL must be one non-empty model name')

    auth = env.get('AURALIS_ENGINE_AUTH', 'api_key')
    if auth not in {'api_key', 'chatgpt'}:
        raise ValueError('AURALIS_ENGINE_AUTH must be "api_key" or "chatgpt"')

    url = env.get('AURALIS_ENGINE_URL', _DEFAULT_PROVIDER_URLS[protocol])
    url = url.rstrip('/')
    if (
        not url
        or len(url) > 512
        or not url.startswith(('https://', 'http://'))
        or '\\' in url
        or any(
            character.isspace() or _unsafe_text_character(character)
            for character in url
        )
    ):
        raise ValueError('AURALIS_ENGINE_URL must be a valid http(s) URL')
    try:
        parsed = urlsplit(url)
        port = parsed.port
        hostname = parsed.hostname
    except ValueError:
        raise ValueError('AURALIS_ENGINE_URL must be a valid http(s) URL') from None
    if (
        parsed.scheme not in {'http', 'https'}
        or not parsed.netloc
        or not hostname
        or port == 0
        or '@' in parsed.netloc
        or parsed.query
        or parsed.fragment
    ):
        raise ValueError('AURALIS_ENGINE_URL must be a valid http(s) URL')
    if auth == 'chatgpt' and (protocol != 'openai' or url != _OPENAI_URL):
        raise ValueError(
            'ChatGPT subscription requires the official OpenAI API URL'
        )

    key_env = env.get('AURALIS_ENGINE_KEY_ENV', _DEFAULT_PROVIDER_KEYS[protocol])
    if (
        not _ENV_NAME.fullmatch(key_env)
        or key_env.lower().startswith('sk')
    ):
        raise ValueError('AURALIS_ENGINE_KEY_ENV must be an environment variable name')

    name = env.get('AURALIS_ENGINE_NAME', provider)
    if (
        not name.strip()
        or len(name) > 80
        or any(_unsafe_text_character(character) for character in name)
    ):
        raise ValueError('AURALIS_ENGINE_NAME must be a short single-line name')
    return {
        'provider': provider,
        'protocol': protocol,
        'auth': auth,
        'model': model,
        'url': url,
        'key_env': key_env,
        'name': name,
    }


def _unsafe_text_character(character):
    return unicodedata.category(character) in {'Cc', 'Cf', 'Cs'}


def _validate_proxy_setting(value):
    value = value.strip()
    if (
        not value
        or len(value) > 256
        or any(
            character.isspace() or _unsafe_text_character(character)
            for character in value
        )
    ):
        raise ValueError(
            'AURALIS_ENGINE_PROXY_URL must be an HTTP proxy such as '
            'http://127.0.0.1:7890'
        )
    host = value.removeprefix('http://')
    if not host:
        raise ValueError(
            'AURALIS_ENGINE_PROXY_URL must be an HTTP proxy such as '
            'http://127.0.0.1:7890'
        )
    if host == value:
        try:
            port = int(value.rsplit(':', 1)[1])
        except (IndexError, ValueError):
            raise ValueError(
                'AURALIS_ENGINE_PROXY_URL must include an HTTP proxy port'
            ) from None
        if not 0 <= port <= 65535:
            raise ValueError('AURALIS_ENGINE_PROXY_URL has an invalid port')
    trimmed_host = host[:-1] if host.endswith('/') else host
    if any(character in trimmed_host for character in '/@?#\\'):
        raise ValueError(
            'AURALIS_ENGINE_PROXY_URL cannot include credentials, a path, '
            'a query, or a fragment'
        )
    try:
        parsed = urlsplit('http://' + host)
        parsed_port = parsed.port
    except ValueError:
        raise ValueError(
            'AURALIS_ENGINE_PROXY_URL must be a valid HTTP proxy address'
        ) from None
    if (
        parsed.scheme != 'http'
        or not parsed.hostname
        or parsed_port == 0
    ):
        raise ValueError(
            'AURALIS_ENGINE_PROXY_URL must be a valid HTTP proxy address'
        )
    return value


def _boolean_from_env(name):
    value = os.environ[name]
    if value not in {'0', '1'}:
        raise ValueError(f'{name} must be "0" or "1"')
    return value == '1'


def _optimization_from_env():
    env = os.environ
    present = [name for name in _OPTIMIZATION_ENV_KEYS if name in env]
    if not present:
        return {}
    if 'AURALIS_ENGINE_PROXY_MODE' not in env:
        raise ValueError('AURALIS_ENGINE_PROXY_MODE is required')
    mode = env['AURALIS_ENGINE_PROXY_MODE']
    if mode not in {'system', 'direct', 'custom'}:
        raise ValueError(
            'AURALIS_ENGINE_PROXY_MODE must be "system", "direct", or "custom"'
        )
    optimization = {}
    if mode == 'system':
        optimization['proxy'] = ''
    elif mode == 'direct':
        optimization['proxy'] = 'none'
    else:
        optimization['proxy'] = _validate_proxy_setting(
            env.get('AURALIS_ENGINE_PROXY_URL', '')
        )
    if 'AURALIS_ENGINE_EFFORT' in env:
        effort = env['AURALIS_ENGINE_EFFORT']
        if effort not in {'none', 'low', 'high', 'max'}:
            raise ValueError(
                'AURALIS_ENGINE_EFFORT must be "none", "low", "high", or "max"'
            )
        optimization['effort'] = effort
    if 'AURALIS_ENGINE_GO_ON_S' in env:
        try:
            go_on_s = float(env['AURALIS_ENGINE_GO_ON_S'])
        except ValueError:
            raise ValueError('AURALIS_ENGINE_GO_ON_S must be a number') from None
        if not math.isfinite(go_on_s) or not 0.0 <= go_on_s <= 3600.0:
            raise ValueError(
                'AURALIS_ENGINE_GO_ON_S must be between 0 and 3600 seconds'
            )
        optimization['go_on_s'] = go_on_s
    if 'AURALIS_ENGINE_FILM' in env:
        optimization['film'] = _boolean_from_env('AURALIS_ENGINE_FILM')
    if 'AURALIS_ENGINE_TWICE' in env:
        optimization['twice'] = _boolean_from_env('AURALIS_ENGINE_TWICE')
    if 'AURALIS_ENGINE_PLAIN_AFTER_MS' in env:
        value = env['AURALIS_ENGINE_PLAIN_AFTER_MS']
        if not value.isascii() or not value.isdigit():
            raise ValueError(
                'AURALIS_ENGINE_PLAIN_AFTER_MS must be an integer number of milliseconds'
            )
        plain_after_ms = int(value)
        if plain_after_ms != 0 and not 500 <= plain_after_ms <= 60000:
            raise ValueError(
                'AURALIS_ENGINE_PLAIN_AFTER_MS must be 0 or 500-60000'
            )
        optimization['plain_after_ms'] = plain_after_ms
    return optimization


_TOML_KEY_TOKEN = r'''(?:[A-Za-z0-9_-]+|"(?:[^"\\\r\n]|\\.)*"|'[^'\r\n]*')'''
_TOML_DOTTED_NAME = rf'{_TOML_KEY_TOKEN}(?:\s*\.\s*{_TOML_KEY_TOKEN})*'


def _toml_name_tokens(name):
    tokens = []
    for match in re.finditer(_TOML_KEY_TOKEN, name):
        token = match.group()
        if token.startswith('"'):
            token = re.sub(
                r'\\U([0-9A-Fa-f]{8})',
                lambda escape: chr(int(escape.group(1), 16)),
                token,
            )
            token = json.loads(token)
        elif token.startswith("'"):
            token = token[1:-1]
        tokens.append(token)
    return tuple(tokens)


def _toml_statements(text):
    statements = []
    start = 0
    position = 0
    quote = None
    depth = 0
    while position < len(text):
        character = text[position]
        if quote:
            if quote.startswith('"') and character == '\\':
                position += 2
                continue
            if text.startswith(quote, position):
                if len(quote) == 3:
                    while position < len(text) and text[position] == quote[0]:
                        position += 1
                else:
                    position += 1
                quote = None
                continue
        elif character == '#':
            newline = text.find('\n', position)
            position = len(text) if newline == -1 else newline
            continue
        elif character in "\"'":
            quote = character * (3 if text.startswith(character * 3, position) else 1)
            position += len(quote)
            continue
        elif character in '[{':
            depth += 1
        elif character in ']}':
            depth -= 1
        if character == '\n' and quote is None and depth == 0:
            statements.append(text[start:position + 1])
            start = position + 1
        position += 1
    if quote or depth:
        raise ValueError('Engine settings contain an unfinished TOML value')
    if start < len(text):
        statements.append(text[start:] + '\n')
    return statements


def _toml_table_name(line):
    stripped = line.strip()
    if not stripped or stripped.startswith('#'):
        return None
    match = re.fullmatch(
        rf'\[\s*({_TOML_DOTTED_NAME})\s*\]\s*(?:#.*)?',
        stripped,
    )
    if not match:
        return None
    return _toml_name_tokens(match.group(1))


def _toml_key(line):
    match = re.match(
        rf'^\s*({_TOML_KEY_TOKEN})\s*=',
        line,
    )
    return _toml_name_tokens(match.group(1))[0] if match else None


def _table_bounds(lines, table_name):
    start = None
    end = None
    for index, line in enumerate(lines):
        name = _toml_table_name(line)
        if name is None:
            continue
        if start is not None and end is None:
            end = index
        matches = name == table_name
        if len(name) == len(table_name) == 2 and name[0] == table_name[0] == 'provider':
            matches = name[1].strip().lower() == table_name[1]
        if matches:
            if start is not None:
                raise ValueError('Engine settings define the selected TOML table twice')
            start = index + 1
    return (start, end if end is not None else len(lines)) if start is not None else (None, None)


def _replace_model_provider(lines, provider):
    start, end = _table_bounds(lines, ('model',))
    value_line = f'provider = {json.dumps(provider, ensure_ascii=False)}\n'
    if start is None:
        return ['[model]\n', value_line, '\n'] + lines
    body = []
    inserted = False
    for line in lines[start:end]:
        if _toml_key(line) == 'provider':
            if not inserted:
                body.append(value_line)
                inserted = True
        else:
            body.append(line if line.endswith('\n') else line + '\n')
    if not inserted:
        body.insert(0, value_line)
    return lines[:start] + body + lines[end:]


def _toml_literal(value):
    if isinstance(value, bool):
        return 'true' if value else 'false'
    if isinstance(value, int):
        return str(value)
    if isinstance(value, float):
        if not math.isfinite(value):
            raise ValueError('TOML number must be finite')
        return repr(value)
    return json.dumps(str(value), ensure_ascii=False)


def _toml_table_name_text(table_name):
    return '[' + '.'.join(
        token
        if re.fullmatch(r'[A-Za-z0-9_-]+', token)
        else json.dumps(token, ensure_ascii=False)
        for token in table_name
    ) + ']\n'


def _replace_table_values(lines, table_name, values):
    replacements = {
        key: f'{key} = {_toml_literal(value)}\n'
        for key, value in values.items()
    }
    start, end = _table_bounds(lines, table_name)
    if start is None:
        prefix = list(lines)
        if prefix and not prefix[-1].endswith('\n'):
            prefix = prefix[:-1] + [prefix[-1] + '\n']
        block = ['\n'] if prefix else []
        block.append(_toml_table_name_text(table_name))
        block.extend(replacements.values())
        return prefix + block

    remaining = dict(replacements)
    body = []
    for line in lines[start:end]:
        key = _toml_key(line)
        if key in replacements:
            if key in remaining:
                body.append(remaining.pop(key))
            continue
        body.append(line if line.endswith('\n') else line + '\n')
    body.extend(remaining.values())
    return lines[:start] + body + lines[end:]


def _replace_provider_section(lines, profile, overrides=None):
    overrides = overrides or {}
    table_name = ('provider', profile['provider'])
    start, end = _table_bounds(lines, table_name)
    controlled = {
        'api',
        'auth',
        'model',
        'url',
        'key_env',
        'live',
        'transcribe',
    }
    incompatible = {'tier'} if profile['protocol'] == 'deepseek' else {
        'show_press',
        'halves',
        'twice',
        'plain_after_ms',
        'effort',
    }
    values = {
        'api': profile['protocol'],
        'auth': profile['auth'],
        'model': profile['model'],
        'url': profile['url'],
        'key_env': profile['key_env'],
        'live': '',
        'transcribe': 'deepseek',
    }
    if profile['protocol'] == 'deepseek':
        if 'effort' in overrides:
            controlled.add('effort')
            values['effort'] = overrides['effort']
        for name in ('twice', 'plain_after_ms'):
            if name in overrides:
                controlled.add(name)
                values[name] = overrides[name]
    if start is None:
        if profile['provider'] in _DEFAULT_PROVIDER_URLS:
            header = f'[provider.{profile["provider"]}]\n'
        else:
            header = (
                f'[provider.{json.dumps(profile["provider"], ensure_ascii=False)}]\n'
            )
        body = [
            f'{name} = {json.dumps(value, ensure_ascii=False)}\n'
            for name, value in values.items()
        ]
        prefix = lines
        if prefix and not prefix[-1].endswith('\n'):
            prefix = prefix[:-1] + [prefix[-1] + '\n']
        return prefix + ['\n', header] + body

    body = []
    for line in lines[start:end]:
        key = _toml_key(line)
        if key in controlled or key in incompatible:
            continue
        normalized = line if line.endswith('\n') else line + '\n'
        legacy_keep = re.match(
            r'''^(\s*["']?keep_tokens["']?\s*=\s*)(?:18000|18_000)(?=\s|#|$)''',
            normalized,
        )
        if profile['protocol'] == 'deepseek' and legacy_keep:
            # Earlier releases shipped 18,000 as the DeepSeek default,
            # which reset a task after only a few screenshots. Update only
            # that exact generated default; explicit budgets stay untouched.
            normalized = (
                legacy_keep.group(1)
                + '64000'
                + normalized[legacy_keep.end():]
            )
        body.append(normalized)
    body.extend(
        f'{name} = {json.dumps(value, ensure_ascii=False)}\n'
        for name, value in values.items()
    )
    return lines[:start] + body + lines[end:]


def _desktop_engine_config(profile, optimization=None):
    """Make a session copy; never overwrite the user's engine settings."""
    optimization = optimization or {}
    candidates = (
        RUNTIME / 'settings.toml',
        RUNTIME / 'defaults' / 'settings.toml',
        ROOT / 'defaults' / 'settings.toml',
    )
    source = next((path for path in candidates if path.is_file()), None)
    if source is None:
        raise RuntimeError('Cannot find the engine defaults for the desktop session')
    text = source.read_text(encoding='utf-8-sig')
    lines = _toml_statements(text)
    provider_overrides = {}
    if profile['protocol'] == 'deepseek':
        for name in ('effort', 'twice', 'plain_after_ms'):
            if name in optimization:
                provider_overrides[name] = optimization[name]
    lines = _replace_provider_section(lines, profile, provider_overrides)
    lines = _replace_model_provider(lines, profile['provider'])
    if 'film' in optimization:
        lines = _replace_table_values(
            lines,
            ('model',),
            {'film': optimization['film']},
        )
    if 'go_on_s' in optimization:
        lines = _replace_table_values(
            lines,
            ('session',),
            {'go_on_s': optimization['go_on_s']},
        )
    if 'proxy' in optimization:
        lines = _replace_table_values(
            lines,
            ('app',),
            {'proxy': optimization['proxy']},
        )
    result = ''.join(lines)
    # The engine validates the resulting TOML before executing anything.
    config = RUNTIME / 'desktop.engine.toml'
    temporary = config.with_suffix('.tmp')
    RUNTIME.mkdir(parents=True, exist_ok=True)
    temporary.write_text(result, encoding='utf-8')
    temporary.replace(config)
    return config


def engine_command():
    profile = _engine_profile_from_env()
    optimization = _optimization_from_env()
    if optimization and profile is None:
        raise ValueError(
            'AURALIS_ENGINE_PROVIDER is required when optimization settings are set'
        )
    provider = profile['provider'] if profile else 'deepseek'
    command = [str(ENGINE), 'run', '--start', '--execute', '--provider', provider]
    if profile is not None:
        command.extend(
            ['--config', str(_desktop_engine_config(profile, optimization))]
        )
    return command


def main(argv=None):
    parser = build_parser()
    args = parser.parse_args(argv)
    _validate_args(parser, args)

    if args.benchmark:
        print(json.dumps(run_synthetic_benchmark(args.benchmark_seconds), indent=2))
        return

    secret = key()
    asr = ASRClient(secret)
    try:
        if args.probe:
            text = asr.transcribe(bytes(24000 * 2), 24000)
            log(f'ASR API OK; silence transcript length={len(text)}')
            return

        import sounddevice as sd
        import msvcrt

        instance_lock = _acquire_instance_lock(msvcrt)
        try:
            done = threading.Event()
            child = None
            pipeline = None
            child_log = None
            dropped_audio_blocks = 0
            try:
                STOP.unlink(missing_ok=True)
                status_profile = _engine_profile_from_env() or {
                    'provider': 'deepseek',
                    'protocol': 'deepseek',
                    'auth': 'api_key',
                    'model': 'deepseek-flash',
                    'name': 'DeepSeek',
                }
                write_status(
                    state='starting',
                    pid=os.getpid(),
                    started_at=now_iso(),
                    session_id=int(os.environ.get('AURALIS_SESSION_ID', '0')),
                    provider=status_profile['provider'],
                    provider_name=status_profile['name'],
                    protocol=status_profile['protocol'],
                    auth=status_profile['auth'],
                    model=status_profile['model'],
                    execute=True,
                    last_event='监听器启动中',
                    error=None,
                )
                device = sd.query_devices(kind='input')
                rate = int(device['default_samplerate'])
                sd.check_input_settings(
                    channels=1, dtype='int16', samplerate=rate
                )
                chunks = queue.Queue(maxsize=100)
                child_log = (RUNTIME / 'continuous.agent.log').open(
                    'w', encoding='utf-8'
                )
                child = subprocess.Popen(
                    engine_command(),
                    cwd=RUNTIME,
                    stdin=subprocess.PIPE,
                    stdout=child_log,
                    stderr=subprocess.STDOUT,
                )

                def voice_signal(busy):
                    """Tell Auralis that speech may arrive or that ASR work is over."""
                    if child.stdin is None:
                        return
                    try:
                        child.stdin.write(
                            f'AURALIS_VOICE_BUSY {1 if busy else 0}\n'
                            .encode('utf-8')
                        )
                        child.stdin.flush()
                    except (BrokenPipeError, OSError):
                        pass

                voice_activity = VoiceActivity(voice_signal)

                def deliver(result):
                    if done.is_set() or STOP.exists():
                        return
                    if result.error is not None:
                        if result.status in FATAL_ASR_STATUSES:
                            log(
                                'ASR HTTP '
                                f'{result.status}; stopping listener '
                                f'(asr_ms={result.asr_ms:.0f}, '
                                f'delivery_delay_ms='
                                f'{result.delivery_delay_ms:.0f}, '
                                f'total_ms={result.total_ms:.0f})'
                            )
                            done.set()
                            write_status(
                                state='error',
                                error=f'ASR HTTP {result.status}',
                                last_event='转写服务拒绝了请求',
                            )
                        else:
                            log(
                                f'Transcription failed '
                                f'(error={result.error_type or "unknown"}, '
                                f'status={result.status}, '
                                f'asr_ms={result.asr_ms:.0f}, '
                                f'delivery_delay_ms='
                                f'{result.delivery_delay_ms:.0f}, '
                                f'total_ms={result.total_ms:.0f}); '
                                'listening continues'
                            )
                            write_status(
                                last_event='一次转写失败，继续监听',
                            )
                        return

                    compact = ' '.join(result.text.splitlines()).strip()
                    if not compact:
                        log(
                            'No speech recognized '
                            f'(asr_ms={result.asr_ms:.0f}, '
                            f'total_ms={result.total_ms:.0f}); '
                            'listening continues'
                        )
                        return
                    if is_stop_phrase(compact):
                        done.set()
                        log('Voice stop requested')
                        return

                    # The pipeline's delivery gate remains held across this
                    # check and write; close() waits for any active delivery.
                    if done.is_set() or STOP.exists():
                        return
                    try:
                        child.stdin.write((compact + '\n').encode('utf-8'))
                        child.stdin.flush()
                    except (BrokenPipeError, OSError):
                        log('Auralis stdin closed; stopping listener')
                        done.set()
                        write_status(
                            state='error',
                            error='Auralis stdin closed',
                            last_event='Auralis 输入连接已关闭',
                        )
                        return
                    log(
                        f'Transcription delivered '
                        f'(characters={len(compact)}, sequence={result.sequence}, '
                        f'queue_wait_ms={result.queue_wait_ms:.0f}, '
                        f'asr_ms={result.asr_ms:.0f}, '
                        f'delivery_delay_ms={result.delivery_delay_ms:.0f}, '
                        f'total_ms={result.total_ms:.0f}, '
                        f'queue_depth={max(0, pipeline.in_flight - 1)})'
                    )
                    write_status(
                        sequence=result.sequence,
                        last_transcription=compact,
                        last_transcription_at=now_iso(),
                        asr_ms=result.asr_ms,
                        total_ms=result.total_ms,
                        last_event='转写已送达 Auralis',
                    )

                def transcribe_audio(pcm):
                    return asr.transcribe(pcm, rate)

                def deliver_and_finish(result):
                    try:
                        deliver(result)
                    finally:
                        # Complete only this utterance. Another recording or
                        # pending result still keeps the aggregate state busy.
                        voice_activity.transcription_finished()

                pipeline = TranscriptionPipeline(
                    transcribe_audio,
                    deliver_and_finish,
                    stop=done,
                    workers=args.workers,
                    capacity=args.queue_size,
                )
                pipeline.start()

                def callback(indata, frames, timing, status):
                    nonlocal dropped_audio_blocks
                    try:
                        chunks.put_nowait((bytes(indata), time.monotonic()))
                    except queue.Full:
                        dropped_audio_blocks += 1

                segmenter = AdaptiveSegmenter(
                    threshold=args.threshold,
                    endpoint_ms=args.endpoint_ms,
                    pre_roll_ms=args.pre_roll_ms,
                    steady_noise_ms=args.steady_noise_ms,
                    sample_rate=rate,
                    on_speech_start=voice_activity.speech_started,
                    on_speech_end=voice_activity.speech_ended,
                )
                with sd.RawInputStream(
                    samplerate=rate,
                    blocksize=max(1, int(rate * 0.03)),
                    channels=1,
                    dtype='int16',
                    callback=callback,
                ):
                    log(
                        f'LISTENING: {device["name"]}, {rate} Hz; execute mode; '
                        f'provider={status_profile["provider"]} '
                        f'protocol={status_profile["protocol"]} '
                        f'auth={status_profile["auth"]}'
                    )
                    log(
                        f'Speak normally; pause about {args.endpoint_ms / 1000:.1f} '
                        'seconds to submit. Say 停止监听 to exit.'
                    )
                    write_status(
                        state='listening',
                        device=str(device['name']),
                        sample_rate=rate,
                        execute=True,
                        threshold=segmenter.threshold,
                        noise_floor=segmenter.noise_floor,
                        last_event='麦克风已打开，等待语音',
                        error=None,
                    )
                    last_health = time.monotonic()
                    peak_rms = 0
                    while not done.is_set() and not STOP.exists():
                        if child.poll() is not None:
                            raise RuntimeError(
                                'Auralis exited; see continuous.agent.log'
                            )
                        try:
                            block, captured_at = chunks.get(timeout=0.2)
                        except queue.Empty:
                            continue
                        peak_rms = max(peak_rms, audioop.rms(block, 2))
                        previous_steady = segmenter.steady_noise_drops
                        previous_short = segmenter.short_noise_drops
                        utterance = segmenter.feed(
                            block, captured_at=captured_at
                        )
                        if segmenter.steady_noise_drops > previous_steady:
                            log(
                                f'Steady noise absorbed '
                                f'(drops={segmenter.steady_noise_drops}, '
                                f'noise_floor={segmenter.noise_floor:.0f}, '
                                f'threshold={segmenter.threshold:.0f})'
                            )
                        if segmenter.short_noise_drops > previous_short:
                            log(
                                f'Too-short sound discarded '
                                f'(drops={segmenter.short_noise_drops})'
                            )
                        if utterance is not None:
                            depth = pipeline.submit(utterance)
                            if depth is None:
                                voice_activity.transcription_finished()
                                log(
                                    f'Utterance skipped '
                                    f'(reason=queue-full, '
                                    f'speech_ms={utterance.speech_ms:.0f}, '
                                    f'audio_ms={utterance.duration_ms:.0f}, '
                                    f'speech_end_to_segment_ms='
                                    f'{utterance.speech_end_to_segment_ms:.0f}, '
                                    f'capacity={args.queue_size})'
                                )
                            else:
                                log(
                                    f'Utterance ready '
                                    f'(reason={utterance.reason}, '
                                    f'speech_ms={utterance.speech_ms:.0f}, '
                                    f'audio_ms={utterance.duration_ms:.0f}, '
                                    f'speech_end_to_segment_ms='
                                    f'{utterance.speech_end_to_segment_ms:.0f}, '
                                    f'capture_to_segment_ms='
                                    f'{utterance.capture_to_segment_ms:.0f}, '
                                    f'queue_depth={depth})'
                                )
                        if time.monotonic() - last_health >= 10:
                            log(
                                f'Microphone active; peak_rms={peak_rms}, '
                                f'threshold={segmenter.threshold:.0f}, '
                                f'noise_floor={segmenter.noise_floor:.0f}, '
                                f'dropped_audio_blocks={dropped_audio_blocks}'
                            )
                            write_status(
                                peak_rms=peak_rms,
                                threshold=segmenter.threshold,
                                noise_floor=segmenter.noise_floor,
                                dropped_audio_blocks=dropped_audio_blocks,
                                last_event='麦克风工作正常',
                            )
                            last_health, peak_rms = time.monotonic(), 0
                write_status(state='stopping', last_event='监听器正在停止')
            finally:
                done.set()
                if pipeline is not None:
                    pipeline.close()
                asr.close()
                _terminate_child(child)
                if child_log is not None:
                    child_log.close()
                log('STOPPED: microphone closed')
                write_status(state='stopped', last_event='监听器已停止')
        finally:
            _release_instance_lock(msvcrt, instance_lock)
    finally:
        asr.close()


if __name__ == '__main__':
    # Elevated launches have no inherited redirected console. Keep listener
    # diagnostics in one file; help and the offline benchmark stay on stdout.
    console_mode = any(
        arg in ('--benchmark', '--help', '-h') for arg in sys.argv[1:]
    )
    if console_mode:
        main()
    else:
        RUNTIME.mkdir(parents=True, exist_ok=True)
        with LISTENER_LOG.open(
            'a', encoding='utf-8', buffering=1
        ) as diagnostic_log:
            sys.stdout = diagnostic_log
            sys.stderr = diagnostic_log
            log('Listener starting')
            try:
                main()
            except KeyboardInterrupt:
                pass
            except Exception as error:
                log(f'Listener failed: {type(error).__name__}: {error}')
                write_status(
                    state='error',
                    error=f'{type(error).__name__}: {error}',
                    last_event='监听器启动失败',
                )
                raise SystemExit(1)
