# 真实媒体适配说明与验收边界

> **核验状态**：本轮接入了 Windows GSMTC 与 macOS AppleScript 真实媒体代码路径，并修复了第二轮审查中的权限独立降级、命令权限优先级、Windows 控制目标校验及状态文案问题。当前开发环境是 Linux：已完成 Linux 离线单元/离屏 UI 测试（32 个通过），以及 `x86_64-pc-windows-msvc`、`x86_64-apple-darwin`、`aarch64-apple-darwin` 的 `cargo clippy --all-targets --locked -- -D warnings` 交叉检查（Windows target 另含 3 个、macOS target 另含 6 个仅在该 target 编译的平台纯单测）。**尚未在 Windows 或 macOS 实机上运行 GSMTC、触发 macOS Automation 弹窗、验证 `-1743` 或实际播放控制，因此不宣称实机媒体验证已通过。** 文末验收清单全部保持未勾选，需在目标机器逐项执行。

## 1. 支持范围与明确不覆盖项

| 平台 | 实现与最低要求 | 覆盖来源 | 能读取 / 控制 | 明确不覆盖 |
|---|---|---|---|---|
| Windows | GSMTC（`windows = "=0.62.2"`，features 仅 `Media_Control`、`Win32_System_Com`）；最低 **Windows 10 1809（10.0.17763）** | 系统通过 `GlobalSystemMediaTransportControlsSessionManager.GetCurrentSession()` 选出的当前会话 | 标题、艺术家、`PlaybackStatus == Playing`、来源 AUMID；校验目标 AUMID 后的 Play / Pause（`TryPlayAsync` / `TryPauseAsync`） | 多会话列表选择 UI、封面、进度/总时长、歌词、切歌、音量、当前会话变化事件订阅 |
| macOS | 只调用绝对路径 **`/usr/bin/osascript`** 执行 AppleScript；目标 macOS 桌面系统（仓库窗口基线为 macOS 13+） | 严格白名单 **Music（Apple Music，`com.apple.Music`）** 与 **Spotify（`com.spotify.client`）** | `player state`、当前曲名/艺术家、`play` / `pause` 明确命令；按来源独立降级权限 | 浏览器媒体（Safari/Chrome/Edge/Arc 等标签页音频）、VLC/IINA/其他播放器、macOS 全系统 Now Playing、私有 `MediaRemote` / `MediaRemoteAdapter`、封面、进度、歌词、切歌 |
| 其他平台 | `platform_factory()` 内联回退 | 无 | Connect 后返回 `Unavailable` | 无 OS 媒体集成 |

Windows `GetCurrentSession()` 由系统决定“当前最相关”的会话，不一定等于最后点击的播放器或正在发声的播放器；本轮没有会话选择器。Microsoft 的 UWP 文档页面为 GSMTC 标注了 `globalMediaControl` capability 和 1809 最低版本；非打包桌面程序通常可直接访问 SMTC，但不同系统版本、企业策略、打包身份和会话提供方行为**必须真机确认**。

## 2. macOS Automation 权限设置与按来源降级

macOS 读取 `player state` / `current track` 与发送 `play` / `pause` 会向目标 App 发送 Apple Events，需要 **Automation（自动化）** 权限。权限粒度是“发起方责任进程 → 目标应用”，因此 Music 和 Spotify 可能是两个独立开关：

1. 打开 **System Settings（系统设置）→ Privacy & Security（隐私与安全性）→ Automation（自动化）**。
2. 找到实际责任进程并允许它控制 **Music** 和/或 **Spotify**：
   - 开发期 `cargo run` 或从终端直接运行二进制时，TCC 责任进程可能被归到终端宿主（如 Terminal / iTerm）；
   - 后续打包、签名后的 `.app` 责任进程会变成该应用本身，必须用最终签名产物重新测试；
   - `cargo run` 内嵌的测试二进制也可能在开发期出现不同责任进程归因。
3. 只读属性 `application "Music" is running` 按 Apple 官方定义不发送 Apple Event、不启动应用；但查询脚本在同一进程内随后读取播放器属性，所以未授权时整个查询仍可能以 `-1743` 失败。

权限状态按来源独立处理，不再因为“另一个来源 `-1743`”把健康来源清空或拖停：

