<p align="center">
  <img src="assets/banner.svg" alt="Auralis — Voice in. Presence out." width="100%">
</p>

<p align="center">
  <strong>Auralis</strong><br>
  A Windows desktop agent that sees the screen, understands intent, and acts with precision.
</p>

<p align="center">
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="desktop/README.zh-CN.md">Desktop console</a> ·
  <a href="CONTINUOUS-LISTEN.zh-CN.md">Always-on voice guide</a> ·
  <a href="#safety">Safety</a> ·
  <a href="#license">License</a>
</p>

**Auralis turns natural speech into careful, verifiable desktop action.** It reads screenshots for layout and state, uses a UI Automation element table for stable semantic targets, and executes mouse, keyboard, scrolling, and app-launch steps through a safety-checked executor. A desktop console manages model channels, always-on voice, status, and clean process shutdown; the command-line engine remains available for direct use.

## What changed in v0.3.2

- **Cross-display crash fixed:** when a window moved from one display to another with a different resolution, the old tile-layout history was indexed against the new frame and could panic. Incompatible layouts are now treated as a screen change, and settle logic no longer panics.
- **More reliable low latency:** DeepSeek-protocol requests use racing and a no-reasoning fallback; racing only accepts complete actions that pass safety checks, and discarded requests are cancelled.
- **Cleaner context:** `watch` replay attachments remain local to one request and no longer leak into later OpenAI responses.
- **Bounded replay memory:** the roughly 20-second replay history has a 96 MB budget and downsamples before allocating oversized data.
- **Safer takeover recovery:** recording, pending transcription, and real keyboard/mouse activity are considered before automatic resume.
- **Desktop multi-channel switching:** DeepSeek API, OpenAI API, ChatGPT plan, and custom compatible channels can be managed and switched in one place.

## Capabilities

| Capability | Description |
|---|---|
| **Vision + UIA** | Screenshots carry layout and state; the UI Automation element table provides numbered `#N` semantic targets. |
| **Multi-channel models** | Built-in DeepSeek API, OpenAI API, and ChatGPT plan templates, plus custom OpenAI/DeepSeek-compatible providers. |
| **Always-on voice** | Speak without holding a key; speech is transcribed through DeepSeek ASR and sent to the agent. |
| **Low-latency execution** | DeepSeek-protocol channels can race requests and append a no-reasoning fallback. |
| **Screen replay** | The model can call `watch` to inspect about 20 seconds of recent screen changes. |
| **Exact shortcuts** | Tabs, refresh, undo, zoom, find, and some whitelisted apps run locally without a model request. |
| **Aurora Obsidian UI** | Midnight navy, aurora cyan, ice blue, violet, and champagne gold status capsule. |

## Install

Download `Auralis-Setup-0.3.2-x64.exe` and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/DevYangJC/Auralis/releases), verify the hash, and run the installer:

```powershell
Get-FileHash .\Auralis-Setup-0.3.2-x64.exe -Algorithm SHA256
```

The installer bundles the desktop console, Rust engine, and Python listener, so normal users do not need to install Python or Rust. It requests administrator access for installation and for controlling elevated windows. Because the installer is not Authenticode-signed yet, Windows SmartScreen may show a warning; verify the SHA-256 first and choose **More info → Run anyway**.

### Direct executable

```powershell
.\auralis.exe check           # create config and inspect keys, microphones, and displays
.\auralis.exe run             # dry run
.\auralis.exe run --execute   # execute mode
```

## Channels and models

The desktop **Channels** page can add, edit, test, delete, and activate model channels:

- **DeepSeek API** covers model requests and always-on ASR.
- **OpenAI API** covers model requests; Live and transcription require `OPENAI_API_KEY`.
- **ChatGPT plan** uses browser authorization and covers model requests only; it does not replace the DeepSeek ASR key.
- **Custom compatible channels** can select the OpenAI or DeepSeek protocol and use their own endpoint and key.

Keys stay in the local `.env`; the UI and logs show only masked values. The active channel and the last remaining channel cannot be deleted. When the listener is running, switching or editing the active channel safely restarts it and applies the new configuration.

## UI and voice

The desktop console uses the Aurora Obsidian theme. The status capsule shows listening, transcribing, working, and waiting states. Closing the main window keeps the app in the tray and continues listening; explicit exit from the tray or power button ends the whole process tree.

Common controls:

| Control | Action |
|---|---|
| `Ctrl+Alt+Shift+F9` | Start or end a session |
| Hold `F8` | Push to talk; release to transcribe |
| `Esc Esc` | Stop the current task immediately |
| `Ctrl+Alt+Shift+Enter` | Confirm an irreversible step |
| `Ctrl+C` | Exit and release held keys |
| On-screen stop button | Stop the current task and keep annotations |

Always-on voice does not require a key. The active model channel and the DeepSeek ASR channel are configured separately; a ChatGPT subscription cannot replace the transcription key.

## UIA element table

