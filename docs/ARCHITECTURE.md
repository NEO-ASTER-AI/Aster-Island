# 架构与窗口/媒体行为

Aster Island 当前是一个单 Cargo 包、单 CPUI 0.4.3 窗口的应用。代码结构：

- `src/main.rs`：窗口选项、`Island` 悬停/锁定/焦点/尺寸状态机、紧凑与展开视图绑定，以及离屏 `cpui-test` 契约测试。它只通过 `MediaBridge` 观察和发送命令，不直接调用 GSMTC 或子进程。
- `src/media.rs`：跨平台纯数据契约（`TrackInfo`、`MediaSnapshot`、`MediaIssue`、`MediaCommand`）、`MediaSource` trait、`MediaPhase`、`MediaBridge`、worker 循环和平台 factory 分发；非 Windows/macOS 平台内联回退为 `Unavailable`，不触碰 OS。
- `src/media/windows.rs`（`#[cfg(windows)]`）：GSMTC + 专属线程 MTA COM 实现。
- `src/media/macos.rs`（`#[cfg(target_os = "macos")]`）：白名单 Music/Spotify 的 AppleScript + `/usr/bin/osascript` 实现，纯 `std`，无 JSON 依赖。

不依赖 `cpui-desktop`、async runtime（无 tokio/futures executor）或额外序列化 crate。后台通信只用 `std::sync::mpsc`、普通 `std::thread` 和 CPUI `Waker`；跨线程消息只包含 `String`、`bool`、`Option` 和普通枚举/结构体，WinRT COM/WinRT 接口对象从不跨线程传给 UI。

## 媒体生命周期与线程模型

### Factory 注入与显式 Connect

`main()` 是唯一注入生产平台 factory 的地方：

```text
main() -> Island::with_media_factory(media::platform_factory())
```

`Island::default()` 使用 `MediaBridge::default()`，其中 factory 被显式调用时也只返回 `MediaIssue::Unavailable`，因此 `Harness` 或预览测试即使误点 `Connect` 也不会调用 WinRT 或 `/usr/bin/osascript`。测试可再通过内部 `with_test_launcher` 把 worker 启动替换为纯 channel 捕获（`FakePeer`），完全不创建后台线程。

启动时 `MediaBridge` 处于 `MediaPhase::Disconnected`，`track=None`、`issue=None`，`cmd_tx`/`evt_rx` 都不存在，不 spawn 线程。唯一启动 worker 的入口是 `MediaBridge::connect(waker)`：

1. 若当前为 `Connecting` 或 `Connected` 且 `cmd_tx` 仍在，立即返回（幂等，防同一点击/立即帧重复 spawn）。
2. 仅在 `Disconnected` 或 `Stopped` 继续：丢弃任何残留旧通道，创建新的 `(cmd_tx, cmd_rx)` 和 `(evt_tx, evt_rx)` 无界 channel，同步落账 `cmd_tx`/`evt_rx` 并把 `phase` 设为 `Connecting`，然后调用 launcher spawn 线程。
3. 生产 launcher 用 `thread::Builder::name("aster-media-worker").spawn(...)`；返回 `Err`（创建线程失败）时返回 `false`，`MediaBridge` 转入 `Stopped`/`WorkerStopped` 而不是 panic。测试 launcher 同步把新 channel 端点存入 `FakePeer` 列表并返回 `true`，使启动计数同步可断言。

### Worker 循环

factory 在 **worker 线程内部**执行，返回 `Result<Box<dyn MediaSource>, MediaIssue>`。`MediaSource` 是只在 worker 内可变借用的串行接口：

```rust
pub(crate) trait MediaSource: Send {
    fn snapshot(&mut self) -> Result<MediaSnapshot, MediaIssue>;
    fn set_playing(&mut self, app_id: &str, playing: bool) -> Result<(), MediaIssue>;
    fn refresh(&mut self) {}
}
```

`MediaSnapshot` 语义：

```text
TrackInfo { app_id, title, artist, playing, source_label }
MediaSnapshot { track: Option<TrackInfo>, issue: Option<MediaIssue> }
MediaIssue = PermissionDenied | PartialPermissionDenied | CommandFailed | Unavailable | WorkerStopped
MediaCommand = SetPlaying { app_id, playing } | Refresh | Shutdown
```

