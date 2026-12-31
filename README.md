# Aster Island

基于 [CPUI](https://github.com/DEEIX-AI/cpui) 的桌面悬浮胶囊原型，当前目标平台为 **Windows 和 macOS**。

窗口以透明、无边框、置顶胶囊的形态显示在当前显示器 `work_area` 顶部居中位置（`work_area.y + 12`）。它不是 macOS 原生刘海容器：macOS 没有向普通应用开放 iOS 灵动岛 API，且 `work_area` 从菜单栏下方起算，因此窗口位于菜单栏下方而非嵌入物理刘海。

## 当前交互与媒体能力

- **真实媒体（显式 Connect）**：应用启动默认 `Disconnected`，不自动读取媒体、不创建媒体 worker，也不再显示固定的 `Midnight City` 假曲目。紧凑态第一个按钮和展开态底部操作槽显示 `Connect`；只有用户点击 `Connect` 后才 spawn 专属后台 worker 并在同一线程内初始化平台媒体接口。`Disconnected` 与 `Stopped`（worker/channel 断开）都可显式重连，`connect` 自身幂等防止重复启动。
- **播放/暂停由真实快照驱动**：点击 `Play`/`Pause` 只发送 `SetPlaying { app_id, playing }` 命令，不在本地翻转布尔值；只有后台补查返回的新 `MediaSnapshot` 才更新标题、艺术家和播放状态。无会话、完整权限拒绝、worker 断开时立即清除旧曲目并禁用 `Play`；`Connecting` 时 `Play` 也禁用。无曲目时显示 phase/issue 状态文案，不显示 `Unknown artist` 或紫色 `Paused`/`Playing`；`CommandFailed + track=None` 在紧凑态明确显示 `Command failed`，展开可 `Retry`。
- **按来源独立权限降级与 Retry**：macOS 一个来源（Music 或 Spotify）返回 Automation `-1743`、另一来源仍有健康曲目时，返回 `PartialPermissionDenied` + 健康 `track`：被拒来源加入缓存并在普通周期跳过，健康来源继续按周期刷新，UI 保留真实曲目/状态和可用 `Play`/`Pause`，展开 footer 提供权限提示与 `Retry`。只有无可用健康曲目的完整 `PermissionDenied`（以及控制命令返回 `PermissionDenied` 时，无论补查 `Unavailable` 还是成功曲目）才清空曲目并让 worker 停靠等待 `Refresh`；显式 `Refresh` 先调用 `source.refresh()` 清 denied 缓存并重新查询两个来源。暂态 `Unavailable` 与 `CommandFailed` 也提供固定短文案和 `Retry`（后者有补查曲目时保留真实状态）；不展示原始 stderr/HRESULT。channel 断开进入 `Stopped` 并提供 `Connect` 重连。
- **平台媒体范围（差异很大，详见 [docs/MEDIA.md](docs/MEDIA.md)）**：
  - **Windows**：通过 GSMTC（`GlobalSystemMediaTransportControlsSessionManager`）读取系统当前会话，最低 **Windows 10 1809（10.0.17763）**。读取标题、艺术家与播放状态，先校验当前 session 的 AUMID 与命令 `app_id` 匹配（空 AUMID 共享占位不盲控），再只在已校验的同一 session 对象上调用 `TryPlayAsync`/`TryPauseAsync`，防止会话切换竞态误控 B；不匹配返回 `CommandFailed` 并由补查同步新会话真实状态。后台专属 MTA COM 线程以 `.join()` 等待 WinRT 异步操作。
  - **macOS**：只用 `/usr/bin/osascript` 白名单控制 **Music（Apple Music）** 与 **Spotify**，通过 `System Settings → Privacy & Security → Automation` 授权。脚本在同一进程中先检查 `is running` 再读取，不启动未运行应用；内层 metadata 错误对 `-1743`/`-1712`/`-600`/`-609` 全部重抛，避免把超时/退出伪装成空标题播放中。控制使用绑定 `app_id` 的明确 `play`/`pause`。脚本内 `with timeout of 1 seconds` + Rust 外层 `1.5s` `try_wait` 观察阈值（超时尝试 `kill` + `wait`）。**不覆盖浏览器、其他播放器或系统级 Now Playing（私有 MediaRemote）**。
- **悬停预览**：指针进入胶囊约 300 ms 后展开未锁定预览；移出约 400 ms 后自动收起未锁定预览（重新移入会取消收起计时）。媒体更新和播放失败不会改变 `expanded` 或 `locked`。
- **点击锁定**：点击 `Expand` 展开并锁定；锁定后移出指针不会自动收起。点击 `Collapse` 或按 `Esc` 收起并解除锁定。
- **键盘与焦点**：启动设置 `focused(false)`，不主动抢占前台窗口的键盘焦点；用户点击窗口后仍可 Tab 导航、Enter 激活。显式点击/`Esc` 展开或收起后焦点落到替代按钮（`Collapse` / `Expand`）上；紧凑与展开保留独立 `ui.key("compact")` / `ui.key("expanded")` 作用域，`Connect`/`Retry` 放在不影响 `Collapse`/`Quit`/播放按钮 ID 的作用域或槽位中。
- **文本缩放与长文本**：跟随系统 `ui.theme().text_scale`（`TextScale::System`），窗口宽高默认随文本缩放比例同步调整；超出 `work_area`（含 `TOP_MARGIN`）时按统一 `fit` 比例缩小窗口并用 CPUI `scale(fit)` 缩放内容。真实曲名和歌手使用 `.truncate()` 与固定合理宽度，避免超长元数据挤压按钮。
- **按钮形态**：紧凑态使用可见短文本按钮（`Pause`/`Play` 或 `Connect`、`Expand`），不使用 `icon_only` 和窗内 tooltip，避免 tooltip 遮挡小胶囊内的按钮。

## 当前范围与边界

- **不支持的能力**：不读取封面、进度、歌词或系统通知；不做切歌、多会话选择器、文件托盘、全局快捷键、自启动、托盘图标、签名安装包，也不接入 `cpui-desktop`。macOS 不支持浏览器/任意播放器的全系统 Now Playing；Windows 只控制系统选出的当前 GSMTC 会话。未打包桌面程序访问 GSMTC 的 `globalMediaControl` capability/企业策略边界需真机确认。
- **媒体轮询成本不为零**：未 Connect 时零媒体轮询。Connect 后 Windows 默认 1 秒周期检查 GSMTC（命令立即唤醒 worker）；macOS 每轮串行调用最多两次 `/usr/bin/osascript`（Music、Spotify 各一次），完成后等待约 2 秒再查下一轮（名义约 60 次进程创建/分钟），会产生进程创建、脚本编译与 Apple Event IPC 开销。worker 严格串行、子进程无重叠，详情与成本说明见 [docs/MEDIA.md](docs/MEDIA.md)。
- **两个明确保留的底层阻塞边界（本轮不做复杂线程改造）**：
  - macOS `osascript` 运行期间未并发排空 stdout/stderr，超大输出可能填满管道被误判超时；1.5 秒只是 `try_wait` 观察阈值，超时后的阻塞 `wait()` 与退出后的 `wait_with_output()` 不受其硬约束，**不能宣称回收段有绝对硬 deadline**。
  - Windows WinRT `.join()` 内部无限等待：若永久卡住，worker 可在 `Connecting`/`Connected` 中一直阻塞，当前 UI 没有强制重置 worker 的入口，且 `connect()` 在这些 phase 幂等返回，当前应用会话内可能无法重连媒体；但 UI 线程和 `Drop` 不 `join`，进程退出由 OS 回收残留线程。
- **`skip_taskbar` 仅 Windows 生效**：CPUI 0.4.3 只在 Windows 接线该选项；macOS 会忽略它，应用仍出现在 Dock 和 Cmd+Tab 中。
- **窗口不可拖拽与普通置顶层级**：无边框且 `resizable(false)`，代码未调用 `drag_window`。`always_on_top(true)` 只保证普通桌面层级，不承诺覆盖独占全屏、系统菜单、锁屏或安全桌面。
- 仓库 CI 产物用于开发验证，不是面向最终用户的签名发行版本。

## 验证范围、实机核验状态与无障碍边界

**真实媒体代码尚未在 Windows 或 macOS 实机运行验证。** 本轮只在当前 Linux 环境执行了离线测试和交叉编译/clippy 检查，不能据此宣称 GSMTC 实机控制、macOS TCC Automation 弹窗/拒绝恢复、防自启动、AppleScript 超时回收或双平台最终桌面行为已通过。`docs/MEDIA.md` 提供了逐项未勾选的 Windows 与 macOS 真机验收清单。

离线测试覆盖：

- 窗口选项、300 ms/400 ms 虚拟时间悬停边界、点击锁定与 Collapse/Esc 解锁、显式 Tab/Enter/Esc 焦点交接、双向自动悬停焦点不串扰；
- 尺寸/工作区分离缓存、resize 当帧定位→次帧补定位→稳态零请求、`work_area` 丢失恢复补定位、1.0/1.5/2.0/2.25 文本缩放与 `640×480` 小工作区拟合；
- 显式且幂等的 Connect、`FakePeer`/channel 快照回包驱动 `Play`/`Pause` 且无乐观翻转、无会话清旧曲并恢复、完整与部分权限状态及 `Retry` 发 `Refresh`、命令失败保留真实状态和锁定/焦点、双向 channel 断开进入 `Stopped` 并重连；launcher 返回 `false` 进入 `Stopped` 后可重连、旧 `evt_tx` 在重连后发送不污染新 UI；
- 无 track 的 Disconnected/Connecting/Stopped/权限/Unavailable/无会话/`CommandFailed` 组合均不渲染 `Unknown artist` 或紫色 `Paused`/`Playing`，紧凑 `CommandFailed + track=None` 显示 `Command failed` 且展开可 `Retry`，`PartialPermissionDenied` 保留健康真实标题/状态/控制与 footer `Retry`；
- worker 先 `send` 后 `Waker::wake`、稳态去重（等待第 6 次查询证明第 5 次已完成去重）、命令立即执行并补查、命令 `PermissionDenied` 不被补查 `Unavailable` 或成功 track 覆盖且停靠到 `Refresh`、`PartialPermissionDenied` 不停靠且 `Refresh` 先调 `source.refresh()`、初始化失败不 panic 且 `Refresh` 重试、`Drop` 发 `Shutdown` 且不 `join`；
- 真实长标题/歌手（含长无空格文本）与 `Retry` 同时出现时的 `truncate` 和跨文本缩放几何不重叠检查。

这些测试通过 CPUI 无障碍树中的 `Role::Button`/`Role::Label` 名称定位控件，**不等于 macOS VoiceOver 或 Windows UI Automation/Narrator 实机认证**，也不等于真实媒体会话认证。`Harness` 不创建原生窗口（`window_monitor()` 恒为 `None`），原生多显示器、`work_area` 变化、透明置顶层级、`focused(false)` 点击激活以及 macOS AppKit `setContentSize` 左下角锚定后的顶部最终落点仍需双平台真机验收。

竞品对比与本轮取舍见 [docs/COMPETITORS.md](docs/COMPETITORS.md)，媒体实现和验收细节见 [docs/MEDIA.md](docs/MEDIA.md)。

## 本地运行

安装 [Rust](https://www.rust-lang.org/tools/install)。仓库通过 `rust-toolchain.toml` 固定 Rust 1.100.0、Clippy 和 rustfmt。

```bash
cargo run
```

发布构建：

```bash
cargo build --release --locked
```

可执行文件位于 `target/release/aster-island`；Windows 文件名带 `.exe`。

## 检查

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked
```

在装有对应 Rust target 的主机上还可以做目标代码交叉检查（只证明类型/feature/cfg 编译正确，不证明实机行为）：

```bash
cargo check --target x86_64-pc-windows-msvc --locked
cargo check --target x86_64-apple-darwin --locked
cargo clippy --target x86_64-pc-windows-msvc --all-targets --locked -- -D warnings
cargo clippy --target x86_64-apple-darwin --all-targets --locked -- -D warnings
```

GitHub Actions 在 `windows-latest` 和 `macos-26-intel` 原生 runner 上执行格式、clippy、`cargo test` 与 Release 构建并上传可执行文件。macOS 原生 CI 当前覆盖 x86_64；ARM64 另做交叉编译检查，不能据此宣称 ARM 原生或实机媒体验证已通过。

## 文档

- [架构与窗口行为](docs/ARCHITECTURE.md)
- [真实媒体范围、降级与真机验收清单](docs/MEDIA.md)
- [竞品对比与迭代取舍](docs/COMPETITORS.md)
