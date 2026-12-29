# Auralis v0.2.3

本版集中修复重新安装后的渠道配置、ChatGPT / OpenAI API 授权切换，以及滚动页面后无法拖动窗口的问题。

## 下载与安装

1. 下载 `Auralis-Setup-0.2.3-x64.exe` 和 `SHA256SUMS.txt`。
2. 可选：在 PowerShell 中核对安装包 SHA-256：

   ```powershell
   Get-FileHash .\Auralis-Setup-0.2.3-x64.exe -Algorithm SHA256
   ```

3. 双击安装包，允许管理员权限，并选择安装位置。安装器默认进行所有用户安装，同时创建开始菜单和桌面快捷方式。
4. 启动 Auralis 后，在 **渠道** 页选择或管理操作模型渠道，在 **设置** 页管理 DeepSeek ASR 转写 Key。

## 本版主要更新

- **修复“设置文件格式不正确”**：兼容带 UTF-8 BOM 的旧版 `settings.json`，保留旧的模型、语音阈值和自动监听设置，并在首次保存时迁移为规范 JSON。
- **ChatGPT 订阅授权并切换**：未登录时点击渠道会直接打开浏览器授权，等待授权期间有明确状态和取消按钮；软件验证本地加密凭据确实包含可用的订阅授权后自动切换。取消、拒绝或未完成授权时不会改动当前渠道，也不会停止正在运行的监听器。
- **OpenAI API 配置并切换**：缺少 API Key 时点击切换会直接打开凭据表单和官方 Key 页面，保存后自动切换并在需要时安全重启监听器；OpenAI API 使用独立 Key，不冒充 ChatGPT 订阅授权。
- **切换前完整性保护**：后端在切换前验证模型凭据与持续监听所需的 DeepSeek ASR Key，只有确认新配置可以启动才会修改当前渠道或停止旧监听器。
- **修复窗口拖动**：标题栏固定在顶部，滚动只发生在内容区域；标题栏空白与标题文字区域均可拖动原生窗口。
- **明确本地凭据边界**：安装包与 GitHub 仓库不包含你的 `.env`、API Key、桌面设置或 ChatGPT 登录文件。重装后自动监听是因为升级与重装会保留本机 `%LOCALAPPDATA%\Auralis` 和 `%APPDATA%\com.auralis.desktop` 中的旧配置。

## 系统要求与说明

- Windows 10（2004 或更新版本）或 Windows 11，x64。
- 需要能访问 GitHub 和所选模型服务商的网络连接；Microsoft Edge WebView2 Runtime 由安装器按 Tauri 默认策略处理。
- ChatGPT 订阅只覆盖操作模型请求；持续免按键监听仍需要独立的 DeepSeek ASR Key。
- OpenAI API 与 ChatGPT 订阅是两套计费和认证方式。OpenAI API 需要从 OpenAI Platform 获取 API Key，不能复用 ChatGPT 订阅登录。
- 当前安装包未做 Authenticode 代码签名，Windows SmartScreen 可能显示“Windows 已保护你的电脑”。请先核对上方的 SHA-256，再通过“更多信息 → 仍要运行”继续安装。
- 卸载可使用 Windows“已安装的应用”或安装目录中的 `uninstall.exe`；升级和卸载不会主动删除本机的 API Key、设置与任务日志。

源码、许可证和问题反馈：[GitHub 仓库](https://github.com/DevYangJC/Auralis)
