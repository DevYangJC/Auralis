# Auralis v0.2.2

Auralis 桌面端现已支持多渠道模型管理与一键切换。安装后可在同一个桌面控制台中管理模型渠道、DeepSeek 持续监听、语音设置、日志与进程，无需手动启动三个进程。

## 下载与安装

1. 下载 `Auralis-Setup-0.2.2-x64.exe` 和 `SHA256SUMS.txt`。
2. 可选：在 PowerShell 中核对安装包 SHA-256：

   ```powershell
   Get-FileHash .\Auralis-Setup-0.2.2-x64.exe -Algorithm SHA256
   ```

3. 双击安装包，允许管理员权限，并选择安装位置。安装器默认进行所有用户安装，同时创建开始菜单和桌面快捷方式。
4. 首次启动 Auralis 时 Windows 会请求管理员权限；这是桌面实操所需的权限。随后在 **渠道** 页选择或添加操作模型渠道，在 **设置** 页填写 DeepSeek ASR Key 并开始监听。

## 本版主要更新

- **多渠道管理**：内置 DeepSeek API、OpenAI API、ChatGPT 订阅，并支持添加自定义 OpenAI / DeepSeek 兼容渠道；可编辑、测试、删除并独立保存各渠道 Key。
- **一键切换**：渠道卡片提供一键切换；监听器运行中保存当前渠道或切换渠道会自动安全重启并应用配置。
- **语音与操作分离**：明确区分操作模型渠道与 DeepSeek ASR 转写 Key；ChatGPT 订阅不包含语音转写。
- **凭据保护**：界面与日志仅显示掩码 Key，各渠道使用独立环境变量；ChatGPT 订阅被限制在官方接口并使用本地加密登录凭据。
- **延续已有能力**：保留 UI Automation 元素表、长任务上下文、滚动循环防护、显示缩放修复与桌面托盘生命周期管理。

## 系统要求与说明

- Windows 10（2004 或更新版本）或 Windows 11，x64。
- 需要能访问 GitHub 和所选模型服务商的网络连接；Microsoft Edge WebView2 Runtime 由安装器按 Tauri 默认策略处理。
- 当前安装包未做 Authenticode 代码签名，Windows SmartScreen 可能显示“Windows 已保护你的电脑”。请先核对上方的 SHA-256，再通过“更多信息 → 仍要运行”继续安装。
- 卸载请使用 Windows“已安装的应用”或安装目录中的 `uninstall.exe`。升级和卸载不会删除用户保存在本地的 API Key、配置与任务日志。

源码、许可证和问题反馈：[GitHub 仓库](https://github.com/DevYangJC/Auralis)
