# 竞品对比与本轮取舍

本文基于对产品官网、官方 FAQ/Changelog、官方 GitHub README/Release 与部分窗口源码的只读核验整理，**未下载或真机实测这些产品**。表中“已核实”指官方材料明确写明；“未核实/未见说明”表示本次官方材料不足以确认，不代表产品绝对没有该功能。官网与版本更新较快，采购或立项前应再试用复核。

## 五款产品对比

| 产品（平台） | 紧凑 / 展开形态 | 媒体能力 | 悬停与展开交互 | 多显示器 | 文件能力 |
|---|---|---|---|---|---|
| **NotchNook**（macOS / Windows，商业） | 紧凑 Nook 常驻顶部/刘海或 Windows 顶部自绘 pill；展开为可重排小组件面板（Pro 含 Live Activities、歌词、会议/agent 进度等） | 已核实：Apple Music/Spotify 播放控制、封面、歌词，可选跟随媒体来源（需 Automation 权限）；Windows 版亦有音乐小组件 | 已核实：悬停或触控板下滑打开（Windows 指到屏幕顶部打开）；未见官方给出可调延迟毫秒数的统一说明 | 已核实：支持无物理刘海外接屏、可选在哪些屏幕显示；Windows 支持每屏独立岛；建议热插拔后检查 | 已核实（Mac）：持久 Tray 拖入/拖出、AirDrop、文件转换，Pro 分类 Pockets；Windows 官方明确无 AirDrop 对应实现 |
| **Alcove**（macOS 15+，商业） | 紧凑活动态 + 展开态，支持多 Live Activity 切换、日历活动、AirPods 电量提醒 | 已核实：宣称 system player 全来源，支持播放/随机/循环、进度/倍速、歌词/播客标识；日志注明 Spotify 部分能力依赖 AppleScript | 已核实：悬停展开且 hover duration 可调、空闲活动恢复；支持下滑循环活动、滑动关闭等手势 | 已核实：首选显示器配置、日志含 `show notch on all displays`、无刘海屏胶囊/模拟刘海、合盖模式 | **未确认**当前正式版有完整文件架：旧日志称 tray 仍在完善，后续版本提到未来 tray 更新 |
| **MediaMate**（macOS，付费） | 偏事件驱动 HUD：音量、亮度、键盘背光和切歌时弹出，可定制时长；Notch 主题支持悬停刘海显示 Now Playing | 已核实：音量/亮度 HUD 为核心，支持 Apple Music/Spotify 与 system-wide 选项、±15s；官方记录 macOS 15.4 私有 API 收紧导致部分 App 媒体控制无法保证 | 已核实：刘海悬停与 Now Playing 悬停展开均可开关 | 已核实：有刘海/无刘海显示器可选不同样式；日志持续修复多屏位置与避免所有屏同时弹 HUD | 未见文件架或文件拖放证据（旧日志 “Drag support” 指 HUD 拖动） |
| **boring.notch**（macOS，开源） | 紧凑刘海，活动短暂展开（如切歌 Sneak Peek）；展开面板含音乐、日历、文件架、镜子等标签页 | 已核实：播放控制、封面色彩与可视化；macOS 15.4+ Now Playing 借助开源 MediaRemoteAdapter，另有 Apple Music/Spotify 等专用控制器 | 已核实：`Open notch on hover` 开关与 0–1s 延迟可调；双指下滑开/上滑关手势开关、全局快捷键 | 已核实（源码）：`showOnAllDisplays`、首选屏幕 UUID、跟随主屏、插拔监听、每屏窗口检测；`.mainMenu + 3` 等特殊窗口层级 | 已核实：File Shelf 拖入暂存、拖出/分享与 AirDrop，源码有持久化与临时文件存储 |
| **DynamicWin**（Windows，开源 C#/SkiaSharp） | 常驻小部件（时间、音乐可视化等），悬停岛体打开大组件或点 Tray 打开文件托盘 | 已核实（README 勾选）：Media Playback Widget、Spotify 桌面曲名/歌手检测、音乐可视化；无系统媒体控制跨来源承诺 | 已核实：悬停打开组件；作者警告交互过快可能菜单变空需移开鼠标恢复、代码正重写 | 未核实：README 未明确说明多显示器策略与全屏隐藏策略 | 已核实：文件拖到岛加入 File Tray、拖出前保留；README 警告从托盘移除可能删除文件导致原 App 找不到文件；“类 AirDrop”仅为未来设想 |

