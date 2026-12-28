# Auralis P0 Speedup Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `subagent-driven-development` and finish each task with a specification review and a code-quality review.

**Goal:** Cut the most visible latency in the DeepSeek continuous-listening path without weakening window, stale-frame, or confirmation safety.

**Architecture:** Three isolated worktrees implement independent changes: a lower-latency adaptive voice endpoint with ordered concurrent ASR, a strict deterministic command router that reuses the normal executor, and a bounded image-encoding cache plus latency-log summarizer. The integration branch owns configuration defaults, request-policy tuning, full verification, release deployment, and an elevated listener smoke test.

**Tech Stack:** Rust 2024 / Tokio 1.55 / Windows GNU target, Python 3 standard library listener, Git worktrees, Cargo tests, PowerShell smoke checks.

---

## Acceptance Criteria

1. The continuous listener ends ordinary speech after about 620 ms of trailing quiet by default, adapts its threshold to room noise, preserves 300 ms of pre-roll and the 240 ms minimum speech check, and does not submit pure silence, short clicks, or steady narrow-band fan noise.
2. Transcript delivery remains ordered while two ASR requests may run concurrently. Reused TLS/HTTP connections fall back to reconnect safely. Logs expose speech-end, ASR latency, and delivery latency without printing API keys or transcript text.
3. Exact, low-risk commands such as tab switching, reload, undo, page find, zoom, navigation, and a fixed application allowlist run without a model request. They pass through the existing foreground check, `Job::Do`, and executor safety checks. Ambiguous or compound sentences still go to the model.
4. A successful deterministic command finishes locally without starting `quick`, vision, or hedge requests. A rejected or failed shortcut returns to the existing model path.
5. Re-encoding the same immutable frame for the same size and quality reuses cached bytes. Cache growth is bounded and cache hits/misses are visible in request telemetry.
6. A standard-library report tool summarizes JSONL run logs with p50/p95 for encoding, headers, first action, step completion, requests, and reason counts.
7. `git diff --check`, Python tests, focused Rust tests, the full Rust suite, release build, executable smoke checks, and an elevated listener process check pass after integration.

## Worktree Layout

- Voice: `.worktrees/p0-voice`, branch `feat/p0-voice`
- Instant commands: `.worktrees/p0-instant`, branch `feat/p0-instant`
- Vision cache and latency report: `.worktrees/p0-request-cache`, branch `feat/p0-request-cache`

Each worktree starts from the plan commit and owns only the files listed for its task. Agents commit their work on their branch and report the commit SHA and exact verification output. Integration happens on `main` only after both reviews.

## Build Environment

Run Rust commands from the relevant worktree with:

```powershell
$gcc = 'D:\Develop\DevelopTool\w64devkit\w64devkit'
$temp = Join-Path (Get-Location) 'runtime\temp'
New-Item -ItemType Directory -Force -Path $temp | Out-Null
$env:RUSTUP_HOME = 'D:\Develop\DevelopTool\Rust\rustup'
$env:CARGO_HOME = 'D:\Develop\DevelopTool\Rust\cargo'
$env:RUSTUP_TOOLCHAIN = 'stable-x86_64-pc-windows-gnu'
$env:PATH = "$gcc\bin;D:\Develop\DevelopTool\Rust\cargo\bin;$env:PATH"
$env:CC = 'gcc'; $env:CXX = 'g++'; $env:AR = 'ar'
$env:TMP = $temp; $env:TEMP = $temp
cargo test --target x86_64-pc-windows-gnu
```

Python tests use `Auralis\.venv-listen\Scripts\python.exe` and never require a real API key.

---

## Task 1: Adaptive Endpoint and Ordered ASR Pipeline

**Files:**

- Modify: `tools/continuous_listen.py`
- Modify: `tools/test_continuous_listen.py`
- Modify: `CONTINUOUS-LISTEN.zh-CN.md`

