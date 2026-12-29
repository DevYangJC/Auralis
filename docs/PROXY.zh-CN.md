# 网络代理

Auralis 的模型 HTTP 请求、ChatGPT 登录与 WebSocket 对话、持续监听 WebSocket 共用同一套代理规则。默认跟随 Windows“Internet 选项”中的系统代理，不需要额外启动环境变量。

在 `settings.toml` 顶部的 `[app]` 中配置：

```toml
[app]
# 留空：跟随 Windows 系统代理
# none：始终直连
# 或填写 HTTP 代理地址，例如 127.0.0.1:7890
proxy = ""
```

三个取值：

- `""`：读取 Windows 当前系统代理；系统关闭代理时直连。包括用户的 `ProxyOverride` 绕过规则。
- `"none"`：忽略系统代理与代理环境变量，直接连接。
- `"127.0.0.1:7890"` 或 `"http://127.0.0.1:7890"`：显式使用指定 HTTP 代理。

显式代理只接受不带用户名、密码、路径和查询参数的 HTTP 地址。Auralis 暂不直接配置 SOCKS5；如 Clash、v2rayN 等代理软件只提供 SOCKS 入口，请在代理软件内同时开启 HTTP 混合端口，再填写该端口。

代理只改变网络出口，不会绕过服务自身的地区限制。OpenAI 返回 `unsupported_country_region_territory` 时，需要把 Windows 系统代理或 `[app] proxy` 指向你实际可用的网络出口，然后重新启动 Auralis。

这套代理路由移植自 SayHand（MIT），并适配了 Auralis 的模型请求、ChatGPT WebSocket 和实时监听连接。