- **部分权限拒绝 `PartialPermissionDenied`**：一个来源查询返回 `-1743`、另一个来源仍有可用 `Track` 时，快照为 `track=Some(健康来源曲目)`、`issue=Some(PartialPermissionDenied)`。worker **不停靠**，继续按正常周期刷新健康来源；UI 显示真实标题、艺术家和真实 `playing`（展开态 `Playing`/`Paused`，紧凑态 `Now playing`/`Paused`），`Play`/`Pause` 保持可用并只绑定健康来源的 `app_id`。展开态 footer 持续显示 `Automation permission needed` 和 `Retry`，不会在隐藏 denied 状态的同时丢掉授权恢复入口。
- **拒绝来源缓存**：`MacosMediaSource` 缓存已返回 `-1743` 的 `Player`。普通周期轮询用缓存状态表达该来源仍拒绝，不再为被拒绝来源每 2 秒重跑 `osascript`；健康来源仍正常查询。部分权限状态快照与普通稳态一样去重，曲目或错误状态未变化时不重复发送或 wake。
- **`Retry` 与 `MediaSource::refresh`**：点击 `Retry` 发送 `MediaCommand::Refresh`。worker 在每次显式 `Refresh` 查询前先调用 `source.refresh()`（trait 默认 no-op）；macOS 实现清空 denied 缓存，随后该次查询重新执行 Music 与 Spotify 两个来源。若授权后已恢复，返回 `issue=None`；若仍只有一个来源拒绝而另一来源健康，则回到 `PartialPermissionDenied` 并继续轮询健康来源；若已无任何可用曲目且权限拒绝仍存在，进入下述完整权限停靠。
- **完整 `PermissionDenied`**：只有无可用健康 `track` 的权限拒绝才产生 `track=None, issue=Some(PermissionDenied)`（例如两者都拒绝且无其他健康来源曲目）。worker 发送后停靠等待 `Refresh`，UI 禁用 `Play`，显示权限文案与 `Retry`。

控制命令本身返回 `PermissionDenied`（例如对某来源发送 `play`/`pause` 时命中 `-1743`）时，命令权限错误优先级最高：即使紧接着的补查返回 `Unavailable` 或成功补到另一来源的真实曲目，worker 也强制发出 `track=None, issue=PermissionDenied` 并停靠等待 `Refresh`。普通 `CommandFailed` 不遵循这一清空规则，而是保留补查到的真实曲目状态。

排查权限问题时，数值错误码 `-1743` 比 `"Not authorized"` 文本可靠（后者随系统语言本地化）。不要把非英文系统上的英文消息匹配当作判断依据。

## 3. 连接生命周期与 UI 状态

`main()` 通过 `Island::with_media_factory(media::platform_factory())` 注入真实平台 factory。`Island::default()`（预览与 `Harness` 默认路径）携带只在被显式 Connect 时返回 `Unavailable` 的安全 factory，**不会触碰 Windows GSMTC 或 `/usr/bin/osascript`**。测试 fixture 使用内存 `mpsc` channel 与 `FakePeer`，不启动 OS 后端。

- 启动默认 `Disconnected`，**不会自动 Connect、不会创建 worker、不会轮询 OS**。
- 用户点击 `Connect` 才创建一对新的 `(cmd_tx, cmd_rx)` 与 `(evt_tx, evt_rx)` channel 并 spawn 一个专属 worker。launcher 返回 `false`（线程创建失败）时立即进入 `Stopped`/`WorkerStopped`，之后仍可点击 `Connect` 重新尝试。
- `connect()` 对 `Connecting` / `Connected` 且命令通道仍存在的调用直接幂等返回，即使同一帧重复触发也不会重复 spawn。
- `Disconnected` 和 `Stopped` 都可以重新 `Connect`。进入 `Stopped` 或重连前已清空旧 `cmd_tx`/`evt_rx` 和旧曲目：旧 `evt_tx` 仍被旧 worker 持有时也只能向已 drop 的旧 `evt_rx` 发送（返回 `Err` 并令旧 worker 退出），无法写入新 receiver 污染新 UI。

| 状态 / 快照 | 标题、艺术家与播放状态 | 按钮与 footer / `Retry` |
|---|---|---|
| `Disconnected` | `Not connected`；副行 `Connect media`；不显示 `Unknown artist`、`Paused` 或紫色播放状态行 | `Connect`；footer `Media disconnected` |
| `Connecting` | `Connecting…`；副行 `Connecting…` | `Play` 存在但 `.disabled(true)`；footer `Connecting to media` |
| `Connected` 且 `track=Some`、无错误 | 真实标题/艺术家（健康曲目空标题显示 `Untitled`，空艺术家显示 `Unknown artist`）；按真实 `playing` 显示紫色 `Playing`/`Paused` 与 `Pause`/`Play` | 按钮可用；footer `Connected · {source_label}` |
| `Connected` 且无会话（`track=None, issue=None`） | 立即清除旧曲名；`No session`；副行 `No active session`；无紫色 `Paused` 或 `Unknown artist` | `Play` 禁用；footer `No active media session`，无 `Retry` |
| `PartialPermissionDenied` 且 `track=Some` | 保留健康来源真实标题、艺术家和真实 `Playing`/`Paused` | `Pause`/`Play` 可用且控制健康来源 `app_id`；footer `Automation permission needed` + `Retry` |
| `PermissionDenied`（完整，`track=None`） | `Permission needed`；副行 `Automation needed`；无 `Unknown artist`、无 `Paused` | `Play` 禁用；footer `Automation permission needed` + `Retry` |
| `Unavailable`（`track=None`） | `Media unavailable`；副行 `Unavailable`；无 `Paused` 或 `Unknown artist` | `Play` 禁用；footer `Media temporarily unavailable` + `Retry` |
| `CommandFailed` 且补查有真实曲目 | 保留真实标题/艺术家和真实 `playing`；不本地翻转 | `Pause`/`Play` 可再次尝试；footer `Playback command failed` + `Retry` |
| `CommandFailed` 且 `track=None`（例如补查也无会话） | 紧凑态标题明确显示 **`Command failed`**，副行 `Playback command rejected`，不再只显示 `No session`/`No active session`；展开态也不渲染 `Paused`/`Unknown artist` | `Play` 禁用；展开态 footer `Playback command failed` + `Retry`（紧凑态可 Expand 后点击 `Retry`） |
| `Stopped`（launcher false、channel 断开或发送失败，`issue=WorkerStopped`） | `Media stopped`；副行 `Worker stopped`；无 `Paused` 或 `Unknown artist` | 操作槽为 `Connect`；footer `Media worker stopped` |

