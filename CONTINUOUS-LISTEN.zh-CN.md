# 聆曜 Auralis · 持续监听实操指南

[返回中文 README](README.zh-CN.md) · [English README](README.md)

持续监听模式让 Auralis 在 Windows 上免按键工作：麦克风在本地持续采集，检测到讲话并停顿约 0.6 秒后，将语音片段发送给 DeepSeek ASR；识别文字通过标准输入交给 `auralis.exe run --start --execute`，进入实操模式并驱动鼠标与键盘。

持续监听中的语音识别固定使用 DeepSeek ASR，因此始终需要 `DEEPSEEK_API_KEY`。操作模型则可以在桌面控制台的 **渠道** 页面选择 DeepSeek API、OpenAI API、ChatGPT 订阅或自定义兼容渠道；不用桌面端独立运行时默认仍使用 DeepSeek。联网会产生对应转写与模型调用费用。

## 桌面端多渠道切换

从安装包启动 Auralis 后，打开左侧 **渠道** 页面：

1. 在 DeepSeek、OpenAI、ChatGPT 订阅模板中选择，或添加自定义 OpenAI / DeepSeek 兼容渠道。
2. 为 API Key 渠道填写 Key；OpenAI API 与 ChatGPT 订阅使用不同的认证方式，前者到 OpenAI Platform 获取独立 Key，后者在点击 **授权并切换** 后直接打开浏览器 OAuth，授权成功会自动切换。
3. 点击 **一键切换**（缺少凭据时显示 **配置并切换** 或 **授权并切换**）。只有新凭据就绪后才会切换；监听器运行期间，桌面端会自动安全停止并重启监听器，把新渠道写入本次会话配置。取消授权不会停止原渠道。
4. 在 **设置** 页单独填写 DeepSeek ASR Key。ChatGPT 订阅只覆盖模型请求，不包含持续监听需要的语音转写。

桌面端会把渠道配置写成 `desktop.engine.toml` 会话副本，不改写你的 `settings.toml`；Key 仍保存在本机 runtime 的 `.env` 中，界面与日志只显示掩码。以下独立运行步骤适合没有安装桌面端、直接使用仓库运行监听器的情况。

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
Speak normally; pause about 0.6 seconds to submit. Say 停止监听 to exit.
```

程序以管理员身份运行时，才能操作同样以管理员身份运行的窗口。普通麦克风采集与模型调用同样需要可用的网络和有效的 DeepSeek Key。

### 可调参数

`start-auralis.cmd` 使用下列默认值。需要微调时，可在具有管理员权限的 PowerShell 中直接运行监听器：

| 参数 | 默认值 | 作用 |
|---|---:|---|
| `--endpoint-ms` | `600` | 讲话结束后需要等待的静音时长，用于自动分句 |
| `--threshold` | `400` | PCM RMS 的基础/最低语音阈值；环境自适应只会在此基础上提高 |
| `--pre-roll-ms` | `300` | 起点前保留的音频，避免吞掉第一个音节 |
| `--steady-noise-ms` | `1800` | 连续稳定噪声持续多久后将其吸收并提高阈值 |
| `--workers` | `2` | 可并发执行的 ASR 请求数 |
| `--queue-size` | `3` | 排队、转写和等待按序交付的片段总数上限 |
| `--probe` | 关闭 | 只验证一次 DeepSeek ASR；结果写入监听日志 |
| `--benchmark` | 关闭 | 运行不联网、不需要 Key 的 30 秒合成分句基准 |

```powershell
.\.venv-listen\Scripts\python.exe -u tools\continuous_listen.py `
  --endpoint-ms 600 --threshold 400 --workers 2 --queue-size 3
```

离线验证分句与稳态噪声吸收：

```powershell
.\.venv-listen\Scripts\python.exe tools\continuous_listen.py --benchmark
```

## 处理流程

| 阶段 | 行为 |
|---|---|
| **本地采集** | 以 30 ms 为块持续读取麦克风 PCM，只在内存中排队，不写入音频文件 |
| **噪声自适应** | 从安静块缓慢估计房间噪声底，阈值默认不低于 400；噪声升高时相应提高，安静后逐步回落 |
| **语音检测与前置缓冲** | 保留最近约 300 ms 音频；有效语音至少达到 240 ms 才可能提交 |
| **稳态噪声吸收** | 持续约 1.8 秒、音量波动很小且没有间断的声音可能被当作稳态背景声丢弃，并提高阈值；带短暂停顿的讲话不会仅因累计达到 1.8 秒而触发该判断 |
| **自动分句** | 尾静音达到默认约 600 ms，或单段达到 20 秒上限时结束当前片段 |
| **并发排队与保序** | 最多 2 个 ASR 请求并行，未完成总数受 `--queue-size` 限制；结果严格按音频顺序交付，较新的请求即使先返回也必须等待较早片段 |
| **连接复用** | 每个 ASR worker 复用可保持的 HTTPS 连接；服务端关闭连接或发生断线时，丢弃旧连接、重新连接并最多重试一次，避免无限重试风暴 |
| **DeepSeek ASR** | 将单声道 PCM WAV 以 multipart 发送到 DeepSeek ASR；空结果会忽略并继续监听 |
| **送入 Auralis** | 非空识别文字以 UTF-8 写入子进程标准输入；Auralis 以 `--start --execute` 持续运行 |
| **停止保护** | 收到停止信号后取消未交付结果；关闭会等待已经开始的交付回调完成，关闭返回后不会再写入 Auralis 标准输入 |
| **异常退出** | 子进程 `auralis.exe` 退出时，监听器记录错误并关闭麦克风，避免无声重试 |

