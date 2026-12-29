<p align="center">
  <img src="assets/banner.svg" alt="Auralis — Voice in. Presence out." width="100%">
</p>

<p align="center">
  <strong>Auralis · 聆曜</strong><br>
  A Windows voice agent that sees the screen, understands intent, and acts with precision.
</p>

<p align="center">
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="CONTINUOUS-LISTEN.zh-CN.md">Always-on voice guide</a> ·
  <a href="#safety">Safety</a> ·
  <a href="#license">License</a>
</p>

**Auralis turns natural speech into careful desktop action.** You say what you want; a vision model reads the current screen, operates the mouse and keyboard, or draws directly on the desktop. It is a single Rust executable for Windows, with no browser extension: the model sees a screenshot and, alongside it, a read-only UI Automation element table that lists the target app's controls as stable semantic targets.

- **See and act.** OpenAI or DeepSeek models turn the current display into click, type, scroll, drag, and launch actions.
- **Name the target, not the pixels.** The model can reference a control by its element number (`#N`) from the UI Automation element table; screenshots remain the visual fallback for layout and state.
- **Hear in your own rhythm.** Use an always-on Live session, hold-to-talk transcription, terminal input, or an always-on DeepSeek voice workflow for purely spoken control.
- **Skip the model for exact commands.** Common tab, history, edit, zoom, and allowlisted app commands run directly through the same checked executor.
- **Stay in command.** Auralis has its own pointer and borrows the system pointer only for the instant of a click. Your click, wheel movement, or key press pauses automation; after you stop for a moment, it can pick up from the new screen or wait for your next instruction.
- **See what just happened.** A bounded in-memory replay lets the model inspect recent screen changes with `watch`, including short-lived prompts and transitions.
- **Rehearse first.** Without `--execute`, every action is printed and demonstrated without touching the desktop.
- **One desktop console.** The Auralis desktop app starts, watches, stops, and cleans up the always-on voice stack; closing to the tray keeps listening while explicit exit ends the whole process tree. Manage DeepSeek API, OpenAI API, a ChatGPT plan, and custom compatible channels in one place, then switch the active model with one click.

> [!WARNING]
> With `--execute`, a language model can operate your PC and may misread the screen. Screenshots go to your chosen provider; with Live, audio and video are streamed while the session is open. Read [Safety](#safety) and [Privacy](#privacy) before enabling execution.

The interface, default prompts, and local spoken stop/confirm phrases are in Chinese. The model follows the language you use.

## Aurora Obsidian interface

<p align="center">
  <img src="assets/ui-status-capsule.png" alt="Auralis Aurora Obsidian status capsule in listening, transcribing, working, and waiting states" width="100%">
</p>

Auralis now carries the midnight navy, aurora cyan, ice blue, violet, and champagne gold of its emblem onto the desktop. Its 46 px status capsule keeps clicks passing through, never takes focus, stays out of screen captures, and scales with the active display.

- **Listening** breathes in aurora cyan;
- **Transcribing** uses ice blue and a quiet progress glint;
- **Working** shows the model's task name in champagne gold with an indeterminate progress line;
- **Waiting** slows down to a faint violet pulse and keeps the stop control close at hand.

The custom pointer now uses the same midnight navy and emits an aurora-cyan click ripple. Default annotations use the emblem's violet and navy plate. When Windows client-area animations are disabled, the capsule switches immediately to a static, fully visible state.

## Voice, in four modes

| Mode | Best for | Model path |
|---|---|---|
| **Live session** | Natural, continuous conversation while Auralis watches the screen | OpenAI `gpt-live-1.2` plus vision |
| **Hold to talk** | Deliberate one-shot requests; press `F8` to speak, release to send | OpenAI or DeepSeek transcription + vision |
| **Always-on DeepSeek voice** | Hands-free Windows operation with your own microphone and DeepSeek ASR | DeepSeek ASR → `auralis.exe run --start --execute` |
| **Terminal input** | Quiet environments, accessibility, and scripted workflows | Text input through the same agent loop |

The always-on workflow launches Auralis with administrator rights, segments speech locally, transcribes through DeepSeek, and feeds each utterance into the agent. See the [always-on voice guide](CONTINUOUS-LISTEN.zh-CN.md) for setup, logs, stopping, and privacy details.

## Quick start

### One-click Windows installer (recommended)

Download `Auralis-Setup-0.3.1-x64.exe` and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/DevYangJC/Auralis/releases). The installer includes the desktop console, Rust engine, and Python listener, so normal users do not need to install Python or Rust or start three processes by hand.

```powershell
Get-FileHash .\Auralis-Setup-0.3.1-x64.exe -Algorithm SHA256
```

