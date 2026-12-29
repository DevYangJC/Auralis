<p align="center">
  <img src="assets/banner.svg" alt="Auralis 聆濯 — 言出，境随" width="100%">
</p>

<p align="center">
  <strong>聆濯 · Auralis</strong><br>
  看见屏幕，听懂意图，精准行动的 Windows 桌面智能体。
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="desktop/README.zh-CN.md">桌面控制台</a> ·
  <a href="CONTINUOUS-LISTEN.zh-CN.md">持续监听指南</a> ·
  <a href="#安全">安全</a> ·
  <a href="#许可证">许可证</a>
</p>

**Auralis 把自然语言变成克制、可验证的桌面操作。** 它用截图理解界面，用 UI Automation 元素表定位语义目标，再在执行器里完成鼠标、键盘、滚动、启动应用等操作。桌面控制台负责多模型渠道、持续监听、状态观察和安全退出；命令行模式仍然可直接使用。

## v0.3.2 重点更新

- **跨屏不再崩溃**：窗口从一块分辨率不同的显示器移动到另一块时，旧版会用旧屏幕的分区索引读取新画面并越界崩溃；现在跨屏布局不兼容时按画面变化处理，等待稳定逻辑也不再 panic。
- **低延迟更可靠**：DeepSeek 协议默认双发竞速、无推理回退，竞速只让完整且通过安全检查的动作胜出，废弃请求会立即取消。
- **上下文更干净**：`watch` 回放图只服务当次请求，不会混入后续 OpenAI 响应链或对话历史。
- **内存回放更稳**：约 20 秒画面回放有 96 MB 预算，存储、查询和拼图会先降采样，高分屏瞬时内存峰值受限。
- **接管恢复更谨慎**：录音、待完成转写、真实按键鼠标都会参与恢复判断；上一句仍在转写而下一句仍在录音时不会误自动继续。
- **桌面端多渠道**：DeepSeek API、OpenAI API、ChatGPT 订阅和自定义兼容渠道可集中管理并一键切换；监听器运行中切换会安全重启并应用新配置。

## 核心能力

| 能力 | 说明 |
|---|---|
| **视觉 + UIA 双通道** | 截图负责布局与状态，UI Automation 元素表提供 `#N` 语义目标；截图仍是视觉兜底。 |
| **多渠道管理** | 内置 DeepSeek API、OpenAI API 和 ChatGPT 订阅模板，也支持自定义 OpenAI/DeepSeek 兼容渠道。 |
| **持续监听** | 桌面端可免按键直接说话；语音经 DeepSeek ASR 转写后进入智能体。 |
| **低延迟执行** | DeepSeek 协议可双发竞速并追加无推理回退；OpenAI API 仍走单请求路径。 |
| **画中回放** | 模型可用 `watch` 查看最近约 20 秒的画面变化，判断短暂提示或过场。 |
| **精确指令直达** | 标签页、刷新、撤销、缩放、查找和部分白名单应用命令不经模型，直接由执行器完成。 |
| **Aurora Obsidian 界面** | 深夜蓝、极光青、冰蓝、紫和香槟金的状态胶囊，屏幕顶端提示当前状态。 |

## 安装

