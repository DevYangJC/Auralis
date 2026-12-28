"""Local voice segmentation -> DeepSeek ASR -> Auralis's UTF-8 stdin."""
import argparse
import audioop
from collections import deque
import io
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.request
import wave

ROOT = Path(__file__).resolve().parents[1]
RUNTIME = ROOT / 'runtime' / 'auralis-0.2.0-windows-x64'
STOP = RUNTIME / 'continuous.stop'


def log(message):
    print(time.strftime('%H:%M:%S'), message, flush=True)


def read_env_key(path):
    if not path.is_file():
        return None
    for line in path.read_text(encoding='utf-8-sig').splitlines():
        name, separator, value = line.partition('=')
        if separator and name.strip() == 'DEEPSEEK_API_KEY':
            return value.strip().strip('"\'') or None
    return None


def key():
    # 用户环境变量优先；随后兼容 runtime 与项目根目录的本地 .env。
    value = os.environ.get('DEEPSEEK_API_KEY', '').strip()
    if value:
        return value
    for path in (RUNTIME / '.env', ROOT / '.env'):
        value = read_env_key(path)
        if value:
            return value
    raise RuntimeError('Missing DEEPSEEK_API_KEY in the environment or .env')


def transcribe(pcm, rate, secret):
    wav = io.BytesIO()
    with wave.open(wav, 'wb') as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(rate)
        out.writeframes(pcm)
    boundary = 'auralis-local-audio-47dc'
    body = (f'--{boundary}\r\nContent-Disposition: form-data; name="file"; '
            'filename="speech.wav"\r\nContent-Type: audio/wav\r\n\r\n').encode()
    body += wav.getvalue() + f'\r\n--{boundary}--\r\n'.encode()
    request = urllib.request.Request('https://api.deepseek.com/v1/tools/asr', data=body,
        headers={'Authorization': 'Bearer ' + secret,
                 'Content-Type': 'multipart/form-data; boundary=' + boundary})
    with urllib.request.urlopen(request, timeout=40) as response:
        return json.load(response).get('text', '').strip()


class Segmenter:
    """Keep 300 ms before speech; submit after 900 ms silence or 20 seconds."""
    def __init__(self, threshold=400):
        self.threshold = threshold
        self.pre = deque(maxlen=10)
        self.active = []
        self.quiet = 0
        self.voiced = 0

    def feed(self, block):
        loud = audioop.rms(block, 2) >= self.threshold
        if not self.active:
            self.pre.append(block)
            if not loud:
                return None
            self.active = list(self.pre)
            self.pre.clear()
        else:
            self.active.append(block)
        self.voiced += int(loud)
        self.quiet = 0 if loud else self.quiet + 1
        if self.quiet >= 30 or len(self.active) >= 667:
            result = b''.join(self.active) if self.voiced >= 8 else None
            self.active, self.quiet, self.voiced = [], 0, 0
            return result
        return None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--probe', action='store_true')
    args = parser.parse_args()
    secret = key()
    if args.probe:
        text = transcribe(bytes(24000 * 2), 24000, secret)
        log(f'ASR API OK; silence transcript length={len(text)}')
        return
    import sounddevice as sd
    import msvcrt
    instance_lock = (RUNTIME / 'continuous.lock').open('a+b')
    instance_lock.seek(0)
    instance_lock.write(b'0')
    instance_lock.flush()
    instance_lock.seek(0)
    try:
        msvcrt.locking(instance_lock.fileno(), msvcrt.LK_NBLCK, 1)
    except OSError:
        raise RuntimeError('A continuous listener is already running') from None
    STOP.unlink(missing_ok=True)
    device = sd.query_devices(kind='input')
    rate = int(device['default_samplerate'])
    sd.check_input_settings(channels=1, dtype='int16', samplerate=rate)
    chunks = queue.Queue(maxsize=100)
    utterances = queue.Queue(maxsize=3)
    done = threading.Event()
    child = None
    child_log = (RUNTIME / 'continuous.agent.log').open('w', encoding='utf-8')
    try:
        child = subprocess.Popen([str(RUNTIME / 'auralis.exe'), 'run', '--start', '--execute'],
            cwd=RUNTIME, stdin=subprocess.PIPE, stdout=child_log, stderr=subprocess.STDOUT)

        def worker():
            while not done.is_set():
                try:
                    pcm = utterances.get(timeout=0.2)
                except queue.Empty:
                    continue
                try:
                    text = transcribe(pcm, rate, secret)
                    if done.is_set() or STOP.exists():
                        return
                    if not text:
                        log('No speech recognized; listening continues')
                        continue
                    if text.strip(' 。！!，,') in ('停止监听', '关闭监听', '退出监听'):
                        log('Voice stop requested')
                        done.set()
                        return
                    child.stdin.write((' '.join(text.splitlines()) + '\n').encode('utf-8'))
                    child.stdin.flush()
                    log(f'Transcription delivered ({len(text)} characters)')
                except urllib.error.HTTPError as error:
                    log(f'ASR HTTP {error.code}; listening continues')
                    if error.code in (401, 402, 403, 404):
                        done.set()
                except Exception as error:
                    log(f'Transcription failed ({type(error).__name__}); listening continues')

        threading.Thread(target=worker, daemon=True).start()

        def callback(indata, frames, timing, status):
            try:
                chunks.put_nowait(bytes(indata))
            except queue.Full:
                pass

        segmenter = Segmenter()
        with sd.RawInputStream(samplerate=rate, blocksize=int(rate * .03),
                               channels=1, dtype='int16', callback=callback):
            log(f'LISTENING: {device["name"]}, {rate} Hz; execute mode')
            log('Speak normally; pause 0.9 seconds to submit. Say 停止监听 to exit.')
            last_health = time.monotonic()
            peak_rms = 0
            while not done.is_set() and not STOP.exists():
                if child.poll() is not None:
                    raise RuntimeError('Auralis exited; see continuous.agent.log')
                try:
                    block = chunks.get(timeout=.2)
                except queue.Empty:
                    continue
                peak_rms = max(peak_rms, audioop.rms(block, 2))
                utterance = segmenter.feed(block)
                if utterance:
                    try:
                        utterances.put_nowait(utterance)
                        log(f'Speech detected ({len(utterance) / (rate * 2):.1f}s); transcribing')
                    except queue.Full:
                        log('Transcription queue full; this utterance was skipped')
                if time.monotonic() - last_health >= 10:
                    log(f'Microphone active; peak RMS={peak_rms}, threshold={segmenter.threshold}')
                    last_health, peak_rms = time.monotonic(), 0
    finally:
        done.set()
        if child is not None and child.poll() is None:
            child.terminate()
            child.wait(timeout=10)
        child_log.close()
        log('STOPPED: microphone closed')


if __name__ == '__main__':
    # Elevated launches have no inherited redirected console. Keep diagnostics
    # in the same file regardless of how this launcher was started.
    diagnostic_log = (RUNTIME / 'continuous.listener.log').open('a', encoding='utf-8', buffering=1)
    sys.stdout = diagnostic_log
    sys.stderr = diagnostic_log
    log('Listener starting')
    try:
        main()
    except KeyboardInterrupt:
        pass
    except Exception as error:
        log(f'Listener failed: {type(error).__name__}: {error}')
        raise SystemExit(1)