`MediaIssue` 只携带枚举类别，不携带 `HRESULT`、AppleScript stderr 或路径，因此 UI 不可能把整段 stderr 渲染进窄面板。`track=None` 是全量快照的一部分，`MediaBridge` 直接替换 `track`，绝不保留旧标题假装在播放。展开态只在 `track=Some` 时渲染艺术家/`Unknown artist` 和紫色 `Playing`/`Paused` 状态行；没有曲目时第二行显示 phase/issue 对应的短状态文案。

`MediaCommand::SetPlaying { app_id, playing }` 是显式目标状态命令：UI 只把当前快照中的 `app_id` 和 `!track.playing` 发出去，不修改 `track.playing`；只有 worker 补查后的 `MediaSnapshot` 才能改变播放/暂停标签。控制命令和悬停/锁定互不修改：`media.poll()` 只写 `media` 字段，不碰 `expanded`、`locked`、`pending_focus` 或悬停计时。

## 4. Worker、Waker 与退出契约

`MediaSource` 在 worker 内串行调用：

```rust
pub(crate) trait MediaSource: Send {
    fn snapshot(&mut self) -> Result<MediaSnapshot, MediaIssue>;
    fn set_playing(&mut self, app_id: &str, playing: bool) -> Result<(), MediaIssue>;
    fn refresh(&mut self) {}
}
```

- `Ok(MediaSnapshot { track, issue })` 直接作为本轮查询快照，因而 macOS 能表达 `Ok({ track: Some(健康曲目), issue: Some(PartialPermissionDenied) })`。`Err(issue)` 统一转换成 `{ track: None, issue: Some(issue) }`。
- 跨线程只发送普通 Rust 数据（`TrackInfo`、`MediaSnapshot`、`MediaIssue`、`MediaCommand` 中的 `String`/`bool`）。WinRT manager/session 只在专属 worker 内创建、缓存和使用，不跨线程发送。
- factory 在 worker 线程内调用：Windows COM 初始化、`RequestAsync().join()` 和 manager 缓存都发生在同一个后台 MTA 线程；不在 UI 点击帧做阻塞初始化。
- worker 用 `cmd_rx.recv_timeout(poll_interval)` 同时等待命令和下一轮周期查询：
  - **命令优先即时处理**：收到 `SetPlaying` 立即调用后端 `set_playing`，随后立刻补查一次 `snapshot()`。若命令返回 `Err(PermissionDenied)`，无论补查返回成功曲目、`Unavailable` 或其他结果，最终快照固定为 `{ track: None, issue: Some(PermissionDenied) }`；若命令返回 `Err(CommandFailed)`（后端 `Unavailable` 也规范化为 `CommandFailed`）且补查 `issue=None`，附加 `CommandFailed` 并保留补查真实 `track`；若补查自身带 `issue`（例如更具体的 `PartialPermissionDenied`），不覆盖补查状态。`CommandFailed` 结果即使与上次快照相同，也按显式命令 `force=true` 发送一次并 wake。
  - **`Refresh` 清缓存再查**：普通状态下收到 `Refresh` 先调用 `source.refresh()`，再查询并以 `force=true` 发送一次；完整权限停靠期间的 `Refresh` 同样先执行 `source.refresh()` 再查询。初始化失败时 `Refresh` 重新调用 factory。
  - **先 send 后 wake**：`evt_tx.send(snapshot)` 成功后才调用 CPUI `Waker::wake()`。CPUI 收到 wake 会先执行 `App::update` 再重绘。
  - **稳态去重**：普通周期 `Timeout` 查询只有完整 `MediaSnapshot`（含 `track` 与 `issue`）和上次成功发送值不同才发送并 wake。测试在第 5 个相同答案后等待第 6 次 `snapshot` 请求到达，确认第 5 次去重判断已完成，再断言 `wakes == 1` 且无重复事件/wake。
