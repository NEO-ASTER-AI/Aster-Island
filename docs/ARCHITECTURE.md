# 架构与窗口行为

Aster Island 当前是一个单 Cargo 包、单 CPUI 0.4.3 窗口的应用。代码位于 `src/main.rs`，不依赖 `cpui-desktop` 或平台私有 API；窗口创建、显示器信息和无障碍树由 CPUI 提供。

## 状态与交互状态机

`Island` 保存展开状态 `expanded`、锁定状态 `locked`、本地假播放状态 `playing`、悬停边沿与计时字段（`hovered`、`hover_started`、`left_at`）、一次性焦点转移请求 `pending_focus`，以及分开维护的窗口尺寸缓存 `applied_size` 和工作区缓存 `applied_work_area`。

- **紧凑态基准尺寸**：`320 × 60`（100% 文本缩放下），展示固定曲名 `Midnight City`、本地播放状态、`Pause`/`Play` 与 `Expand` 短文本按钮。
- **展开态基准尺寸**：`380 × 240`（100% 文本缩放下），展示本地活动详情、`Collapse` 按钮、`Pause`/`Play` 与 `Quit`。
- **悬停预览与锁定**：
  - 根容器通过 `children_with_response` 提供整个胶囊区域的 `hovered()`。进入边沿记录 `hover_started = ui.elapsed()`，累计满 `HOVER_OPEN_DELAY`（300 ms）后展开且 `locked = false`。
  - 未锁定预览在指针离开时记录 `left_at`，满 `HOVER_CLOSE_DELAY`（400 ms）后收起；重新进入会清除 `left_at` 取消收起。
  - 点击 `Expand` 设置 `expanded = true, locked = true`；锁定态移出不收起，面板内切换播放/暂停不修改 `locked` 或 `expanded`。
  - 点击 `Collapse` 或按 `Esc`（`ui.take_key(Key::Escape)`）执行收起并设置 `locked = false`，清空悬停计时；收起后若指针仍在胶囊内，需移出再移入才会触发下一次悬停展开，避免刚收起就自动弹回。
- **定时唤醒而非轮询**：只在存在待完成的悬停/离开计时器时调用 `ui.request_repaint_after(remaining)`（用目标剩余时间计算，避免重设周期造成漂移）。计时到期或稳态时不请求唤醒，也不调用 `ui.request_repaint()` 做空转。
- **焦点交接与视图隔离**：点击 `Expand`、`Collapse` 或按 `Esc` 引起视图切换时，通过 `pending_focus` 在新视图渲染出替代按钮后调用 `ui.focus(&response)`（`Collapse` ↔ `Expand`）。紧凑与展开分支分别包在 `ui.key("compact", …)` 与 `ui.key("expanded", …)` 内，使紧凑首行的 `Pause` 与展开首行的 `Collapse` 不再复用同一 widget ID：悬停自动展开/收起既不主动抢占焦点，也不会让残留 `ctx.focus` 落到另一动作上（若原紧凑控件随收起重新出现，焦点可回到原控件自身）。窗口选项 `.focused(false)` 使启动不激活窗口、不抢前台应用焦点；点击按钮后窗口照常获得焦点和键盘输入。

## 窗口约束与平台边界

创建窗口时启用：

- `transparent(true)`、`decorations(false)`、`always_on_top(true)`、`resizable(false)`：普通置顶、无边框、透明悬浮窗。独占全屏应用、系统菜单、锁屏/安全桌面的层级仍由 OS 决定。
- **`skip_taskbar(true)` 仅在 Windows 接线**（CPUI 0.4.3 `with_skip_taskbar` 仅在 `#[cfg(windows)]` 下生效）。macOS 忽略该选项，应用仍会出现在 Dock 和 Cmd+Tab 中。
- **`focused(false)`**：启动时不请求激活窗口，macOS 与 Windows 启动均不主动抢前台焦点。macOS 实机上点击未激活悬浮窗后的焦点切换行为需真机确认。
- **窗口不可拖拽**：代码中没有 `.drag_window()` 或 `ui.drag_window()`，用户不能拖动窗口位置；跨显示器迁移只能由系统（例如拔掉当前显示器后系统挪窗）触发。
- **非原生刘海容器**：macOS 未向普通应用开放 iOS Dynamic Island API。本窗口只是自绘胶囊，且定位在 `work_area.y + 12`；macOS 的 `work_area` 通常从菜单栏下方起算，因此窗口在菜单栏下方，**不在物理刘海内**。
- **本地假媒体**：不读取 Now Playing / GSMTC，不发系统媒体命令，不接收系统通知。

## 尺寸同步与系统文本缩放

内容基准尺寸由 `island_size(expanded, ui.theme().text_scale)` 计算，宽高随 `text_scale` 线性缩放（保留 `Options` 默认的 `TextScale::System`，不强制 `TextScale::Fixed(1.0)`）。内部按钮高度和字号由 CPUI `Theme::with_text_scale` 放大，窗口放大可避免 1.5–2.25 倍文本缩放下的裁切与重叠。

当放大后的内容在较小 `work_area`（如 `640×480` 或较矮的远程桌面）放不下时，使用统一的“未按 fit 缩放的内容尺寸 + fit 比例”方案（纯函数 `fit_scale` / `scaled_window_size`）：

```text
fit = clamp(min(work_area.w / content_w, (work_area.h - TOP_MARGIN) / content_h), 0.05, 1.0)
window_size = (content_w * fit, content_h * fit)
```