核心循环语义：

- `Ok(MediaSnapshot { track, issue })` 原样作为查询快照，因此可表达 `track=Some(健康曲目), issue=Some(PartialPermissionDenied)`；`Err(issue)` 统一读作 `MediaSnapshot { track: None, issue: Some(issue) }`。
- 若 `source` 尚未建立，调用 `factory()`：成功后立即初始查询；失败则发送 `MediaSnapshot { track: None, issue: Some(issue) }`（先 send 后 wake），并阻塞在 `wait_for_refresh(cmd_rx)`。初始化失败不会 panic，也不会在每个 tick 上无间隔重跑 factory；收到 `Refresh` 后下一轮重新调用 factory。
- 周期等待使用 `cmd_rx.recv_timeout(poll_interval)`，Windows 为 **1 秒**，macOS 为 **2 秒**（上一轮完成并处理完命令后的间隔，不追赶积压）：
  - `SetPlaying { app_id, playing }` 一到立即调用 `set_playing(&app_id, playing)` 并**紧接着补查一次** `snapshot()`。**命令权限错误优先级最高**：命令返回 `Err(PermissionDenied)` 时，无论补查返回 `Err(Unavailable)` 还是成功真实曲目，最终快照都强制为 `{ track: None, issue: Some(PermissionDenied) }` 并停靠。普通 `CommandFailed`（含后端 `Unavailable` 的规范化）只在补查 `issue=None` 时附加到快照上，从而保留补查到的真实曲目和 `playing`；补查自身已有 `issue`（如部分权限提示）时不覆盖它。
  - `Refresh` 在查询前先调用 `source.refresh()`（默认 no-op；macOS 清空 denied 来源缓存），随后立即查询并以 `force=true` 发送完成反馈。`Shutdown` 或命令通道 `Disconnected` 立即退出循环。
  - 普通 `Timeout` 查询产生的 `MediaSnapshot` 只有与 `last_sent` 不同才调用 `emit_snapshot` 发送；显式命令/`Refresh`/初始查询用 `force=true` 发送一次完成反馈。
- `emit_snapshot` 严格执行 **先 `evt_tx.send` 成功后 `waker.wake()`**，只有发送成功才更新 `last_sent`；发送失败（UI 接收端已消失）直接退出 worker。CPUI 收到 `Event::Wake` 会先执行 `App::update` 再绘制所有窗口；对已销毁事件循环调用 `wake()` 在 CPUI 内部安全忽略错误。
- **完整权限停靠，部分权限不停靠**：只有待发送快照 `issue == Some(PermissionDenied)` 才进入 `cmd_rx.recv()` 阻塞循环，不再触发 `recv_timeout`；期间忽略 `SetPlaying`，收到 `Refresh` 后先 `source.refresh()` 再立即查询，收到 `Shutdown`/通道断开则退出。`PartialPermissionDenied` 有健康曲目时**不进入停靠**，继续周期查询健康来源并允许控制。初始化失败（无论 `Unavailable` 还是 `PermissionDenied`）同样停靠等待 `Refresh`/`Shutdown`，避免 factory 失败紧循环。
- 查询返回普通 `Unavailable` 或带健康曲目的 `PartialPermissionDenied` 时，worker 保持存活，后续周期可自愈，用户也可 `Retry` 立即触发 `Refresh`。所有 `track=None` 快照在 UI 侧都是全量替换，立即清除旧曲名与播放状态。

### `MediaBridge`（UI 侧）与状态映射

`MediaBridge` 只在 UI 线程持有，字段包含 `phase`、`track`、`issue`、可选的 `cmd_tx`/`evt_rx`、`factory` 和 `launcher`。`track` 与 `phase` 分离：连接状态不能用 `track.is_some()` 代替。