- `App::update` 和 `Island::frame` 都调用 `media.poll()` 非阻塞排空快照。`poll()` 使用显式 `try_recv` 区分 `Empty` 和 `Disconnected`，绝不使用会混淆两者的 `try_iter()` 结束条件，也不自动重启 worker。
- **完整权限停靠**：只有待发送快照 `issue == Some(PermissionDenied)` 才进入 `wait_for_refresh`（`PartialPermissionDenied` 不进入）。worker 阻塞在 `cmd_rx.recv()`，不触发 `recv_timeout`；期间忽略 `SetPlaying`，只响应 `Refresh`、退出指令或通道断开。初始化失败（无论 `Unavailable` 还是 `PermissionDenied`）同样发一次错误快照并等待 `Refresh`/`Shutdown`，避免 factory 初始化失败紧循环。查询阶段的普通 `Unavailable` 和带健康曲目的 `PartialPermissionDenied` 都在后续周期继续尝试。
- **Drop 不 join**：`MediaBridge::drop` 先向 `cmd_tx` 发送 `Shutdown`，随后丢弃 `cmd_tx` 与 `evt_rx`。worker 的 `JoinHandle` 在 spawn 后即分离，Drop 从不 `join()`，UI 线程不会因 WinRT `.join()` 或 macOS 子进程回收阻塞。worker 在从当前 OS 调用返回后发现 `evt_tx.send` 失败或 `cmd_rx` 断开/`Shutdown` 即退出；OS 阻塞调用本身何时返回见第 7 节已知边界。

## 5. Windows GSMTC 实现细节

代码位于 `src/media/windows.rs`：

1. **MTA COM 生命周期**：worker 线程第一次初始化时调用 `CoInitializeEx(None, COINIT_MULTITHREADED).ok()?`（`S_OK` 和 `S_FALSE` 都返回成功）并创建 RAII `ComGuard`（Drop 调 `CoUninitialize`）。不使用 `RoInitialize` 或 `Win32_System_WinRT`。局部变量先声明 `_com` 再声明 `manager`；结构体字段 `manager` 声明在 `_com` 前面，保证所有 WinRT 对象先析构、最后 `CoUninitialize()`。
2. **manager 缓存**：`GlobalSystemMediaTransportControlsSessionManager::RequestAsync().join()` 成功后缓存在 `WindowsMediaSource` 内；每次查询和控制都重新取当前会话，不缓存易失效的旧 session。
3. **无会话与其他错误区分**：windows-rs 0.62.2 把 WinRT 返回的 null 接口映射成 `Err(Error::empty())`，其 `.code()` 为 `HRESULT(0)`。`current_session()` 只把 `e.code() == HRESULT(0)` 映射为 `Ok(None)`；其他非零 `HRESULT` 原样返回 `Err`，由查询映射为 `Unavailable`、由控制映射为 `CommandFailed`，绝不 `.ok()` 吞掉所有错误。
4. **字符串属性错误映射**：纯转换辅助函数 `property_text(result, failure_issue)` 对 `SourceAppUserModelId()`、`Title()`、`Artist()` 统一执行：`Ok(v)` 转为字符串；`Err(e)` 且 `is_empty_result(e)`（`HRESULT(0)`）降级为空字符串；其他非零 `Err` 返回 `failure_issue`。查询时该错误为 `Unavailable`，控制校验 AUMID 时为 `CommandFailed`。`TryGetMediaPropertiesAsync()` 或其 `.join()` 整体返回 `HRESULT(0)` 空结果时同样降级为两个空字符串（UI 对健康 track 显示 `Untitled`/`Unknown artist`）；其他 operation/join 错误返回 `Unavailable`。
5. **AUMID 规范化与共享占位边界**：纯 helper `normalize_app_id` 把空字符串映射为常量 `windows.unknown-session`，非空原样返回；快照 `app_id` 使用该规则。共享占位符**不是唯一会话身份**，因此 `command_matches_session` 只允许非占位符且双方规范化后相等的 ID 通过；空 AUMID 对应占位 ID 或字面值等于 `windows.unknown-session` 的请求不会被当作授权去盲控任意未知会话，而是返回 `CommandFailed`。
6. **控制目标与当前会话切换竞态**：
   - 命令执行时通过同一 manager 重新 `GetCurrentSession()`，读取该 `session` 的 `SourceAppUserModelId`（AUMID 非零错误返回 `CommandFailed`）。
   - 在创建 `TryPlayAsync`/`TryPauseAsync` 之前，用上述同一规范化规则比对当前 AUMID 与 UI 命令携带的 `app_id`。**不匹配、无会话或占位符未知 ID 直接返回 `CommandFailed`，绝不调用 `TryPlayAsync`/`TryPauseAsync`**，因此按钮点击后若系统当前会话已从 A 切到 B，不会向 B 发送暂停/播放。
   - 匹配通过后，命令在**刚刚校验过 AUMID 的同一个 `session` 对象**上调用 `TryPlayAsync`/`TryPauseAsync`，不会再次查询并转发给新的当前会话。OS 不提供“原子校验当前会话并切换其内部状态”的全局锁；若校验后该会话自身状态变化或结束，操作可能失败或作用于已结束对象，但不会被代码重定向到刚切换的 B 会话。
   - 命令返回 `CommandFailed` 后，worker 立即补查真实当前会话：若补查成功得到新会话 B 的曲目且 `issue=None`，发送 `{ track: Some(B), issue: Some(CommandFailed) }`，UI 展示 B 的真实状态并显示 `Playback command failed` + `Retry`，用户可在新会话上重新发起明确命令。