After checking the hash, run the installer, approve administrator access, and choose an installation folder. It installs for all users by default and creates desktop and Start Menu shortcuts. The first Auralis launch also requests UAC so it can operate elevated windows. If Windows shows SmartScreen because the installer is not Authenticode-signed yet, verify the SHA-256 above and choose **More info → Run anyway**.

### Desktop console

Use `desktop\README.zh-CN.md` when you want one Windows application instead of separate listener and engine processes. It manages model channels, voice settings, status, logs, tray behavior, login startup, and safe process cleanup.

#### Multiple channels with one-click switching

Open **渠道 (Channels)** in the desktop console to manage:

- **DeepSeek API**, **OpenAI API**, and **ChatGPT plan** presets;
- custom OpenAI-compatible or DeepSeek-compatible providers with their own name, model, endpoint, and API key;
- connection testing, a masked credential status, and a clear **一键切换 (Switch)** action.

The active channel is used for model requests. When the listener is running, saving the active channel or switching to another one safely restarts it and applies the generated session configuration. Credentials stay in the local runtime `.env` file with separate environment variables per channel; the UI and logs only receive masked values. ChatGPT credentials stay in the encrypted local engine store.

Switching to an unauthorized **ChatGPT plan** channel opens the browser authorization flow and automatically activates the channel after a valid credential is saved. Cancelling the login leaves the previous channel and listener untouched. **OpenAI API** uses a separate key from the OpenAI Platform and does not use ChatGPT subscription OAuth; switching without one opens the key form and the official key console, then activates the channel after saving.

Speech recognition in the always-on desktop workflow still uses **DeepSeek ASR** and needs `DEEPSEEK_API_KEY`. A ChatGPT subscription covers model requests only and does not replace the transcription key.

#### Execution policy and network tuning

Open **设置 (Settings)** to tune the SayHand-derived runtime features without editing TOML by hand:

- choose whether model requests follow the Windows system proxy, connect directly, or use a custom HTTP proxy;
- set how long user takeover pauses before automatic resume, and enable or disable the 20-second in-memory `watch` replay;
- choose the DeepSeek reasoning effort, enable or disable request racing, and set the no-reasoning fallback delay. Racing doubles model request cost while enabled;
- when the listener is already running, saving a changed runtime setting safely restarts it once and applies the generated session configuration.

### Always-on DeepSeek voice

Use Python 3.10–3.12. From the repository root:

```powershell
python -m venv .venv-listen
.\.venv-listen\Scripts\python.exe -m pip install -r tools\requirements-listen.txt
```

Place `auralis.exe` in `runtime\auralis-0.2.0-windows-x64\`, then generate its configuration:

```powershell
.\runtime\auralis-0.2.0-windows-x64\auralis.exe check
```

Set `provider = "deepseek"` under `[model]` in `runtime\auralis-0.2.0-windows-x64\settings.toml`, then add a local `.env` beside it:

```dotenv
DEEPSEEK_API_KEY=your-key-here
```

Then double-click **`start-auralis.cmd`**. Windows asks for administrator permission through UAC; approving it lets Auralis operate elevated windows as well as normal desktop applications. Double-click **`stop-auralis.cmd`** to stop listening and close the agent.

### Direct executable

```powershell
.\auralis.exe check           # create settings.toml and prompts\; inspect keys, microphones, displays
.\auralis.exe run             # dry run
.\auralis.exe run --execute   # operate the desktop
```

`auralis --help` lists every command. Settings, prompts, and logs live beside the executable, so place it in a dedicated folder.

## Requirements

### Runtime

For normal users, download and run `Auralis-Setup-0.3.1-x64.exe` from [Releases](https://github.com/DevYangJC/Auralis/releases). The installer requests administrator access, supports a custom installation directory, and handles Microsoft Edge WebView2 Runtime through Tauri's standard installer behavior. Uninstall from Windows **Installed apps** or the installed `uninstall.exe`; upgrades and reinstall keep keys, settings, and logs under `%LOCALAPPDATA%\Auralis` and `%APPDATA%\com.auralis.desktop` so configured channels remain available. The installer contains only program resources and never packages the local `.env`, settings, or login credentials.

Advanced users who only need the command-line engine can clone the repository and build `auralis.exe` using the toolchain instructions below. The executable is not code-signed, so Windows may show a warning on first launch.

| | |
|---|---|
| **OS** | Windows 10 version 2004 (build 19041) or later, or Windows 11, x64. Developed and tested on Windows 11 (build 26200) only |
| **Standalone executable** | No Python required. The C runtime is linked statically; no Rust or Visual C++ Redistributable is required |
| **Always-on listener** | Python 3.10–3.12 with `tools/requirements-listen.txt`. The listener imports `audioop`, which Python 3.13 removed |
| **Rights** | A normal user can operate normal applications. Administrator rights are needed to control elevated windows; `start-auralis.cmd` requests them automatically |
| **Display** | A GPU driver with DXGI desktop duplication, present in standard desktop sessions |
| **Audio** | A microphone for speech; terminal input remains available without one |
| **Account** | OpenAI API key, an OpenAI ChatGPT plan for typing, or a DeepSeek API key |

### Accounts and speech

| Setup | Configuration | Speech |
|---|---|---|
| OpenAI API key | `OPENAI_API_KEY` | Live or hold-to-talk |
| OpenAI ChatGPT plan | `auralis login` | Typing only; Live and transcription need `OPENAI_API_KEY` as well |
| DeepSeek | `DEEPSEEK_API_KEY` | Hold-to-talk or always-on voice with DeepSeek ASR; no OpenAI key required |
| Custom compatible provider | Add it in the desktop console | Model requests use its own protocol, endpoint, and key; always-on desktop speech still uses DeepSeek ASR |

### Build toolchain

The primary build uses the Rust MSVC toolchain:

- Rust stable with edition 2024
- Visual Studio 2022 Build Tools with **Desktop development with C++** (compiler, linker, Windows SDK)
- CMake on `PATH`, used to build libopus
- Optional: NASM on `PATH` for a faster H.264 encoder

```powershell
cargo build --release
```

The result is `target\release\auralis.exe`.

The MinGW GNU toolchain is also supported:

```powershell
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

