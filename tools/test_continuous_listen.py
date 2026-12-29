import concurrent.futures
import contextlib
import http.client
import io
import json
import math
import os
import struct
import sys
import tempfile
import threading
import time
import types
import unittest
import wave
from pathlib import Path
from unittest import mock

if __package__ and 'continuous_listen' not in sys.modules:
    from . import continuous_listen
    sys.modules.setdefault('continuous_listen', continuous_listen)
else:
    import continuous_listen
from continuous_listen import (
    ASR_BOUNDARY,
    ASRClient,
    ASRError,
    AdaptiveSegmenter,
    RUNTIME,
    Segmenter,
    TranscriptionPipeline,
    Utterance,
    build_parser,
    is_stop_phrase,
    key,
    main,
    read_env_key,
    run_synthetic_benchmark,
)


RATE = 24000
FRAME_SAMPLES = 720
FRAME_SECONDS = 0.03
SILENCE = bytes(FRAME_SAMPLES * 2)


def alternating_block(amplitude, samples=FRAME_SAMPLES):
    value = int(round(amplitude))
    pattern = struct.pack('<hh', value, -value)
    block = pattern * (samples // 2)
    if samples % 2:
        block += struct.pack('<h', value)
    return block


def wait_until(predicate, timeout=2.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return True
        time.sleep(0.005)
    return predicate()


class DesktopStatusTests(unittest.TestCase):
    def test_status_snapshot_is_json_and_contains_no_secret(self):
        with tempfile.TemporaryDirectory() as folder:
            status = Path(folder) / 'continuous.status.json'
            with (
                mock.patch.object(continuous_listen, 'STATUS_FILE', status),
                mock.patch.object(continuous_listen, 'RUNTIME', Path(folder)),
                mock.patch.dict(continuous_listen._STATUS, {}, clear=True),
            ):
                continuous_listen.write_status(
                    state='listening',
                    sequence=3,
                    last_event='转写已送达 Auralis',
                )
            raw = status.read_text(encoding='utf-8')
            payload = json.loads(raw)
            self.assertEqual(payload['state'], 'listening')
            self.assertEqual(payload['sequence'], 3)
            self.assertEqual(payload['last_event'], '转写已送达 Auralis')
            self.assertIn('last_event_at', payload)
            self.assertNotIn('DEEPSEEK_API_KEY', raw)

    def test_status_timestamp_is_rfc3339_with_colon_offset(self):
        value = continuous_listen.now_iso()
        self.assertRegex(value, r'^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}[+-]\d{2}:\d{2}$')


class SegmentationTests(unittest.TestCase):
    def setUp(self):
        self.voice = alternating_block(1000)

    def test_silence_never_submits(self):
        segmenter = AdaptiveSegmenter()
        results = [
            segmenter.feed(SILENCE, captured_at=index * FRAME_SECONDS)
            for index in range(1000)
        ]
        self.assertTrue(all(result is None for result in results))
        self.assertEqual(segmenter.steady_noise_drops, 0)
        self.assertEqual(segmenter.short_noise_drops, 0)

    def test_speech_submits_at_600ms_endpoint_with_300ms_preroll_and_240ms_minimum(self):
        segmenter = AdaptiveSegmenter()
        index = 0
        for _ in range(10):
            self.assertIsNone(segmenter.feed(SILENCE, captured_at=index * FRAME_SECONDS))
            index += 1
        for _ in range(20):
            self.assertIsNone(segmenter.feed(self.voice, captured_at=index * FRAME_SECONDS))
            index += 1
        for _ in range(19):
            self.assertIsNone(segmenter.feed(SILENCE, captured_at=index * FRAME_SECONDS))
            index += 1

        utterance = segmenter.feed(SILENCE, captured_at=index * FRAME_SECONDS)

        self.assertIsInstance(utterance, Utterance)
        self.assertEqual(utterance.reason, 'endpoint')
        self.assertEqual(utterance.speech_ms, 600.0)
        self.assertEqual(utterance.duration_ms, 1500.0)
        self.assertGreaterEqual(utterance.speech_end_to_segment_ms, 600.0)
        self.assertLessEqual(utterance.speech_end_to_segment_ms, 660.0)
        self.assertEqual(utterance.pcm[: 10 * FRAME_SAMPLES * 2], SILENCE * 10)
        self.assertEqual(utterance.voiced_blocks, 20)
        self.assertTrue(
            all(
                segmenter.feed(SILENCE, captured_at=(index + offset) * FRAME_SECONDS)
                is None
                for offset in range(1, 101)
            )
        )

    def test_endpoint_is_configurable_inside_acceptance_band(self):
        segmenter = AdaptiveSegmenter(endpoint_ms=630)
        index = 0
        for _ in range(10):
            segmenter.feed(SILENCE, captured_at=index * FRAME_SECONDS)
            index += 1
        for _ in range(20):
            segmenter.feed(self.voice, captured_at=index * FRAME_SECONDS)
            index += 1
        for _ in range(20):
            self.assertIsNone(
                segmenter.feed(SILENCE, captured_at=index * FRAME_SECONDS)
            )
            index += 1
        utterance = segmenter.feed(SILENCE, captured_at=index * FRAME_SECONDS)
        self.assertIsNotNone(utterance)
        self.assertEqual(utterance.speech_end_to_segment_ms, 630.0)

    def test_preroll_keeps_only_the_latest_300ms_before_speech(self):
        segmenter = AdaptiveSegmenter()
        quiet_blocks = [alternating_block(10 + index * 10) for index in range(20)]
        for index, block in enumerate(quiet_blocks):
            self.assertIsNone(
                segmenter.feed(block, captured_at=index * FRAME_SECONDS)
            )
        index = len(quiet_blocks)
        for _ in range(20):
            segmenter.feed(self.voice, captured_at=index * FRAME_SECONDS)
            index += 1
        utterance = None
        for _ in range(20):
            utterance = segmenter.feed(
                SILENCE, captured_at=index * FRAME_SECONDS
            )
            index += 1
        self.assertIsNotNone(utterance)
        self.assertEqual(utterance.pcm[: 10 * FRAME_SAMPLES * 2], b''.join(quiet_blocks[-10:]))
        self.assertEqual(utterance.duration_ms, 1500.0)

    def test_short_noise_is_discarded(self):
        segmenter = AdaptiveSegmenter()
        for index in range(7):
            self.assertIsNone(
                segmenter.feed(self.voice, captured_at=index * FRAME_SECONDS)
            )
        results = [
            segmenter.feed(SILENCE, captured_at=(7 + offset) * FRAME_SECONDS)
            for offset in range(60)
        ]
        self.assertTrue(all(result is None for result in results))
        self.assertEqual(segmenter.last_reason, 'too-short')
        self.assertEqual(segmenter.short_noise_drops, 1)

    def test_exact_240ms_minimum_speech_is_kept(self):
        segmenter = AdaptiveSegmenter()
        index = 0
        for _ in range(8):
            segmenter.feed(self.voice, captured_at=index * FRAME_SECONDS)
            index += 1
        for _ in range(19):
            self.assertIsNone(
                segmenter.feed(SILENCE, captured_at=index * FRAME_SECONDS)
            )
            index += 1
        utterance = segmenter.feed(
            SILENCE, captured_at=index * FRAME_SECONDS
        )
        self.assertIsNotNone(utterance)
        self.assertEqual(utterance.speech_ms, 240.0)
        self.assertEqual(utterance.reason, 'endpoint')

    def test_modulated_long_speech_is_capped_at_twenty_seconds(self):
        segmenter = AdaptiveSegmenter()
        results = []
        for index in range(700):
            amplitude = 1500 + 350 * math.sin(2 * math.pi * index / 8)
            utterance = segmenter.feed(
                alternating_block(amplitude),
                captured_at=index * FRAME_SECONDS,
            )
            if utterance is not None:
                results.append(utterance)
        self.assertEqual(len(results), 1)
        self.assertEqual(results[0].reason, 'max-utterance')
        self.assertEqual(results[0].duration_ms, 20000.0)
        self.assertEqual(segmenter.steady_noise_drops, 0)

    def test_moderate_room_noise_raises_floor_and_voice_still_submits(self):
        segmenter = AdaptiveSegmenter()
        room_noise = alternating_block(330)
        for index in range(150):
            self.assertIsNone(
                segmenter.feed(room_noise, captured_at=index * FRAME_SECONDS)
            )
        self.assertGreater(segmenter.noise_floor, 300)
        self.assertGreater(segmenter.threshold, 500)
        self.assertGreaterEqual(segmenter.threshold, 400)

        index = 150
        for _ in range(20):
            self.assertIsNone(
                segmenter.feed(
                    alternating_block(1100), captured_at=index * FRAME_SECONDS
                )
            )
            index += 1
        result = None
        for _ in range(30):
            result = segmenter.feed(SILENCE, captured_at=index * FRAME_SECONDS)
            index += 1
            if result is not None:
                break
        self.assertIsNotNone(result)
        self.assertEqual(result.reason, 'endpoint')
        self.assertEqual(result.speech_ms, 600.0)

    def test_steady_fan_noise_is_absorbed_and_later_voice_is_detected(self):
        segmenter = AdaptiveSegmenter()
        fan_results = []
        for index in range(120):
            fan_rms = 536 + 16 * math.sin(2 * math.pi * index / 8)
            fan_results.append(
                segmenter.feed(
                    alternating_block(fan_rms),
                    captured_at=index * FRAME_SECONDS,
                )
            )
        self.assertTrue(all(result is None for result in fan_results))
        self.assertEqual(segmenter.steady_noise_drops, 1)
        self.assertGreater(segmenter.threshold, 760)
        self.assertGreater(segmenter.noise_floor, 500)

        for index in range(120, 220):
            self.assertIsNone(
                segmenter.feed(
                    alternating_block(536 + 16 * math.sin(2 * math.pi * index / 8)),
                    captured_at=index * FRAME_SECONDS,
                )
            )
        self.assertEqual(segmenter.steady_noise_drops, 1)

        index = 220
        for _ in range(20):
            self.assertIsNone(
                segmenter.feed(
                    alternating_block(1400), captured_at=index * FRAME_SECONDS
                )
            )
            index += 1
        voice_result = None
        for _ in range(20):
            voice_result = segmenter.feed(SILENCE, captured_at=index * FRAME_SECONDS)
            index += 1
        self.assertIsNotNone(voice_result)
        self.assertEqual(voice_result.reason, 'endpoint')
        self.assertEqual(voice_result.speech_ms, 600.0)
        self.assertEqual(segmenter.steady_noise_drops, 1)

    def test_louder_steady_noise_does_not_submit_at_twenty_second_cap(self):
        for level in (950, 1200):
            with self.subTest(level=level):
                segmenter = AdaptiveSegmenter()
                for index in range(750):
                    amplitude = level + 10 * math.sin(2 * math.pi * index / 8)
                    self.assertTrue(segmenter.feed(
                        alternating_block(amplitude),
                        captured_at=index * FRAME_SECONDS,
                    ) is None, f'noise level {level} produced a segment at {index}')
                self.assertGreaterEqual(segmenter.steady_noise_drops, 1)
                self.assertGreater(segmenter.threshold, level)

    def test_soft_modulated_speech_over_steady_noise_duration_is_not_discarded(self):
        segmenter = AdaptiveSegmenter()
        for index in range(100):
            amplitude = 600 + 120 * math.sin(2 * math.pi * index / 8)
            self.assertIsNone(segmenter.feed(
                alternating_block(amplitude),
                captured_at=index * FRAME_SECONDS,
            ))
        results = [
            segmenter.feed(SILENCE, captured_at=(100 + i) * FRAME_SECONDS)
            for i in range(20)
        ]
        utterances = [result for result in results if result is not None]
        self.assertEqual(len(utterances), 1)
        self.assertEqual(utterances[0].reason, 'endpoint')
        self.assertEqual(utterances[0].speech_ms, 3000.0)
        self.assertEqual(segmenter.steady_noise_drops, 0)

    def test_soft_intermittent_speech_is_not_classified_as_continuous_noise(self):
        segmenter = AdaptiveSegmenter()
        for index in range(140):
            amplitude = 600 if index % 20 < 15 else 0
            self.assertIsNone(segmenter.feed(
                alternating_block(amplitude),
                captured_at=index * FRAME_SECONDS,
            ))
        results = [
            segmenter.feed(SILENCE, captured_at=(140 + i) * FRAME_SECONDS)
            for i in range(20)
        ]
        self.assertEqual(sum(result is not None for result in results), 1)
        self.assertEqual(segmenter.steady_noise_drops, 0)

    def test_segmenter_wrapper_keeps_bytes_return_contract(self):
        segmenter = Segmenter()
        results = [
            segmenter.feed(self.voice, captured_at=index * FRAME_SECONDS)
            for index in range(20)
        ]
        results.extend(
            segmenter.feed(SILENCE, captured_at=(20 + index) * FRAME_SECONDS)
            for index in range(20)
        )
        submitted = [result for result in results if result is not None]
        self.assertEqual(len(submitted), 1)
        self.assertIsInstance(submitted[0], bytes)
        self.assertEqual(segmenter.last_reason, 'endpoint')

    def test_stop_phrases_accept_whitespace_and_punctuation(self):
        self.assertTrue(is_stop_phrase('停止监听。'))
        self.assertTrue(is_stop_phrase(' 关闭监听！ '))
        self.assertFalse(is_stop_phrase('请停止监听并保存'))


class CLIAndBenchmarkTests(unittest.TestCase):
    def test_cli_defaults_cover_latency_contract(self):
        args = build_parser().parse_args([])
        self.assertEqual(args.endpoint_ms, 600)
        self.assertEqual(args.threshold, 400)
        self.assertEqual(args.pre_roll_ms, 300)
        self.assertEqual(args.steady_noise_ms, 1800)
        self.assertEqual(args.workers, 2)
        self.assertEqual(args.queue_size, 3)

    def test_synthetic_thirty_second_benchmark(self):
        report = run_synthetic_benchmark(30.0)
        self.assertEqual(report['blocks'], 1000)
        self.assertEqual(report['steady_noise_drops'], 1)
        self.assertEqual(report['short_noise_drops'], 1)
        self.assertEqual(len(report['utterances']), 4)
        self.assertTrue(
            all(
                item['reason'] == 'endpoint'
                for item in report['utterances']
            )
        )
        self.assertTrue(
            all(
                600 <= item['speech_end_to_segment_ms'] <= 660
                for item in report['utterances']
            )
        )
        self.assertGreater(report['peak_threshold'], 760)


class BrandAndConfigTests(unittest.TestCase):
    def test_runtime_uses_the_auralis_layout(self):
        self.assertEqual(RUNTIME.name, 'auralis-0.2.0-windows-x64')
        self.assertEqual(RUNTIME.parent.name, 'runtime')

    def test_env_file_reader_trims_and_ignores_other_values(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / '.env'
            path.write_text(
                'OPENAI_API_KEY=x\nDEEPSEEK_API_KEY="test-value"\n',
                encoding='utf-8',
            )
            self.assertEqual(read_env_key(path), 'test-value')
            self.assertIsNone(read_env_key(Path(folder) / 'missing.env'))

    def test_environment_key_takes_precedence(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            with mock.patch.dict('os.environ', {'DEEPSEEK_API_KEY': 'from-environment'}):
                with mock.patch('continuous_listen.RUNTIME', root), mock.patch(
                    'continuous_listen.ROOT', root
                ):
                    self.assertEqual(key(), 'from-environment')


class FakeResponse:
    def __init__(self, body=b'', status=200, will_close=False):
        self.status = status
        self.reason = 'OK' if status < 400 else 'ERROR'
        self.will_close = will_close
        self._body = body

    def read(self):
        return self._body


class FakeConnection:
    def __init__(self, actions, on_request=None):
        self.actions = list(actions)
        self.on_request = on_request
        self.calls = []
        self.closed = False

    def request(self, method, path, body=None, headers=None):
        self.calls.append(
            {
                'method': method,
                'path': path,
                'body': body,
                'headers': dict(headers or {}),
            }
        )
        if self.on_request is not None:
            self.on_request()

    def getresponse(self):
        action = self.actions.pop(0)
        if isinstance(action, BaseException):
            raise action
        return action

    def close(self):
        self.closed = True


class ScriptedFactory:
    def __init__(self, scripts, on_request=None):
        self._scripts = [list(script) for script in scripts]
        self._on_request = on_request
        self.connections = []
        self.lock = threading.Lock()

    def __call__(self, host, port, timeout):
        with self.lock:
            connection = FakeConnection(self._scripts.pop(0), self._on_request)
            self.connections.append(connection)
            return connection


def json_response(text, status=200, will_close=False):
    return FakeResponse(
        json.dumps({'text': text}).encode('utf-8'),
        status=status,
        will_close=will_close,
    )


class ASRClientTests(unittest.TestCase):
    def setUp(self):
        self.secret = 'unit-test-secret-never-log-this'
        self.pcm = alternating_block(100, samples=320)

    def test_multipart_wav_and_keepalive_headers(self):
        response = json_response(' hello \n')
        factory = ScriptedFactory([[response]])
        client = ASRClient(self.secret, connection_factory=factory)
        try:
            result = client.transcribe(self.pcm, 16000)
        finally:
            client.close()

        self.assertEqual(result, 'hello')
        connection = factory.connections[0]
        call = connection.calls[0]
        self.assertEqual(call['method'], 'POST')
        self.assertEqual(call['path'], '/v1/tools/asr')
        self.assertEqual(call['headers']['Authorization'], 'Bearer ' + self.secret)
        self.assertEqual(call['headers']['Connection'], 'keep-alive')
        self.assertEqual(
            call['headers']['Content-Type'],
            f'multipart/form-data; boundary={ASR_BOUNDARY}',
        )
        self.assertEqual(
            call['headers']['Content-Length'], str(len(call['body']))
        )
        prefix = (
            f'--{ASR_BOUNDARY}\r\n'
            'Content-Disposition: form-data; name="file"; '
            'filename="speech.wav"\r\n'
            'Content-Type: audio/wav\r\n\r\n'
        ).encode('ascii')
        suffix = f'\r\n--{ASR_BOUNDARY}--\r\n'.encode('ascii')
        wav_audio = call['body'][len(prefix) : -len(suffix)]
        self.assertTrue(call['body'].startswith(prefix))
        self.assertTrue(call['body'].endswith(suffix))
        with wave.open(io.BytesIO(wav_audio), 'rb') as input_wav:
            self.assertEqual(input_wav.getnchannels(), 1)
            self.assertEqual(input_wav.getsampwidth(), 2)
            self.assertEqual(input_wav.getframerate(), 16000)
            self.assertEqual(input_wav.getnframes(), 320)
            self.assertEqual(input_wav.readframes(320), self.pcm)
        self.assertTrue(connection.closed)

    def test_default_transport_is_https_connection(self):
        connection = mock.Mock()
        connection.getresponse.return_value = json_response('https')
        with mock.patch(
            'continuous_listen.http.client.HTTPSConnection',
            return_value=connection,
        ) as constructor:
            client = ASRClient(self.secret, timeout=12.5)
            try:
                self.assertEqual(client.transcribe(self.pcm, RATE), 'https')
            finally:
                client.close()
        constructor.assert_called_once_with(
            'api.deepseek.com',
            443,
            timeout=12.5,
            context=None,
        )
        self.assertTrue(connection.closed)

    def test_connection_is_reused_for_successive_requests(self):
        factory = ScriptedFactory(
            [[json_response('first'), json_response('second')]]
        )
        client = ASRClient(self.secret, connection_factory=factory)
        try:
            self.assertEqual(client.transcribe(self.pcm, RATE), 'first')
            self.assertEqual(client.transcribe(self.pcm, RATE), 'second')
        finally:
            client.close()
        self.assertEqual(len(factory.connections), 1)
        self.assertEqual(len(factory.connections[0].calls), 2)

    def test_connection_closed_by_response_is_replaced(self):
        factory = ScriptedFactory(
            [
                [json_response('first', will_close=True)],
                [json_response('second')],
            ]
        )
        client = ASRClient(self.secret, connection_factory=factory)
        try:
            self.assertEqual(client.transcribe(self.pcm, RATE), 'first')
            self.assertEqual(client.transcribe(self.pcm, RATE), 'second')
        finally:
            client.close()
        self.assertEqual(len(factory.connections), 2)
        self.assertTrue(factory.connections[0].closed)

    def test_remote_disconnect_reconnects_and_retries_once(self):
        factory = ScriptedFactory(
            [
                [http.client.RemoteDisconnected('remote closed')],
                [json_response('recovered')],
            ]
        )
        client = ASRClient(self.secret, connection_factory=factory)
        try:
            self.assertEqual(client.transcribe(self.pcm, RATE), 'recovered')
        finally:
            client.close()
        self.assertEqual(len(factory.connections), 2)
        self.assertEqual(len(factory.connections[0].calls), 1)
        self.assertEqual(len(factory.connections[1].calls), 1)
        self.assertTrue(factory.connections[0].closed)

    def test_reconnect_failure_is_sanitized(self):
        factory = ScriptedFactory(
            [
                [http.client.RemoteDisconnected('bad ' + self.secret)],
                [ConnectionResetError('again ' + self.secret)],
            ]
        )
        client = ASRClient(self.secret, connection_factory=factory)
        try:
            with self.assertRaises(ASRError) as caught:
                client.transcribe(self.pcm, RATE)
        finally:
            client.close()
        self.assertEqual(len(factory.connections), 2)
        self.assertNotIn(self.secret, str(caught.exception))
        self.assertEqual(
            str(caught.exception),
            'ASR connection failed (ConnectionResetError)',
        )

    def test_timeout_is_reported_without_retrying_uncertain_request(self):
        factory = ScriptedFactory(
            [[TimeoutError('request may already have been processed')]]
        )
        client = ASRClient(self.secret, connection_factory=factory)
        try:
            with self.assertRaises(ASRError) as caught:
                client.transcribe(self.pcm, RATE)
        finally:
            client.close()
        self.assertEqual(len(factory.connections), 1)
        self.assertEqual(
            str(caught.exception),
            'ASR connection failed (TimeoutError)',
        )

    def test_http_error_exposes_status_without_response_body_or_secret(self):
        response = FakeResponse(
            json.dumps({'error': 'invalid key ' + self.secret}).encode('utf-8'),
            status=401,
        )
        factory = ScriptedFactory([[response]])
        client = ASRClient(self.secret, connection_factory=factory)
        try:
            with self.assertRaises(ASRError) as caught:
                client.transcribe(self.pcm, RATE)
        finally:
            client.close()
        self.assertEqual(caught.exception.status, 401)
        self.assertNotIn(self.secret, str(caught.exception))
        self.assertNotIn('invalid key', str(caught.exception))

    def test_invalid_json_is_reported_as_asr_error(self):
        factory = ScriptedFactory([[FakeResponse(b'not-json', status=200)]])
        client = ASRClient(self.secret, connection_factory=factory)
        try:
            with self.assertRaises(ASRError) as caught:
                client.transcribe(self.pcm, RATE)
        finally:
            client.close()
        self.assertEqual(caught.exception.status, 200)

    def test_same_client_uses_thread_local_connections_concurrently(self):
        barrier = threading.Barrier(2)
        scripts = [[json_response('one')], [json_response('two')]]
        factory = ScriptedFactory(scripts, on_request=barrier.wait)
        client = ASRClient(self.secret, connection_factory=factory)
        try:
            with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                futures = [
                    pool.submit(client.transcribe, self.pcm, RATE)
                    for _ in range(2)
                ]
                values = [future.result(timeout=2) for future in futures]
        finally:
            client.close()
        self.assertEqual(sorted(values), ['one', 'two'])
        self.assertEqual(len(factory.connections), 2)

    def test_other_thread_cannot_reuse_connection_after_close(self):
        factory = ScriptedFactory([[json_response('first'), json_response('late')]])
        client = ASRClient(self.secret, connection_factory=factory)
        ready = threading.Event()
        resume = threading.Event()

        def worker():
            first = client.transcribe(self.pcm, RATE)
            ready.set()
            if not resume.wait(2):
                raise AssertionError('test did not release worker')
            try:
                client.transcribe(self.pcm, RATE)
            except ASRError as exc:
                return first, str(exc)
            return first, 'incorrectly reused connection'

        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
            future = pool.submit(worker)
            try:
                self.assertTrue(ready.wait(2))
                client.close()
            finally:
                resume.set()
            first, after_close = future.result(timeout=2)
        self.assertEqual(first, 'first')
        self.assertEqual(after_close, 'ASR client is closed')
        self.assertEqual(len(factory.connections[0].calls), 1)

    def test_close_between_connection_lookup_and_request_prevents_request(self):
        factory = ScriptedFactory([[json_response('must not be requested')]])
        client = ASRClient(self.secret, connection_factory=factory)
        got_connection = threading.Event()
        resume = threading.Event()
        original_get = client._get_connection

        def delayed_get():
            connection = original_get()
            got_connection.set()
            if not resume.wait(2):
                raise AssertionError('test did not release worker')
            return connection

        with mock.patch.object(client, '_get_connection', side_effect=delayed_get):
            with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                future = pool.submit(client.transcribe, self.pcm, RATE)
                try:
                    self.assertTrue(got_connection.wait(2))
                    client.close()
                finally:
                    resume.set()
                with self.assertRaisesRegex(ASRError, 'client is closed'):
                    future.result(timeout=2)
        self.assertEqual(len(factory.connections[0].calls), 0)

    def test_close_prevents_late_inflight_response_from_being_accepted(self):
        request_started = threading.Event()
        resume = threading.Event()

        def block_request():
            request_started.set()
            if not resume.wait(2):
                raise AssertionError('test did not release worker')

        factory = ScriptedFactory([[json_response('late')]], on_request=block_request)
        client = ASRClient(self.secret, connection_factory=factory)
        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
            future = pool.submit(client.transcribe, self.pcm, RATE)
            try:
                self.assertTrue(request_started.wait(2))
                before = time.monotonic()
                client.close()
                self.assertLess(time.monotonic() - before, 0.5)
            finally:
                resume.set()
            with self.assertRaisesRegex(ASRError, 'client is closed'):
                future.result(timeout=2)
        self.assertEqual(len(factory.connections[0].calls), 1)

    def test_close_after_final_check_disables_http_automatic_reconnect(self):
        connection = http.client.HTTPSConnection('example.invalid', timeout=1)
        connection.connect = mock.Mock(side_effect=AssertionError('unexpected reconnect'))
        client = ASRClient(
            self.secret,
            connection_factory=lambda host, port, timeout: connection,
        )
        checked = threading.Event()
        resume = threading.Event()
        original_ensure = client._ensure_open
        checks = 0

        def delayed_check():
            nonlocal checks
            original_ensure()
            checks += 1
            if checks == 2:
                checked.set()
                if not resume.wait(2):
                    raise AssertionError('test did not release worker')

        with mock.patch.object(client, '_ensure_open', side_effect=delayed_check):
            with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                future = pool.submit(client.transcribe, self.pcm, RATE)
                try:
                    self.assertTrue(checked.wait(2))
                    client.close()
                finally:
                    resume.set()
                with self.assertRaisesRegex(ASRError, 'client is closed'):
                    future.result(timeout=2)
        connection.connect.assert_not_called()


def make_utterance(payload):
    now = time.monotonic()
    return Utterance(
        pcm=payload,
        captured_at=now - 0.02,
        ended_at=now,
        reason='endpoint',
        speech_ms=300.0,
        voiced_blocks=10,
        last_voiced_at=now,
        sample_rate=RATE,
    )


class TranscriptionPipelineTests(unittest.TestCase):
    def test_idle_callback_runs_when_the_last_asr_result_is_delivered(self):
        delivered = []
        idle = []
        pipeline = TranscriptionPipeline(
            lambda pcm: 'ready',
            delivered.append,
            threading.Event(),
            workers=1,
            capacity=1,
            on_idle=lambda: idle.append(True),
        )
        try:
            self.assertEqual(pipeline.submit(make_utterance(b'audio')), 1)
            self.assertTrue(wait_until(lambda: len(delivered) == 1))
            self.assertTrue(wait_until(lambda: bool(idle)))
        finally:
            pipeline.close()

    def test_speech_callbacks_cover_a_really_spoken_segment(self):
        started = []
        ended = []
        segmenter = AdaptiveSegmenter(
            on_speech_start=lambda: started.append(True),
            on_speech_end=lambda speech: ended.append(speech),
        )
        blocks = [alternating_block(1000)] * 20 + [SILENCE] * 25
        for index, block in enumerate(blocks):
            segmenter.feed(block, captured_at=index * FRAME_SECONDS)
        self.assertEqual(started, [True])
        self.assertEqual(ended, [True])

    def test_speech_callbacks_clear_a_steady_noise_false_start(self):
        started = []
        ended = []
        segmenter = AdaptiveSegmenter(
            on_speech_start=lambda: started.append(True),
            on_speech_end=lambda speech: ended.append(speech),
        )
        for _ in range(80):
            segmenter.feed(alternating_block(500))
        self.assertEqual(started, [True])
        self.assertEqual(ended, [False])

    def test_two_requests_overlap_but_delivery_stays_in_audio_order(self):
        stop = threading.Event()
        first_started = threading.Event()
        second_started = threading.Event()
        delivered = []
        delivered_lock = threading.Lock()
        state_lock = threading.Lock()
        state = {'active': 0, 'max_active': 0}

        def transcribe(pcm):
            with state_lock:
                state['active'] += 1
                state['max_active'] = max(state['max_active'], state['active'])
            try:
                if pcm == b'first':
                    first_started.set()
                    if not second_started.wait(2):
                        raise AssertionError('second request did not overlap')
                    time.sleep(0.03)
                else:
                    second_started.set()
                    if not first_started.wait(2):
                        raise AssertionError('first request did not overlap')
                    time.sleep(0.005)
                return pcm.decode('ascii')
            finally:
                with state_lock:
                    state['active'] -= 1

        def on_delivered(result):
            with delivered_lock:
                delivered.append(result)

        pipeline = TranscriptionPipeline(
            transcribe, on_delivered, stop, workers=2, capacity=3
        )
        try:
            self.assertEqual(pipeline.submit(make_utterance(b'first')), 1)
            self.assertEqual(pipeline.submit(make_utterance(b'second')), 2)
            self.assertTrue(wait_until(lambda: len(delivered) == 2))
        finally:
            pipeline.close()

        self.assertEqual(state['max_active'], 2)
        self.assertEqual([result.sequence for result in delivered], [1, 2])
        self.assertEqual([result.text for result in delivered], ['first', 'second'])
        self.assertTrue(all(result.error is None for result in delivered))
        self.assertTrue(all(result.asr_ms >= 0 for result in delivered))
        self.assertTrue(all(result.total_ms >= 0 for result in delivered))

    def test_capacity_counts_running_queued_and_awaiting_delivery_items(self):
        stop = threading.Event()
        started = threading.Event()
        release = threading.Event()
        delivered = []

        def transcribe(pcm):
            if pcm == b'first':
                started.set()
                release.wait(2)
            return pcm.decode('ascii')

        pipeline = TranscriptionPipeline(
            transcribe,
            delivered.append,
            stop,
            workers=1,
            capacity=2,
        )
        try:
            self.assertEqual(pipeline.submit(make_utterance(b'first')), 1)
            self.assertTrue(started.wait(2))
            self.assertEqual(pipeline.submit(make_utterance(b'second')), 2)
            self.assertIsNone(pipeline.submit(make_utterance(b'third')))
            self.assertEqual(pipeline.queue_depth, 2)
            release.set()
            self.assertTrue(wait_until(lambda: len(delivered) == 2))
        finally:
            pipeline.close()
        self.assertEqual([result.text for result in delivered], ['first', 'second'])

    def test_stop_discards_late_result(self):
        stop = threading.Event()
        started = threading.Event()
        release = threading.Event()
        delivered = []

        def transcribe(pcm):
            started.set()
            release.wait(2)
            return 'late transcript must never be delivered'

        pipeline = TranscriptionPipeline(
            transcribe,
            delivered.append,
            stop,
            workers=2,
            capacity=2,
        )
        try:
            self.assertEqual(pipeline.submit(make_utterance(b'audio')), 1)
            self.assertTrue(started.wait(2))
            stop.set()
            release.set()
            self.assertFalse(wait_until(lambda: bool(delivered), timeout=0.2))
        finally:
            pipeline.close()
        self.assertEqual(delivered, [])

    def test_stop_discards_newer_result_waiting_for_audio_order(self):
        stop = threading.Event()
        first_started = threading.Event()
        second_finished = threading.Event()
        release_first = threading.Event()
        delivered = []

        def transcribe(pcm):
            if pcm == b'first':
                first_started.set()
                release_first.wait(2)
                return 'first'
            second_finished.set()
            return 'second finished first'

        pipeline = TranscriptionPipeline(
            transcribe,
            delivered.append,
            stop,
            workers=2,
            capacity=3,
        )
        try:
            pipeline.submit(make_utterance(b'first'))
            self.assertTrue(first_started.wait(2))
            pipeline.submit(make_utterance(b'second'))
            self.assertTrue(second_finished.wait(2))
            time.sleep(0.02)
            stop.set()
            release_first.set()
            self.assertFalse(wait_until(lambda: bool(delivered), timeout=0.2))
        finally:
            pipeline.close()
        self.assertEqual(delivered, [])
        self.assertEqual(pipeline.dropped_count, 2)

    def test_close_is_bounded_while_network_call_is_blocked(self):
        started = threading.Event()
        release = threading.Event()

        def transcribe(pcm):
            started.set()
            release.wait(5)
            return 'too late'

        pipeline = TranscriptionPipeline(
            transcribe,
            lambda result: None,
            threading.Event(),
            workers=2,
            capacity=2,
        )
        pipeline.submit(make_utterance(b'audio'))
        self.assertTrue(started.wait(2))
        before = time.monotonic()
        pipeline.close(timeout=0.2)
        elapsed = time.monotonic() - before
        release.set()
        self.assertLess(elapsed, 1.0)

    def test_close_waits_for_active_delivery_callback_before_returning(self):
        entered_callback = threading.Event()
        release_callback = threading.Event()
        close_started = threading.Event()
        close_returned = threading.Event()
        side_effects = []

        def deliver(result):
            entered_callback.set()
            if not release_callback.wait(2):
                raise AssertionError('test did not release callback')
            side_effects.append(result.text)

        pipeline = TranscriptionPipeline(
            lambda pcm: 'delivery', deliver, threading.Event(),
            workers=1, capacity=1,
        )
        pipeline.submit(make_utterance(b'audio'))
        self.assertTrue(entered_callback.wait(2))

        def closer():
            close_started.set()
            pipeline.close(timeout=0.01)
            close_returned.set()

        thread = threading.Thread(target=closer, daemon=True)
        thread.start()
        try:
            self.assertTrue(close_started.wait(2))
            self.assertFalse(close_returned.wait(0.1))
            self.assertEqual(side_effects, [])
        finally:
            release_callback.set()
            thread.join(timeout=2)
        self.assertTrue(close_returned.is_set())
        self.assertEqual(side_effects, ['delivery'])
        time.sleep(0.05)
        self.assertEqual(side_effects, ['delivery'])

    def test_errors_are_delivered_with_metadata(self):
        delivered = []

        def transcribe(pcm):
            raise ASRError('ASR HTTP 503', status=503)

        pipeline = TranscriptionPipeline(
            transcribe,
            delivered.append,
            threading.Event(),
            workers=1,
            capacity=1,
        )
        try:
            pipeline.submit(make_utterance(b'audio'))
            self.assertTrue(wait_until(lambda: len(delivered) == 1))
        finally:
            pipeline.close()
        result = delivered[0]
        self.assertEqual(result.text, '')
        self.assertEqual(result.error_type, 'ASRError')
        self.assertEqual(result.status, 503)
        self.assertIsInstance(result.error, ASRError)


class DesktopEngineConfigTests(unittest.TestCase):
    def test_standalone_listener_explicitly_selects_deepseek(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            command = continuous_listen.engine_command()
        self.assertEqual(command[-2:], ['--provider', 'deepseek'])
        self.assertNotIn('--config', command)

    def test_desktop_model_uses_a_copy_and_disables_second_audio_listener(self):
        source = (
            '# User configuration must remain intact.\n'
            '[model]\nprovider = "openai"\ninstant = false\n'
            '[provider."deepseek"]\nmodel = "old-model" # custom model\n'
            'live = "openai-live"\nsmall_height = 900\n'
            '[screen]\njpeg_quality = 87\n'
        )
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            original = runtime / 'settings.toml'
            original.write_text(source, encoding='utf-8')
            with (
                mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                mock.patch.object(continuous_listen, 'ROOT', runtime),
                mock.patch.dict(os.environ, {
                    'AURALIS_ENGINE_PROVIDER': 'deepseek',
                    'AURALIS_ENGINE_MODEL': 'desktop-model',
                }, clear=True),
            ):
                command = continuous_listen.engine_command()
            config = runtime / 'desktop.engine.toml'
            configured = config.read_text(encoding='utf-8')
            self.assertEqual(original.read_text(encoding='utf-8'), source)
            self.assertEqual(command[-4:], ['--provider', 'deepseek', '--config', str(config)])
            self.assertIn('model = "desktop-model"\n', configured)
            self.assertNotIn('model = "old-model"', configured)
            self.assertIn('live = ""\n', configured)
            self.assertNotIn('live = "openai-live"', configured)
            self.assertIn('small_height = 900\n', configured)
            self.assertIn('instant = false\n', configured)
            self.assertIn('[screen]\njpeg_quality = 87\n', configured)

    def test_clean_install_uses_packaged_defaults_without_creating_user_settings(self):
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            defaults = runtime / 'defaults'
            defaults.mkdir()
            (defaults / 'settings.toml').write_text(
                '[model]\nprovider = "openai"\n[screen]\njpeg_quality = 85\n',
                encoding='utf-8',
            )
            with (
                mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                mock.patch.object(continuous_listen, 'ROOT', runtime),
                mock.patch.dict(os.environ, {'AURALIS_ENGINE_MODEL': 'deepseek-flash'}, clear=True),
            ):
                command = continuous_listen.engine_command()
            self.assertFalse((runtime / 'settings.toml').exists())
            config = (runtime / 'desktop.engine.toml').read_text(encoding='utf-8')
            self.assertIn('[model]\nprovider = "deepseek"\n', config)
            self.assertIn('[provider.deepseek]\n', config)
            self.assertIn('api = "deepseek"\n', config)
            self.assertIn('auth = "api_key"\n', config)
            self.assertIn('model = "deepseek-flash"\n', config)
            self.assertIn('url = "https://api.deepseek.com"\n', config)
            self.assertIn('key_env = "DEEPSEEK_API_KEY"\n', config)
            self.assertIn('live = ""\n', config)
            self.assertIn('transcribe = "deepseek"\n', config)
            self.assertIn('deepseek', command)
            self.assertIn('[screen]\njpeg_quality = 85\n', config)

    def test_desktop_session_migrates_only_the_old_deepseek_default(self):
        source = (
            '[model]\nprovider = "deepseek"\n'
            '[provider.deepseek]\n'
            'keep_tokens = 18_000 # old packaged default\n'
            'model = "old-model"\n'
        )
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            original = runtime / 'settings.toml'
            original.write_text(source, encoding='utf-8')
            with (
                mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                mock.patch.object(continuous_listen, 'ROOT', runtime),
                mock.patch.dict(os.environ, {'AURALIS_ENGINE_MODEL': 'deepseek-flash'}, clear=True),
            ):
                continuous_listen.engine_command()
            configured = (runtime / 'desktop.engine.toml').read_text(encoding='utf-8')
            self.assertEqual(original.read_text(encoding='utf-8'), source)
            self.assertIn('keep_tokens = 64000 # old packaged default\n', configured)

    def test_desktop_session_preserves_an_explicit_keep_tokens_choice(self):
        source = (
            '[model]\nprovider = "deepseek"\n'
            '[provider.deepseek]\n'
            'keep_tokens = 24000 # chosen for a tighter budget\n'
        )
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            (runtime / 'settings.toml').write_text(source, encoding='utf-8')
            with (
                mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                mock.patch.object(continuous_listen, 'ROOT', runtime),
                mock.patch.dict(os.environ, {'AURALIS_ENGINE_MODEL': 'deepseek-flash'}, clear=True),
            ):
                continuous_listen.engine_command()
            configured = (runtime / 'desktop.engine.toml').read_text(encoding='utf-8')
            self.assertIn('keep_tokens = 24000 # chosen for a tighter budget\n', configured)

    def test_invalid_model_or_provider_does_not_replace_session_configuration(self):
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            config = runtime / 'desktop.engine.toml'
            config.write_text('keep', encoding='utf-8')
            with (
                mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                mock.patch.dict(os.environ, {'AURALIS_ENGINE_MODEL': 'bad model'}, clear=True),
            ):
                with self.assertRaises(ValueError):
                    continuous_listen.engine_command()
            self.assertEqual(config.read_text(encoding='utf-8'), 'keep')
            with mock.patch.dict(
                os.environ,
                {'AURALIS_ENGINE_PROVIDER': '../openai'},
                clear=True,
            ):
                with self.assertRaises(ValueError):
                    continuous_listen.engine_command()

    def test_openai_api_profile_keeps_user_settings_and_uses_api_key_auth(self):
        source = (
            '[model]\nprovider = "deepseek"\ninstant = false\n'
            '[provider.openai]\n'
            'auth = "chatgpt"\nmodel = "old-model"\nurl = "https://proxy.invalid/v1"\n'
            'tier = "default"\nsmall_height = 720\n'
            '[screen]\njpeg_quality = 91\n'
        )
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            original = runtime / 'settings.toml'
            original.write_text(source, encoding='utf-8')
            with (
                mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                mock.patch.object(continuous_listen, 'ROOT', runtime),
                mock.patch.dict(
                    os.environ,
                    {
                        'AURALIS_ENGINE_PROVIDER': 'openai',
                        'AURALIS_ENGINE_PROTOCOL': 'openai',
                        'AURALIS_ENGINE_AUTH': 'api_key',
                        'AURALIS_ENGINE_MODEL': 'gpt-6.1-terra',
                        'AURALIS_ENGINE_URL': 'https://api.openai.com/v1',
                        'AURALIS_ENGINE_KEY_ENV': 'OPENAI_API_KEY',
                    },
                    clear=True,
                ),
            ):
                command = continuous_listen.engine_command()
            configured = (runtime / 'desktop.engine.toml').read_text(encoding='utf-8')
            self.assertEqual(original.read_text(encoding='utf-8'), source)
            self.assertEqual(
                command[-4:],
                ['--provider', 'openai', '--config', str(runtime / 'desktop.engine.toml')],
            )
            self.assertEqual(configured.count('[provider.openai]'), 1)
            self.assertIn('[model]\nprovider = "openai"\n', configured)
            self.assertIn('api = "openai"\n', configured)
            self.assertIn('auth = "api_key"\n', configured)
            self.assertIn('tier = "default"\n', configured)
            self.assertIn('small_height = 720\n', configured)
            self.assertIn('live = ""\n', configured)
            self.assertIn('transcribe = "deepseek"\n', configured)
            self.assertIn('[screen]\njpeg_quality = 91\n', configured)

    def test_chatgpt_profile_uses_plan_auth_and_never_url_credentials(self):
        source = (
            '[model]\nprovider = "deepseek"\n'
            '[provider."chatgpt"]\nmodel = "old"\nauth = "api_key"\n'
            '[screen]\nfps = 20\n'
        )
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            (runtime / 'settings.toml').write_text(source, encoding='utf-8')
            with (
                mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                mock.patch.object(continuous_listen, 'ROOT', runtime),
                mock.patch.dict(
                    os.environ,
                    {
                        'AURALIS_ENGINE_PROVIDER': 'chatgpt',
                        'AURALIS_ENGINE_PROTOCOL': 'openai',
                        'AURALIS_ENGINE_AUTH': 'chatgpt',
                        'AURALIS_ENGINE_MODEL': 'gpt-6.1-terra',
                        'AURALIS_ENGINE_URL': 'https://api.openai.com/v1',
                        'AURALIS_ENGINE_KEY_ENV': 'AURALIS_KEY_CHATGPT',
                    },
                    clear=True,
                ),
            ):
                continuous_listen.engine_command()
            configured = (runtime / 'desktop.engine.toml').read_text(encoding='utf-8')
            self.assertEqual(configured.count('[provider."chatgpt"]'), 1)
            self.assertIn('auth = "chatgpt"\n', configured)
            self.assertNotIn('auth = "api_key"\n', configured)
            self.assertIn('key_env = "AURALIS_KEY_CHATGPT"\n', configured)
            self.assertIn('model = "gpt-6.1-terra"\n', configured)
            self.assertIn('[screen]\nfps = 20\n', configured)

    def test_custom_openai_and_deepseek_profiles_remove_incompatible_fields(self):
        source = (
            '[model]\nprovider = "deepseek"\n'
            '[provider."team-gateway"]\n'
            'api = "deepseek"\ntier = "fast"\nshow_press = true\nhalves = true\n'
            'model = "old-team"\n[provider."cheap-deepseek"]\n'
            'api = "openai"\ntier = "fast"\nkeep_tokens = 18_000 # old default\n'
        )
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            (runtime / 'settings.toml').write_text(source, encoding='utf-8')
            with mock.patch.object(continuous_listen, 'RUNTIME', runtime), mock.patch.object(
                continuous_listen, 'ROOT', runtime
            ):
                with mock.patch.dict(
                    os.environ,
                    {
                        'AURALIS_ENGINE_PROVIDER': 'team-gateway',
                        'AURALIS_ENGINE_PROTOCOL': 'openai',
                        'AURALIS_ENGINE_AUTH': 'api_key',
                        'AURALIS_ENGINE_MODEL': 'team-vision',
                        'AURALIS_ENGINE_URL': 'https://gateway.example/v1',
                        'AURALIS_ENGINE_KEY_ENV': 'AURALIS_KEY_TEAM_GATEWAY',
                    },
                    clear=True,
                ):
                    command = continuous_listen.engine_command()
                configured = (runtime / 'desktop.engine.toml').read_text(encoding='utf-8')
                self.assertIn('--provider', command)
                self.assertEqual(command[command.index('--provider') + 1], 'team-gateway')
                self.assertEqual(configured.count('[provider."team-gateway"]'), 1)
                self.assertIn('api = "openai"\n', configured)
                self.assertIn('model = "team-vision"\n', configured)
                self.assertIn('url = "https://gateway.example/v1"\n', configured)
                self.assertNotIn('show_press', configured)
                self.assertNotIn('halves', configured)
                self.assertNotIn('model = "old-team"', configured)

                with mock.patch.dict(
                    os.environ,
                    {
                        'AURALIS_ENGINE_PROVIDER': 'cheap-deepseek',
                        'AURALIS_ENGINE_PROTOCOL': 'deepseek',
                        'AURALIS_ENGINE_AUTH': 'api_key',
                        'AURALIS_ENGINE_MODEL': 'deepseek-fast',
                        'AURALIS_ENGINE_URL': 'https://api.deepseek.com',
                        'AURALIS_ENGINE_KEY_ENV': 'AURALIS_KEY_CHEAP_DEEPSEEK',
                    },
                    clear=True,
                ):
                    continuous_listen.engine_command()
                configured = (runtime / 'desktop.engine.toml').read_text(encoding='utf-8')
                self.assertEqual(configured.count('[provider."cheap-deepseek"]'), 1)
                self.assertIn('api = "deepseek"\n', configured)
                self.assertIn('keep_tokens = 64000 # old default\n', configured)
                self.assertEqual(configured.count('tier = "fast"'), 1)

    def test_invalid_provider_profiles_never_replace_the_previous_config(self):
        valid = {
            'AURALIS_ENGINE_PROVIDER': 'custom',
            'AURALIS_ENGINE_PROTOCOL': 'openai',
            'AURALIS_ENGINE_AUTH': 'api_key',
            'AURALIS_ENGINE_MODEL': 'vision-model',
            'AURALIS_ENGINE_URL': 'https://gateway.example/v1',
            'AURALIS_ENGINE_KEY_ENV': 'AURALIS_KEY_CUSTOM',
        }
        invalid_variants = [
            {'AURALIS_ENGINE_PROVIDER': '../custom'},
            {'AURALIS_ENGINE_PROVIDER': 'live'},
            {'AURALIS_ENGINE_PROVIDER': 'custom.profile'},
            {'AURALIS_ENGINE_PROVIDER': 'custom\n'},
            {'AURALIS_ENGINE_PROVIDER': 'UpperCase'},
            {'AURALIS_ENGINE_PROVIDER': 'custom' * 6},
            {'AURALIS_ENGINE_PROTOCOL': 'anthropic'},
            {'AURALIS_ENGINE_PROTOCOL': ''},
            {'AURALIS_ENGINE_PROTOCOL': 'openai\n'},
            {'AURALIS_ENGINE_AUTH': 'oauth'},
            {'AURALIS_ENGINE_AUTH': 'apikey'},
            {'AURALIS_ENGINE_AUTH': ''},
            {'AURALIS_ENGINE_MODEL': 'bad\nmodel'},
            {'AURALIS_ENGINE_MODEL': 'model\n'},
            {'AURALIS_ENGINE_MODEL': ''},
            {'AURALIS_ENGINE_MODEL': 'model\x7f'},
            {'AURALIS_ENGINE_MODEL': 'model\u0085'},
            {'AURALIS_ENGINE_MODEL': 'model\u202e'},
            {'AURALIS_ENGINE_URL': 'ftp://gateway.example/v1'},
            {'AURALIS_ENGINE_URL': 'https://user@gateway.example/v1'},
            {'AURALIS_ENGINE_URL': 'https://user:password@gateway.example/v1'},
            {'AURALIS_ENGINE_URL': 'https://gateway.example/v1?key=fixture'},
            {'AURALIS_ENGINE_URL': 'https://gateway.example/v1\n'},
            {'AURALIS_ENGINE_URL': 'https://gateway.example/\x7f'},
            {'AURALIS_ENGINE_URL': 'https://gateway.example:invalid/v1'},
            {'AURALIS_ENGINE_URL': 'https://[invalid/v1'},
            {'AURALIS_ENGINE_URL': 'https:///v1'},
            {'AURALIS_ENGINE_URL': 'https://gateway.example\\v1'},
            {'AURALIS_ENGINE_URL': ''},
            {'AURALIS_ENGINE_KEY_ENV': 'sk-not-a-name'},
            {'AURALIS_ENGINE_KEY_ENV': 'sk_fixture'},
            {'AURALIS_ENGINE_KEY_ENV': '1_KEY'},
            {'AURALIS_ENGINE_KEY_ENV': 'KEY\n'},
            {'AURALIS_ENGINE_KEY_ENV': 'KEY"\n[model]'},
            {'AURALIS_ENGINE_KEY_ENV': ''},
            {'AURALIS_ENGINE_NAME': 'Name\x1b[31m'},
            {'AURALIS_ENGINE_NAME': 'Name\x7f'},
            {'AURALIS_ENGINE_NAME': 'Name\u202e'},
            {
                'AURALIS_ENGINE_PROVIDER': 'plan',
                'AURALIS_ENGINE_AUTH': 'chatgpt',
                'AURALIS_ENGINE_URL': 'https://proxy.example/v1',
            },
            {
                'AURALIS_ENGINE_AUTH': 'chatgpt',
                'AURALIS_ENGINE_PROTOCOL': 'deepseek',
                'AURALIS_ENGINE_URL': 'https://api.openai.com/v1',
            },
        ]
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            (runtime / 'settings.toml').write_text(
                '[model]\nprovider = "deepseek"\n',
                encoding='utf-8',
            )
            config = runtime / 'desktop.engine.toml'
            config.write_text('keep', encoding='utf-8')
            for changes in invalid_variants:
                environment = {**valid, **changes}
                with (
                    self.subTest(changes=changes),
                    mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                    mock.patch.object(continuous_listen, 'ROOT', runtime),
                    mock.patch.dict(os.environ, environment, clear=True),
                ):
                    with self.assertRaises(ValueError):
                        continuous_listen.engine_command()
                    self.assertEqual(config.read_text(encoding='utf-8'), 'keep')

    def test_generated_session_config_contains_no_secret_value(self):
        source = '[model]\nprovider = "deepseek"\n'
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            (runtime / 'settings.toml').write_text(source, encoding='utf-8')
            with (
                mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                mock.patch.object(continuous_listen, 'ROOT', runtime),
                mock.patch.dict(
                    os.environ,
                    {
                        'AURALIS_ENGINE_PROVIDER': 'openai',
                        'AURALIS_ENGINE_PROTOCOL': 'openai',
                        'AURALIS_ENGINE_AUTH': 'api_key',
                        'AURALIS_ENGINE_MODEL': 'gpt-6.1-terra',
                        'AURALIS_ENGINE_URL': 'https://api.openai.com/v1',
                        'AURALIS_ENGINE_KEY_ENV': 'OPENAI_API_KEY',
                        'OPENAI_API_KEY': 'fixture-not-a-key',
                    },
                    clear=True,
                ),
            ):
                continuous_listen.engine_command()
            configured = (runtime / 'desktop.engine.toml').read_text(encoding='utf-8')
            self.assertNotIn('fixture-not-a-key', configured)
            self.assertIn('key_env = "OPENAI_API_KEY"\n', configured)

    def test_engine_key_environment_does_not_override_the_asr_key(self):
        with (
            mock.patch.dict(os.environ, {
                'AURALIS_ENGINE_KEY_ENV': 'TEAM_API_KEY',
                'TEAM_API_KEY': 'fixture-engine-key',
                'DEEPSEEK_API_KEY': 'fixture-asr-key',
            }, clear=True),
            mock.patch.object(
                continuous_listen,
                'read_env_key',
                side_effect=AssertionError('No credential file should be read'),
            ),
        ):
            self.assertEqual(continuous_listen.key(), 'fixture-asr-key')

    def generate_config(self, source, environment):
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            original = runtime / 'settings.toml'
            original.write_text(source, encoding='utf-8')
            with (
                mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                mock.patch.object(continuous_listen, 'ROOT', runtime),
                mock.patch.dict(os.environ, environment, clear=True),
            ):
                continuous_listen.engine_command()
            self.assertEqual(original.read_text(encoding='utf-8'), source)
            return (runtime / 'desktop.engine.toml').read_text(encoding='utf-8')

    def test_provider_only_environment_creates_session_copy(self):
        configured = self.generate_config(
            '[model]\nprovider = "openai"\n',
            {'AURALIS_ENGINE_PROVIDER': 'deepseek'},
        )
        self.assertIn('[model]\nprovider = "deepseek"\n', configured)
        self.assertIn('[provider.deepseek]\n', configured)

    def test_final_provider_header_without_a_newline_remains_valid(self):
        configured = self.generate_config(
            '[model]\nprovider = "openai"\n[provider.deepseek]',
            {'AURALIS_ENGINE_PROVIDER': 'deepseek'},
        )
        self.assertIn('[provider.deepseek]\napi = "deepseek"\n', configured)
        self.assertIn('[model]\nprovider = "deepseek"\n', configured)

    def test_numeric_custom_provider_is_a_valid_quoted_key(self):
        configured = self.generate_config(
            '[model]\nprovider = "deepseek"\n',
            {
                'AURALIS_ENGINE_PROVIDER': '123-gateway',
                'AURALIS_ENGINE_PROTOCOL': 'openai',
            },
        )
        self.assertIn('[provider."123-gateway"]\n', configured)
        self.assertIn('[model]\nprovider = "123-gateway"\n', configured)

    def test_chatgpt_official_url_allows_a_trailing_slash(self):
        configured = self.generate_config(
            '[model]\nprovider = "deepseek"\n',
            {
                'AURALIS_ENGINE_PROVIDER': 'openai',
                'AURALIS_ENGINE_AUTH': 'chatgpt',
                'AURALIS_ENGINE_URL': 'https://api.openai.com/v1/',
            },
        )
        self.assertIn('auth = "chatgpt"\n', configured)
        self.assertIn('url = "https://api.openai.com/v1"\n', configured)

    def test_multiline_values_are_replaced_as_complete_statements(self):
        configured = self.generate_config(
            '[model] # [header in comment]\nprovider = """\nopenai"""\n'
            'instant = false\n'
            '[provider.deepseek]\nmodel = """\n'
            '[model]\nprovider = "within a string"\n'
            '"""\nurl = \'\'\'https://old.example\n/v1\'\'\'\n'
            'live = """old\nlistener"""\n'
            '[screen]\nfps = 20\n',
            {'AURALIS_ENGINE_MODEL': 'desktop-model'},
        )
        self.assertIn('instant = false\n', configured)
        self.assertIn('model = "desktop-model"\n', configured)
        self.assertNotIn('within a string', configured)
        self.assertNotIn('/v1\'\'\'', configured)
        self.assertEqual(configured.count('provider = "deepseek"'), 1)
        self.assertIn('[screen]\nfps = 20\n', configured)

    def test_escaped_provider_keys_are_updated_without_duplicate_sections(self):
        configured = self.generate_config(
            '[model]\n"\\u0070rovider" = "deepseek"\n'
            '[ provider . "\\u006fpenai" ] # existing\n'
            '"\\u006dodel" = "old"\nshow_press = true\nhalves = true\n'
            'small_height = 720\n',
            {'AURALIS_ENGINE_PROVIDER': 'openai'},
        )
        self.assertEqual(configured.count('existing'), 1)
        self.assertNotIn('[provider.openai]', configured)
        self.assertNotIn('show_press', configured)
        self.assertNotIn('halves', configured)
        self.assertNotIn('"old"', configured)
        self.assertIn('small_height = 720\n', configured)
        self.assertIn('provider = "openai"\n', configured)

    def test_ambiguous_provider_sections_do_not_overwrite_previous_config(self):
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            (runtime / 'settings.toml').write_text(
                '[model]\nprovider = "openai"\n'
                '[provider.openai]\nmodel = "one"\n'
                '[provider.OpenAI]\nmodel = "two"\n',
                encoding='utf-8',
            )
            config = runtime / 'desktop.engine.toml'
            config.write_text('previous', encoding='utf-8')
            with (
                mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                mock.patch.dict(os.environ, {'AURALIS_ENGINE_PROVIDER': 'openai'}, clear=True),
            ):
                with self.assertRaises(ValueError):
                    continuous_listen.engine_command()
            self.assertEqual(config.read_text(encoding='utf-8'), 'previous')

    def test_model_toml_punctuation_is_encoded_as_a_string_value(self):
        model = 'vision"\\[model]#'
        configured = self.generate_config(
            '[model]\nprovider = "deepseek"\n',
            {'AURALIS_ENGINE_MODEL': model},
        )
        model_line = next(line for line in configured.splitlines() if line.startswith('model = '))
        self.assertEqual(json.loads(model_line.partition('=')[2]), model)
        self.assertEqual(configured.count('[model]'), 2)

    def test_repository_defaults_work_when_runtime_does_not_exist(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            defaults = root / 'defaults'
            defaults.mkdir()
            (defaults / 'settings.toml').write_text(
                '[model]\nprovider = "openai"\n[session]\nask_first = false\n',
                encoding='utf-8',
            )
            runtime = root / 'new-runtime'
            with (
                mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                mock.patch.object(continuous_listen, 'ROOT', root),
                mock.patch.dict(os.environ, {'AURALIS_ENGINE_PROVIDER': 'openai'}, clear=True),
            ):
                continuous_listen.engine_command()
            configured = (runtime / 'desktop.engine.toml').read_text(encoding='utf-8')
            self.assertIn('[session]\nask_first = false\n', configured)
            self.assertFalse((runtime / 'settings.toml').exists())

    def runtime_optimization_environment(self):
        return {
            'AURALIS_ENGINE_PROVIDER': 'deepseek',
            'AURALIS_ENGINE_PROTOCOL': 'deepseek',
            'AURALIS_ENGINE_AUTH': 'api_key',
            'AURALIS_ENGINE_MODEL': 'deepseek-flash',
            'AURALIS_ENGINE_URL': 'https://api.deepseek.com',
            'AURALIS_ENGINE_KEY_ENV': 'AURALIS_KEY_DEEPSEEK',
            'AURALIS_ENGINE_PROXY_MODE': 'custom',
            'AURALIS_ENGINE_PROXY_URL': 'http://127.0.0.1:7890',
            'AURALIS_ENGINE_GO_ON_S': '5.5',
            'AURALIS_ENGINE_FILM': '0',
            'AURALIS_ENGINE_EFFORT': 'high',
            'AURALIS_ENGINE_TWICE': '0',
            'AURALIS_ENGINE_PLAIN_AFTER_MS': '2500',
        }

    def test_runtime_optimization_settings_are_written_to_the_session_copy(self):
        source = (
            '[app]\nproxy = ""\n'
            '[model]\nprovider = "openai"\nfilm = true\n'
            '[provider.deepseek]\n'
            'model = "old-model"\ntwice = true\nplain_after_ms = 4000\n'
            'effort = "low"\n'
        )
        configured = self.generate_config(
            source,
            self.runtime_optimization_environment(),
        )
        self.assertIn('[app]\nproxy = "http://127.0.0.1:7890"\n', configured)
        self.assertIn('film = false\n', configured)
        self.assertIn('effort = "high"\n', configured)
        self.assertIn('twice = false\n', configured)
        self.assertIn('plain_after_ms = 2500\n', configured)
        self.assertIn('[session]\ngo_on_s = 5.5\n', configured)
        self.assertEqual(configured.count('[app]'), 1)
        self.assertEqual(configured.count('[model]'), 1)
        self.assertEqual(configured.count('[session]'), 1)
        self.assertEqual(configured.count('[provider.deepseek]'), 1)
        self.assertNotIn('twice = true', configured)
        self.assertNotIn('plain_after_ms = 4000', configured)
        self.assertNotIn('effort = "low"', configured)

    def test_openai_profile_ignores_and_removes_deepseek_racing_fields(self):
        environment = self.runtime_optimization_environment()
        environment.update({
            'AURALIS_ENGINE_PROVIDER': 'openai',
            'AURALIS_ENGINE_PROTOCOL': 'openai',
            'AURALIS_ENGINE_MODEL': 'gpt-test',
            'AURALIS_ENGINE_URL': 'https://api.openai.com/v1',
            'AURALIS_ENGINE_KEY_ENV': 'OPENAI_API_KEY',
            'AURALIS_ENGINE_PROXY_MODE': 'direct',
        })
        environment.pop('AURALIS_ENGINE_PROXY_URL')
        configured = self.generate_config(
            '[model]\nprovider = "deepseek"\nfilm = true\n'
            '[provider.openai]\nmodel = "old"\ntwice = true\nplain_after_ms = 4000\n'
            'effort = "low"\n'
            '[app]\nproxy = ""\n[session]\ngo_on_s = 3.0\n',
            environment,
        )
        self.assertIn('[app]\nproxy = "none"\n', configured)
        self.assertIn('film = false\n', configured)
        self.assertIn('[session]\ngo_on_s = 5.5\n', configured)
        self.assertNotIn('twice', configured)
        self.assertNotIn('plain_after_ms', configured)
        self.assertNotIn('effort', configured)

    def test_invalid_runtime_optimization_environment_never_replaces_previous_config(self):
        base = self.runtime_optimization_environment()
        variants = []
        for key, value in [
            ('AURALIS_ENGINE_PROXY_MODE', 'proxy'),
            ('AURALIS_ENGINE_PROXY_MODE', ''),
            ('AURALIS_ENGINE_PROXY_URL', ''),
            ('AURALIS_ENGINE_PROXY_URL', 'socks5://127.0.0.1:1080'),
            ('AURALIS_ENGINE_PROXY_URL', 'http://127.0.0.1:7890/path'),
            ('AURALIS_ENGINE_PROXY_URL', 'http://user@127.0.0.1:7890'),
            ('AURALIS_ENGINE_PROXY_URL', 'http://127.0.0.1:0'),
            ('AURALIS_ENGINE_PROXY_URL', 'http://127.0.0.1:65536'),
            ('AURALIS_ENGINE_GO_ON_S', 'nan'),
            ('AURALIS_ENGINE_GO_ON_S', 'inf'),
            ('AURALIS_ENGINE_GO_ON_S', '-0.1'),
            ('AURALIS_ENGINE_GO_ON_S', '3600.1'),
            ('AURALIS_ENGINE_GO_ON_S', 'later'),
            ('AURALIS_ENGINE_FILM', 'true'),
            ('AURALIS_ENGINE_FILM', '2'),
            ('AURALIS_ENGINE_EFFORT', 'medium'),
            ('AURALIS_ENGINE_EFFORT', ''),
            ('AURALIS_ENGINE_TWICE', 'yes'),
            ('AURALIS_ENGINE_PLAIN_AFTER_MS', '250'),
            ('AURALIS_ENGINE_PLAIN_AFTER_MS', '60001'),
            ('AURALIS_ENGINE_PLAIN_AFTER_MS', '-1'),
            ('AURALIS_ENGINE_PLAIN_AFTER_MS', 'later'),
        ]:
            variants.append({**base, key: value})
        missing_mode = dict(base)
        missing_mode.pop('AURALIS_ENGINE_PROXY_MODE')
        variants.append(missing_mode)
        missing_url = dict(base)
        missing_url.pop('AURALIS_ENGINE_PROXY_URL')
        variants.append(missing_url)
        provider_keys = {
            'AURALIS_ENGINE_PROVIDER',
            'AURALIS_ENGINE_PROTOCOL',
            'AURALIS_ENGINE_AUTH',
            'AURALIS_ENGINE_MODEL',
            'AURALIS_ENGINE_URL',
            'AURALIS_ENGINE_KEY_ENV',
        }
        variants.append({key: value for key, value in base.items() if key not in provider_keys})

        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            (runtime / 'settings.toml').write_text(
                '[model]\nprovider = "deepseek"\n',
                encoding='utf-8',
            )
            config = runtime / 'desktop.engine.toml'
            config.write_text('previous', encoding='utf-8')
            for environment in variants:
                with (
                    self.subTest(environment=environment),
                    mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                    mock.patch.object(continuous_listen, 'ROOT', runtime),
                    mock.patch.dict(os.environ, environment, clear=True),
                ):
                    with self.assertRaises(ValueError):
                        continuous_listen.engine_command()
                    self.assertEqual(config.read_text(encoding='utf-8'), 'previous')


class MainFlowTests(unittest.TestCase):
    def test_asr_completion_keeps_busy_while_the_next_sentence_is_recording(self):
        self.assert_voice_interleaving(discard_second=False)

    def test_short_noise_cannot_clear_an_older_pending_asr_request(self):
        self.assert_voice_interleaving(discard_second=True)

    def assert_voice_interleaving(self, *, discard_second):
        # Run the real main wiring with synchronous microphone/ASR events.
        # Sentence A goes to ASR, then B starts before A completes. A false
        # start for B must not clear A, and A must not clear a real B recording.
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            stop_path = runtime / 'continuous.stop'
            signals = []
            captured = {}

            class FakeStdin:
                def write(self, payload):
                    prefix = b'AURALIS_VOICE_BUSY '
                    if payload.startswith(prefix):
                        signals.append(payload[len(prefix):].strip() == b'1')

                def flush(self):
                    pass

            class FakeProcess:
                stdin = FakeStdin()
                returncode = None

                def poll(self):
                    return self.returncode

                def terminate(self):
                    self.returncode = 0

                kill = terminate

                def wait(self, timeout=None):
                    return self.returncode

            class OrderedASR:
                def __init__(self, transcribe, deliver, **kwargs):
                    self.deliver = deliver
                    self.idle = kwargs.get('on_idle')
                    self.in_flight = 0
                    captured['pipeline'] = self

                def start(self):
                    pass

                def submit(self, utterance):
                    self.in_flight += 1
                    return self.in_flight

                def complete(self):
                    self.deliver(types.SimpleNamespace(
                        error=None, text='', asr_ms=1, total_ms=1,
                    ))
                    self.in_flight -= 1
                    if self.in_flight == 0 and self.idle is not None:
                        self.idle()

                def close(self):
                    pass

            class OrderedMicrophone:
                threshold = 400
                noise_floor = 100
                steady_noise_drops = short_noise_drops = 0

                def __init__(self, **kwargs):
                    self.start = kwargs['on_speech_start']
                    self.end = kwargs['on_speech_end']
                    self.blocks = 0

                def feed(self, block, captured_at=None):
                    self.blocks += 1
                    if self.blocks == 1:
                        self.start()
                        self.end(True)
                        return make_utterance(b'A')
                    if self.blocks == 2:
                        self.start()
                        if discard_second:
                            self.end(False)
                        captured['while_pending'] = signals[-1]
                    if self.blocks == 3:
                        captured['pipeline'].complete()
                        captured['after_asr'] = signals[-1]
                        if not discard_second:
                            self.end(False)
                        stop_path.write_text('stop', encoding='utf-8')
                    return None

            class FakeInputStream:
                def __init__(self, **kwargs):
                    self.callback = kwargs['callback']

                def __enter__(self):
                    for _ in range(3):
                        self.callback(SILENCE, FRAME_SAMPLES, None, None)
                    return self

                def __exit__(self, *args):
                    return False

            sounddevice = types.SimpleNamespace(
                query_devices=lambda **kwargs: {
                    'name': 'Synthetic microphone', 'default_samplerate': RATE,
                },
                check_input_settings=lambda **kwargs: None,
                RawInputStream=FakeInputStream,
            )
            with (
                mock.patch.object(continuous_listen, 'RUNTIME', runtime),
                mock.patch.object(continuous_listen, 'STOP', stop_path),
                mock.patch.object(
                    continuous_listen, 'STATUS_FILE', runtime / 'status.json',
                ),
                mock.patch.object(continuous_listen, 'key', return_value='fixture'),
                mock.patch.object(continuous_listen, 'ASRClient', mock.Mock()),
                mock.patch.object(
                    continuous_listen, '_acquire_instance_lock', return_value=None,
                ),
                mock.patch.object(continuous_listen, '_release_instance_lock'),
                mock.patch.object(
                    continuous_listen.subprocess, 'Popen',
                    return_value=FakeProcess(),
                ),
                mock.patch.object(
                    continuous_listen, 'engine_command', return_value=['unused'],
                ),
                mock.patch.object(
                    continuous_listen, 'TranscriptionPipeline', OrderedASR,
                ),
                mock.patch.object(
                    continuous_listen, 'AdaptiveSegmenter', OrderedMicrophone,
                ),
                mock.patch.dict(sys.modules, {'sounddevice': sounddevice}),
                mock.patch.dict(os.environ, {}, clear=True),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                main([])

            self.assertTrue(
                captured['while_pending'],
                'a false start must not clear sentence A while ASR is pending',
            )
            self.assertEqual(
                captured['after_asr'], not discard_second,
                'ASR completion may clear busy only when no sentence is recording',
            )
            self.assertFalse(signals[-1], 'all sources are idle at the end')

    def test_listener_delivers_once_without_logging_text_or_key(self):
        self.assert_listener_flow({})

    def test_openai_listener_status_and_asr_credentials_are_independent(self):
        self.assert_listener_flow({
            'AURALIS_ENGINE_PROVIDER': 'team-openai',
            'AURALIS_ENGINE_PROTOCOL': 'openai',
            'AURALIS_ENGINE_AUTH': 'api_key',
            'AURALIS_ENGINE_MODEL': 'team-model',
            'AURALIS_ENGINE_URL': 'https://gateway.example/v1',
            'AURALIS_ENGINE_KEY_ENV': 'TEAM_API_KEY',
            'AURALIS_ENGINE_NAME': 'Team Gateway',
            'TEAM_API_KEY': 'separate-engine-key',
        })

    def assert_listener_flow(self, environment):
        secret = 'main-flow-secret-never-log-this'
        transcript = '打开浏览器'
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            (runtime / 'settings.toml').write_text(
                '[model]\nprovider = "deepseek"\n',
                encoding='utf-8',
            )
            stop_path = runtime / 'continuous.stop'
            written = []
            voice_signals = []
            engine_calls = []

            class FakeStdin:
                def write(self, payload):
                    if payload.startswith(b'AURALIS_VOICE_BUSY '):
                        voice_signals.append(payload)
                        return
                    written.append(bytes(payload))
                    stop_path.write_text('stop', encoding='utf-8')

                def flush(self):
                    pass

            class FakeProcess:
                def __init__(self, *args, **kwargs):
                    engine_calls.append(args[0])
                    self.stdin = FakeStdin()
                    self.returncode = None

                def poll(self):
                    return self.returncode

                def terminate(self):
                    self.returncode = 0

                def kill(self):
                    self.returncode = 1

                def wait(self, timeout=None):
                    return self.returncode

            created_asr = []
            clock = [1000.0]

            class FakeASRClient:
                def __init__(self, api_key):
                    self.api_key = api_key
                    self.calls = 0
                    self.closed = False
                    created_asr.append(self)

                def transcribe(self, pcm, rate):
                    self.calls += 1
                    return transcript

                def close(self):
                    self.closed = True

            fed_blocks = 0

            class FakeInputStream:
                def __init__(self, **kwargs):
                    self.callback = kwargs['callback']

                def __enter__(self):
                    nonlocal fed_blocks
                    blocks = [SILENCE] * 10 + [alternating_block(1000)] * 20
                    blocks += [SILENCE] * 20
                    for block in blocks:
                        clock[0] += FRAME_SECONDS
                        self.callback(block, FRAME_SAMPLES, None, None)
                        fed_blocks += 1
                    return self

                def __exit__(self, exc_type, exc, traceback):
                    return False

            fake_sounddevice = types.SimpleNamespace(
                query_devices=lambda kind: {
                    'name': 'Synthetic microphone',
                    'default_samplerate': RATE,
                },
                check_input_settings=lambda **kwargs: None,
                RawInputStream=FakeInputStream,
            )
            fake_time = types.SimpleNamespace(
                strftime=time.strftime,
                localtime=time.localtime,
                time=time.time,
                monotonic=lambda: clock[0],
            )
            output = io.StringIO()

            with mock.patch('continuous_listen.RUNTIME', runtime), mock.patch(
                'continuous_listen.STATUS_FILE', runtime / 'continuous.status.json'
            ), mock.patch(
                'continuous_listen.STOP', stop_path
            ), mock.patch('continuous_listen.key', return_value=secret), mock.patch(
                'continuous_listen.ASRClient', FakeASRClient
            ), mock.patch(
                'continuous_listen._acquire_instance_lock',
                return_value=mock.Mock(close=lambda: None),
            ), mock.patch(
                'continuous_listen._release_instance_lock'
            ), mock.patch(
                'continuous_listen.subprocess.Popen', FakeProcess
            ), mock.patch.dict(
                sys.modules, {'sounddevice': fake_sounddevice}
            ), mock.patch(
                'continuous_listen.time', fake_time
            ), mock.patch.dict(
                os.environ, {'AURALIS_SESSION_ID': '17', **environment}, clear=True
            ), contextlib.redirect_stdout(output):
                main([])

            logs = output.getvalue()
            self.assertEqual(fed_blocks, 50)
            self.assertEqual(created_asr[0].calls, 1)
            self.assertEqual(written, [(transcript + '\n').encode('utf-8')])
            self.assertIn(b'AURALIS_VOICE_BUSY 1\n', voice_signals)
            self.assertIn(b'AURALIS_VOICE_BUSY 0\n', voice_signals)
            command = engine_calls[0]
            provider = environment.get('AURALIS_ENGINE_PROVIDER', 'deepseek')
            self.assertEqual(command[command.index('--provider') + 1], provider)
            status = json.loads((runtime / 'continuous.status.json').read_text(encoding='utf-8'))
            self.assertEqual(status['session_id'], 17)
            self.assertEqual(status['provider'], provider)
            self.assertEqual(status['model'], environment.get('AURALIS_ENGINE_MODEL', 'deepseek-flash'))
            self.assertEqual(created_asr[0].api_key, secret)
            self.assertIn('Utterance ready', logs)
            self.assertIn('speech_end_to_segment_ms=600', logs)
            self.assertIn('Transcription delivered', logs)
            self.assertIn('STOPPED: microphone closed', logs)
            self.assertNotIn(transcript, logs)
            self.assertNotIn(secret, logs)
            self.assertNotIn('separate-engine-key', logs)
            self.assertNotIn('https://gateway.example', logs)


if __name__ == '__main__':
    unittest.main()