7. **控制结果**：`TryPlayAsync`/`TryPauseAsync` 或 `.join()` 返回非零错误、`Ok(false)` 都映射为 `CommandFailed`；返回 `true` 也不乐观修改 UI，随后补查真实 `PlaybackStatus`。

## 6. macOS AppleScript、超时与来源选择

代码位于 `src/media/macos.rs`：

- **绝对路径与参数传递**：`Command::new("/usr/bin/osascript").arg("-e").arg(script)`，不经 shell，不拼接任何来自曲目或用户的字符串。脚本中的应用名只来自 `Player::{Music, Spotify}` 两个常量变体。
- **防自启动与同一脚本检查**：每个查询脚本先执行 `if application "Music" is running then`（或 Spotify），仅在 `true` 分支内 `tell application ...` 读取状态；不包含 `launch`、`run`、`activate`、`open -a` 或 `playpause`。脚本内 `tell` 块包在 **`with timeout of 1 seconds`** 中，避免默认 120 秒 Apple Event 超时。
- **内层 metadata `try` 不吞运行期错误**：读取 `current track` 的 `name`/`artist` 失败时，内层 `on error` 对 **`-1743`、`-1712`、`-600`、`-609` 全部执行 `error errorMessage number errorNumber` 重抛**，让 `osascript` 非零退出并交给 Rust `classify_stderr`。只有其余普通的“无 current track”类错误才回退空标题/艺术家，避免把超时或目标退出吞成“空标题但 `playing=true`”。脚本单测直接断言重抛分支包含这四个错误码。
- **三段输出**：脚本返回 `state & (ASCII character 31) & title & (ASCII character 31) & artist`，未运行返回精确字符串 `NOT_RUNNING`。Rust 侧先严格 UTF-8 解码，只去掉末尾一个 `\n`（或 `\r\n`），不 `.trim()`；必须恰好 3 段，状态只接受 `playing`（`playing=true`）和 `paused`/`stopped`（`false`），其他状态、字段数不为 3 或非法 UTF-8 一律视为本轮 `Unavailable`。`stopped` 且无标题视为无会话。
- **进程 1.5 s 观察 deadline 与回收（非绝对硬上限）**：外层用 `try_wait()` 每 20 ms 检查一次，`Instant` 目标 deadline 为 **1.5 秒**；`try_wait` 观察到退出后用 `wait_with_output()` 收集输出，超时或 `try_wait` 报错则尝试 `child.kill()` 后执行阻塞 `child.wait()` 回收。单一 worker 串行执行所有查询和命令，上一轮子进程处理完之前不会启动下一个子进程，因此子进程不会因轮询叠加。
  - **已知边界（本轮明确不做并发 reader 改造）**：子进程存活期间代码只轮询 `try_wait()`，**没有并发排空 stdout/stderr 管道**。若子进程输出超过 OS 管道容量，它可能先阻塞在写管道上、无法退出，随后被误判为 1.5 秒超时。
  - **不能宣称回收段绝对硬 deadline**：超时分支忽略 `kill()` 结果并调用可能阻塞的 `child.wait()`；正常退出分支的 `wait_with_output()` 也要等待管道 EOF/读完数据。因此 1.5 秒只是 `try_wait` 观察阈值，**不是整个 kill/reap/读取阶段 wall-clock 的严格上限**；若进程处于不可中断状态或管道 EOF 一直不来，清理时间可能明显超过 1.5 秒。正常可退出路径会通过 `wait`/`wait_with_output` 回收直接子进程，但这里也不承诺在所有内核/管道异常下都有有界回收时间。

### 错误码映射

通过数字边界匹配 stderr 中的错误码（不依赖本地化文案，也不让 `-17430` 误命中 `-1743`）：