- [x] **Step 1:** Add failing tests for a 600–660 ms clean-speech endpoint, adaptive threshold under moderate stationary noise, steady-noise escape, 300 ms pre-roll, short-noise rejection, and ordering when an older ASR request finishes after a newer one.
- [x] **Step 2:** Implement a testable `AdaptiveSegmenter` (keep `Segmenter` as a compatible wrapper or alias) with a bounded adaptive noise floor, `--endpoint-ms` default 600, `--threshold` minimum override, pre-roll, and 20-second maximum utterance.
- [x] **Step 3:** Replace per-request `urlopen` with reconnectable `http.client.HTTPSConnection` reuse, keep multipart construction identical, and use two bounded workers plus an ordered delivery thread. Stop must drain/cancel cleanly and never deliver after shutdown.
- [x] **Step 4:** Attach monotonic timing metadata to each utterance and log only durations and sizes: capture-to-segment, ASR duration, delivery delay, queue depth, and transition reason.
- [x] **Step 5:** Document defaults, tuning flags, DeepSeek streaming limitation, and the deliberate decision not to enable paid early transcription by default.
- [x] **Step 6:** Run all tests in `tools/test_continuous_listen.py`, a synthetic 30-second segmentation benchmark, `py_compile`, and `git diff --check`; commit.

**Acceptance evidence:** Tests show no input on silence and steady fan noise, first utterance submission after 600–660 ms trailing quiet, two requests can overlap, and delivery stays in sequence.

## Task 2: Deterministic Instant Commands

**Files:**

- Create: `src/instant.rs`
- Modify: `src/agent.rs`
- Modify: `src/config.rs`
- Modify: `src/main.rs`
- Modify: `src/agent_tests.rs`
- Modify: `defaults/settings.toml`
- Modify: `README.md`
- Modify: `README.zh-CN.md`

- [x] **Step 1:** Write table-driven parser tests for exact Chinese and English commands covering next/previous/new tab, reload, undo/redo, page find, zoom in/out/reset, previous/next page, and a fixed application allowlist. Add negative tests for compounds, punctuation with extra clauses, unknown applications, confirmation text, and generic ambiguous words.
- [x] **Step 2:** Implement `instant::parse(text) -> Option<Plan>` where `Plan` contains one `Action`, a stable rule id, and a short label. Normalize whitespace and terminal punctuation only; do not fuzzy-match.
- [x] **Step 3:** Add `[model] instant = true` with parser and config-test coverage. A disabled setting must restore current model-only behavior.
- [x] **Step 4:** In whole-sentence input, after confirmation/stop/finish handling and before `ask_quick`/`ask`, attempt an instant command. Reuse a fresh frame, current foreground, `Flight`/`Claim`, `Job::Do`, `on_executed`, and the original safety checks. Mark the acting row as instant so success finishes without asking the model; failure or stale rejection resumes the normal model path.
- [x] **Step 5:** Emit `instant` and `instant_done` JSONL events with rule id, elapsed milliseconds, image count zero, and result. Never log typed arguments or secrets.
- [x] **Step 6:** Test successful dispatch, zero model launches, confirmation/compound fallback, disabled fallback, and stale/failed executor fallback. Run focused and full Rust tests plus `git diff --check`; commit.

**Acceptance evidence:** Deterministic parser tests pass; an Agent fixture proves successful instant actions send no model request and failed ones fall back exactly once.

## Task 3: Bounded Encoded-Frame Cache and Latency Summary

**Files:**

- Modify: `src/vision.rs`
- Create: `tools/summarize_latency.py`
- Create: `tools/test_summarize_latency.py`

- [x] **Step 1:** Add failing `vision.rs` tests proving a second request for the same `Arc<Frame>`, size, and quality reuses the data URL, changing size/quality or frame identity misses, and inserting more entries than the capacity evicts old entries.
- [x] **Step 2:** Implement a small thread-safe, bounded LRU cache keyed by weak frame identity plus size and quality. Store both encoded JPEG bytes and its data URL where useful. Never cache mutable `bgra` by value. Expose hit/miss counters and include them in existing usage telemetry without adding image bytes to logs.
- [x] **Step 3:** Write a Python-only JSONL summarizer accepting one or more `run-*.jsonl` files or a logs directory. Report request counts by `why`, `picture_outdated`, failures/retries, and available timing fields as count/min/p50/p95/max. Malformed lines are counted and skipped.
- [x] **Step 4:** Add unit tests for percentile interpolation, missing fields, malformed input, and multiple-file aggregation. Run Python tests, focused `vision` tests, `git diff --check`; commit.

**Acceptance evidence:** Cache hit/miss/eviction tests pass, and the report command produces a stable p50/p95 table from a checked-in temporary fixture generated by the test.

