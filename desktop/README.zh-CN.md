# Auralis 桌面控制台

Auralis Desktop 把持续监听、语音设置、状态观察和进程治理收进一个 Tauri 2 应用。你不再需要分别打开 Python 监听器、Rust 引擎和日志窗口；主窗口关闭后会收进系统托盘，托盘里的“退出”才结束麦克风和引擎。

## 界面

主界面保持 Aurora Obsidian 语言：深夜蓝底、极光青呼吸、香槟金执行态。左侧是状态、设置、日志；中央是状态核心球、最后一句转写、ASR 与端到端耗时、麦克风噪声底、PID 和事件轨迹。

## 桌面行为

- **持续监听**：启动后直接说话，自然停顿后提交，不再依赖按住 F8。
- **自动启动**：可在设置里让 Auralis 启动后自动进入监听。
- **登录自启**：写入当前用户的 Windows 登录项，登录后窗口收进托盘。
- **关闭到托盘**：默认开启；关闭主窗口不会停止监听。
- **安全退出**：托盘退出、右上角电源按钮或未开启托盘驻留时的窗口关闭，都会先停止监听器。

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

DeepSeek Key 只写入本地 runtime 的 `.env`，不会出现在状态、日志或前端。桌面只展示遮罩尾部；测试连接只把 Key 用在本机到 DeepSeek 的请求中。

应用 manifest 保留 `requireAdministrator`，因此安装包启动后仍会请求 UAC。这是为了能操作以管理员身份运行的窗口；拒绝授权时应用不会进入监听。