| 错误码 / 情况 | 查询处理 | 控制（`SetPlaying`）处理 |
|---|---|---|
| `-1743` | 该来源 `SourceQuery::PermissionDenied` 并加入 denied 缓存：另一来源有健康曲目时返回该曲目 + `PartialPermissionDenied`（不停靠）；无健康曲目时整体 `PermissionDenied`（worker 停靠等待 `Refresh`） | `set_playing` 返回 `PermissionDenied` 并缓存该来源；worker 补查后强制覆盖为 `track=None, issue=PermissionDenied` 并停靠到 `Refresh` |
| `-600`（未运行）/ `-609`（连接失效） | 脚本内层重抛后经 stderr 分类视为该来源 `NotRunning`；若无其他健康曲目则 `track=None` 清旧曲 | `CommandFailed`，随后补查真实状态；若该控制错误伴随完整权限问题则按权限规则处理 |
| `-1712`（Apple Event 超时，含内层重抛）/ 外层 1.5 s 观察超时 / spawn 失败 / 非零其他错误 / 非法输出 | 本轮该来源 `Unavailable`；无可用曲目时本轮 `track=None, issue=Unavailable`，worker 保留并允许周期或 `Retry` 重试 | `CommandFailed`；补查有健康且无 issue 曲目时保留真实曲目状态 |
| 脚本正常退出但 stdout 为 `NOT_RUNNING` | `NotRunning` | `CommandFailed`（不启动应用） |

### 来源选择与拒绝缓存规则

同一轮只对未被 denied 缓存的来源运行查询脚本（初查或清缓存后的 `Refresh` 会依次尝试 Music、Spotify），未查询的 denied 来源在决策数组中保留 `PermissionDenied` 标记，然后纯函数 `select_snapshot` 决策：

1. 在可用曲目中优先选择 `playing=true` 的来源（两个同时在播时按固定顺序 Music 优先）并把 `selected_app` 更新为该来源。
2. 没有正在播放的来源时，若先前选中的 `selected_app` 仍在可用曲目中（例如暂停态），保持展示它；若已选来源已退出/被拒绝/不存在，再回退到另一个有可用状态的来源（先 Music 后 Spotify）。
3. 选出了可用曲目时返回 `Ok(MediaSnapshot { track: Some(chosen), issue })`：本轮（含 denied 缓存标记）存在权限拒绝则 `issue=Some(PartialPermissionDenied)`，否则 `issue=None`。健康曲目不会被另一来源的 `PermissionDenied` 或 `Unavailable` 丢弃。
4. 没有任何可用曲目时清空 `selected_app`：只要存在权限拒绝标记就返回完整 `Err(PermissionDenied)`（交由 worker 停靠）；否则有 `Unavailable` 返回 `Err(Unavailable)`；两者都明确 `NotRunning` 才返回 `Ok(MediaSnapshot { track: None, issue: None })`。

`SetPlaying` 通过 `app_id` 白名单反查唯一 `Player`（未知 `app_id` 直接 `CommandFailed`，不启动任何进程），只向该 App 的脚本发送显式 **`play`** 或 **`pause`**，不使用易在连点/延迟下反转错状态的 `playpause`，也绝不会把命令转发给另一个当前来源。命令成功后更新 `selected_app` 为该 `app_id` 并立即由 worker 补查；补查时 denied 缓存中的另一来源不重跑，健康来源补查仍返回健康曲目和 `PartialPermissionDenied` 提示。

## 7. 轮询成本、已知限制与风险

- **未 Connect 时零媒体成本**：不创建 worker、不启动子进程、不初始化 COM/WinRT，也不调用 `request_repaint_after`。
- **Windows 轮询与 `.join()` 永久阻塞边界（本轮明确不做可取消改造）**：worker 空闲时以 1 秒 `recv_timeout` 周期间隔轮询当前会话（命令到达立即唤醒 worker）。每轮包含本地 WinRT/SMTC IPC 与异步操作 `.join()`。未订阅 `CurrentSessionChanged` 事件，换来较少的状态订阅生命周期复杂度，代价是状态变化最多有约一个轮询周期延迟。
  - `IAsyncOperation::join()` 内部使用无限等待完成事件。若 `RequestAsync().join()` 在初始化时永久不返回，worker 一直卡在工厂初始化，bridge 一直 `Connecting`；若后续 `.join()` 永久卡住，bridge 可能停在 `Connecting` 或 `Connected`。
  - 当前 `connect()` 对 `Connecting`/`Connected` 且 `cmd_tx.is_some()` 幂等返回，且本轮**没有**强制重置 worker/bridge 的 UI 入口：因此一旦发生 `.join()` 永久阻塞，当前应用会话内无法仅靠点击 `Connect` 恢复媒体功能（无 UI 假死或自动重连承诺）。UI 线程自身不调用 `.join()`，媒体状态也不会乐观假翻转。
  - `Drop` 不 `join`：退出窗口/进程时 UI Drop 立即返回，进程退出由 OS 回收残留线程；若旧 worker 日后从 OS 调用返回，会因 channel 关闭而退出。若未来要求不残留阻塞线程或在会话内恢复，需把 WinRT 异步等待改为可取消/有期限协议并增加显式 bridge reset，而不能靠 UI 线程 `join`。
