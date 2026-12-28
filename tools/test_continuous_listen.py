import struct
import tempfile
import unittest
from unittest import mock
from pathlib import Path

from continuous_listen import RUNTIME, Segmenter, key, read_env_key


class SegmentationTests(unittest.TestCase):
    def setUp(self):
        self.silence = bytes(720 * 2)
        self.voice = struct.pack('<720h', *([1000, -1000] * 360))

    def test_silence_never_submits(self):
        segmenter = Segmenter()
        self.assertTrue(all(segmenter.feed(self.silence) is None for _ in range(1000)))

    def test_speech_submits_once_after_pause_and_resets(self):
        segmenter = Segmenter()
        for _ in range(10):
            self.assertIsNone(segmenter.feed(self.silence))
        for _ in range(20):
            self.assertIsNone(segmenter.feed(self.voice))
        for _ in range(29):
            self.assertIsNone(segmenter.feed(self.silence))
        self.assertIn(self.voice, segmenter.feed(self.silence))
        self.assertTrue(all(segmenter.feed(self.silence) is None for _ in range(100)))

    def test_short_noise_is_discarded(self):
        segmenter = Segmenter()
        segmenter.feed(self.voice)
        self.assertTrue(all(segmenter.feed(self.silence) is None for _ in range(40)))

    def test_long_speech_is_bounded(self):
        segmenter = Segmenter()
        results = [segmenter.feed(self.voice) for _ in range(700)]
        self.assertEqual(sum(result is not None for result in results), 1)


class BrandAndConfigTests(unittest.TestCase):
    def test_runtime_uses_the_auralis_layout(self):
        self.assertEqual(RUNTIME.name, 'auralis-0.2.0-windows-x64')
        self.assertEqual(RUNTIME.parent.name, 'runtime')

    def test_env_file_reader_trims_and_ignores_other_values(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / '.env'
            path.write_text('OPENAI_API_KEY=x\nDEEPSEEK_API_KEY="test-value"\n', encoding='utf-8')
            self.assertEqual(read_env_key(path), 'test-value')
            self.assertIsNone(read_env_key(Path(folder) / 'missing.env'))

    def test_environment_key_takes_precedence(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            with mock.patch.dict('os.environ', {'DEEPSEEK_API_KEY': 'from-environment'}):
                with mock.patch('continuous_listen.RUNTIME', root), mock.patch('continuous_listen.ROOT', root):
                    self.assertEqual(key(), 'from-environment')


if __name__ == '__main__':
    unittest.main()