With w64devkit's `bin` and `x86_64-w64-mingw32\bin` directories on `PATH`, the result is `target\x86_64-pc-windows-gnu\release\auralis.exe`. Copy the executable into its own folder before running it.

## Daily use

| Control | Action |
|---|---|
| `Ctrl+Alt+Shift+F9` | Start or end a session |
| Hold `F8` | Push-to-talk when Live is disabled; release to transcribe |
| `Esc Esc` | Stop the current task immediately |
| `Ctrl+Alt+Shift+Enter` | Confirm an irreversible step |
| `Ctrl+C` | Stop the program and release held keys |
| Stop button at the top of the screen | Stop the current task; annotations remain |

Useful commands:

| Command | Purpose |
|---|---|
| `auralis check` | Generate configuration and prompts; inspect keys, microphones, and displays without network calls |
| `auralis mic` | List microphones and measure their levels |
| `auralis prompt` | Print the exact prompt Auralis sends |
| `auralis restore` | Back up edited prompts and restore defaults |
| `auralis login` | Sign in to a ChatGPT plan |
| `auralis run --provider deepseek` | Run with the DeepSeek profile |
| `auralis run --sim testdata\sim\sim.json` | Replay the bundled simulated desktop |

## Keys and accounts

A key is resolved in this order:

1. The environment variable named by `key_env`.
2. The current user's Windows environment (`HKCU\Environment`), so a newly set variable works without opening a new terminal.
3. A `.env` file beside `settings.toml`, following [.env.example](.env.example).

Keys are refused in `settings.toml`, omitted from logs, and redacted from error messages. Never commit `.env` or paste a key into a shared issue or terminal recording.

### ChatGPT plan

```powershell
.\auralis.exe login
.\auralis.exe run --auth chatgpt --execute
```