- **macOS 轮询成本与缓存效果**：周期间隔为上一轮完成后的 **2 秒**（固定完成后间隔，不追赶积压）。无 denied 缓存时每轮顺序调用 **2 次** `osascript`（Music、Spotify 各一次，未运行时很快返回 `NOT_RUNNING`），相当于约每分钟最多 60 次子进程创建；某来源进入 denied 缓存后，普通周期只查询另一个健康来源（每轮 1 次 `osascript`），直到用户点击 `Retry` 清空缓存。每次查询都有进程创建、OpenScripting/AppleScript 加载、脚本编译和 Apple Event IPC 开销；经验估计单次常见几十毫秒，但本轮未在 Mac 上实测，不能宣传为“零成本”或对笔记本续航无影响。
  - 脚本内 `with timeout of 1 seconds` 和外层 1.5 秒 `try_wait` 观察阈值降低了常见挂起等待，但受上节管道排空与阻塞回收边界影响，**不能把单轮或单命令总耗时宣称为严格不超过 1.5 秒或 3 秒的硬上限**。唯一能确定的是 worker 串行执行，前一次子进程处理返回前不会启动下一次，因此不会因定时器累积并发子进程。
  - 命令也在同一 worker 串行执行：命令结束后立即补查，期间新命令在 channel 中排队、按序执行。UI 只发命令、从不等待这些子进程。
- **输出分隔符边界**：U+001F 极少出现在真实曲名中，但若元数据确实含 ASCII 31，严格三段解析会拒绝本轮并报 `Unavailable`，不会错位拼接标题和艺术家；内部换行、引号、`|`、逗号均不影响解析。
- **无事件推送/无封面进度**：当前只轮询标题、艺术家和播放状态，不含封面下载解码、进度估算、歌词、系统媒体通知或切歌命令，刻意控制首版复杂度与故障面。

## 8. 真机验收清单（全部待目标机器执行）

以下项目**均未在本开发环境执行**；完成前不得对外宣称 Windows 或 macOS 实机媒体验证通过。

### Windows（至少覆盖 Windows 10 1809 或更高补丁版 + Windows 11）

- [ ] 在 1809（17763）及 Windows 11 上分别启动未打包 Release/Debug 可执行文件；确认不点 `Connect` 前进程无 `aster-media-worker` 活动、无任何媒体控制副作用，窗口置顶/透明正常。
- [ ] 所有播放器关闭时点击 `Connect`：`GetCurrentSession` 空结果进入 `No session`，无旧曲名，展开态无 `Unknown artist`/`Paused`，`Play` 禁用；启动一个支持 SMTC 的播放器开始播放后，无需重新 Connect，1 秒级周期内出现真实标题/艺术家并进入 `Pause`。
- [ ] 在 Spotify、系统媒体播放器、支持 SMTC 的浏览器等来源间播放/暂停并切换焦点会话，记录系统 `GetCurrentSession()` 实际选中的来源；确认旧会话消失时 `track=None` 清掉旧曲名。
- [ ] **AUMID 目标校验与切换竞态**：快照显示会话 A 时点击 `Pause`，在命令排队/执行前把系统当前会话切到 B；确认不会向 B 发送 `TryPause`，命令返回 `CommandFailed` 后补查展示 B 的真实状态并显示 `Playback command failed` + `Retry`。对空 AUMID 会话点击控制确认不盲控并进入 `CommandFailed`。
- [ ] 点击 `Play`/`Pause` 后按钮标签只在 worker 补查回包后改变；人为让会话退出或不支持控制使 `TryPlayAsync`/`TryPauseAsync` 返回 `false`（或失败）时显示 `Playback command failed`，真实 `playing` 不翻转，锁定展开状态不被解开，`Retry` 能立即补查。
- [ ] 非零 COM/WinRT 错误不会被当成 `Ok(None)` 或空字符串静默吞掉：`SourceAppUserModelId`/`Title`/`Artist` 非零错误在查询表现为 `Unavailable` + `Retry`，worker 后续仍能恢复；切歌瞬间 `HRESULT(0)` 空 metadata 显示 `Untitled`/`Unknown artist`（仅此时有健康 `track`）而不是崩溃。
- [ ] 在连接、权限/错误模拟（如平台允许）、锁定展开、悬停预览等状态检查 `Collapse`/`Expand`/`Pause`/`Quit` 焦点与 widget ID 稳定；真实超长标题和歌手名显示省略号且不遮挡按钮。
- [ ] 播放中分别点击窗内 `Quit`、Cmd+Q 或窗口关闭快捷键（Windows Alt+F4）退出：事件循环退出，进程完全消失，没有残留媒体线程阻止退出。

