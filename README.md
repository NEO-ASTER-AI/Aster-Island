# Aster Island

基于 [CPUI](https://github.com/DEEIX-AI/cpui) 的桌面灵动岛原型，当前目标是 **Windows 和 macOS**。

窗口以透明、无边框、置顶胶囊的形态显示在当前屏幕顶部。点击展开按钮查看活动详情，点击播放按钮切换演示状态，展开后可收起或退出。

## 当前范围

- Windows 10 及以上、macOS 13 及以上，与 CPUI 0.4.3 的已验证桌面平台保持一致。
- 使用同一套 Rust + CPUI 界面代码，不维护平台 UI 分支。
- 展开和收起时重新计算当前显示器工作区，使窗口保持顶部居中。
- CPUI 无障碍交互测试覆盖播放状态、展开、收起、窗口尺寸和退出。

**音乐和播放状态仅为本地演示。** 当前版本不读取系统媒体，不接收系统通知，也不提供托盘、自启动或签名安装包。仓库中的 CI 产物用于开发验证，不是面向最终用户的发行版本。当前不包含 HarmonyOS 支持。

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

GitHub Actions 在 `windows-latest` 和 `macos-latest` 上执行相同检查、构建 Release 并上传可执行文件。

## 文档

- [架构与窗口行为](docs/ARCHITECTURE.md)