This uses [Sign in with ChatGPT](https://developers.openai.com/siwc), available to open-source and local personal projects as a preview for Plus and Pro. Requests count against your own plan; inspect [usage](https://chatgpt.com/settings/usage). Tokens are stored in `%USERPROFILE%\.auralis\chatgpt.dat` and encrypted for your Windows account with DPAPI. When the plan limit is reached, the session ends; Auralis never silently switches to a paid API key. Voice is not included in the plan and is billed to `OPENAI_API_KEY` when Live is enabled. OpenAI's [terms](https://openai.com/policies/sign-in-with-chatgpt-terms/) apply, including personal-account use and restrictions on sharing or resale.

## Configuration

On first run, Auralis creates a commented `settings.toml`. The complete defaults are in [defaults/settings.toml](defaults/settings.toml).

| Key | What it controls |
|---|---|
| `[app] proxy` | Follow the Windows system proxy, force a direct connection, or use an explicit HTTP proxy |
| `[model] provider` | `openai`, `deepseek`, or a custom `[provider.<name>]` |
| `[model] instant` | Run exact whole-sentence shortcuts locally; set `false` to send everything through the model |
| `[model] film` | Keep about 20 seconds of recent screen changes in memory for the `watch` action |
| `[provider.*] model`, `effort`, `tier` | Model ID, reasoning effort, and service tier |
| `[provider.*] twice`, `plain_after_ms` | DeepSeek-protocol latency controls: race two screenshot requests and add one no-reasoning fallback when a request stays silent |
| `[provider.*] live` | `""` disables Live and uses push-to-talk |
| `[audio] microphone` | Part of the device name; empty selects the Windows default. `auralis mic` measures every device |
| `[session] ask_first` | Ask before irreversible actions |
| `[session] go_on_s` | Resume after user takeover once input has stayed still this long; doubles on repeated takeovers and `0` waits for speech |
| `[budget] daily_usd`, `total_usd` | Stop at an estimated cost; `0` means no limit |
| `[log] keep_days`, `max_total_mb` | Local log retention, by default 14 days and 200 MB |

Prompts and tool descriptions are ordinary files under `prompts\<provider>\`. `auralis prompt` prints what will be sent; `auralis restore` moves edited files to `backup-<time>\` and restores the defaults.

### Instant commands

For whole sentences from push-to-talk, terminal input, and the always-on listener, Auralis checks a fixed shortcut table after the existing confirmation, stop, and finish handling and before `quick` or vision requests.

| Exact command | Execution |
|---|---|
| 下一标签页 / 下一个标签页 / next tab | `Ctrl+Tab` |
| 上一标签页 / 上一个标签页 / previous tab / prev tab | `Ctrl+Shift+Tab` |
| 新标签页 / 新建标签页 / 打开新标签页 / new tab / open new tab / open a new tab | `Ctrl+T` |
| 刷新 / 刷新页面 / 重新加载 / 重新加载页面 / reload / reload page / refresh / refresh page | `Ctrl+R` |
| 撤销 / undo · 重做 / redo | `Ctrl+Z` · `Ctrl+Y` |
| 页面查找 / 页内查找 / 查找页面 / 在当前页面查找 / page find / find on page / find in page | `Ctrl+F` |
| 放大 / 放大页面 / 放大网页 / zoom in · 缩小 / 缩小页面 / 缩小网页 / zoom out · 重置缩放 / 恢复缩放 / 实际大小 / reset zoom / zoom reset / actual size | `Ctrl+=`, `Ctrl+-`, `Ctrl+0` |
| 上一页 / 后退一页 / previous page / page back · 下一页 / 前进一页 / next page / page forward | `Alt+Left`, `Alt+Right` |

The fixed application allowlist uses these exact phrases:

| Application | Exact phrases |
|---|---|
| Notepad | 打开记事本 / 启动记事本 / open notepad / launch notepad |
| Calculator | 打开计算器 / 启动计算器 / open calculator / launch calculator |
| File Explorer | 打开文件资源管理器 / 启动文件资源管理器 / 打开资源管理器 / open file explorer / open explorer |
| Paint | 打开画图 / 打开画图工具 / 启动画图 / open paint / launch paint |
| Microsoft Edge | 打开Edge / 打开微软浏览器 / open edge / open microsoft edge |
| Google Chrome | 打开Chrome / 打开谷歌浏览器 / open chrome / open google chrome |

Generic requests such as `打开浏览器`, unlisted applications, extra clauses, internal punctuation, and ambiguous words stay with the model.

Normalisation is deliberately narrow: repeated and surrounding whitespace is collapsed, ASCII case is ignored, and sentence-ending punctuation (`。 . ! ！ ? ？ …`) is removed. There is no fuzzy matching. A fresh frame and the current foreground are snapshotted into the normal `Flight`/`Acting` row and sent as `Job::Do`, so foreground, display, elevation, generation, and generation-cancellation checks still apply. On success the command ends locally without starting `quick`, vision, or hedge requests. A refusal, stale check, or execution failure returns to the normal model path once; foreground rejection also keeps the existing backoff.

Each attempt writes `instant` and `instant_done` JSONL events with a stable rule ID, elapsed milliseconds, `images: 0`, and the result. Shortcut wording and action arguments are redacted even when general `[log] text = true` logging is enabled. Set `[model] instant = false` to restore the previous model-only path.

### How early it acts

With Live, Auralis begins reasoning while you are still speaking. The prompt asks the model to make reversible progress first—open an application or page, switch windows, park the pointer, or search the words heard so far—then correct course as more words arrive. Sending, deleting, and paying wait for a complete request and `ask_confirm`. Speech not addressed to the assistant is ignored.

| Setting | Default | Earlier | Later |
|---|---|---|---|
| `[live] ask_every_ms` — minimum interval for new words | 1000 | 500 | 3000; `0` uses probability only |
| `[live] act_gate` — confidence that an action is possible | 0.3 | 0.1 | 0.6 |
| `[live] pause_ms` — look after a pause | 700 | 400 | 1200 |
| `[live] gate` — confidence that speech is addressed to Auralis | 0.6 | Lower reacts to nearby conversation | 0.8 |
| `prompts\<provider>\system.md`, section `# 听` | Make a reversible guess | | “Wait until the request is complete” |
| `prompts\live\questions.toml`, `watch.md` | | What Live is asked and when it calls the model | |

Every extra look is a request with a screenshot. For a conservative profile, set `ask_every_ms = 0` and `act_gate = 0.6`.

<details>
<summary>Why the defaults use a timer</summary>

Live's audio-only confidence alone was unreliable for long requests. In 55 real requests of 25 or more characters, 26 began before the user finished speaking; one 90-character request never rose above 0.10. Across 1,234 speech segments, answers rated 0.3–0.6 led to an action about as often as answers above 0.6. In a small first trial, three long requests began 1.7–2.6 seconds after the first word, five to eight seconds before the utterance ended. The same 3.5 minutes of continuous use cost about USD 1.50 with an OpenAI API key and Live. Treat these as small-sample observations, not guarantees.

Live's `speech_eagerness` remains unexposed because it affects how soon Live speaks; Auralis keeps Live silent.

</details>

### Setup by a coding agent

Paste this into an agent that can run commands on your Windows PC:

```text
Set up Auralis (this repository) on my Windows PC.
1. Read README.md and defaults/settings.toml. If there is a release, use its auralis.exe; otherwise inspect Rust,
   VS 2022 Build Tools with C++, and CMake, report anything missing, and build with `cargo build --release`.
2. Put auralis.exe in a dedicated folder and run `auralis check` there.
3. Ask whether I want an OpenAI API key, a ChatGPT plan, or DeepSeek, then edit settings.toml accordingly.
   Never ask me to paste a key into chat; tell me which environment variable or .env line to fill in myself.
4. If the default microphone is wrong, run `auralis mic` and set [audio] microphone.
5. Start with `auralis run` (dry run). Add `--execute` only when I explicitly ask.
Later, edit settings.toml and prompts/<provider>/ and restart; `auralis restore` restores defaults.
```

## Architecture

```mermaid
flowchart LR
  mic[Microphone] --> listener[listener / live_rtc<br>gpt-live-1.2, WebRTC]
  mic --> ptt[push_to_talk<br>transcriber]
  mic --> asr[DeepSeek ASR<br>local segmentation]
  kb[Terminal input] --> agent
  asr -->|text| agent
  screen[DXGI desktop duplication] --> frames[(FrameStore)]
  frames --> listener
  listener -->|transcript, decisions| agent
  ptt -->|text| agent
  frames --> agent[agent<br>single-threaded state machine]
  agent -->|screenshot, events| vision[vision / conversation]
  vision <-->|streamed tool calls| api[(OpenAI / DeepSeek)]
  vision -->|actions| agent
  agent --> executor --> input[SendInput]
  agent --> annotate[annotate / Direct2D]
  frames --> executor
  hook[input_hook] -->|user input| executor
  hook --> agent
```

All orchestration lives in one event loop in [agent.rs](src/agent.rs). Capture, execution, drawing, input hooks, audio, and networking run in their own threads or tasks and communicate through channels.

| Layer | Modules | Responsibility |
|---|---|---|
| **Orchestration** | [agent.rs](src/agent.rs), [push_to_talk.rs](src/push_to_talk.rs) | Request timing, context, valid answers, retries, confirmation, stopping |
| **Models** | [vision.rs](src/vision.rs), [conversation.rs](src/conversation.rs), [crops.rs](src/crops.rs) | Requests, streaming parser, WebSocket continuation, enlarged crops |
| **Actions** | [action.rs](src/action.rs), [prompts.rs](src/prompts.rs) | Tool schemas, incremental JSON, prompt files |
| **Voice** | [listener.rs](src/listener.rs), [live_rtc.rs](src/live_rtc.rs), [transcriber.rs](src/transcriber.rs), [audio.rs](src/audio.rs) | Live media, H.264/Opus over WebRTC, transcription, microphone capture |
| **Screen** | [capture.rs](src/capture.rs), [frame.rs](src/frame.rs), [displays.rs](src/displays.rs) | Capture, change and settle detection, coordinate mapping, multi-display |
| **Accessibility** | [uia.rs](src/uia.rs), [uia_win.rs](src/uia_win.rs) | Foreground UI Automation snapshot, privacy trimming, numbered element table, stale-target verification |
| **Execution** | [executor.rs](src/executor.rs), [input.rs](src/input.rs), [pointer_lease.rs](src/pointer_lease.rs), [overlay.rs](src/overlay.rs) | Pointer path, pre-action checks, `SendInput`, pointer loan, overlay |
| **Annotations** | [annotate.rs](src/annotate.rs), [annotate_window.rs](src/annotate_window.rs), [track.rs](src/track.rs) | Desktop markings, moving-content tracking, Direct2D rendering |
| **Identity** | [auth.rs](src/auth.rs), [key.rs](src/key.rs), [chatgpt.rs](src/chatgpt.rs), [wincrypt.rs](src/wincrypt.rs) | API keys, ChatGPT OAuth/PKCE, DPAPI |
| **Operations** | [ledger.rs](src/ledger.rs), [log.rs](src/log.rs) | Cost accounting and limits, local logs and retention |

### Life of a request

1. **Speech.** Live streams a transcript plus two probabilities for each new fragment: whether it is addressed to Auralis and whether a step can be taken now. A screenshot request starts when actionability reaches `act_gate`, and at each `ask_every_ms` interval while new words arrive. Push-to-talk transcribes a complete utterance when the key is released; the DeepSeek always-on workflow feeds completed utterances through standard input.
2. **Exact shortcuts.** With `[model] instant = true`, a whole sentence that matches the fixed command table becomes one normal executor step without starting a model request. Everything else continues to the model path below.
3. **Parallel reasoning.** When `quick = true`, a text-only request that may open apps, clear annotations, or wait runs beside the screenshot request. Whichever produces the first valid action wins.
4. **Fresh screenshot and element table.** The newest frame of the active display is scaled and encoded as JPEG in about 10 ms. OpenAI requests start at the pixel count of a 1067×600 image and may request clear detail up to 1920×1080; DeepSeek receives the largest size it does not downscale (1722×966 for 16:9). A bounded, privacy-trimmed UI Automation snapshot of the same foreground app is added as a numbered table; if UI Automation is unavailable, the screenshot request still proceeds without it.
5. **Streaming execution.** Tool arguments are parsed as they arrive. Each completed step can run while the model is still writing the rest of the answer.
6. **Checks before every input.** A step is refused if the foreground window changed, the display changed, the target area no longer matches the screenshot, an element target no longer matches the element table (role, name, or frame; `stale_target`), an annotation covers the target, or the user is holding a modifier key. The reason and a fresh screenshot go back to the model.
7. **Settle and continue.** After an action, Auralis waits for a visible change, then waits for the screen to remain quiet for `quiet_ms`, capped at `max_settle_ms`, before asking again. Repeated foreground instability is debounced and backed off, and stale screen-wait events cannot revive an earlier task.
8. **End.** A successful shortcut ends locally; ordinary tasks end when the model calls `done`, `reply`, or `wait`.

### Action model

Input goes through one function, `act`, containing a list of steps:

```json
{
  "name": "act",
  "arguments": {
    "steps": [
      {"do": "click", "x": 312, "y": 88},
      {"do": "type_text", "text": "weather tomorrow"},
      {"do": "hotkey", "keys": "enter"},
      {"do": "wait"}
    ]
  }
}
```

A single function with a list lets the model return a whole sequence instead of one step per response. On the simulated keypad, nine clicks took 2.6 seconds in one answer and 10.9 seconds one by one.

Available input steps: `click`, `double_click`, `right_click`, `move`, `drag`, `hold`, `release`, `scroll`, `type_text`, `hotkey`, `open_app`, `click_element`, `focus_element`, `type_element`, `pause`, `wait`, `task`, `take_note`. Annotation functions: `draw`, `label`, `edit_text`, `move_mark`, `restyle`, `erase`. Screen functions: `look_closer`, `look_back`, `switch_display`. Flow functions: `ask_confirm`, `reply`, `wait`, `done`.

Coordinates refer to pixels in the screenshot sent with that request, then map through display scaling and orientation to physical pixels and the virtual desktop. Displays may have different resolutions, scaling, orientations, or negative origins and can be connected or removed while Auralis runs.

The element-table steps are `click_element` and `focus_element` with an element `id`, and `type_element` with an element `id` plus `text`. `#N` is valid only for the screenshot and table in that model request. Before any input, Auralis re-reads the same foreground app and matches the element's role, identifying text, automation id, and rectangle; a changed or missing target is refused as stale. A click on an element without a UIA pattern may use the center of the re-verified rectangle. `type_element` refuses password fields. Coordinate steps keep the screenshot-drift check and remain available everywhere.

### Providers

| | OpenAI API key | OpenAI ChatGPT plan | DeepSeek |
|---|---|---|---|
| **Transport** | Responses API over one WebSocket with HTTP fallback | Same | Responses-style API over HTTP |
| **Context** | `previous_response_id` within the connection; `store: false` | Same | Full conversation in every request |
| **Long sessions** | Restart from a state summary at `keep_tokens` | Same | Compact old screenshots; reset only past `2 × keep_tokens` |
| **Small text** | Model may request a larger screenshot | Same | Model may request an enlarged crop |
| **Request form** | Plain tools, `service_tier: fast` | Namespaced tools, `service_tier: priority`, some fields omitted | Plain tools |

For DeepSeek's stateless transport, the four newest screenshots remain verbatim while older ones become short placeholders; task observations, tool calls, tool results, and reasoning stay in the conversation. A paused task keeps its written context, and an at-rest pause no longer starts a new conversation. A scroll guard warns after repeated direction reversals or unchanged screens; if scrolling continues after that warning, the task pauses and refuses more scrolls until a different real action succeeds.

A custom provider selects its protocol with `api = "openai"` or `api = "deepseek"` and receives its own prompt directory.

DeepSeek-protocol profiles default to lower latency: `effort = "none"`, `twice = true`, and `plain_after_ms = 4000`. Each regular non-planning screenshot request is sent twice at once and the first valid answer wins, so model request cost is roughly doubled. If a copy begins producing an action, no fallback is sent. If neither copy has produced anything after four seconds, one fallback request is sent with reasoning forced off; it reuses the same screenshot and UIA snapshot and may only perform ordinary mouse/keyboard steps, safe UI Automation element actions, app launches, or non-final visual annotations. It cannot finish the task, ask for confirmation, wait, switch screens, or change the task name or notes. An explicitly configured `effort` is preserved for normal requests; the no-reasoning fallback always forces `none`.

To reduce cost at the expense of some tail latency, disable the racing pair and fallback:

```toml
[provider.deepseek]
twice = false
plain_after_ms = 0
```

`twice` and `plain_after_ms` are ignored for OpenAI-protocol profiles.

Configurations generated by older versions may still contain an explicit `effort = "low"`. Explicit values are preserved for compatibility when the engine is run manually; change it to `effort = "none"` unless you deliberately chose low reasoning effort. The desktop console manages this separately under **设置 → DeepSeek 推理强度**, defaults to **关闭**, overrides an old default in the generated session copy after an upgrade, and still lets you select low, high, or max.

## Historical performance reference

The figures below are historical observations carried over from the pre-Auralis 0.1 codebase. They were not re-measured for 0.2.0 and are not part of the current verification results. Samples were small, and provider models, pricing, and latency can change; use this table only for rough orientation and confirm current rates with your provider.

| Path | Observation |
|---|---|
| OpenAI `gpt-6.1-terra`, `fast`, request to first action | 0.75–0.85 s |
| Text-only request to open an app | About 0.5 s |
| ChatGPT plan vs API key, same screenshot request | 0.36 s slower at the median across 12 pairs |
| DeepSeek `deepseek-flash`, `effort = "low"` | 1.5–1.6 s median to first action; 1.2 s with `none` |
| Complete real-world OpenAI step | 2.4 s average: settle 0.37, encode 0.01, upload/queue 0.43, first action 0.60, input 0.23, extra looks 0.80 |
| OpenAI request cost | About USD 0.006 with a screenshot; about USD 0.0013 text-only |
| OpenAI Live | USD 0.05 per minute; USD 0.07 with screen watching |

The defaults deliberately trade throughput against cost and responsiveness:

- OpenAI uses `effort = "none"` because most steps are perception rather than deep reasoning. When Live identifies planning work, the first request uses `think`.
- `tier = "fast"` costs twice as much and saves roughly one second per request.
- A 600-line screenshot reduces upload and token cost; the model asks for more detail when needed.
- DeepSeek is the lower-cost choice for short, direct requests. Evaluate it on a representative set of your own tasks before relying on it for important workflows.

## Safety

- Without `--execute`, Auralis sends no mouse or keyboard input.
- `Esc Esc`, the on-screen stop button, and `Ctrl+C` stop immediately and release held keys. Your click, scroll, or key press pauses a task; moving the pointer does not. After `go_on_s` seconds of stillness (3 by default, with exponential backoff on repeated takeovers), Auralis looks at the new screen and resumes unless you speak or set `go_on_s = 0`.
- `ask_first = true` instructs the model to call `ask_confirm` before sending, deleting, or paying. This is a prompt-level control, not a hard technical boundary.
- UI Automation reads are limited to the target process of the foreground window and are read-only. Password fields are listed as `secure` with a frame only; their names, values, dialog text, and subtrees are never read or listed. `type_element` refuses secure fields unconditionally. Element actions re-locate the target before every input and refuse stale targets instead of acting on a guess.
- Prompt injection remains possible even though screen text is declared as content rather than instructions. Do not run unattended on untrusted pages.
- Run Auralis as administrator only when needed. Even then, UAC dialogs and the lock screen cannot be automated.

## Privacy

Auralis has no project-operated server and no telemetry. Data travels directly from your PC to the provider you choose, under your account and its terms:

- **Live:** microphone audio, plus screen video when `watch = true`, stream to OpenAI for the duration of the session.
- **Push-to-talk:** audio recorded while the key is held goes to the transcription service.
- **Each step:** a screenshot of one display and the conversation text go to the selected model. OpenAI requests use `store: false`, but the provider's own retention rules still apply.
- **Element table:** read-only UI Automation data of the bound target's own windows is sent to the model next to the screenshot. Password fields carry no name or value, and nothing under a password field is listed.
- **Always-on voice:** each detected utterance goes to DeepSeek ASR; recognized text is sent to the local Auralis process. The listener logs lengths, while the agent log may include recognized text.

Earlier screenshots and the 20-second replay buffer stay in memory. Screenshots are never written to disk. Local run logs contain lengths rather than speech content by default unless `[log] text = true` is enabled.

## Known limits

- The interface, default prompts, and local stop/confirm wording are Chinese; other spoken confirmations should use the hotkey.
- A model sees one display at a time and can switch between displays.
- Screenshot detail is capped at the equivalent of 1920×1080. Small text on a 4K display at 100% scaling can be hard for OpenAI models to read; DeepSeek can request enlarged crops.
- Protected content, including DRM video and some password managers, appears black in captures.
- Remote desktop sessions, virtual machines, and laptops that force Auralis onto a GPU without display output may not support desktop duplication.
- Upright displays and hot-plug display changes are covered by offline tests, not real hardware testing.
- During real multi-display or foreground-window switching, Auralis has previously exited in Windows runtime code with `0xC0000005`. Foreground debouncing, backoff, request generation checks, and pre-input window checks are in place, but this path still needs further hardening. Save work and rehearse important tasks before enabling `--execute`.
- Only Windows x64 is built. x86 is unsupported, and ARM64 is expected to require x64 emulation and has not been tested.
- Cost figures are estimates from published prices, not provider invoices.
- Some timing-sensitive tests are not reliable under heavy parallel load. Run the test suite with `--test-threads=1` for deterministic results.

## Development

```powershell
cargo test -- --test-threads=1
```

The test suite is offline. Local stand-ins impersonate the APIs, and [sim.rs](src/sim.rs) replaces the desktop with still pictures and rules such as “a click in this region shows that picture.” Timing tests are intended for the debug profile; do not add `--release`.

The simulator also works with a real model for manual runs, which incur usage charges:

```powershell
.\target\release\auralis.exe run --provider deepseek --sim testdata\sim\sim.json --say "打开计算器" --once 60
```

Images in `testdata/sim` are produced by the scripts in [tools](tools) using Python and Playwright. Before distributing a binary, generate the dependency notices:

```powershell
python tools\third_party.py THIRD-PARTY-LICENSES.txt
```

Ship `THIRD-PARTY-LICENSES.txt` with the release. Rust embeds dependency source paths in the executable, including parts of your Windows user path; set `CARGO_HOME` outside your user profile when producing a release build.

## License

[MIT](LICENSE). The UI Automation adaptation in `src/uia.rs` and `src/uia_win.rs` draws from [Freefall](https://github.com/walidboulanouar/freefall) under the MIT License; the upstream copyright and permission notice are retained in [docs/UIA-SAFETY.zh-CN.md](docs/UIA-SAFETY.zh-CN.md). Proxy routing, in-memory screen replay, `watch`, low-latency request racing, and takeover recovery draw from [SayHand](https://github.com/Lenfaa/sayhand) under the MIT License; its notice is retained in [LICENSE-SAYHAND.txt](LICENSE-SAYHAND.txt), and the adaptations are summarized in [docs/SAYHAND-OPTIMIZATIONS.zh-CN.md](docs/SAYHAND-OPTIMIZATIONS.zh-CN.md). Auralis is not affiliated with or endorsed by OpenAI or DeepSeek. Product names belong to their respective owners.