## Task 4: Integration, Request-Policy Tuning, and Review

**Files:**

- Merge changes from Tasks 1–3 into `main`
- Resolve any shared-file edits in favor of explicit configuration and existing safety invariants
- Modify: `defaults/settings.toml` if profiling justifies a different hedge default
- Modify: `README.zh-CN.md`, `CONTINUOUS-LISTEN.zh-CN.md` for final commands and measured results

- [x] **Step 1:** Review each branch first against its written acceptance criteria, then for code quality and unsafe state transitions.
- [x] **Step 2:** Merge in order: voice, instant commands, request cache. After each merge run the owned tests; after all merges run the complete suite.
- [x] **Step 3:** Tune DeepSeek hedge default conservatively. Do not enable paid early ASR by default. Keep foreground stabilization, exponential retry backoff, stale-request generations, and executor pre-action checks unchanged.
- [x] **Step 4:** Run `git diff --check`, Python tests, full Cargo tests with one test thread where required by the README, release build, and `auralis.exe --help`.
- [x] **Step 5:** Run an offline simulated desktop smoke test, then a controlled DeepSeek simulation if credentials are locally present and no other instance is running. Record request count and elapsed timings without exposing the key or transcript.
- [x] **Step 6:** Run final specification and code-quality review; commit any fixes.

## Task 5: Deployment and Operational Acceptance

**Files:**

- Ignored runtime: `runtime/auralis-0.2.0-windows-x64/auralis.exe`
- Ignored runtime config: preserve provider, key source, and user preferences
- Update runtime listener documentation when deployed

- [x] **Step 1:** Stop any existing listener through `continuous.stop`; verify no Auralis listener or child `auralis.exe` remains.
- [x] **Step 2:** Replace the runtime executable with the release build and add only required MinGW runtime DLLs after checking imports.
- [x] **Step 3:** Preserve the existing DeepSeek configuration. Update only newly documented settings if present and safe.
- [x] **Step 4:** Start the continuous listener hidden and elevated with `Start-Process -Verb RunAs -WindowStyle Hidden`.
- [x] **Step 5:** Verify `elevated=true`, `execute=true`, the listening banner, stable PID, no crash loop, clean listener log, and no `picture_outdated` storm. Perform `--probe` separately only if it does not create a second listener instance.
- [x] **Step 6:** Leave the listener running only if all checks pass; otherwise stop it and report the exact failed check.

## Verification Snapshot (2026-12-28)

- Python: `python -m unittest discover -s tools -p 'test_*.py' -v` passed all 47 tests; `py_compile` and `git diff --check` passed.
- Offline segmentation benchmark: four synthetic utterances ended at a 600.0 ms trailing endpoint; one steady fan window was absorbed, one short sound was discarded, and the adaptive threshold peaked at 859.6 before returning to 400.0.
- Rust full suite: `cargo test --target x86_64-pc-windows-gnu -- --test-threads=1` passed 343 tests with 0 failures and 2 existing ignored tests in 330.99 s. The repeated-frame cache path was also exercised by the existing six-frame conversation test with 5 hits and 1 miss.
- Release: `cargo build --release --target x86_64-pc-windows-gnu` succeeded. SHA-256: `E07DB9F6E3FAD4EDA0C041F7F6C6E69AD9A08A57346FF1B5DCBF0DCC6D8A01CB`. The import table contains Windows system DLLs only, so no MinGW runtime DLL was added. `auralis.exe --help` exited 0.
- Offline instant-command simulation: the exact shortcut finished through the normal executor with `instant_done = done`, `images = 0`, redacted wording, and zero `ask`/`answered`/`call` events.
- DeepSeek ASR probe: exited 0 with the expected empty transcript for synthesized silence; no key or transcript was logged.
- Controlled DeepSeek desktop simulation: a two-step task completed in 2.3 s; four model requests succeeded, with no failures, retries, or `picture_outdated` events. The frame cache reported 1 hit, 3 misses, and 0 evictions.
- Deployment: the listener was started hidden and elevated; its agent log recorded `elevated=true` and `execute=true`, and the listener log recorded the `execute mode` banner. During the live microphone smoke the endpoint stayed at 593-609 ms, ASR calls completed in 375-641 ms, and the observed run log had no failures, retries, or `picture_outdated` events.