### macOS（Intel 与 Apple Silicon 上按发布形态补测；至少 macOS 13+）

- [ ] 运行 `sdef /System/Applications/Music.app > /tmp/Music.sdef` 与 `sdef /Applications/Spotify.app > /tmp/Spotify.sdef`，核对 `player state`、名称/艺术家属性和 `play`/`pause` 字典定义与脚本一致；核对脚本源码内层错误分支重抛 `-1743`/`-1712`/`-600`/`-609`。
- [ ] **防自启动**：Music 与 Spotify 均未运行时点击 `Connect`，停留并触发多次周期查询、断开后重连、无会话时尝试控件；检查 Dock、Cmd-Tab 和 `pgrep -x Music` / `pgrep -x Spotify`，确认两个 App **一次都没有被启动**。
- [ ] **首次授权弹窗与设置路径**：分别测试 Music、Spotify 首次查询时的 TCC Automation 弹窗；确认允许后读取成功。记录 `cargo run`、终端直接执行 Release 二进制时责任进程在 **System Settings → Privacy & Security → Automation** 中显示的名称；若后续有签名 `.app`，再用最终签名包重复。
- [ ] **来源独立权限降级与 Retry**：
  1. **Music 拒绝 + Spotify 播放**：确认 UI 显示 Spotify 真实标题/艺术家和 `Playing`/`Pause`，footer 有 `Automation permission needed` + `Retry`，点击 `Pause`/`Play` 只控制 Spotify。等待至少 10 秒，确认 Spotify 切歌/暂停仍能在 2 秒级周期刷新，而被拒的 Music 没有每 2 秒重跑 `osascript`（用 `log stream`/进程审计确认）。
  2. **Spotify 拒绝 + Music 播放**：反向重复上一步，确认健康 Music 不被 Spotify `-1743` 清空或拖停，且暂停态 Music 仍按真实 `Paused` 展示与播放控制。
  3. **两者都拒绝**：确认最终 `track=None`、显示权限文案与禁用 `Play`，worker 停靠、两个来源都不继续周期轮询。
  4. 在系统设置中只为被拒来源开启 Automation 后点击 `Retry`：确认不重启 worker、不重新 Connect 即触发两个来源重新探测，恢复无 `issue` 的正常快照；若只开一个仍缺另一个权限且另一来源健康，则回到部分权限提示并继续健康来源轮询。对健康来源控制后立即补查确认仍保留健康 track 与部分权限 footer。
- [ ] **完整命令权限拒绝优先级**：模拟对当前目标 `play`/`pause` 返回 `-1743`，同时让紧随的补查遇到超时/`Unavailable` 或成功返回另一来源曲目，确认最终都显示 `track=None` 的完整 `PermissionDenied`、禁用 `Play` 并停靠，只有 `Retry` 触发 `source.refresh()` 后重查。
- [ ] **不串来源控制**：同时打开 Music（暂停）和 Spotify（播放），确认优先展示 Spotify；暂停 Spotify 后确认保持当前已选来源或按文档回退行为一致；点击 `Pause`/`Play` 后核对只有与当前快照 `app_id` 绑定的那个 App 收到显式 `pause`/`play`，另一个 App 从未收到翻转命令。
- [ ] **特殊文本与长文本**：播放含双引号、竖线 `|`、逗号、换行和首尾空白的标题/艺术家，确认 US 三段解析正确、首尾空白不被 `trim` 掉；用超长中英文标题测试 100%/125%/150%/200%/225% 文本缩放下省略号、按钮不重叠、点击命中正确。
- [ ] **退出/超时错误不伪装成空标题播放**：查询读取 metadata 时让目标退出/连接失效（`-600`/`-609`）或制造 Apple Event 超时（`-1712`），确认错误被内层重抛、映射为 `NotRunning`/`Unavailable`，**不会**出现 `Untitled` + `Unknown artist` + 可点击 `Pause` 的假播放态；确认正常路径无残留直接子进程，同时刻最多只有一个 `osascript` 子进程。若测试极端管道阻塞或内核不可中断退出，不把 1.5 秒当作回收段绝对硬上限来判定（见第 6、7 节已知边界）。
- [ ] **性能与间隔实测**：在播放器播放状态下执行 `time (for i in {1..30}; do /usr/bin/osascript -e 'tell application "Music" to player state as string' >/dev/null; done)` 记录基线；再观察 Aster Island 默认 2 秒轮询间隔下 CPU/能耗和进程创建情况，确认没有重叠调用或稳态 UI 空转 wake（CPUI Waker 只在快照变化/命令或 Refresh 强制反馈时触发）。
- [ ] **关闭退出**：播放中点击 `Quit`、按 Cmd+Q、关闭最后一个窗口，确认 `App::update` 的 `windows.is_empty()` 分支正常 `app.quit()`，应用进程消失且无遗留 `osascript` 子进程。
