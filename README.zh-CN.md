<p align="center">
  <img src="assets/banner.svg" alt="Auralis 聆曜 — 言出，境随。" width="100%">
</p>

<p align="center">
  <strong>聆曜 · Auralis</strong><br>
  看见屏幕，听懂意图，精准行动的 Windows 语音桌面智能体。
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="CONTINUOUS-LISTEN.zh-CN.md">持续监听指南</a> ·
  <a href="#安全">安全</a> ·
  <a href="#许可证">许可证</a>
</p>

**Auralis 把自然语言变成克制、可验证的桌面操作。** 你说出想做的事，视觉模型读取当前屏幕，操作鼠标键盘，或直接在桌面上绘制标注。它用 Rust 写成，交付为单个 Windows 可执行文件，也不装浏览器插件；模型看到截图，同时拿到一张只读的 UI Automation 元素表，把目标程序的控件列为稳定的语义目标。

- **看得见，也做得准。** OpenAI 或 DeepSeek 模型把当前显示器转换为点击、输入、滚动、拖拽与启动应用等动作。
- **按名称定位，而非猜测像素。** 模型可以按元素表中的编号（`#N`）引用控件；截图仍是理解布局与状态的视觉兜底。
- **以自己的节奏开口。** 支持 Live 持续会话、按住说话、终端输入，以及完全基于 DeepSeek 的持续语音实操工作流。
- **确定的指令不必等模型。** 常见的标签页、浏览历史、撤销重做、缩放与白名单应用命令，直接经过同一套安全执行器完成。
- **始终由你掌控。** Auralis 使用自己的指针，只在点击的瞬间借用系统指针；你的点击、滚轮或按键都会让它暂停，停手片刻后可从新画面接着做，也可以等你下一次开口。
- **看得见刚刚发生的变化。** 有界内存回放允许模型用 `watch` 查看短暂闪现的提示与界面变化。
- **先演练，再行动。** 未加 `--execute` 时只展示将要执行的动作，不触碰桌面。
- **一个桌面控制台。** 桌面应用统一启动、观察、停止并清理持续语音链路；关闭到托盘时继续监听，显式退出才结束整个进程树。还能集中管理 DeepSeek API、OpenAI API、ChatGPT 订阅与自定义兼容渠道，一键切换当前操作模型。

