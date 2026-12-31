# Aster Island

基于 [CPUI](https://github.com/DEEIX-AI/cpui) 的桌面悬浮胶囊原型，当前目标平台为 **Windows 和 macOS**。

窗口以透明、无边框、置顶胶囊的形态显示在当前显示器 `work_area` 顶部居中位置（`work_area.y + 12`）。它不是 macOS 原生刘海容器：macOS 没有向普通应用开放 iOS 灵动岛 API，且 `work_area` 从菜单栏下方起算，因此窗口位于菜单栏下方而非嵌入物理刘海。

## 当前交互

- **悬停预览**：指针进入胶囊约 300 ms 后展开未锁定预览；移出约 400 ms 后自动收起未锁定预览（重新移入会取消收起计时）。
- **点击锁定**：点击 `Expand` 展开并锁定；锁定后移出指针不会自动收起。点击 `Collapse` 或按 `Esc` 收起并解除锁定。
- **本地假媒体**：曲名固定为 `Midnight City`，播放/暂停仅切换本地布尔状态，不会改变锁定状态。不读取或控制系统媒体。
- **键盘与焦点**：启动设置 `focused(false)`，不主动抢占前台窗口的键盘焦点（包括 macOS 启动时不抢启动焦点）；用户点击窗口后仍可 Tab 导航、Enter 激活。显式点击/`Esc` 展开或收起后焦点自动落到替代按钮（`Collapse` / `Expand`）上；紧凑与展开使用独立 `ui.key` 作用域，悬停自动展开/收起不会把焦点偷换到另一个动作按钮。
- **文本缩放**：跟随系统 `ui.theme().text_scale`（保持 `TextScale::System`，不强制固定 1.0 倍缩放），窗口宽高默认随文本缩放比例同步调整；当目标尺寸超出当前 `work_area`（含顶部 `TOP_MARGIN`）时，按统一 `fit` 比例同时缩小窗口并通过 CPUI `scale(fit)` 缩放内容，避免小屏幕/远程桌面下按钮越出屏幕。
- **按钮形态**：紧凑态使用可见短文本按钮（`Pause`/`Play`、`Expand`），不使用 `icon_only` 和窗内 tooltip，避免 tooltip 遮挡小胶囊内的按钮。

## 当前范围与边界

- Windows 10 及以上、macOS 13 及以上，使用单套 Rust + CPUI 0.4.3 代码，不维护平台 UI 分支。
- **窗口不可拖拽**：无边框且 `resizable(false)`，代码未调用 `drag_window`；跨显示器移动只能由系统（如拔插显示器）触发，窗口随后按当前 `work_area` 重新居中。
- **`skip_taskbar` 仅 Windows 生效**：CPUI 0.4.3 只在 Windows 接线该选项；macOS 会忽略它，应用仍出现在 Dock 和 Cmd+Tab 中。
- **普通置顶窗口**：`always_on_top(true)` 只保证普通桌面层级，不承诺覆盖独占全屏、系统菜单、锁屏或安全桌面。
- 当前不读取系统媒体、不接收系统通知，也不提供文件托盘、全局快捷键、自启动、签名安装包；未接入 `cpui-desktop`。不含 HarmonyOS 支持。
- 仓库 CI 产物用于开发验证，不是面向最终用户的发行版本。

## 验证范围与无障碍边界

`cpui-test` 的离屏测试覆盖：本地播放切换、点击展开/收起/退出、悬停 300 ms 展开与 400 ms 延迟收起（Harness 虚拟时间）、锁定保持、Tab/Enter/Esc 显式焦点交接、双向自动悬停焦点不串扰、尺寸变化后“当帧定位→下一帧补定位→稳态零请求”序列与 `work_area` 丢失恢复补定位、1.0/1.5/2.0/2.25 文本缩放边界检查，以及 `640×480` 小工作区下 225% 缩放的窗口拟合、缩放后响应矩形与点击命中。

这些测试通过 CPUI 无障碍树中的 `Role::Button`/`Role::Label` 名称定位控件，**不等于 macOS VoiceOver 或 Windows UI Automation/Narrator 实机认证**。`Harness` 不创建原生窗口（`window_monitor()` 恒为 `None`），真实多显示器、`work_area` 变化、文本缩放、透明置顶层级以及 `focused(false)` 下的点击激活行为仍需在 Windows 和 macOS 真机验收。**特别是 macOS 原生位置**：AppKit `setContentSize` 保持左下角 origin 不变，展开/收起高度变化后的顶部位置依赖下一帧补定位，必须在 macOS 真机实测确认窗口顶部稳定在菜单栏下方 `work_area.y + 12`。

竞品对比与本轮取舍见 [docs/COMPETITORS.md](docs/COMPETITORS.md)。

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
```

GitHub Actions 在 `windows-latest` 和 `macos-26-intel` 上执行相同检查、构建 Release 并上传可执行文件。macOS 原生 CI 当前覆盖 x86_64；ARM64 另做交叉编译检查，不能据此宣称 ARM 原生验证已通过。

## 文档

- [架构与窗口行为](docs/ARCHITECTURE.md)
- [竞品对比与迭代取舍](docs/COMPETITORS.md)