- `window_monitor()` 为 `None` 或正常大屏时 `fit = 1.0`，布局与原先完全一致。
- 窗口目标尺寸按 `fit` 缩小；根内容固定为未按 fit 缩放的 `content_size`，外层包在 `ui.stack().fill().scale(fit)` 中。CPUI 按 `1/fit` 给子树本地布局空间，再把绘制、命中测试、焦点和无障碍矩形统一按 `fit` 映射到窗口坐标，保持 `TextScale::System`，不靠只缩窗口或 `Fixed(1.0)` 造成裁切。`fit` 下限 `0.05` 与 CPUI `scale` 的最小缩放倍数一致。

## 尺寸与位置分离缓存

`plan_window_sync(target_size, work_area, applied_size, applied_work_area)` 是纯决策函数，`sync_window` 每帧以拟合后的 `window_size` 执行它：

1. **尺寸缓存 `applied_size`**：只在目标尺寸与上次已请求尺寸不同时调用 `ui.set_window_size` 并更新 `applied_size`，不需要 `work_area`。
2. **位置缓存 `applied_work_area`**：仅当 `work_area` 为 `Some` 且（`work_area` 元组 `(x, y, w, h)` 与缓存不同或本轮发出了尺寸变更）时，计算 `top_center(work_area, target_width)` 并发出 `set_window_position`。
3. **resize 后位置次帧确认**：本轮只要发出了 `set_size`，输出的 `applied_work_area` 就保持 `None`（位置未确认）；下一帧若尺寸不再变化，会再单独补发一次 `set_position` 并把 `applied_work_area` 落账为 `Some(key)`；第三帧起稳态不再发 `resize`/`position`。
4. **None 清除位置缓存**：`work_area` 为 `None` 时输出的 `applied_work_area` 一律清为 `None`。无论初始就没有显示器，还是 `Some(A) → None → Some(A)` 短暂丢失后恢复，拿到显示器后都会补发定位请求。
5. **同尺寸工作区变化重定位**：任务栏/Dock 移到顶部导致 `work_area.y` 变化、分辨率或缩放变化、窗口被系统迁到另一显示器（`work_area` 改变），或目标宽度改变时都会重新居中。
6. **稳态零重复请求**：位置已确认且 `work_area`、尺寸均未变化时，`output.window_size`、`output.window_position` 均不产生新请求。CPUI 在显示器插拔、`WM_DISPLAYCHANGE`/`SPI_SETWORKAREA`、macOS 屏幕参数变化及跨屏移动时会主动触发重绘，因此无需额外定时轮询显示器。

定位公式：

```text
x = work_area.x + max(work_area.width - window_width, 0) / 2
y = work_area.y + 12
```

`Monitor::work_area` 在 CPUI 中已是逻辑像素，与 `set_window_position` 入参一致。

**为什么“先移后缩”后还要下一帧补定位**：CPUI 帧末先执行 `move_window`，再执行 `request_inner_size`（`src/app/view.rs`）。winit macOS 的 `set_outer_position` 换算后设置 frame 左上角，而 `request_inner_size` 调用 AppKit `setContentSize`，后者保持屏幕坐标系中 frame **左下角 origin** 不变；当高度变化 `Δh = new_h - old_h` 时，屏幕左上角的 y 会偏移 `-Δh`（展开变高时顶部被推到菜单栏上方，收起变矮时顶部下坠），仅靠同帧先发 `set_position` 再 resize 无法保证左上角停在 `work_area.y + 12`，因此必须在下一帧尺寸生效后补一次 `set_position`。原生 macOS 的 resize 时序与最终顶部位置不能靠离屏测试证明，**仍须在 macOS 真机验收**（含首次非 100% 文本缩放高度调整、点击锁定展开/收起和悬停预览）。

## 验证边界

`cpui-test` 在离屏内存目标中执行真实控件布局与交互：

- 使用 `ui.elapsed()` 与 `Harness::advance`/`leave`/`move_to` 的虚拟时间验证 300 ms/400 ms 边界，不使用真实 `sleep`。
- 使用 `rect()` 验证 1.0/1.5/2.0/2.25 文本缩放下所有按钮与可见标签完整落在窗口内且互不重叠，并在展开后按 `output.window_size` 实际尺寸 `resize` 再验；额外在 `640×480` `work_area` 下以 225% 文本缩放验证窗口拟合、`scale(fit)` 后响应矩形不越界，以及点击缩放后按钮确实命中目标动作。
- 使用纯函数测试验证 resize 当帧定位 → 下一帧补定位 → 稳态零请求、收起对称序列，以及 `Some(A) → None → Some(A)` 清除并恢复位置缓存。
- 使用 `Role::Button`/`Role::Label` 与 `Harness::focused()` 验证 Tab+Enter 展开后立即 Enter 收起、Esc 收起与显式焦点交接、双向悬停自动展开/收起不把焦点转移到另一动作，以及 `options().focused == false`。

**测试不等于实机认证**：通过 CPUI 无障碍角色测试不等于通过 macOS VoiceOver 或 Windows UIA/Narrator 实机测试；`Harness` 的 `ctx.native` 为 `None`，`window_monitor()` 恒为 `None`，因此原生 `set_window_position`/`setContentSize` 先后时序与 macOS 最终顶部位置、次帧补定位、多显示器排列、Retina/HiDPI、独占全屏共存和 `focused(false)` 点击激活仍需双平台真机验收（其中 macOS 顶部位置为本轮必修真机确认项）。系统媒体、通知、文件托盘、全局快捷键、自启动、托盘图标与签名安装包均不在本轮范围。