> 通知与系统集成说明：以上产品的“Live Activities / 通知”宣传不等于接管系统通知中心（例如 boring.notch README 仍将 Notifications 标为考虑中）。NotchNook Mac、Alcove、boring.notch 的部分 HUD/全屏能力依赖 macOS 辅助功能权限；Alcove FAQ 明示依赖私有 API 有随系统更新失效的风险。

## 已核实来源 URL

- **NotchNook**：
  - 产品页：https://lo.cafe/notchnook/ 、Pro 页：https://lo.cafe/notchnook/pro/ 、Windows 专页：https://lo.cafe/notchnook/windows/
  - 首次使用（悬停/下滑）：https://lo.cafe/journal/notchnook-first-48-hours/
  - 音乐来源与权限：https://lo.cafe/journal/music-in-the-mac-notch/ 、https://lo.cafe/journal/notchnook-macos-permissions/
  - 多屏与文件：https://lo.cafe/journal/notchnook-on-two-displays/ 、https://lo.cafe/journal/a-file-handoff-with-notchnook/
- **Alcove**（官方当前域名为 `tryalcove.com`）：
  - 官网与 FAQ：https://tryalcove.com/ 、https://tryalcove.com/faqs
  - Changelog：https://tryalcove.com/changelog
- **MediaMate**（原 `wouter01.github.io/MediaMate/` 在核验时返回 404，以作者 GitHub Releases 为准）：
  - Releases 总页：https://github.com/Wouter01/MediaMate-Releases/releases
  - 多屏样式 v3.1.0：https://github.com/Wouter01/MediaMate-Releases/releases/tag/v3.1.0_256
  - 悬停选项/±15s v3.5.0：https://github.com/Wouter01/MediaMate-Releases/releases/tag/v3.5.0_278
  - macOS 15.4 限制 v3.7.0：https://github.com/Wouter01/MediaMate-Releases/releases/tag/v3.7.0_294
  - 刘海悬停显示 v3.8.3：https://github.com/Wouter01/MediaMate-Releases/releases/tag/v3.8.3_319
- **boring.notch**：
  - 官网：https://www.boringnotch.com/
  - README（Roadmap 勾选状态）：https://github.com/TheBoredTeam/boring.notch/blob/main/README.md
  - 窗口层级源码：https://github.com/TheBoredTeam/boring.notch/blob/main/boringNotch/components/Notch/BoringNotchWindow.swift
  - 多屏/顶部定位源码：https://github.com/TheBoredTeam/boring.notch/blob/main/boringNotch/boringNotchApp.swift
  - 悬停/手势设置源码：https://github.com/TheBoredTeam/boring.notch/blob/main/boringNotch/components/Settings/SettingsView.swift
- **DynamicWin**：
  - README（Features、Known Issues、重写声明）：https://github.com/FlorianButz/DynamicWin/blob/main/README.md

## 本轮选择的功能

交互基线轮建立了跨平台共享的悬浮交互（仍不加 `cpui-desktop`）：

1. **统一悬停预览与点击锁定状态机**：300 ms 悬停展开未锁定预览、400 ms 移出仅收起未锁定预览、点击 `Expand` 锁定、`Collapse`/`Esc` 收起并解锁；用 `ui.elapsed()` + `request_repaint_after` 按需唤醒，稳态不空转。对应 NotchNook / Alcove / boring.notch 的悬停与预览防丢上下文共性。
2. **文本缩放自适应与紧凑文本按钮**：窗口宽高默认随 `ui.theme().text_scale` 缩放，避免 Windows 辅助功能文本放大裁切；小 `work_area` 放不下放大内容时以同一 `fit` 缩小窗口并用 CPUI `scale(fit)` 缩放内容（保持 `TextScale::System`），保证右侧操作不越出屏幕；紧凑态使用可见短文本按钮去掉窗内 tooltip 遮挡。
3. **键盘焦点闭环与不抢启动焦点**：`focused(false)`，显式展开/收起后焦点落在 `Collapse`/`Expand` 替代按钮上，支持 Tab+Enter 立即反向操作和 Esc；紧凑/展开视图以独立 `ui.key` 隔离控件 ID。
4. **窗口同步缓存修正**：尺寸与工作区位置缓存分离，`work_area` 变化或目标尺寸变化即重定位；考虑 macOS `setContentSize` 左下角锚定，在 resize 次帧补定位并随后稳态零请求。

**本轮（真实媒体适配第一轮）**在上面交互基线之上接入受限、可降级的真实媒体，替换本地假 `playing` 和固定曲名：