- `poll()`：显式 `while` + `try_recv` 排空快照队列。`Ok(snapshot)` 全量替换 `track`/`issue` 并置 `phase = Connected`；`Empty` 结束本轮；`Disconnected` 调用 `mark_stopped()`。刻意不用 `try_iter()` 是因为它无法区分 `Empty` 和 `Disconnected`。
- `set_playing(playing)`：从当前 `track` 取 `app_id`，发送 `SetPlaying { app_id, playing }`，不修改 `self.track`；`send` 失败（对端已退出）调用 `mark_stopped()`。
- `retry()`：向仍存在的 `cmd_tx` 发送 `MediaCommand::Refresh`，不本地清除 `issue`；发送失败同样 `mark_stopped()`。
- `mark_stopped()`：丢弃并置空两侧 channel，`track=None`、`issue=Some(WorkerStopped)`、`phase=Stopped`；只操作 `media` 自身字段，不改 `expanded`/`locked`/焦点。launcher 同步返回 `false` 也走同一 `mark_stopped()`，之后 `Connect` 可再次启动。重连或 `Stopped` 会 drop 旧 `evt_rx`、换新 receiver；即使旧 worker 仍持有旧 `evt_tx`，旧 sender 发送也只会失败并退出，不能写入新 channel 污染新 UI（有跨重连持有旧 sender 的单元与 UI 测试覆盖）。
- `Drop for MediaBridge`：取出 `cmd_tx` 发送 `Shutdown` 后 drop sender，并 drop `evt_rx`。**从不调用 `join()`**，`JoinHandle` 在 launcher 中即被分离，因此即使 worker 卡在 WinRT `.join()` 或 macOS 子进程阻塞回收中，UI Drop 也立即返回。

UI 集中按 `phase`/`issue`/`track` 派生标题、副行、footer 和按钮，不在无曲目时合成艺术家或紫色播放状态：

| `phase` / `issue` / `track` | UI 播放槽与状态 |
|---|---|
| `Disconnected` | 操作槽为 `Connect`；标题 `Not connected`、副行 `Connect media`；footer `Media disconnected` |
| `Connecting` | `Play` 禁用；标题 `Connecting…` / footer `Connecting to media`；无 `Paused`/`Unknown artist` |
| `Connected`, `track=Some`, `issue=None` | 显示真实标题/歌手（空字段才用 `Untitled`/`Unknown artist`）和真实 `Pause`/`Play`；footer `Connected · {source_label}` |
| `Connected`, `track=None`, `issue=None` | `No session`；无 `Unknown artist`、无紫色 `Paused`/`Playing`；`Play` 禁用；footer `No active media session` |
| `Connected`, `issue=PartialPermissionDenied`, `track=Some` | **健康来源的真实标题、艺术家、`playing` 和可用 `Pause`/`Play`**；紧凑副行仍是 `Now playing`/`Paused`；footer `Automation permission needed` + `Retry` |
| `Connected`, `issue=PermissionDenied` | 完整权限失败 `track=None`：`Permission needed` / footer `Automation permission needed` + `Retry`；`Play` 禁用；不渲染 `Paused`/`Unknown artist` |
| `Connected`, `issue=Unavailable` | `Unavailable` 状态文案；`Play` 禁用；footer `Media temporarily unavailable` + `Retry`；无 `Paused`/`Unknown artist` |
| `Connected`, `issue=CommandFailed`, `track=Some` | 保留真实曲名和真实 `playing`；`Play`/`Pause` 可继续发命令；`Playback command failed` + `Retry` |
| `Connected`, `issue=CommandFailed`, `track=None` | 紧凑态显示 **`Command failed`**（副行 `Playback command rejected`），展开态显示 phase/issue 状态行；`Play` 禁用；footer `Playback command failed` + `Retry` |
| `Stopped` | `Media stopped` / footer `Media worker stopped`；操作槽重新出现 `Connect`；无 `Paused`/`Unknown artist` |

展开态只有 `track=Some` 才渲染艺术家行（含健康曲目空 artist 的 `Unknown artist`）和紫色 `Playing`/`Paused` 行；`track=None` 时第二行改为 phase/issue 短状态文案，不渲染紫色播放状态行。`can_control_playback` 要求 `phase == Connected`、`track.is_some()` 且 issue 不是完整 `PermissionDenied`/`Unavailable`/`WorkerStopped`，所以 `PartialPermissionDenied` 和 `CommandFailed + track=Some` 不误禁用控制。

`Island` 在 `frame` 开头和 `App::update` 中都会调用 `media.poll()`（`App::ui` 调用 `frame`，所以生产帧和 `cpui-test::Harness::frame()` 都能排空 channel）。`App::update` 同时保留默认空窗口退出契约：

```rust
fn update(&mut self, app: &mut cpui::AppControl<'_>) {
    self.media.poll();
    if app.windows().is_empty() {
        app.quit();
    }
}
```