Besides the screenshot, Auralis sends a numbered UI Automation element table:

- `click_element`, `focus_element`, and `type_element` address controls by `#N`.
- Before any input, Auralis re-reads the same foreground process and verifies role, identifying text, automation id, and rectangle; stale targets are refused.
- Secure fields expose only a `secure` role and rectangle. Their names, values, dialog text, and subtrees are never read, and `type_element` refuses secure fields unconditionally.
- A click without a UIA pattern may use the center of the re-verified rectangle; typing can focus the element and send real keyboard input.

## Configuration

Run `auralis check` to create `settings.toml`. The desktop console exposes the common settings; command-line examples:

| Key | Purpose |
|---|---|
| `[model] provider` | `openai`, `deepseek`, or a custom provider |
| `[model] film` | Enable the in-memory replay and `watch` |
| `[model] instant` | Enable local exact-sentence shortcuts |
| `[provider.deepseek] twice` | Enable DeepSeek request racing; roughly doubles request cost |
| `[provider.deepseek] plain_after_ms` | Delay before adding the no-reasoning fallback; `0` disables it |
| `[session] go_on_s` | Seconds of stillness before automatic resume; `0` waits for speech |
| `[session] ask_first` | Ask before irreversible steps |
| `[budget] daily_usd` / `[budget] total_usd` | Estimated cost limits |

Never put keys in `settings.toml`. Use `.env` or Windows user environment variables.

## Architecture

```mermaid
flowchart LR
  mic[Microphone] --> listener[Always-on listener<br/>DeepSeek ASR]
  mic --> ptt[Push to talk]
  mic --> live[OpenAI Live]
  kb[Terminal input] --> agent
  listener -->|text| agent
  ptt -->|text| agent
  screen[DXGI desktop duplication] --> frames[FrameStore]
  frames --> agent[agent state machine]
  agent <-->|screenshots / streamed tool calls| api[OpenAI / DeepSeek / custom channels]
  agent --> executor[executor]
  executor --> input[SendInput]
  frames --> executor
  uia[UI Automation] --> agent
  uia --> executor
  agent --> overlay[annotations and overlay]
```

- **Orchestration:** `src/agent.rs` manages timing, context, confirmation, and stopping.
- **Screen:** `src/capture.rs` and `src/frame.rs` handle capture, change detection, and coordinate mapping.
- **Models:** `src/vision.rs` and `src/conversation.rs` handle requests, streaming, and context.
- **Accessibility:** `src/uia.rs` and `src/uia_win.rs` handle privacy trimming and stale-target verification.
- **Execution:** `src/executor.rs` and `src/input.rs` handle pre-action checks and input.
- **Desktop:** `desktop/` uses Tauri 2 for status, channels, logs, and process cleanup.

## Safety

- Without `--execute`, Auralis sends no mouse or keyboard input.
- Your click, wheel movement, or key press pauses automation and releases held keys.
- Every input re-checks the foreground window, display, screenshot drift, element properties, and user takeover.
- Confirmation, stopping, held-key release, scroll-loop protection, and cost limits cannot be bypassed by racing or the fallback request.
- UI Automation reads are read-only and limited to the foreground window's process; secure fields are not semantically exposed.
- Prompt injection remains possible; do not run unattended on untrusted pages.

## Privacy

Auralis has no project server and no telemetry. Data goes directly to the provider you choose:

- Each step sends one display screenshot and conversation text.
- The UIA element table travels with the screenshot; secure fields keep only role and rectangle.
- Always-on speech goes to DeepSeek ASR, and recognized text goes to the local agent.
- Replay history stays in memory for about 20 seconds and is never written to disk.
- Local logs record lengths by default; `[log] text = true` records text.

## Known limits

- Windows x64 only; x86 is unsupported and ARM64 is untested.
- The installer is not Authenticode-signed, so SmartScreen may warn on first run.
- The model sees one display at a time and can switch displays.
- DRM video and some protected password managers can appear black in screenshots.
- UAC dialogs and the lock screen cannot be automated.
- Cost figures are estimates from public prices, not invoices.

## Development

```powershell
cargo test -- --test-threads=1
```

Tests are fully offline; `src/sim.rs` replaces the desktop with still images and deterministic rules. Generate third-party notices before distributing:

```powershell
python tools\third_party.py THIRD-PARTY-LICENSES.txt
```

Build the desktop installer with:

```powershell
.\tools\build_desktop_release.ps1
```

## License

[MIT](LICENSE). The UI Automation adaptation in `src/uia.rs` and `src/uia_win.rs` draws from [Freefall](https://github.com/walidboulanouar/freefall). Proxy routing, screen replay, `watch`, low-latency racing, and takeover recovery draw from [SayHand](https://github.com/Lenfaa/sayhand). MIT notices are retained in `LICENSE-FREEFALL.txt`, `LICENSE-SAYHAND.txt`, and `docs/`. Auralis is not affiliated with OpenAI or DeepSeek.