稳态检测是基于音量及其变化的启发式方法，无法可靠地区分所有人声与环境声：持续平稳的人声可能被丢弃，变化较大的风扇噪声可能被送去转写，较高的噪声阈值也可能掩盖较轻的人声。请在实际麦克风和环境中验证；如需减少误判，可以调整 `--steady-noise-ms`、`--threshold` 或改善声源距离。

此模式没有唤醒词。当前环境里任何被音量检测捕获并成功转写的讲话，都可能被当作桌面指令；它更适合安静、可控的环境。

### 分段与转写延迟说明

默认约 600 ms 的尾静音端点是可调的最低延迟；实际等待还取决于 30 ms 音频块的到达节奏，因此正常验收落在约 600–660 ms。缩短端点会更灵敏，也更容易把停顿或环境声切进片段；如无明确需要，建议保留默认值。

两个 ASR worker 只并发处理已经分句的不同片段，让后一段的联网转写不必等前一段结束；它们不会让同一段语音提前发送。DeepSeek 当前的 ASR 接口是整段请求、整段响应的非流式接口，因此没有默认开启“提前转写”或预测性并发提交。提前转写需要额外发送尚未说完的音频，可能产生重复请求和额外费用，只适合在明确评估模型支持与成本后单独启用。

操作模型侧也做了延迟优化。DeepSeek 协议渠道默认使用 `effort = "none"`、`twice = true` 和 `plain_after_ms = 4000`：每个带截图请求同时竞速两份，先到的有效回答生效；若四秒内仍无任何动作，则用同一张截图和 UIA 快照追加一次关闭推理的回退请求，且回退只能执行安全的鼠标键盘、UIA 元素动作、打开应用或非最终标注，不能结束任务、确认、等待、切换屏幕或修改任务状态。双副本会使模型请求费用约翻倍，回退触发时还会多一次请求；桌面端可在 **设置 → 执行策略与网络** 中调整推理强度、竞速开关和回退延迟，手动启动时也可在 `settings.toml` 中设置 `effort = "none"`、`twice = false` 和 `plain_after_ms = 0`。该策略只影响操作模型，不改变 DeepSeek ASR 的分段、转写或 Key 要求。

## 停止

任选一种安全方式：

1. 双击仓库根目录的 **`stop-auralis.cmd`**。脚本会在运行目录创建 `continuous.stop` 信号，监听器关闭麦克风、取消未交付任务并终止 Auralis。
2. 说“停止监听”“关闭监听”或“退出监听”。此方式依赖 DeepSeek 转写成功；确认停止词后不会再把该文本作为应用指令写入 Auralis。
3. 若监听控制台仍可见，按 `Ctrl+C`。

`Esc` 等会话快捷键只控制 Auralis 当前任务，不会关闭持续监听的麦克风；请使用上述停止方式。停止过程中已经在网络层等待的线程设为后台线程，关闭流程不会等待完整的 40 秒 ASR 超时；任何迟到的成功或失败结果都不会继续交付。如果某次交付已经开始，关闭会先等待它结束再终止子进程，确保关闭完成后没有迟到写入。

## 前台切换与重试保护

实操期间，窗口启动动画、通知或桌面切换会短暂改变前台窗口。Auralis 对此做了以下保护：

- 新前台窗口需要连续稳定 500 ms，才被视为真实切换并替换旧截图请求。
- 连续失效按 250 ms、500 ms、1 s、2 s、4 s 指数退避，避免对持续变化的窗口形成请求风暴。
- 已经收到模型输出的旧请求继续完成，不阻塞新的语音指令。
- 画面等待事件携带唯一序号；过期事件无法在新请求完成或任务结束后再次触发请求。
- 执行每一步前仍保留原始前台窗口、显示器和目标区域检查，防止旧截图误操作新窗口。
- UI Automation 元素目标（`click_element`、`focus_element`、`type_element`）在执行前重新定位：role、可识别文本、automation id 或坐标框与元素表不符即拒绝该步。元素表按编号（`#N`）提供稳定的语义目标，只是坐标动作之外的新增选项；密码字段仅列出角色与坐标框，`type_element` 会直接拒绝它。
- 执行器因前台窗口变化拒绝动作时同样进入退避，避免另一条路径形成重试循环。