因此 `Quit` 继续使用 `ui.close_window()` 后仍能退出事件循环和进程。媒体轮询不使用 `ui.request_repaint_after`，只通过 worker 的 `Waker` 驱动必要更新。

## 平台媒体后端

### Windows：GSMTC（最低 Windows 10 1809 / 10.0.17763）

Cargo 只在 Windows 下直接依赖 `windows = "=0.62.2"`，features 精确为 `Media_Control` 和 `Win32_System_Com`（不开 `Win32_System_WinRT`）。

- 专属 worker 线程里先 `CoInitializeEx(None, COINIT_MULTITHREADED).ok()`，成功后由 `ComGuard` 配对 `CoUninitialize()`（`S_FALSE` 同样配对）。局部变量 `_com` 声明在 `manager` 前，结构体字段 `manager` 声明在 `_com` 前（Rust 字段按声明顺序析构），确保 WinRT manager/session 比 COM apartment 先释放。不使用 `RoInitialize`。
- `RequestAsync().and_then(|op| op.join())` 在 worker 上阻塞获取并缓存 manager；`MediaSource` 的 session 对象不跨线程。
- `GetCurrentSession()` 在 windows-rs 0.62.2 返回 `Result<Session>`：null ABI 变成 `Error::empty()`，`.code() == HRESULT(0)` 时专门映射为 `Ok(None)`；其他非零错误原样返回并映射为 `Unavailable`（命令为 `CommandFailed`），绝不 `.ok()` 吞掉。
- 字符串属性经纯 helper `property_text(result, failure_issue)` 处理：`Ok` 转字符串、`Err` 且 `HRESULT(0)` 才降级为空字符串，其他非零错误返回指定 issue。查询的 `SourceAppUserModelId`/`Title`/`Artist` 非零属性错误因此返回本轮 `Unavailable`，不再 `unwrap_or_default` 吞错；`TryGetMediaPropertiesAsync` 或 `.join()` 的 `HRESULT(0)` 空结果才给空标题/艺术家。`PlaybackStatus` 仅 `Playing` 为真，`source_label` 固定 `"System media"`。
- AUMID 规范化统一由纯函数 `normalize_app_id` 完成：空 AUMID 映射为 `windows.unknown-session` 占位。`command_matches_session` 要求规范化后非占位符且双方相等；空 AUMID 的共享占位符不是稳定唯一身份，不能拿来匹配/盲控任意当前未知会话。
- **控制目标校验与竞态**：`set_playing` 执行时重新取当前 `session`，读取其 AUMID（非零错误映射 `CommandFailed`）并与命令 `app_id` 比对；无会话、不匹配或占位 ID 都在调用 `TryPlayAsync`/`TryPauseAsync` 前返回 `CommandFailed`。通过后只在**同一已校验 `session` 对象**上发起异步 Play/Pause，不会重取并控制刚切换的新当前会话 B。若 UI 点击 A 后当前会话已变 B，补查会把 B 的真实曲目和 `CommandFailed` 一并送回 UI。OS 没有全局原子“当前会话锁”，但代码不会把命令重定向给 B。
- `Ok(false)` 和异步/调用错误都映射为 `CommandFailed`，UI 不做乐观翻转。已知边界：`.join()` 无超时参数，异常会话可能让 worker **永久**阻塞；本轮不改为可取消/有期限等待，也不增加 bridge 强制重置入口。`Connecting`/`Connected` 且 `cmd_tx` 仍在时 `connect()` 幂等返回，因此卡死期间 UI 无法靠再次点击 `Connect` 恢复；UI 线程和 `Drop` 本身不会被 `.join()` 卡住，进程退出时 OS 回收残留线程。

### macOS：AppleScript（仅 Music 与 Spotify）

