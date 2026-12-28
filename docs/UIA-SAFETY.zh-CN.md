# UI Automation 元素表：实现与安全边界

本文说明 Auralis 从 [Freefall](https://github.com/walidboulanouar/freefall) 适配的 Windows UI Automation（UIA）元素表能力，以及移植、执行和文档必须共同遵守的边界。参考实现来自 Freefall 的 `clients/windows/src/uia.rs`、`clients/windows/src/win/ax.rs`、`clients/core/src/privacy.rs` 与 `src/freefall/elements.py`。

截图依旧是视觉模型理解页面布局、状态和图像内容的主要输入。UIA 元素表是在同一张截图旁边附带的结构化语义索引：模型可按 `#N` 选择控件，并在当前元素表过期时重新查看屏幕。坐标动作继续保留，作为 UIA 不适用或控件没有可编程接口时的通用路径。

## 模块边界

- `src/uia.rs` 保存纯数据结构、角色映射、隐私裁剪、150 元素上限、提示词格式、复验规则和动作规划，便于在离线测试中验证。
- `src/uia_win.rs` 负责 Windows COM/UIA 读取、实时 pattern 查询和动作调用。每次读取和动作都在使用它的线程上初始化 MTA COM，并在同一次调用内保持 COM 指针有效，不把 `IUIAutomationElement` 缓存到另一个线程。
- 模型请求中的元素表绑定到一张截图：前景窗口句柄、目标进程 PID、进程启动时间、截图区域和发送给模型的图像尺寸都会随 `Snapshot` 保存。编号 `#N` 只对这张截图和这个进程实例有效。
- 执行层的 `Basis` 应携带这张 `Snapshot`（或共享引用），使 `click_element`、`focus_element` 与 `type_element` 仍经过 `Job::Do`、generation 中止、用户接管检查和执行器原有的前台窗口检查。

## 读取与隐私

- 只读取当前前台窗口所属进程的 UIA 子树。读取前记录前景窗口、PID 与进程启动时间，读取后再次确认前台窗口没有变化；进程退出、PID 被复用或窗口切换时丢弃本次元素表。
- 读取范围使用缓存的 control view、subtree 和明确的节点预算：`MAX_NODES = 3000`、`MAX_SEEN = 60_000`、`MAX_DEPTH = 40`。预算同时约束节点数量和遍历深度，避免复杂页面拖死智能体线程。
- `IsPassword` 查询失败时按密码字段处理。密码字段的 `ValuePattern.Value` 不在缓存请求中，也不会被单独读取；元素表中只保留 `secure` 角色、坐标框与启用状态，名称、值、automation id、帮助文本、对话框文本和所有子节点都不会被发送给模型。
- 非密码文本字段只读取可见的 name、automation id、help text 与 value，并裁剪为单行和有限长度。对话框文本同样有长度和节点上限。
- 元素按“启用的可操作控件 → 禁用的可操作控件 → 文本和图像内容”分组，再按阅读顺序排序；最多列出 150 个可见元素，并在截断时明确告知模型。
- 每个元素坐标框必须与当前截图区域相交且中心位于区域内。多显示器、负坐标原点和缩放通过同一次 `region → sent` 映射换算，提示词中的中心点与模型看到的截图坐标保持一致。

## 动作协议与执行前复验

模型可使用三个元素动作：

- `click_element { id }`
- `focus_element { id }`
- `type_element { id, text }`

编号只引用当前请求中的 UIA 元素表。执行器收到步骤后，先执行原有的前台窗口、显示器、标注遮挡、用户接管与 generation 检查，再重新读取当前前台进程的 UIA 树。新元素必须与原元素匹配：

- 普通元素核对 role、name、automation id、help text 与坐标框，坐标框允许 1 px 误差。
- `secure` 元素只核对 `secure` 角色与坐标框，因为它的名称、值和标识从未被读取。
- 前台窗口、PID、进程启动时间或任一身份字段发生变化时返回过期结果，不发送输入，也不得退化为对旧坐标的盲点击。

动作执行只选择当前 pattern 支持的一条路径，不逐个试错：

- `click_element` 依次选择 Invoke、Toggle、SelectionItem、ExpandCollapse，文本输入类控件使用 Focus，再到 LegacyIAccessible 默认动作。
- 没有可用 UIA pattern 时，`uia::plan_click` 返回 `FollowUp::ClickAt`。该点只能来自刚刚通过复验的元素矩形；执行器再用现有坐标输入路径完成点击并执行对应的安全检查。
- `focus_element` 使用 `SetFocus`；失败时同样返回复验后矩形中心的 `ClickAt` 交给执行器。
- `type_element` 对密码字段无条件拒绝。普通文本控件有 ValuePattern 时，在执行前读取当前值与只读状态并写入；没有 ValuePattern 时，先尝试 Focus，再由执行器通过正常键盘输入路径发送按键。无法确认焦点或坐标时拒绝该步。

## 与执行器安全机制的关系

UIA 动作不能绕过现有执行器：

- `Job::Do`、generation 校验、用户按键或鼠标接管时的中止、以及失败后的按键释放都由执行器统一管理。
- `Executor::check` 继续验证原始前台窗口和截图来源，防止把旧截图或旧元素表用于新窗口。
- 元素动作返回的过期、拒绝或失败结果应作为该步骤结果反馈给模型，让模型重新截图；不得自动在后端循环重试，也不得把 UIA 过期结果当成一次允许强行执行的 `TARGET_CHANGED`。
- 无 pattern 时的坐标回退必须经过两次安全条件：UIA 复验刚刚确认元素仍在同一位置，执行器再按普通坐标步骤执行自己的检查。

## 文档与界面口径

- 对用户说明 UIA 元素表是截图的补充：模型仍看截图，同时获得可执行的语义目标 `#N`。
- 说明 `click_element`、`focus_element`、`type_element` 只接受当前截图元素表中的编号；过期编号必须重新查看屏幕。
- 说明密码字段只出现 `secure` 角色和坐标框，`type_element` 会拒绝它；不要把截图中的像素或 UIA 表格描述成能够读取密码内容。
- 始终说明原有坐标动作仍然可用，且 `--execute` 的行为、安全检查和多显示器限制继续适用。
- UI Automation 不可用或读取失败时退回普通截图请求，不影响已有视觉与坐标操作。

## 第三方许可

Auralis 的 UIA 适配工作参考并改编了 Freefall 的 MIT 许可代码。上游声明如下：

```text
MIT License

Copyright (c) 2026 Freefall contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## 验证记录

2026-12-28 在 Windows 构建环境完成以下验证：

- 全量 Rust 测试：`cargo test --target x86_64-pc-windows-gnu -- --test-threads=4`，367 项中 365 项通过、0 项失败、2 项忽略，耗时 81.10 秒。
- UIA 纯逻辑专项：14 项通过，覆盖角色映射、多屏与缩放坐标、150 项上限与排序、密码字段隐私、身份复验、动作优先级和回退路径。
- 动作协议与提示词专项：`action::tests` 12 项、`prompts::tests` 6 项通过。
- 执行器与智能体集成测试覆盖：元素动作经过 `Job::Do`、安全字段拒绝、过期元素拒绝、后台坐标只能使用复验后的矩形、连续元素动作保留原前台快照、标注后必须重新看图；原有前台退避、窗口防抖与执行器原始前台检查测试全部保留并通过。
- Python 连续监听器测试 41 项通过；延迟统计测试 6 项通过。
- 全量运行中两个对系统调度敏感的计时测试已增加合理的等待裕量并连续复跑；在一次与 Release 构建并发的运行里出现过 5 个实时用例超时，停止并发构建后 5 项分别复跑通过，随后的无并发全量运行 0 失败。