这些保护显著降低了反复取消、重发请求的概率，但不会消除 Windows 桌面自动化本身的风险。

## 日志与文件

运行目录位于 `runtime\auralis-0.2.0-windows-x64\`：

| 文件 | 内容 |
|---|---|
| `continuous.listener.log` | 启动状态、分段耗时、噪声阈值、队列深度、ASR 耗时、交付延迟和停止信息 |
| `continuous.agent.log` | Auralis 子进程输出；沿用项目日志行为，可能包含识别文本 |
| `continuous.lock` | 单实例锁，防止同时启动两个监听器 |
| `continuous.stop` | 停止信号，启动新会话时会移除 |
| `logs\run-*.jsonl` | Auralis 的本地运行日志，用于排查请求与动作过程 |

监听日志只记录音频时长、有效语音时长、文本长度、队列深度、原因、序号及各项毫秒耗时，不记录原始 PCM、转写正文或 DeepSeek API Key。典型字段包括：

- `speech_end_to_segment_ms`：最后有效语音到自动分句的等待，默认约 600 ms。
- `capture_to_segment_ms`：从前置缓冲起点到分句完成的时长。
- `queue_wait_ms`：片段进入队列后等待 worker 的时间。
- `asr_ms`：单次 ASR 请求耗时。
- `delivery_delay_ms`：ASR 完成后等待前序结果及交付排队的时间。
- `total_ms`：从分句结束到尝试交付 Auralis 的总耗时。
- `queue_depth`、`reason`、`threshold`、`noise_floor`：队列、分句原因与自适应噪声状态。

智能体日志和运行日志在开启文本记录时仍可能包含识别文本或执行内容。共享日志前请检查并脱敏。音频仅在内存中排队，不写入磁盘；每次完整片段转写仍会发送给 DeepSeek。

## 常见问题

**双击后没有开始监听**

确认 UAC 已同意提权，并检查 `.venv-listen\Scripts\python.exe` 是否存在。若依赖缺失，重新执行 `pip install -r tools\requirements-listen.txt`。

**提示已有监听器在运行**

`continuous.lock` 表明另一个进程正持有单实例锁。先双击 `stop-auralis.cmd`，等待日志出现 `STOPPED: microphone closed` 后再启动。

**提示 `auralis exited`**

打开 `continuous.agent.log` 查看最后错误，并确认 `auralis.exe` 位于运行目录、`settings.toml` 中的 DeepSeek 配置有效。修复后再重新启动。

**没有识别出语音**

优先检查麦克风输入设备与健康日志中的 `peak_rms`、`threshold` 和 `noise_floor`。`--threshold` 是基础/最低阈值，默认 400；调低会提高灵敏度，环境较吵时可以调高。稳态噪声吸收会自动抬高阈值，安静后又会缓慢回落，通常不需要手动改代码或固定一个很高的阈值。

**风扇声持续时为什么不说出片段**

连续约 1.8 秒、幅度稳定的低波动声音可能被当作稳态环境声吸收并丢弃。日志会显示 `Steady noise absorbed` 及新的 `threshold`。声音需明显高于当前噪声阈值才可能被识别；这是启发式检测，并不能保证区分全部人声和风扇声。若讲话被误判，可适当增大 `--steady-noise-ms` 并结合 `peak_rms` 调整 `--threshold`。

**语音结束很久才提交**

检查启动参数是否覆盖了 `--endpoint-ms`；默认值为 600 ms，日志中的 `speech_end_to_segment_ms` 可直接验证实际等待。还要确认 ASR 与 Auralis 的模型调用没有网络或服务端延迟；`asr_ms`、`delivery_delay_ms` 和 `total_ms` 可用于区分分句与下游耗时。

**会不会自动产生多份付费转写**

监听器默认只对完整分句提交一次 ASR。稳态噪声和不足 240 ms 的短声不会提交；两个 worker 只并发处理不同片段。没有默认开启预测性提前转写。DeepSeek 的 ASR 与模型调用本身仍按实际请求计费。

**权限或系统窗口无法操作**

只有监听器与 Auralis 都以管理员身份运行时，才能控制高权限窗口。UAC 安全桌面和锁屏界面始终无法自动操作。

**如何停止持续运行**

监听器不会自行重启已退出的 Auralis，也不会在停止信号后重新开麦。请使用 `stop-auralis.cmd` 或语音停止词结束本次会话；需要再次使用时重新运行 `start-auralis.cmd`。