- 白名单 `Player` 只有两个变体：Music（`com.apple.Music`）与 Spotify（`com.spotify.client`）。`app_id` 用于和 UI 命令绑定；不使用私有 `MediaRemote`，不支持浏览器或其他 App。
- 只运行 `Command::new("/usr/bin/osascript").arg("-e").arg(script)`，`stdin` 为 null，不经 shell。脚本源码由白名单常量生成，不含 `launch`、`run`、`activate` 或 `playpause`；查询前检查 `is running`，`tell` 包在 `with timeout of 1 seconds` 中。
- 查询脚本内层 metadata `try` 只对普通“无当前曲目”错误回退空字符串；对 **`-1743`、`-1712`、`-600`、`-609` 全部重抛**，让超时/退出/权限错误进入 stderr 数字分类，不再把 `-1712`/`-600`/`-609` 吞成空标题且 `playing=true` 的成功快照。脚本测试直接断言四个重抛码存在。未运行输出精确 `NOT_RUNNING`。
- 正常输出格式为 `state` + U+001F + `title` + U+001F + `artist`。Rust 严格校验 UTF-8、恰好 3 段、状态白名单，只移除末尾一个换行而不 `trim()`；非法输出为 `Unavailable`。
- **子进程 deadline 的准确边界**：外层每 20 ms `try_wait()`，目标观察 deadline 为 **1.5 秒**；观察到退出后 `wait_with_output()`，超时/`try_wait` 错误时尝试 `kill()` 并阻塞 `wait()`。当前**未实现子进程存活期间的并发 stdout/stderr reader**（本轮明确排除该改造）：超大输出可能填满 OS 管道阻塞子进程并被误判为超时。并且超时分支的 `wait()` 与正常分支的 `wait_with_output()` 不受 1.5 秒硬约束，所以 **1.5 秒不是回收阶段绝对硬 deadline**。能保证的是同一串行 worker 不会并发启动多个子进程；常规路径会回收直接子进程。
- stderr 按数字边界识别 `-1743`（`PermissionDenied`）、`-600`/`-609`（查询视为 `NotRunning`、命令视为 `CommandFailed`）、`-1712` 与外层超时/spawn/非法输出（查询 `Unavailable`、命令 `CommandFailed`）。
- **按来源独立降级与 denied 缓存**：`MacosMediaSource` 记录返回 `-1743` 的 `Player`；普通周期跳过缓存中的 denied 来源（减少重复 Apple Event/子进程和系统提示），健康来源照常查询。`select_snapshot` 优先 `playing`（同播时 Music 固定优先），无播放保持已选暂停来源或回退另一可用来源：
  - 有可用健康曲目时返回 `Ok(MediaSnapshot { track: Some(track), issue })`，若另一来源本轮或缓存中为权限拒绝则 `issue=Some(PartialPermissionDenied)`，不丢曲、不停靠；无曲目且存在权限拒绝时返回完整 `Err(PermissionDenied)` 停靠；无曲目无权限但有 `Unavailable` 返回 `Err(Unavailable)`；全部明确 `NotRunning` 才 `track=None, issue=None`。
  - `MediaSource::refresh()` 清空 denied 缓存；worker 在显式 `Refresh`（包括 `Retry` 和停靠后 `Refresh`）前先调用它，随后重新查询 Music 与 Spotify 两个来源。
- `set_playing` 根据命令 `app_id` 反查白名单 `Player`（非法 ID `CommandFailed`），只向该 App 的 `is running` 保护脚本发送显式 `play` 或 `pause`；返回 `NOT_RUNNING` 算 `CommandFailed`。若脚本返回 `-1743`，缓存该来源并返回 `PermissionDenied`；worker 随后的补查即便查到另一健康来源曲目，也按命令权限优先级覆盖为完整 `PermissionDenied` 并等待 `Refresh`。

平台细节、轮询成本与未执行的真机清单见 [MEDIA.md](MEDIA.md)。

## 状态与交互状态机（窗口/悬停/锁定/焦点）

`Island` 保存展开状态 `expanded`、锁定状态 `locked`、悬停边沿与计时字段（`hovered`、`hover_started`、`left_at`）、一次性焦点转移请求 `pending_focus`、分开维护的窗口尺寸缓存 `applied_size` 和工作区缓存 `applied_work_area`，以及独立的 `media: MediaBridge`。**不再保存本地 `playing` 布尔值**；播放状态始终由 `self.media.track()` 的 `track.playing` 派生。