> [!WARNING]
> 启用 `--execute` 后，语言模型会实际操作你的电脑，也可能误读屏幕。截图会发送到你选择的服务商；使用 Live 时，会话期间会持续传输声音与屏幕画面。开启实操前请先阅读[安全](#安全)与[隐私](#隐私)。

界面、默认提示词与本地“停止/确认”识别用语为中文。模型会跟随你实际使用的语言。

## Aurora Obsidian 界面

<p align="center">
  <img src="assets/ui-status-capsule.png" alt="Auralis 聆听、转写、执行与等待状态下的 Aurora Obsidian 胶囊" width="100%">
</p>

Auralis 把品牌标志中的深夜蓝、极光青、冰蓝、紫与香槟金延伸到桌面上。46 px 状态胶囊始终保持点击穿透、不抢焦点、默认排除在截图之外，并跟随所在显示器的缩放。

- **聆听中**以极光青轻呼吸；
- **正在转写**使用冰蓝与克制的进度光带；
- **执行中**用香槟金显示模型给出的任务名与移动进度线；
- **等待操作**转为缓慢的紫色脉动，并保留清晰的停止按钮。

自绘指针同步改为深夜蓝，点击时释放极光青涟漪；默认标注也统一到品牌紫与深夜蓝底牌。Windows 关闭“在 Windows 中显示动画”时，胶囊会立即显示完整的静态状态，不持续重绘。

## 四种语音方式

| 模式 | 适合场景 | 模型链路 |
|---|---|---|
| **Live 持续会话** | 一边说话、一边让 Auralis 看屏幕并自然理解意图 | OpenAI `gpt-live-1.2` 与视觉模型 |
| **按住说话** | 每次提出一个明确请求；按住 `F8` 说话，松开即发送 | OpenAI 或 DeepSeek 转写与视觉模型 |
| **DeepSeek 持续监听** | 免按键操作 Windows，本地分句后由 DeepSeek ASR 转写 | DeepSeek ASR → `auralis.exe run --start --execute` |
| **终端输入** | 安静环境、无障碍操作与脚本化流程 | 文本直接进入同一智能体事件循环 |

持续监听会以管理员身份启动 Auralis，在本地完成音量检测与分句，经 DeepSeek 转写后把每句话送入智能体。安装、日志、停止方式与隐私边界见[持续监听指南](CONTINUOUS-LISTEN.zh-CN.md)。

## 快速开始

### Windows 一键安装（推荐）

从 [GitHub Releases](https://github.com/DevYangJC/Auralis/releases) 下载 `Auralis-Setup-0.3.2-x64.exe` 和 `SHA256SUMS.txt`。安装包已经包含桌面控制台、Rust 引擎与 Python 监听器，普通用户不需要安装 Python、Rust 或单独启动三个进程。

```powershell
Get-FileHash .\Auralis-Setup-0.3.2-x64.exe -Algorithm SHA256
```

核对哈希后双击安装，按提示允许管理员权限并选择安装目录。安装器默认按“所有用户”安装，并创建桌面与开始菜单快捷方式；首次启动 Auralis 时还会请求一次 UAC，以便执行需要管理员身份的操作。若 Windows 因安装包尚未做 Authenticode 签名而显示 SmartScreen，请先核对上面的 SHA-256，再选择“更多信息 → 仍要运行”。

### 桌面控制台

如果希望用一个 Windows 应用代替手动启动监听器和引擎，请阅读 [桌面控制台指南](desktop/README.zh-CN.md)。它统一管理模型渠道、语音设置、状态、日志、托盘、登录自启和安全清理。

#### 多渠道管理与一键切换

打开桌面控制台的 **渠道** 页面，可以集中管理：

- **DeepSeek API**、**OpenAI API** 与 **ChatGPT 订阅** 三个内置模板；
- 自定义 OpenAI 兼容或 DeepSeek 兼容渠道，独立填写名称、模型、接口地址与 API Key；
- 渠道连接测试、掩码凭据状态，以及 **一键切换** 当前操作渠道。

当前渠道用于模型请求。监听器运行期间保存当前渠道或切换渠道时，桌面端会安全停止并重启监听器，自动应用新的会话配置。各渠道的 Key 保存在本机运行目录的 `.env` 中并使用独立环境变量，界面与日志只显示掩码；ChatGPT 凭据保存在引擎加密的本地登录存储中。

点击未授权的 **ChatGPT 订阅** 渠道时，桌面端会直接打开浏览器授权；授权完成后自动检测有效凭据并切换到该渠道。授权中途取消会保留原渠道和正在运行的监听器。**OpenAI API** 使用 OpenAI Platform 的独立 API Key，不走 ChatGPT 订阅授权；未填写 Key 时点击切换会打开配置窗口和官方 Key 页面，保存后自动切换。

持续监听工作流中的语音识别仍固定使用 **DeepSeek ASR**，因此需要 `DEEPSEEK_API_KEY`。ChatGPT 订阅只覆盖操作模型请求，不能替代语音转写 Key。

#### 执行策略与网络

打开桌面控制台的 **设置** 页面，可以直接调整从 SayHand 借鉴并适配的运行参数：

- 网络代理可选跟随 Windows 系统代理、完全直连或自定义 HTTP 代理；
- 调整用户接管后的自动恢复间隔，并开关 20 秒内存画面回放与 `watch`；
- 选择 DeepSeek 推理强度，开关极速双发竞速并设置无推理回退延迟；双发开启时模型请求费用约为单次请求的两倍；
- 监听器正在运行时，修改上述运行参数并保存会安全重启一次，自动应用到新会话。

### DeepSeek 持续监听实操

请使用 Python 3.10–3.12，在仓库根目录先准备监听环境：

```powershell
python -m venv .venv-listen
.\.venv-listen\Scripts\python.exe -m pip install -r tools\requirements-listen.txt
```

把 `auralis.exe` 放到 `runtime\auralis-0.2.0-windows-x64\`，先生成运行配置：

```powershell
.\runtime\auralis-0.2.0-windows-x64\auralis.exe check
```

在生成的 `runtime\auralis-0.2.0-windows-x64\settings.toml` 中，把 `[model]` 下的 `provider` 设为 `"deepseek"`，再在同目录创建不会提交到 Git 的 `.env`：

```dotenv
DEEPSEEK_API_KEY=your-key-here
```

然后双击 **`start-auralis.cmd`**。Windows 会通过 UAC 请求管理员权限；授权后，Auralis 既能操作普通程序，也能操作以管理员身份运行的窗口。双击 **`stop-auralis.cmd`** 即可关闭麦克风并结束智能体。

### 直接运行

```powershell
.\auralis.exe check           # 生成 settings.toml 与 prompts\，检查 key、麦克风和显示器，不联网
.\auralis.exe run             # 演练模式
.\auralis.exe run --execute   # 进入实操模式
```

`auralis --help` 会列出全部命令。配置、提示词和日志都存放在可执行文件旁，因此请把它放进单独的目录。

## 运行要求

### 运行环境

普通用户请从 [Releases](https://github.com/DevYangJC/Auralis/releases) 下载并运行 `Auralis-Setup-0.3.2-x64.exe`。安装器需要管理员权限，可安装到自定义目录；Microsoft Edge WebView2 Runtime 由 Tauri 安装器按系统缺失情况处理。卸载可使用 Windows“已安装的应用”或安装目录里的 `uninstall.exe`；升级与卸载不会主动删除 `%LOCALAPPDATA%\Auralis` 与 `%APPDATA%\com.auralis.desktop` 中的密钥、设置和日志，以便升级或重装后继续使用已配置的渠道。安装包本身只包含程序资源，不会打包本机 `.env`、设置文件或登录凭据。

只想使用命令行引擎的高级用户可以克隆仓库，并按下方“编译工具链”自行构建 `auralis.exe`。该可执行文件没有代码签名，首次运行时 Windows 可能弹出提示。

| | |
|---|---|
| **系统** | Windows 10 2004（19041）或更高版本，或 Windows 11，x64。目前仅在 Windows 11（26200）上开发与测试 |
| **独立可执行文件** | 不需要 Python。C 运行库已静态链接，不需要 Rust 或 Visual C++ Redistributable |
| **持续监听器** | Python 3.10–3.12，并安装 `tools/requirements-listen.txt`。监听器使用 Python 3.13 已移除的 `audioop` |
| **权限** | 普通用户可操作普通应用；控制管理员窗口时需要管理员权限，`start-auralis.cmd` 会自动请求提权 |
| **显示设备** | 显卡驱动支持 DXGI 桌面复制；标准桌面会话通常都已具备 |
| **音频设备** | 语音模式需要麦克风；无麦克风时仍可使用终端输入 |
| **账号** | OpenAI API key、用于文字模式的 OpenAI ChatGPT 订阅，或 DeepSeek API key |

### 账号与语音能力

| 接入方式 | 配置 | 语音 |
|---|---|---|
| OpenAI API key | `OPENAI_API_KEY` | Live 或按住说话 |
| OpenAI ChatGPT 订阅 | `auralis login` | 仅文字模式；Live 和转写还需要 `OPENAI_API_KEY` |
| DeepSeek | `DEEPSEEK_API_KEY` | 按住说话，或使用 DeepSeek ASR 持续监听；不需要 OpenAI key |
| 自定义兼容渠道 | 在桌面控制台添加 | 模型请求使用各自的协议、地址与 Key；桌面端持续语音仍使用 DeepSeek ASR |

### 编译工具链

首选 Rust MSVC 工具链：

- Rust stable，edition 2024
- Visual Studio 2022 生成工具，安装 **使用 C++ 的桌面开发**（编译器、链接器与 Windows SDK）
- CMake 位于 `PATH`，用于构建 libopus
- 可选：NASM 位于 `PATH`，用于更快的 H.264 编码

```powershell
cargo build --release
```

产物位于 `target\release\auralis.exe`。

同样支持 MinGW GNU 工具链：

```powershell
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

把 w64devkit 的 `bin` 与 `x86_64-w64-mingw32\bin` 加入 `PATH` 后，产物位于 `target\x86_64-pc-windows-gnu\release\auralis.exe`。运行前请把可执行文件复制到独立目录。

## 日常使用

| 操作 | 作用 |
|---|---|
| `Ctrl+Alt+Shift+F9` | 开始或结束会话 |
| 按住 `F8` | 关闭 Live 时按住说话，松开后转写 |
| 连按两次 `Esc` | 立即停止当前任务 |
| `Ctrl+Alt+Shift+Enter` | 确认不可撤销的步骤 |
| `Ctrl+C` | 停止程序并释放所有按住键 |
| 屏幕顶部停止按钮 | 停止当前任务，保留标注 |

常用命令：

| 命令 | 用途 |
|---|---|
| `auralis check` | 生成配置与提示词，检查 key、麦克风和显示器，不联网 |
| `auralis mic` | 列出麦克风并测量音量 |
| `auralis prompt` | 输出实际发送给模型的完整提示词 |
| `auralis restore` | 备份已修改的提示词并恢复默认 |
| `auralis login` | 登录 ChatGPT 订阅 |
| `auralis run --provider deepseek` | 使用 DeepSeek 配置运行 |
| `auralis run --sim testdata\sim\sim.json` | 回放仓库内置的模拟桌面 |

## Key 与账号

Key 按以下顺序查找：

1. `key_env` 指定的环境变量。
2. 当前用户的 Windows 环境变量（`HKCU\Environment`），刚设置后无需重开终端。
3. `settings.toml` 同目录的 `.env` 文件，格式见 [.env.example](.env.example)。

`settings.toml` 不接受 key。Key 不会写入日志，并会从错误信息中移除。请勿提交 `.env`，也不要把 key 贴到公开 issue 或录屏里。

### ChatGPT 订阅

```powershell
.\auralis.exe login
.\auralis.exe run --auth chatgpt --execute
```

此功能使用 OpenAI 的 [Sign in with ChatGPT](https://developers.openai.com/siwc)，面向开源项目与本地运行的个人项目，目前为 Plus 和 Pro 的预览能力。请求计入你自己的订阅额度，详情见[用量页面](https://chatgpt.com/settings/usage)。令牌保存在 `%USERPROFILE%\.auralis\chatgpt.dat`，使用 DPAPI 按当前 Windows 账号加密。订阅额度用尽时会话结束，Auralis 不会自行切换到付费 API key。订阅不包含语音：启用 Live 时，语音费用计入 `OPENAI_API_KEY`。使用时需遵守 OpenAI 的[条款](https://openai.com/policies/sign-in-with-chatgpt-terms/)，包括仅限本人账号使用以及禁止共享或转售。

## 配置

首次运行会生成带完整注释的 `settings.toml`，默认值原文见 [defaults/settings.toml](defaults/settings.toml)。

| 配置项 | 控制内容 |
|---|---|
| `[app] proxy` | 跟随 Windows 系统代理、强制直连或使用指定的 HTTP 代理 |
| `[model] provider` | `openai`、`deepseek` 或自定义 `[provider.<名称>]` |
| `[model] instant` | 在本地执行精确的整句快捷指令；设为 `false` 可恢复全部交给模型的旧路径 |
| `[model] film` | 在内存中保留约 20 秒画面变化，供 `watch` 动作回看 |
| `[provider.*] model`、`effort`、`tier` | 模型 ID、推理强度和服务档位 |
| `[provider.*] twice`、`plain_after_ms` | DeepSeek 协议渠道的延迟策略：同时竞速两份截图请求，并在请求持续无输出时追加一次无推理回退 |
| `[provider.*] live` | 设为 `""` 可关闭 Live，改用按住说话 |
| `[audio] microphone` | 设备名称的一部分；留空使用 Windows 默认设备，`auralis mic` 可测量全部设备 |
| `[session] ask_first` | 执行不可撤销步骤前先确认 |
| `[session] go_on_s` | 用户接手后停手多久自动继续；反复接管时指数退避，设为 `0` 则等用户开口 |
| `[budget] daily_usd`、`total_usd` | 估算费用达到阈值时停止；`0` 表示不限 |
| `[log] keep_days`、`max_total_mb` | 本地日志保留期与总大小，默认 14 天、200 MB |

提示词与工具说明位于 `prompts\<provider>\`，均为普通文件。`auralis prompt` 查看实际发送内容；`auralis restore` 把改过的文件移到 `backup-<时间>\` 并恢复默认值。

### 精确快捷指令

按住说话、终端输入与 DeepSeek 持续监听产生的整句，会在既有的确认、停止与结束处理之后、`quick` 或视觉请求之前检查固定快捷表。

| 精确说法 | 执行动作 |
|---|---|
| 下一标签页 / 下一个标签页 / next tab | `Ctrl+Tab` |
| 上一标签页 / 上一个标签页 / previous tab / prev tab | `Ctrl+Shift+Tab` |
| 新标签页 / 新建标签页 / 打开新标签页 / new tab / open new tab / open a new tab | `Ctrl+T` |
| 刷新 / 刷新页面 / 重新加载 / 重新加载页面 / reload / reload page / refresh / refresh page | `Ctrl+R` |
| 撤销 / undo · 重做 / redo | `Ctrl+Z` · `Ctrl+Y` |
| 页面查找 / 页内查找 / 查找页面 / 在当前页面查找 / page find / find on page / find in page | `Ctrl+F` |
| 放大 / 放大页面 / 放大网页 / zoom in · 缩小 / 缩小页面 / 缩小网页 / zoom out · 重置缩放 / 恢复缩放 / 实际大小 / reset zoom / zoom reset / actual size | `Ctrl+=`、`Ctrl+-`、`Ctrl+0` |
| 上一页 / 后退一页 / previous page / page back · 下一页 / 前进一页 / next page / page forward | `Alt+Left`、`Alt+Right` |

固定应用白名单只接受以下精确说法：

| 应用 | 精确说法 |
|---|---|
| 记事本 | 打开记事本 / 启动记事本 / open notepad / launch notepad |
| 计算器 | 打开计算器 / 启动计算器 / open calculator / launch calculator |
| 文件资源管理器 | 打开文件资源管理器 / 启动文件资源管理器 / 打开资源管理器 / open file explorer / open explorer |
| 画图 | 打开画图 / 打开画图工具 / 启动画图 / open paint / launch paint |
| Microsoft Edge | 打开Edge / 打开微软浏览器 / open edge / open microsoft edge |
| Google Chrome | 打开Chrome / 打开谷歌浏览器 / open chrome / open google chrome |

`打开浏览器` 这类泛化说法、未列入白名单的应用、带附加分句的句子、内部标点与含糊词语仍交给模型。

规范化范围刻意保持严格：只合并连续与首尾空白、忽略英文 ASCII 大小写，并去掉句末标点（`。 . ! ！ ? ？ …`），不做模糊匹配。命中后会把新鲜画面与当前前台窗口写入正常的 `Flight`/`Acting` 行，再通过 `Job::Do` 交给执行器，因此前台、显示器、管理员权限、代次取消与原执行前检查全部保留。成功时在本地结束，不启动 `quick`、视觉或 hedge 请求；被拒绝、画面过期或执行失败时，只回退正常模型路径一次，前台切换仍沿用指数退避。

每次尝试都会写入 `instant` 与 `instant_done` JSONL 事件，包含稳定规则 ID、耗时毫秒、`images: 0` 与结果。快捷指令原文与动作参数始终脱敏，即使开启了通用 `[log] text = true` 也不会写入。把 `[model] instant` 设为 `false` 即可恢复原来的纯模型路径。

### 多早开始行动

使用 Live 时，Auralis 会在你尚未说完时开始理解。提示词要求模型先做可撤回的进展——打开程序或网页、切换窗口、放好指针、搜索已经听到的词——随后根据新增内容修正。发送、删除、付款必须等待完整请求，并经过 `ask_confirm`。不是对 Auralis 说的话会被忽略。

| 配置 | 默认值 | 更早行动 | 更晚行动 |
|---|---|---|---|
| `[live] ask_every_ms`：有新内容时的最小查看间隔 | 1000 | 500 | 3000；`0` 表示只按概率判断 |
| `[live] act_gate`：Live 判断“现在可执行”的概率 | 0.3 | 0.1 | 0.6 |
| `[live] pause_ms`：停顿多久后查看一次 | 700 | 400 | 1200 |
| `[live] gate`：Live 判断“在对 Auralis 说话”的概率 | 0.6 | 调低后会响应周围谈话 | 0.8 |
| `prompts\<provider>\system.md` 的 `# 听` 一节 | 先做可逆猜测 | | 改为“等请求完整后再行动” |
| `prompts\live\questions.toml`、`watch.md` | | 向 Live 提问的内容及主动调用模型的时机 | |

每多查看一次，就会多一个带截图的请求。偏保守时可将 `ask_every_ms` 设为 `0`，并把 `act_gate` 设为 `0.6`。

<details>
<summary>为什么默认值需要定时器</summary>

仅依赖 Live 对音频的判断，很难稳定处理长句：55 次 25 字以上的真实请求中，有 26 次在用户说完之前就开始执行；其中一条 90 字的请求，可执行概率始终未超过 0.10。在 1,234 段真实语音里，概率处于 0.3–0.6 的回答引出动作的比例，与 0.6 以上相差不大。在一次小样本试用中，3 条长请求都在首个字之后 1.7–2.6 秒开始，比说完早 5–8 秒；同样连续使用 3.5 分钟，OpenAI API key 加 Live 约为 1.50 美元。这些结果来自小样本，只能作为调参参考，不能视为保证。

Live 的 `speech_eagerness` 没有开放为配置，因为它影响 Live 多快“开口说话”，而 Auralis 会让 Live 保持静默。

</details>

### 交给 agent 安装与配置

把下面这段发给能在本机执行命令的编程 agent：

```text
在我的 Windows 电脑上安装并配置 Auralis（本仓库）。
1. 阅读 README.zh-CN.md 与 defaults/settings.toml。有 release 就使用其中的 auralis.exe；没有则检查 Rust、
   VS 2022 生成工具（C++）与 CMake，报告缺失项，并用 `cargo build --release` 编译。
2. 把 auralis.exe 放到独立目录，并在那里运行 `auralis check`。
3. 问我选择 OpenAI API key、ChatGPT 订阅还是 DeepSeek，然后相应修改 settings.toml。
   不要让我把 key 发进对话；告诉我该填写哪个环境变量或 .env 行，由我自行填写。
4. 默认麦克风不对时，运行 `auralis mic` 并设置 [audio] microphone。
5. 先用 `auralis run` 演练；只有我明确要求时才加 `--execute`。
以后修改 settings.toml 和 prompts/<provider>/ 后重启；`auralis restore` 可以恢复默认。
```

## 架构

```mermaid
flowchart LR
  mic[麦克风] --> listener[listener / live_rtc<br>gpt-live-1.2，WebRTC]
  mic --> ptt[push_to_talk<br>transcriber]
  mic --> asr[DeepSeek ASR<br>本地分句]
  kb[终端输入] --> agent
  asr -->|文字| agent
  screen[DXGI 桌面复制] --> frames[(FrameStore)]
  frames --> listener
  listener -->|转写、判断| agent
  ptt -->|文字| agent
  frames --> agent[agent<br>单线程状态机]
  agent -->|截图、事件| vision[vision / conversation]
  vision <-->|流式工具调用| api[(OpenAI / DeepSeek)]
  vision -->|动作| agent
  agent --> executor --> input[SendInput]
  agent --> annotate[annotate / Direct2D]
  frames --> executor
  hook[input_hook] -->|用户输入| executor
  hook --> agent
```

全部编排状态集中在一个事件循环中（[agent.rs](src/agent.rs)）。截屏、执行、绘制、键鼠钩子、音频与网络各自在线程或异步任务中运行，通过 channel 与事件循环通信。

| 层次 | 模块 | 职责 |
|---|---|---|
| **编排** | [agent.rs](src/agent.rs)、[push_to_talk.rs](src/push_to_talk.rs) | 请求时机、上下文、有效回答、重试、确认与停止 |
| **模型** | [vision.rs](src/vision.rs)、[conversation.rs](src/conversation.rs)、[crops.rs](src/crops.rs) | 请求、流式解析、WebSocket 续接、局部放大 |
| **动作** | [action.rs](src/action.rs)、[prompts.rs](src/prompts.rs) | 工具 schema、增量 JSON 解析、提示词文件 |
| **语音** | [listener.rs](src/listener.rs)、[live_rtc.rs](src/live_rtc.rs)、[transcriber.rs](src/transcriber.rs)、[audio.rs](src/audio.rs) | Live 媒体流、WebRTC 上的 H.264/Opus、转写、麦克风采集 |
| **屏幕** | [capture.rs](src/capture.rs)、[frame.rs](src/frame.rs)、[displays.rs](src/displays.rs) | 截屏、画面变化与停稳判断、坐标换算、多显示器 |
| **无障碍元素** | [uia.rs](src/uia.rs)、[uia_win.rs](src/uia_win.rs) | 前台窗口 UI Automation 快照、隐私裁剪、编号元素表、过期目标复验 |
| **执行** | [executor.rs](src/executor.rs)、[input.rs](src/input.rs)、[pointer_lease.rs](src/pointer_lease.rs)、[overlay.rs](src/overlay.rs) | 指针路径、执行前检查、`SendInput`、系统指针借用、叠加层 |
| **标注** | [annotate.rs](src/annotate.rs)、[annotate_window.rs](src/annotate_window.rs)、[track.rs](src/track.rs) | 桌面标注、内容移动跟踪、Direct2D 绘制 |
| **身份** | [auth.rs](src/auth.rs)、[key.rs](src/key.rs)、[chatgpt.rs](src/chatgpt.rs)、[wincrypt.rs](src/wincrypt.rs) | API key、ChatGPT OAuth/PKCE、DPAPI |
| **运维** | [ledger.rs](src/ledger.rs)、[log.rs](src/log.rs) | 费用统计与上限、本地日志与清理 |

### 一次请求的过程

1. **语音。** Live 流式返回转写，并为每段新内容给出两个概率：是否在对 Auralis 说话、现在能否执行。可执行概率达到 `act_gate` 时立即发送带截图的请求；有新内容时还会按 `ask_every_ms` 定期请求。按住说话在松开按键后转写整段语音；DeepSeek 持续监听则把本地分好的语音经标准输入送入智能体。
2. **精确快捷指令。** 启用 `[model] instant = true` 时，命中固定快捷表的整句会变成一次正常的执行器步骤，不启动模型请求；其余句子继续走下面的模型路径。
3. **并行请求。** 启用 `quick = true` 时，纯文字请求与带截图请求并行；文字请求只能打开程序、清除标注或等待。先产出有效首个动作的一方生效。
4. **新鲜截图与元素表。** 取当前显示器最新画面，缩放并编码为 JPEG，约 10 ms。OpenAI 请求初始像素量相当于 1067×600，模型可按需请求最高 1920×1080 的清晰图；DeepSeek 获得其不再缩小的最大尺寸（16:9 为 1722×966）。同时为同一前台程序读取一张有数量上限并完成隐私裁剪的 UI Automation 元素表；若 UI Automation 不可用，截图请求仍会正常继续。
5. **流式执行。** 工具参数随回复到达而增量解析。一个步骤的 JSON 完整后即可执行，模型同时可能还在输出后续步骤。
6. **每次输入前检查。** 前台窗口变化、显示器变化、目标区域与截图不一致、元素目标与元素表不符（role、名称或坐标框；`stale_target`）、目标被标注遮挡，或用户按住修饰键时，该步骤会被拒绝；拒绝原因与最新截图会返回模型。
7. **停稳后继续。** 动作之后先等待画面出现变化，再等待画面静止 `quiet_ms`，最长 `max_settle_ms`，随后再次请求。连续前台切换会经过防抖与指数退避，已过期的等待事件无法重新激活旧任务。
8. **结束。** 快捷指令执行成功后本地结束；普通任务由模型调用 `done`、`reply` 或 `wait` 结束。

### 动作格式

键鼠输入统一通过 `act` 函数，参数是步骤列表：

```json
{
  "name": "act",
  "arguments": {
    "steps": [
      {"do": "click", "x": 312, "y": 88},
      {"do": "type_text", "text": "明天天气"},
      {"do": "hotkey", "keys": "enter"},
      {"do": "wait"}
    ]
  }
}
```

用一个带列表的函数，而不是每个动作一个函数，可以让模型一次返回完整步骤序列。在模拟数字键盘上，九次点击放在一次回答里耗时 2.6 秒，逐次回答耗时 10.9 秒。

输入步骤包括：`click`、`double_click`、`right_click`、`move`、`drag`、`hold`、`release`、`scroll`、`type_text`、`hotkey`、`open_app`、`click_element`、`focus_element`、`type_element`、`pause`、`wait`、`task`、`take_note`。标注函数包括：`draw`、`label`、`edit_text`、`move_mark`、`restyle`、`erase`。屏幕函数包括：`look_closer`、`look_back`、`switch_display`。流程函数包括：`ask_confirm`、`reply`、`wait`、`done`。

坐标属于该请求中截图的像素，再依次换算到显示器物理像素和虚拟桌面。各显示器的分辨率、缩放、方向和原点可以不同，运行中也可插拔。

元素表动作是 `click_element`、`focus_element`（参数为元素 `id`）和 `type_element`（参数为元素 `id` 与 `text`）。`#N` 仅在生成该元素表的同一次截图请求内有效。发送输入前，Auralis 会重新读取同一前台程序，并核对元素的 role、可识别文本、automation id 与坐标框；目标发生变化或消失时，该步骤会以过期目标为由拒绝。没有 UIA pattern 的点击可使用复验后坐标框的中心执行，`type_element` 则无条件拒绝密码字段。坐标步骤保留截图漂移检查，继续可用。

### 服务商

| | OpenAI API key | OpenAI ChatGPT 订阅 | DeepSeek |
|---|---|---|---|
| **传输** | Responses API，单条 WebSocket，失败时回退 HTTP | 相同 | Responses 风格 API，HTTP |
| **上下文** | 连接内使用 `previous_response_id`，`store: false` | 相同 | 每次请求携带完整对话 |
| **长会话** | 超过 `keep_tokens` 时从状态摘要重新开始 | 相同 | 压缩旧截图，仅在超过 `2 × keep_tokens` 时重置 |
| **小字** | 模型可请求更大截图 | 相同 | 模型可请求局部放大图 |
| **请求形式** | 普通工具，`service_tier: fast` | namespace 工具，`service_tier: priority`，省略部分字段 | 普通工具 |

DeepSeek 的无状态传输会原样保留最近四张截图，把更早的截图换成简短占位文字；任务观察、工具调用、工具结果和推理历史仍保留在对话中。任务暂停不会清空已保留的上下文，空闲也不会因此重新开始会话。滚动保护会在方向反复切换或连续多次画面不变时提醒模型；提醒后仍继续滚动时，任务会暂停并拒绝后续滚动，直到完成另一种真实操作。

自定义服务商通过 `api = "openai"` 或 `api = "deepseek"` 指定协议，并获得独立的提示词目录。

DeepSeek 协议渠道默认优先保证响应速度：`effort = "none"`、`twice = true`、`plain_after_ms = 4000`。每个常规非规划截图请求会同时发送两份，先到的有效回答生效，因此模型请求费用约为原来的两倍。只要任一副本开始产生动作，就不会再发回退请求；若四秒后两份都仍无任何产出，才会追加一次强制关闭推理的回退请求。该回退复用同一张截图与 UIA 快照，只允许普通鼠标键盘操作、安全的 UI Automation 元素动作、打开应用和非最终标注，不能结束任务、请求确认、等待、切换屏幕或修改任务名与笔记。正常请求会保留显式配置的 `effort`；无推理回退按设计强制使用 `none`。

如果更在意费用、可以接受偶发的长尾延迟，可同时关闭双副本与无推理回退：

```toml
[provider.deepseek]
twice = false
plain_after_ms = 0
```

OpenAI 协议渠道会忽略 `twice` 与 `plain_after_ms`。

旧版本生成的配置可能仍显式包含 `effort = "low"`。手动运行引擎时，为保证兼容，显式值会继续生效；如果你没有主动选择低推理强度，把 DeepSeek 渠道的该行改为 `effort = "none"` 即可使用新的低延迟默认值。桌面端在 **设置 → DeepSeek 推理强度** 中单独管理该选项，默认选择“关闭”，升级后会自动覆盖会话副本里的旧默认值，也可随时改回低、高或最大。

## 历史性能参考

下表是从 Auralis 更名前的 0.1 代码库延续的历史观测数据，未在 0.2.0 上重新测量，也不计入本次验证结果。样本较小，且服务商的模型、价格和延迟可能变化；这些数字仅用于建立量级认识，使用前请以服务商当前计费为准。

| 路径 | 观测结果 |
|---|---|
| OpenAI `gpt-6.1-terra`，`fast`，从请求到首个动作 | 0.75–0.85 秒 |
| 打开程序的纯文字请求 | 约 0.5 秒 |
| ChatGPT 订阅与 API key 处理相同截图请求 | 12 组对比中，中位数慢 0.36 秒 |
| DeepSeek `deepseek-flash`，`effort = "low"` | 首个动作中位数 1.5–1.6 秒；`none` 为 1.2 秒 |
| OpenAI 实际完整一步 | 平均 2.4 秒：停稳 0.37、编码 0.01、上传与排队 0.43、首个动作 0.60、输入 0.23、额外查看 0.80 |
| OpenAI 请求费用 | 带截图约 0.006 美元；纯文字约 0.0013 美元 |
| OpenAI Live | 每分钟 0.05 美元；开启屏幕约为 0.07 美元 |

默认值有如下取舍：

- OpenAI 使用 `effort = "none"`，因为多数步骤依赖识别而非深度推理；Live 判断需要规划时，首个请求改用 `think`。
- `tier = "fast"` 费用翻倍，但每次请求约快一秒。
- 600 行截图可降低上传时间和 token；模型需要时可请求更大的图。
- DeepSeek 更适合短而直接的请求，也是默认的低成本选项。正式用于重要工作流前，请用一组有代表性的真实任务评估效果。

## 安全

- 不加 `--execute` 时不会发送任何鼠标或键盘输入。
- 连按两次 `Esc`、点击屏幕顶部停止按钮或按 `Ctrl+C` 会立即停止并释放所有按住键。你的点击、滚轮或按键会暂停任务；单纯移动指针不会。停手后经过 `go_on_s` 秒（默认 3 秒，反复接管时指数退避），Auralis 会查看新画面并继续；正在说话或把 `go_on_s` 设为 `0` 时则等待指令。
- `ask_first = true` 会要求模型在发送、删除、付款前调用 `ask_confirm`。这是提示词约束，不是技术层面的硬性边界。
- UI Automation 读取只针对前台窗口所属的目标进程，且完全只读。密码字段仅以 `secure` 角色和坐标框列出；其名称、值、对话框文本与子树都不会被读取或列入元素表。`type_element` 无条件拒绝密码字段。元素动作在每次输入前重新定位目标，目标过期即拒绝，而不是凭猜测执行。
- 虽然提示词会声明屏幕文字只是内容而非指令，提示词注入仍可能发生。不要在不可信页面上无人值守运行。
- 仅在需要时以管理员身份运行。即使提权，UAC 弹窗与锁屏界面也无法被自动操作。

## 隐私

Auralis 没有项目自有服务器，也没有遥测。数据从你的电脑直接发送给你选择的服务商，适用你的账号与该服务商的条款：

- **Live：** 会话期间持续把麦克风音频发送给 OpenAI；`watch = true` 时还包括屏幕视频。
- **按住说话：** 按住期间录制的音频发送给转写服务。
- **每一步：** 一块显示器的截图与对话文字发送给所选模型。发给 OpenAI 的请求使用 `store: false`，但服务商自身的数据保留规则仍然适用。
- **元素表：** 绑定目标自身窗口的只读 UI Automation 数据与截图一起发送给模型。密码字段不带名称或值，密码字段子树不列任何内容。
- **持续监听：** 每段检测到的语音发送给 DeepSeek ASR，识别文字送入本地 Auralis 进程。监听日志记录文字长度，智能体日志可能记录识别文本。

历史截图与 20 秒回放缓冲都只保存在内存中，不会写入磁盘。本地运行日志默认只记录长度而非语音内容；仅当 `[log] text = true` 时记录文本。

## 已知限制

- 界面、默认提示词与本地“停止/确认”用语为中文；其他语言的语音确认请改用快捷键。
- 模型同一时刻只查看一块显示器，可以切换。
- 截图清晰度上限相当于 1920×1080。4K 显示器在 100% 缩放下的小字对 OpenAI 模型较难辨认；DeepSeek 可请求局部放大图。
- DRM 视频及部分密码管理器等受保护内容在截图中显示为黑色。
- 远程桌面、虚拟机，以及强制 Auralis 使用非显示输出显卡的笔记本可能无法使用桌面复制。
- 竖屏显示器和运行时热插拔显示器只经过离线测试，尚未在真实硬件上验证。
- 在多屏或前台窗口切换的实测中，曾观察到程序于 Windows 运行时代码中以 `0xC0000005` 退出。前台防抖、指数退避、请求代次校验与执行前窗口检查已经加入，但该路径仍需继续加固；启用 `--execute` 前请保存工作并先演练重要任务。
- 目前只提供 Windows x64 版本。不支持 x86；ARM64 预计需要 x64 模拟运行，尚未测试。
- 费用是根据公开价格计算的估算，不是服务商账单。
- 部分计时测试在高并发负载下不稳定，请使用 `--test-threads=1` 获得确定性结果。

## 开发

```powershell
cargo test -- --test-threads=1
```

测试完全离线：本地替身模拟各服务商 API，[sim.rs](src/sim.rs) 用静态图片和“点击某区域后显示另一张图”之类的规则代替桌面。计时测试面向 debug 配置，请不要加 `--release`。

模拟桌面也可配合真实模型手动运行，会产生调用费用：

```powershell
.\target\release\auralis.exe run --provider deepseek --sim testdata\sim\sim.json --say "打开计算器" --once 60
```

`testdata/sim` 中的图片由 [tools](tools) 下的脚本（Python 与 Playwright）生成。发布二进制前请汇总依赖许可：

```powershell
python tools\third_party.py THIRD-PARTY-LICENSES.txt
```

发布包应随附 `THIRD-PARTY-LICENSES.txt`。Rust 会把依赖源码路径写入可执行文件，其中可能包含 Windows 用户名路径；制作发布版时请把 `CARGO_HOME` 设置在用户目录之外。

## 许可证

[MIT](LICENSE)。`src/uia.rs` 与 `src/uia_win.rs` 中的 UI Automation 适配工作借鉴了采用 MIT 许可证的 [Freefall](https://github.com/walidboulanouar/freefall)；上游版权与许可声明保留在 [docs/UIA-SAFETY.zh-CN.md](docs/UIA-SAFETY.zh-CN.md)。网络代理、内存画面回放、`watch`、低延迟请求竞速与接管恢复借鉴了采用 MIT 许可证的 [SayHand](https://github.com/Lenfaa/sayhand)；其许可声明保留在 [LICENSE-SAYHAND.txt](LICENSE-SAYHAND.txt)，适配说明见 [docs/SAYHAND-OPTIMIZATIONS.zh-CN.md](docs/SAYHAND-OPTIMIZATIONS.zh-CN.md)。Auralis 与 OpenAI、DeepSeek 没有关联，也未获其认可；相关产品名称归各自所有者。
