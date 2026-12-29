# Auralis 桌面控制台

Auralis Desktop 把多渠道模型管理、持续监听、语音设置、状态观察和进程治理收进一个 Tauri 2 应用。你不再需要分别打开 Python 监听器、Rust 引擎和日志窗口；主窗口关闭后会收进系统托盘，托盘里的“退出”才结束麦克风和引擎。

## 下载与安装

从 [GitHub Releases](https://github.com/DevYangJC/Auralis/releases) 下载 `Auralis-Setup-0.3.1-x64.exe` 和 `SHA256SUMS.txt`，在 PowerShell 中核对 SHA-256 后运行安装器：

```powershell
Get-FileHash .\Auralis-Setup-0.3.1-x64.exe -Algorithm SHA256
```

安装器要求管理员权限，默认按“所有用户”安装，并可选择目标目录。它自带 Rust 引擎、Python 3.12 监听运行时、WebView2 安装策略以及桌面和开始菜单快捷方式。首次启动应用时 Windows 还会请求 UAC。当前安装包未做 Authenticode 代码签名，SmartScreen 提示时请先核对哈希，再选择“更多信息 → 仍要运行”。

可从 Windows“已安装的应用”或安装目录中的 `uninstall.exe` 卸载。升级和卸载只处理程序文件，`%LOCALAPPDATA%\Auralis` 中的密钥、配置与日志以及 `%APPDATA%\com.auralis.desktop` 中的界面设置会保留。

## 界面

主界面保持 Aurora Obsidian 语言：深夜蓝底、极光青呼吸、香槟金执行态。左侧是状态、渠道、设置与日志；中央是状态核心球、最后一句转写、ASR 与端到端耗时、麦克风噪声底、PID 和事件轨迹。

## 模型渠道

**渠道** 页面负责操作模型的路由，不只是一个 Key 输入框：

- 内置 DeepSeek API、OpenAI API 和 ChatGPT 订阅模板，默认提供可编辑的模型 ID；
- 可添加任意 OpenAI 兼容或 DeepSeek 兼容渠道，独立设置名称、模型、接口地址和 API Key；
- 每个渠道可单独测试连接；卡片会显示掩码凭据、模型、接口主机和就绪状态；
- 点击 **一键切换** 设为当前渠道。监听器正在运行时，保存当前渠道或切换渠道会先安全停止旧进程，再按新配置重启一次；
- 当前渠道与最后一个渠道受保护，不能误删；删除其他渠道时只移除它独占的本地 Key。

未授权的 ChatGPT 订阅渠道点击 **授权并切换** 后，会直接打开浏览器授权；桌面端验证加密会话确实包含可用的订阅授权后，自动保存并切换渠道。等待期间可以取消，原渠道与监听器保持不变。OpenAI API 使用独立的 Platform API Key，点击 **配置并切换** 会打开 Key 表单与官方控制台，保存后自动切换。

ChatGPT 订阅凭据保存在 `%USERPROFILE%\.auralis\chatgpt.dat`，由 Windows DPAPI 保护。订阅只用于模型请求；桌面端持续语音仍需要独立的 DeepSeek ASR Key，并在 **设置 → 语音转写** 中管理。

## 桌面行为

- **持续监听**：启动后直接说话，自然停顿后提交，不再依赖按住 F8。
- **渠道切换**：当前操作模型与语音转写分开配置；运行中切换或修改当前渠道会自动安全重启监听器。
- **自动启动**：可在设置里让 Auralis 启动后自动进入监听。
- **登录自启**：写入当前用户的 Windows 登录项，登录后窗口收进托盘。
- **关闭到托盘**：默认开启；关闭主窗口不会停止监听。
- **固定标题栏**：标题栏固定在窗口上方，向下滚动内容后仍可拖动空白区或标题文字移动窗口。
- **安全退出**：托盘退出、右上角电源按钮或未开启托盘驻留时的窗口关闭，都会先停止监听器。

## 执行策略与网络

**设置 → 执行策略与网络** 集中提供运行参数，不必手动编辑 TOML：

- **网络代理**：跟随 Windows 系统代理、完全直连或填写自定义 HTTP 代理。操作模型 HTTP/WebSocket、ChatGPT 授权和实时对话共用该路由；DeepSeek ASR 转写保持独立连接。
- **接管后自动恢复**：用户停手后等待多久自动继续；设为 `0` 时等待下一次语音。同一任务反复被接管时，实际等待会指数退避。
- **内存画面回放**：开启后仅在内存保留约 20 秒画面变化供 `watch` 查看，上限 96 MB，不写磁盘。
- **DeepSeek 推理强度**：提供关闭、低、高、最大四档，默认关闭以缩短延迟；该值仅影响 DeepSeek 协议渠道的常规请求，无推理回退始终关闭推理。
- **DeepSeek 极速竞速**：开启后每张常规截图同时发送两份请求，首个安全动作生效；模型请求费用约增加一倍。
- **无推理回退延迟**：填 `500–60000` 毫秒，超时后追加一次关闭推理的安全回退；填 `0` 可关闭。

监听器正在运行时，修改这些运行参数并保存会先安全停止旧进程，再按新配置重启一次。界面备注的“新会话”指生成的 `desktop.engine.toml` 副本；本机的 `.env`、密钥与其他渠道配置继续保留。

## 开发

仓库根目录需要一个可用的监听器虚拟环境：

```powershell
python -m venv .venv-listen
.\.venv-listen\Scripts\python.exe -m pip install -r tools\requirements-listen.txt
pnpm install
pnpm desktop:dev
```

开发模式优先使用仓库根目录的 `.venv-listen` 和现有 `runtime\auralis-0.2.0-windows-x64`。如果本地没有运行时，需要先执行 `pnpm stage:runtime`。

## 构建安装包

在干净仓库中请使用发布脚本；它会构建根引擎、生成第三方许可证、按白名单组装不含本地密钥和日志的运行时、准备固定版本的嵌入式 Python，再调用 Tauri NSIS：

```powershell
.\tools\build_desktop_release.ps1
```

发布文件输出到 `runtime\release\Auralis-Setup-<版本>-x64.exe` 与 `SHA256SUMS.txt`。推送 `v<版本>` 标签后，`.github/workflows/release.yml` 会在 Windows Runner 上完成相同构建并发布到 GitHub Releases。

已预先准备 `runtime` 时也可以直接运行：

```powershell
pnpm desktop:build
```

命令会清空并重新 staging 受控运行时资源，用固定 SHA-256 组装 Python 3.12.10、`sounddevice`、`cffi` 和 `pycparser`，然后交给 Tauri 打包。产物在 `desktop\src-tauri\target\release\bundle\nsis` 下。

桌面端将用户数据放在：

- 运行时与引擎副本：`%LOCALAPPDATA%\Auralis\runtime`
- 监听器 `.env` 与日志：上述 runtime 目录
- 桌面设置：`%APPDATA%\com.auralis.desktop\settings.json`

升级时只覆盖随产品分发的引擎、默认配置和文档；本地的 `.env`、`settings.toml`、提示词和日志不会被替换或删除。

## 生命周期与安全

桌面控制台使用 Windows Job Object 启动监听器，`KILL_ON_JOB_CLOSE` 保证 Python 监听器、`auralis.exe` 及其子孙进程在停止或退出时一起结束。每次启动都带会话代次；旧状态或旧 PID 不能把上一轮展示成仍在聆听。

所有 API Key 只写入本地 runtime 的 `.env`，不会出现在状态、日志或前端；内置渠道使用 `DEEPSEEK_API_KEY`、`OPENAI_API_KEY`，自定义渠道使用独立变量，修改或删除一个渠道不会覆盖其他渠道的 Key。桌面只展示遮罩尾部；测试连接只把对应 Key 发往该渠道配置的接口。接口地址会拒绝用户名、密码、查询参数与片段，ChatGPT 订阅被限制在 OpenAI 官方接口。

应用 manifest 保留 `requireAdministrator`，因此安装包启动后仍会请求 UAC。这是为了能操作以管理员身份运行的窗口；拒绝授权时应用不会进入监听。