- **尺寸与结构**：紧凑态基准 `320 × 60`；展开态基准 `380 × 240`。紧凑态依次为图标、96 宽截断标题/状态列、spacer、操作槽（`Connect` 或 `Play`/`Pause`）、`Expand`；展开态依次为顶行（`Now playing` + `Collapse`）、媒体行（图标 + 250 宽截断标题/艺术家/播放状态列）、底部状态行（固定短文案 + 可选 `Retry`）、底部操作行（操作槽 `Connect` 或 `Play`/`Pause` + `Quit`）。所有标题/艺术家/状态文本用 `.truncate()` 配合固定 `.w(...)`，footer 文本用 `.truncate().w_fill()`。
- **悬停预览与锁定**：
  - 根容器通过 `children_with_response` 提供整个胶囊区域的 `hovered()`。进入边沿记录 `hover_started = ui.elapsed()`，累计满 300 ms 后展开且 `locked = false`。
  - 未锁定预览在指针离开时记录 `left_at`，满 400 ms 后收起；重新进入会清除 `left_at` 取消收起。
  - 点击 `Expand` 设置 `expanded = true, locked = true`；锁定态移出不收起，面板内发送播放命令或接收快照、`PartialPermissionDenied`、`CommandFailed`、`No session`、断线都不修改 `locked` 或 `expanded`。
  - 点击 `Collapse` 或按 `Esc`（`ui.take_key(Key::Escape)`）执行收起并设置 `locked = false`，清空悬停计时；收起后若指针仍在胶囊内，需移出再移入才会触发下一次悬停展开。
- **定时唤醒而非 UI 轮询**：只在存在待完成的悬停/离开计时器时调用 `ui.request_repaint_after(remaining)`。媒体 `poll()` 本身不请求定时唤醒；稳态相同快照不触发 worker `Waker::wake()`，所以锁定后无鼠标活动和媒体变化时保持 `repaint == false`、`wake == None`。
- **焦点交接、ID 与视图隔离**：
  - 点击 `Expand`、`Collapse` 或按 `Esc` 通过 `pending_focus` 在新视图渲染出替代按钮后调用 `ui.focus(&response)`（`Collapse` ↔ `Expand`）。`media.poll()` 从不设置 `pending_focus` 或调用 `ui.focus`。
  - 紧凑与展开分支保留 `ui.key("compact", …)` / `ui.key("expanded", …)`，隔离两棵子树的控件 ID。
  - 紧凑态 `Connect` 与 `Play`/`Pause` 在同一 Kind 槽位二选一；展开态底部操作行同理。`Retry` 只在底部状态行自己的子 `row()` 作用域中声明。因为 CPUI `next_id` 按“父作用域 + Kind + 同类序号”生成，`Connect`/`Retry` 的出现/消失和 `Play`↔`Pause` 文案切换都不会改变 `Collapse`、`Expand`、`Quit` 或播放按钮的 widget ID。测试直接比较了前后帧的 `Element.id`。
  - `.disabled(true)` 的 `Play` 不在 Tab 焦点链中且不能激活，符合完整权限/连接中/无会话时禁用播放的要求（部分权限且有健康 track 时保持启用）。窗口 `.focused(false)` 使启动不激活窗口、不抢前台应用焦点；点击按钮后窗口照常获得焦点和键盘输入。

## 窗口约束与平台边界

创建窗口时启用 `transparent(true)`、`decorations(false)`、`always_on_top(true)`、`resizable(false)`、`skip_taskbar(true)`、`focused(false)` 和 `Appearance::Dark`：

- `skip_taskbar(true)` 仅在 Windows 接线；macOS 忽略它，应用仍出现在 Dock 和 Cmd+Tab 中。
- 独占全屏应用、系统菜单、锁屏/安全桌面的层级由 OS 决定。
- 窗口不可拖拽：没有调用 `.drag_window()` 或 `ui.drag_window()`；跨显示器迁移依赖系统随后触发当前 `work_area` 重新居中。
- 非原生刘海容器：macOS 未向普通应用开放 iOS Dynamic Island API，窗口位于菜单栏下方 `work_area.y + 12`，不在物理刘海内。

## 尺寸同步与系统文本缩放

内容基准尺寸由 `island_size(expanded, ui.theme().text_scale)` 计算，宽高随 `text_scale` 线性缩放（保留 `TextScale::System`）。当放大后的内容在较小 `work_area` 放不下时：

```text
fit = clamp(min(work_area.w / content_w, (work_area.h - TOP_MARGIN) / content_h), 0.05, 1.0)
window_size = (content_w * fit, content_h * fit)
```