5. **Windows GSMTC（最低 Windows 10 1809）**：用 `windows = "=0.62.2"`（仅 `Media_Control` + `Win32_System_Com`）在专属后台 MTA COM 线程通过 `.join()` 获取并缓存 manager，读取系统 `GetCurrentSession()` 当前会话的标题、艺术家与播放状态，执行当前会话 `TryPlayAsync`/`TryPauseAsync`；不引入 `RoInitialize` 或私有 API。相比 DynamicWin 的桌面 Spotify 字符串检测，GSMTC 面向系统标准会话接口，但本轮只取系统当前一个会话，不提供多播放器会话选择器。
6. **macOS 严格限定 Music 与 Spotify 的 AppleScript**：只用 `/usr/bin/osascript`，白名单 Music 与 Spotify，在同一脚本先 `is running` 后读取，不启动未运行应用；使用绑定 `app_id` 的显式 `play`/`pause`，脚本内 1 秒超时 + Rust 1.5 秒 `try_wait` 观察阈值与单 worker 串行队列（回收段非绝对硬 deadline，见 MEDIA.md）。这与 NotchNook 的 Apple Music/Spotify 专用路径有交集，但**不承诺** Alcove / boring.notch 所宣传的 system-wide Now Playing、浏览器来源、封面、歌词、进度或随机/循环/切歌控制，也不使用私有 `MediaRemote` / `MediaRemoteAdapter`。
7. **显式 Connect、非乐观命令与有界降级**：生产默认 `Disconnected` 不轮询；用户显式 `Connect` 才 spawn，且幂等防重。UI 只发 `SetPlaying`/`Refresh`/`Shutdown` 命令、不做本地播放翻转；worker 先 `send` 后 `Waker::wake`、稳态快照去重、命令后补查。macOS 单来源 `-1743` 且另一来源健康时按 `PartialPermissionDenied` 独立降级（跳过缓存的拒绝来源、继续健康来源轮询与控制、footer 提供 `Retry`）；完整 `PermissionDenied`（含控制命令权限拒绝）才清旧曲并让 worker 停靠等 `Refresh`；无会话也禁用 `Play`/清旧曲但不停靠，`CommandFailed` 有真实曲目时保留真实状态与锁定；channel 断开进入 `Stopped` 可重连，`Drop` 关 channel 发 `Shutdown` 且不 `join` 卡 UI。文案只显示固定短状态，不展示原始 stderr。

**验证边界与竞品文章不同的一点**：表内竞品的“已核实”来自官方材料只读核验；本轮 Aster Island 的真实媒体代码只在 Linux 做了离屏 FakePeer/worker 测试及 Windows MSVC、macOS target 交叉编译/clippy，**尚未在 Windows 或 macOS 实机验证媒体读取、Automation 权限或播放控制**，详见 [MEDIA.md](MEDIA.md)。

## 延后项（本轮明确不做）

- **macOS 全系统 Now Playing 与更多来源**：浏览器标签音频、其他播放器和私有 `MediaRemote` / `MediaRemoteAdapter` 仍延后；macOS 当前仅 Music/Spotify。NotchNook/Alcove/boring.notch 的“跟随任意来源/封面/歌词”不在本轮等价承诺内。
- **多会话选择与更丰富媒体控制/元数据**：Windows 多会话 picker、切歌、随机/循环、音量、封面、进度/时长、歌词和封面色彩可视化延后；同时不引入 WinRT 会话事件订阅以控制复杂度。
- **权限拒绝后的后台慢速自动复查**：本轮完整权限拒绝停靠等待用户 `Retry`（`Refresh`），部分权限下被拒来源缓存也只由 `Refresh` 重新探测，不做 30–60 秒后台复查；后续若引入需评估系统弹窗与唤醒成本。
- **文件托盘 / Shelf**：先做不会误删用户原文件的引用/暂存语义设计，明确退出后保留策略，不承诺跨平台 AirDrop。
- **系统通知、实时活动平台与快捷控制（音量/亮度 HUD）**：权限、隐私与私有 API 风险高，不纳入近期原型。
- **多显示器选择 UI、全屏自动隐藏/避让策略、托盘图标与全局快捷键**：全局热键需 `cpui-desktop`，托盘/全屏隐藏需原生窗口策略与实机验证。
- **原生刘海贴合与更高窗口层级**：如未来要嵌入刘海或参与全屏 Space，需专门的 macOS 窗口层级/刘海几何方案，不宣传为普通 CPUI 置顶天然具备的能力。
- **VoiceOver / UIA 与媒体实机验收**：当前媒体仅通过离屏假 peer/worker 测试和交叉编译；实机媒体行为、权限弹窗、读屏与焦点可见性均需专门验收。
