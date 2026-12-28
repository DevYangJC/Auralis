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
            self.assertIn('[provider.deepseek]\nmodel = "deepseek-flash"\nlive = ""\n', config)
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
            with mock.patch.dict(os.environ, {'AURALIS_ENGINE_PROVIDER': 'openai'}, clear=True):
                with self.assertRaises(ValueError):
                    continuous_listen.engine_command()


class MainFlowTests(unittest.TestCase):
    def test_listener_delivers_once_without_logging_text_or_key(self):
        secret = 'main-flow-secret-never-log-this'
        transcript = '打开浏览器'
        with tempfile.TemporaryDirectory() as folder:
            runtime = Path(folder)
            stop_path = runtime / 'continuous.stop'
            written = []
            engine_calls = []

            class FakeStdin:
                def write(self, payload):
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
                os.environ, {'AURALIS_SESSION_ID': '17'}, clear=True
            ), contextlib.redirect_stdout(output):
                main([])

            logs = output.getvalue()
            self.assertEqual(fed_blocks, 50)
            self.assertEqual(created_asr[0].calls, 1)
            self.assertEqual(written, [(transcript + '\n').encode('utf-8')])
            self.assertEqual(engine_calls[0][-2:], ['--provider', 'deepseek'])
            status = json.loads((runtime / 'continuous.status.json').read_text(encoding='utf-8'))
            self.assertEqual(status['session_id'], 17)
            self.assertIn('Utterance ready', logs)
            self.assertIn('speech_end_to_segment_ms=600', logs)
            self.assertIn('Transcription delivered', logs)
            self.assertIn('STOPPED: microphone closed', logs)
            self.assertNotIn(transcript, logs)
            self.assertNotIn(secret, logs)


if __name__ == '__main__':
    unittest.main()
