# 聆曜 Auralis · 持续监听实操指南

[返回中文 README](README.zh-CN.md) · [English README](README.md)

持续监听模式让 Auralis 在 Windows 上免按键工作：麦克风在本地持续采集，检测到讲话并停顿约 0.9 秒后，将语音片段发送给 DeepSeek ASR；识别文字通过标准输入交给 `auralis.exe run --start --execute`，进入实操模式并驱动鼠标与键盘。

这一流程只使用 DeepSeek，不需要 OpenAI key。联网会产生 DeepSeek 转写与模型调用费用。

> [!IMPORTANT]
> 持续监听默认以管理员权限启动并启用 `--execute`。语音指令会实际控制鼠标和键盘，因此请先阅读 [README 中的安全说明](README.zh-CN.md#安全)，在重要任务前保存工作。

## 准备

1. 在仓库根目录准备监听依赖：

   需要 Python 3.10–3.12。当前监听器使用标准库 `audioop`，该模块已在 Python 3.13 中移除。

   ```powershell
   python -m venv .venv-listen
   .\.venv-listen\Scripts\python.exe -m pip install -r tools\requirements-listen.txt
   ```

2. 把编译好的 `auralis.exe` 放到：

   ```text
   runtime\auralis-0.2.0-windows-x64\auralis.exe
   ```

3. 生成本机配置，并在 `runtime\auralis-0.2.0-windows-x64\settings.toml` 的 `[model]` 下设置 `provider = "deepseek"`：

   ```powershell
   .\runtime\auralis-0.2.0-windows-x64\auralis.exe check
   ```

4. 在同一个运行目录放置 `.env`，写入 DeepSeek Key：

   ```dotenv
   DEEPSEEK_API_KEY=your-key-here
   ```

   `.env` 已被 `.gitignore` 忽略，请勿提交、截图或分享。`start-auralis.cmd` 会直接沿用该目录的 `settings.toml`。

## 启动

双击仓库根目录的 **`start-auralis.cmd`**。脚本会检测当前权限；若不是管理员，会通过 Windows UAC 请求提权，请在弹窗中点击“是”。随后脚本启动 `tools\continuous_listen.py`。

启动日志出现以下内容即表示进入实操监听：

```text
LISTENING: <麦克风名称>, <采样率> Hz; execute mode
Speak normally; pause 0.9 seconds to submit. Say 停止监听 to exit.
```

程序以管理员身份运行时，才能操作同样以管理员身份运行的窗口。普通麦克风采集与模型调用同样需要可用的网络和有效的 DeepSeek Key。

## 处理流程

| 阶段 | 行为 |
|---|---|
| **本地采集** | 以 30 ms 为块持续读取麦克风 PCM，不写入音频文件 |
| **语音检测** | 默认按 RMS 阈值 400 判断说话，并保留最多 300 ms 前置音频 |
| **自动分句** | 静音达到约 900 ms，或单段达到 20 秒时结束当前片段；有效语音至少 8 个块 |
| **排队转写** | 最多排队 3 段；队列满时记录日志并跳过新片段，避免延迟无限累积 |
| **DeepSeek ASR** | 将单声道 PCM WAV 发送到 DeepSeek ASR，空结果会忽略并继续监听 |
| **送入 Auralis** | 非空识别文字以 UTF-8 写入子进程标准输入；Auralis 以 `--start --execute` 持续运行 |
| **异常退出** | 子进程 `auralis.exe` 退出时，监听器记录错误并关闭麦克风，避免无声重试 |

此模式没有唤醒词。当前环境里任何被音量检测捕获并成功转写的讲话，都可能被当作桌面指令；它更适合安静、可控的环境。

## 停止

任选一种安全方式：

1. 双击仓库根目录的 **`stop-auralis.cmd`**。脚本会在运行目录创建 `continuous.stop` 信号，监听器关闭麦克风并终止 Auralis。
2. 说“停止监听”“关闭监听”或“退出监听”。此方式依赖 DeepSeek 转写成功。
3. 若监听控制台仍可见，按 `Ctrl+C`。

`Esc` 等会话快捷键只控制 Auralis 当前任务，不会关闭持续监听的麦克风；请使用上述停止方式。

## 前台切换与重试保护

实操期间，窗口启动动画、通知或桌面切换会短暂改变前台窗口。Auralis 对此做了以下保护：

- 新前台窗口需要连续稳定 500 ms，才被视为真实切换并替换旧截图请求。
- 连续失效按 250 ms、500 ms、1 s、2 s、4 s 指数退避，避免对持续变化的窗口形成请求风暴。
- 已经收到模型输出的旧请求继续完成，不阻塞新的语音指令。
- 画面等待事件携带唯一序号；过期事件无法在新请求完成或任务结束后再次触发请求。
- 执行每一步前仍保留原始前台窗口、显示器和目标区域检查，防止旧截图误操作新窗口。
- 执行器因前台窗口变化拒绝动作时同样进入退避，避免另一条路径形成重试循环。

这些保护显著降低了反复取消、重发请求的概率，但不会消除 Windows 桌面自动化本身的风险。

## 日志与文件

运行目录位于 `runtime\auralis-0.2.0-windows-x64\`：

| 文件 | 内容 |
|---|---|
| `continuous.listener.log` | 启动状态、语音片段长度、转写状态、麦克风健康与停止信息 |
| `continuous.agent.log` | Auralis 子进程输出；沿用项目日志行为，可能包含识别文本 |
| `continuous.lock` | 单实例锁，防止同时启动两个监听器 |
| `continuous.stop` | 停止信号，启动新会话时会移除 |
| `logs\run-*.jsonl` | Auralis 的本地运行日志，用于排查请求与动作过程 |

监听日志只记录识别文字长度，但智能体日志和运行日志在开启文本记录时可能包含语音内容。共享日志前请检查并脱敏。音频仅在内存中排队，不写入磁盘；每次转写仍会发送给 DeepSeek。

## 常见问题

**双击后没有开始监听**

确认 UAC 已同意提权，并检查 `.venv-listen\Scripts\python.exe` 是否存在。若依赖缺失，重新执行 `pip install -r tools\requirements-listen.txt`。

**提示已有监听器在运行**

`continuous.lock` 表明另一个进程正持有单实例锁。先双击 `stop-auralis.cmd`，等待日志出现 `STOPPED: microphone closed` 后再启动。

**提示 `auralis exited`**

打开 `continuous.agent.log` 查看最后错误，并确认 `auralis.exe` 位于运行目录、`settings.toml` 中的 DeepSeek 配置有效。修复后再重新启动。

**没有识别出语音**

在 `tools\continuous_listen.py` 中调整 `Segmenter`：默认 `threshold = 400` 为 PCM RMS，调低更敏感；每块 30 ms，默认静音 30 块（约 900 ms）后分句。环境噪音较高时则可以提高阈值。

**权限或系统窗口无法操作**

只有监听器与 Auralis 都以管理员身份运行时，才能控制高权限窗口。UAC 安全桌面和锁屏界面始终无法自动操作。

**如何停止持续运行**

监听器不会自行重启已退出的 Auralis，也不会在停止信号后重新开麦。请使用 `stop-auralis.cmd` 或语音停止词结束本次会话；需要再次使用时重新运行 `start-auralis.cmd`。
