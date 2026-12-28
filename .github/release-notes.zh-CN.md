# Auralis v0.2.1

Auralis 桌面端现已提供 Windows x64 一键安装包。安装后即可在桌面控制台中管理 DeepSeek 持续监听、语音设置、日志与进程，无需手动启动三个进程。

## 下载与安装

1. 下载 `Auralis-Setup-0.2.1-x64.exe` 和 `SHA256SUMS.txt`。
2. 可选：在 PowerShell 中核对安装包 SHA-256：

   ```powershell
   Get-FileHash .\Auralis-Setup-0.2.1-x64.exe -Algorithm SHA256
   ```

3. 双击安装包，允许管理员权限，并选择安装位置。安装器默认进行所有用户安装，同时创建开始菜单和桌面快捷方式。
4. 首次启动 Auralis 时 Windows 会请求管理员权限；这是桌面实操所需的权限。随后在界面中填写 DeepSeek API Key 并开始监听。

## 本版主要更新

- 桌面控制台：一个窗口管理持续监听、状态、设置和日志，托盘可安全停止与退出。
- UI Automation 元素表：在截图之外提供经过隐私裁剪的可操作语义目标，并在执行前复验。
- 长任务上下文保持：DeepSeek 上下文预算提升到 64K，超长任务优先压缩旧截图并保留文字、工具调用与结果。
- 滚动循环防护：检测反复上下滚动或画面停滞，警告后暂停任务，避免在页面里无限重试。
- 显示缩放修复：窗口跨 DPI 变化时继续使用有效 GDI 表面，降低桌面端崩溃风险。

## 系统要求与说明

- Windows 10（2004 或更新版本）或 Windows 11，x64。
- 需要能访问 GitHub 和所选模型服务商的网络连接；Microsoft Edge WebView2 Runtime 由安装器按 Tauri 默认策略处理。
- 当前安装包未做 Authenticode 代码签名，Windows SmartScreen 可能显示“Windows 已保护你的电脑”。请先核对上方的 SHA-256，再通过“更多信息 → 仍要运行”继续安装。
- 卸载请使用 Windows“已安装的应用”或安装目录中的 `uninstall.exe`。升级和卸载不会删除用户保存在本地的 API Key、配置与任务日志。

源码、许可证和问题反馈：[GitHub 仓库](https://github.com/DevYangJC/Auralis)