从 [GitHub Releases](https://github.com/DevYangJC/Auralis/releases) 下载 `Auralis-Setup-0.3.2-x64.exe` 和 `SHA256SUMS.txt`，在 PowerShell 核对哈希后运行：

```powershell
Get-FileHash .\Auralis-Setup-0.3.2-x64.exe -Algorithm SHA256
```

安装包包含桌面控制台、Rust 引擎和 Python 监听器，普通用户无需再装 Python 或 Rust。安装器默认按所有用户安装并创建快捷方式。首启动和执行模式会请求管理员权限；未做 Authenticode 签名时，SmartScreen 可能提示，请先核对 SHA-256 再选择“更多信息 → 仍要运行”。

### 命令行模式

```powershell
.\auralis.exe check           # 生成配置并检查 Key、麦克风和显示器
.\auralis.exe run             # 演练模式
.\auralis.exe run --execute   # 实操模式
```

## 渠道与模型

桌面控制台的 **渠道** 页面可新增、编辑、测试、删除和切换模型渠道：

- **DeepSeek API**：操作模型和持续监听 ASR 都可用。
- **OpenAI API**：操作模型可用；Live 与转写需要 `OPENAI_API_KEY`。
- **ChatGPT 订阅**：通过浏览器授权登录，仅覆盖操作模型请求，不替代 DeepSeek ASR Key。
- **自定义兼容渠道**：可为 OpenAI 兼容或 DeepSeek 兼容服务单独配置协议、端点和 Key。

每个渠道的 Key 保存在本机 `.env` 中，UI 与日志只显示掩码。当前渠道和最后一个渠道不可删除。监听器运行时修改或切换当前渠道，会安全停止旧进程并按新配置重启。

## 界面与语音

桌面控制台使用 Aurora Obsidian 主题。状态胶囊显示监听、转写、执行和等待；关闭主窗口时进入托盘，继续监听；托盘或电源按钮退出时才结束整个进程树。

常用控制：

| 操作 | 作用 |
|---|---|
| `Ctrl+Alt+Shift+F9` | 开始或结束会话 |
| 按住 `F8` | 按住说话，松开转写 |
| 连按两次 `Esc` | 立即停止当前任务 |
| `Ctrl+Alt+Shift+Enter` | 确认不可逆步骤 |
| `Ctrl+C` | 退出并释放按住的键 |
| 屏幕顶部停止按钮 | 停止当前任务并保留标注 |

持续监听不需要按键。当前渠道负责操作模型；DeepSeek ASR 转写渠道独立配置。ChatGPT 订阅不能替代语音转写 Key。

## UIA 元素表

模型除了收到截图，还会收到一份编号的 UI Automation 元素表：

- `click_element`、`focus_element`、`type_element` 用 `#N` 定位控件。
- 每次执行前重新读取同属一个前台进程的元素，匹配角色、可识别文本、automation id 和矩形；目标过期会被拒绝。
- 密码字段只保留 `secure` 角色和矩形，不读取名称、值、对话框文本或子树；`type_element` 无条件拒绝密码字段。
- 无 UIA pattern 的点击可使用复验后的矩形中心，输入可聚焦后再发送真实键鼠事件。

## 配置要点

首次运行 `auralis check` 会生成 `settings.toml`。桌面端已把常用项图形化；命令行常用配置如下：

| 配置 | 作用 |
|---|---|
| `[model] provider` | `openai`、`deepseek` 或自定义渠道 |
| `[model] film` | 开启约 20 秒内存画面回放与 `watch` |
| `[model] instant` | 启用精确整句快捷指令的本地直达路径 |
| `[provider.deepseek] twice` | DeepSeek 双发竞速；开启后费用约为单请求两倍 |
| `[provider.deepseek] plain_after_ms` | 双发无输出后追加无推理回退的延迟；`0` 关闭 |
| `[session] go_on_s` | 用户接管后停手多久自动恢复；`0` 等待下一次语音 |
| `[session] ask_first` | 发送、删除、支付等不可逆步骤前请求确认 |
| `[budget] daily_usd` / `[budget] total_usd` | 估算费用上限 |

Key 永远不要写进 `settings.toml`。请使用 `.env` 或 Windows 用户环境变量。

## 架构

```mermaid
flowchart LR
  mic[麦克风] --> listener[持续监听<br/>DeepSeek ASR]
  mic --> ptt[按住说话]
  mic --> live[OpenAI Live]
  kb[终端输入] --> agent
  listener -->|文本| agent
  ptt -->|文本| agent
  screen[DXGI 桌面复制] --> frames[FrameStore]
  frames --> agent[agent 状态机]
  agent <-->|截图 / 流式工具调用| api[OpenAI / DeepSeek / 自定义渠道]
  agent --> executor[执行器]
  executor --> input[SendInput]
  frames --> executor
  uia[UI Automation] --> agent
  uia --> executor
  agent --> overlay[标注与叠加层]
```

- **编排**：`src/agent.rs` 负责请求时序、上下文、确认和停止。
- **视觉**：`src/capture.rs` 与 `src/frame.rs` 负责捕获、变化判断和坐标映射。
- **模型**：`src/vision.rs` 与 `src/conversation.rs` 负责请求、流式解析和上下文。
- **元素表**：`src/uia.rs` 与 `src/uia_win.rs` 负责隐私裁剪和目标复验。
- **执行**：`src/executor.rs` 与 `src/input.rs` 负责安全检查和输入。
- **桌面端**：`desktop/` 使用 Tauri 2 管理状态、渠道、日志和进程清理。

## 安全

- 不加 `--execute` 时不会发送任何鼠标或键盘输入。
- 用户点击、滚动或按键都会暂停任务，释放按住的键；停手达到 `go_on_s` 后才可恢复。
- 每次输入前仍检查前台窗口、显示器、截图漂移、元素属性和用户接管状态。
- 确认、停止、按键释放、滚动循环保护和费用上限不能被双发竞速或无推理回退绕过。
- UIA 读取只针对当前前台窗口所属进程，只读；密码字段不做语义暴露。
- 提示注入仍可能发生，不要在不可信页面上无人值守执行。

## 隐私

Auralis 没有项目服务器，也没有遥测。数据直接进入你选择的服务商：

- 每一步发送一块当前显示器的截图和对话文本。
- UIA 元素表与截图一起发送，密码字段只保留角色和矩形。
- 持续监听语音进入 DeepSeek ASR，识别文本进入本机智能体。
- 回放历史只在内存中保留约 20 秒，不写磁盘。
- 本地日志默认记录长度而非内容；仅在 `[log] text = true` 时记录文本。

## 限制

- 只提供 Windows x64 安装包；x86 不支持，ARM64 未测试。
- 安装包未做 Authenticode 签名，首启动可能出现 SmartScreen。
- 模型一次看一块显示器，可切换显示器。
- 受保护内容、部分密码管理器和 DRM 视频在截图中可能是黑色。
- UAC 弹窗和锁屏不能被自动化。
- 成本数据按公开价格估算，不是账单。

## 开发

```powershell
cargo test -- --test-threads=1
```

测试完全离线；`src/sim.rs` 用静态图片和规则替代真实桌面。发布前生成依赖说明：

```powershell
python tools\third_party.py THIRD-PARTY-LICENSES.txt
```

桌面安装包可用发布脚本构建：

```powershell
.\tools\build_desktop_release.ps1
```

## 许可证

[MIT](LICENSE)。`src/uia.rs` 与 `src/uia_win.rs` 中的 UI Automation 适配借鉴了 [Freefall](https://github.com/walidboulanouar/freefall)；网络代理、画面回放、`watch`、低延迟竞速和接管恢复借鉴了 [SayHand](https://github.com/Lenfaa/sayhand)。相应 MIT 许可说明保留在 `LICENSE-FREEFALL.txt`、`LICENSE-SAYHAND.txt` 和 `docs/` 下。Auralis 与 OpenAI、DeepSeek 无隶属关系。