`window_monitor()` 为 `None` 或正常大屏时 `fit = 1.0`。外层包在 `ui.stack().fill().scale(fit)` 中，CPUI 按 `1/fit` 给子树本地布局空间，再把绘制、命中测试、焦点和无障碍矩形统一按 `fit` 映射到窗口坐标。固定局部宽度 `96` / `250` 位于未按 fit 缩放的内容坐标系内，因此窗口拟合缩放时文本与按钮按同一比例缩放。

## 尺寸与位置分离缓存

`plan_window_sync(target_size, work_area, applied_size, applied_work_area)` 是纯决策函数：

1. **尺寸缓存 `applied_size`**：只在目标尺寸与上次已请求尺寸不同时调用 `ui.set_window_size` 并更新 `applied_size`。
2. **位置缓存 `applied_work_area`**：仅当 `work_area` 为 `Some` 且（`work_area` 元组变化或本轮发出了尺寸变更）时，计算 `top_center(work_area, target_width)` 发出 `set_window_position`。
3. **resize 后位置次帧确认**：只要发出了 `set_size`，本轮输出的 `applied_work_area` 保持 `None`；下一帧尺寸不再变化时再单独补发一次 `set_position` 并确认缓存；第三帧起稳态不再发 `resize`/`position`。
4. **None 清除位置缓存**：`work_area` 为 `None` 时输出 `applied_work_area=None`，恢复 `Some` 后补定位。
5. **同尺寸工作区变化重定位**：任务栏/Dock 位置、分辨率、缩放或目标宽度变化都会重定位；稳态不重复请求。

定位公式：`x = work_area.x + max(work_area.w - window_width, 0) / 2`，`y = work_area.y + 12`。

macOS AppKit `setContentSize` 保持左下角 origin 不变，而 `move_window` 在 `request_inner_size` 前执行，因此展开/收起当帧高度变化可能移动左上角；次帧补一次 `set_position` 是为此设计的容错。原生最终落点仍需在 macOS 真机确认。

## 验证边界

当前 Linux 环境的测试证据：

- `cargo test --locked` 本地 **32 个测试全部通过**（覆盖原交互契约以及新增 worker/bridge/UI 回归）；Windows target 另含 3 个纯单测（`HRESULT(0)` 判定、`property_text` 错误映射、AUMID 规范化与匹配，共 35 个），macOS target 另含 6 个纯单测（脚本白名单与四错误码重抛、解析、stderr 分类、来源选择、单来源拒绝保留健康曲目、denied 缓存跳过与 `refresh` 重探测，共 38 个）；平台测试在对应 target 的 `--all-targets` clippy 中编译，原生 CI 执行。
- 跨目标执行了 `x86_64-pc-windows-msvc`、`x86_64-apple-darwin`（以及 `aarch64-apple-darwin`）的 `cargo clippy --all-targets --locked -- -D warnings`，确保平台专属代码与平台测试代码在 `-D warnings` 下编译且无 `dead_code`；另执行 Linux `cargo build --release --locked`。
- 测试不依赖真实媒体或固定 `thread::sleep`：UI 测试通过 `FakePeer` channel 同步发送快照和断言命令；worker 测试用脚本化假 source 阻塞在测试提供的响应 channel 上，以 `recv_timeout` 作超时护栏。新增回归明确覆盖：`SetPlaying` 权限拒绝被补查 `Unavailable`/成功曲目覆盖的防护、`PartialPermissionDenied` 继续轮询与控制及 `Refresh` 调 `source.refresh()`、launcher 返回 `false` 后 `Stopped` 重连、重连后持有旧 `evt_tx` 发送不污染新 UI、等待第 6 次查询后验证第 5 次已完成去重、无 track 各 phase/issue 无假 `Paused`/`Unknown artist`、紧凑 `CommandFailed + track=None` 与部分权限 UI 组合。虚拟悬停时间仍用 `ui.elapsed()` + `Harness::advance`。

**这些证据不证明实机媒体行为**：未在 Windows 实机跑 GSMTC，未在 macOS 实机执行 `osascript` 或触发 Automation TCC 权限流程，也未完成 VoiceOver/UIA 实机认证或原生窗口位置/多显示器实测。上线前必须完成 [MEDIA.md](MEDIA.md) 中列出的真机清单。
