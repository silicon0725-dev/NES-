# Linux 渲染验证与透明窗口计划

首批目标：Linux（先 X11/XWayland）和 Windows；原生 Wayland、macOS 不在本轮范围。现有 Win32 开窗路径保留。Linux 支持离屏后端的构建和动态加载，也可以独立创建 X11 ARGB8888 窗口。`SurfaceTarget::new_x11` 已接入 Xlib surface 创建与 alpha 模式选择。透明 surface 按能力选择 RGBA8Unorm 或 BGRA8Unorm，并使用与交换链格式一致的渲染管线。透明 surface 使用独立管线：透明黑清屏，直通 alpha 的片元通过 source-over 混合输出预乘 RGBA，并保留低于 0.5 的 alpha。普通窗口和离屏渲染保留原有清屏与裁剪行为。离屏 GPU 像素回归已通过；在 Ubuntu GNOME 的 XWayland 会话中，原生演示成功呈现 502 帧并经历多次尺寸重配。桌面上的透明外观仍需单独目视确认。构建需要 X11 和 XRender 开发库（Debian/Ubuntu：`libx11-dev`、`libxrender-dev`）。

## 在 Linux 上复现

在仓库根目录运行：

```sh
cargo test --manifest-path nes-render-wgpu/Cargo.toml -- --nocapture
# 使用当前 DISPLAY 验证服务器已创建 32 位 ARGB 窗口（不映射到桌面）
cargo test --manifest-path nes-render-wgpu/Cargo.toml --lib \
  creates_argb_window_on_live_display -- --ignored

NES_RENDER_WGPU_LIB=/absolute/path/libwgpu_native.so \
  cargo run --manifest-path nes-render-wgpu/Cargo.toml --example s41_visual_closure
```

使用与 FFI 绑定匹配的 wgpu-native v29.0.1.1 Linux 构建。本次 x86_64 验证使用 [PyPI wgpu 0.33.0](https://pypi.org/project/wgpu/0.33.0/#files) 的 `manylinux_2_28_x86_64` wheel：核对 wheel 的 SHA-256 后，单独解包其中的 `libwgpu_native-release.so`，将 `NES_RENDER_WGPU_LIB` 指向解包后的绝对路径，无需安装 Python 包。动态库的 `wgpuGetVersion()` 返回 `0x1d000101`（29.0.1.1）。没有动态库时，现有 GPU 回归用例会打印跳过信息；离屏示例会明确报缺库。测试进程正常退出不代表 GPU 出帧成功。Windows 专用窗口测试不会在 Linux 执行。

### GPU 像素回归

```sh
NES_RENDER_WGPU_LIB=/absolute/path/libwgpu_native.so \
  cargo test --manifest-path nes-render-wgpu/Cargo.toml --lib \
  transparent_pipeline_premultiplied_pixels -- --ignored
```

该测试不需要桌面窗口。它读回透明管线的像素，检查透明清屏、低于 0.5 的 alpha、预乘颜色和两层重叠；显式运行时缺库会报错，不会静默跳过。通过只代表 GPU 像素符合预期，不代表桌面合成正确。

### 桌面透明合成演示

```sh
NES_RENDER_WGPU_LIB=/absolute/path/libwgpu_native.so \
  cargo run --manifest-path nes-render-wgpu/Cargo.toml --example x11_transparent
```

示例运行 12 秒。将窗口与有图案的背景重叠：空白区应露出背景，红色块（alpha 96/255）和蓝色块（160/255）都应可见且透出背景，两块相交处应保留两层的贡献。拖动边框改变尺寸，终端应打印 `reconfigured`，画面应继续呈现，不能出现不透明底色。`Presented` 计数只说明帧已提交呈现，不能替代肉眼检查。

### NES 原生五按钮演示

```sh
NES_RENDER_WGPU_LIB=/absolute/path/libwgpu_native.so \
  cargo run --manifest-path nes-render-wgpu/Cargo.toml --example x11_window_controls
```

窗口标题为 `NES Native Transparent Controls`。按钮和文字由 NES 绘制：`Minimize` 最小化后用 Alt+Tab 恢复；`Max/Restore` 切换最大化和还原；按住 `Move` 或 `Resize` 的左键拖动，分别移动窗口或调整右下角；最后用 `Close` 退出。缩放时检查五个按钮仍完整可见、点击区域与画面一致。示例向窗口管理器声明 586×66 的最小客户区尺寸，请求能否生效取决于窗口管理器。

## 最近一次 Linux 验证

- 使用匹配的动态库运行 `cargo test --manifest-path nes-render-wgpu/Cargo.toml -- --include-ignored`，测试进程无失败，包含真实 XWayland 的窗口测试和 GPU 像素断言。Windows 专用测试未在 Linux 上执行。
- 五按钮演示已在真实桌面呈现首帧，NES 绘制了五个按钮及其文字，未报告驱动错误。日志记录了 `Max/Restore` 和 `Minimize` 的点击分发；日志本身不证明窗口管理器执行了请求，也不证明透明外观符合预期。移动、缩放、关闭以及新版最小尺寸的实际效果仍需逐项验收。

## 下一阶段验收

1. 在 X11/XWayland 创建带 alpha 的窗口 visual 和 colormap；不满足条件时明确报错，不静默改用不透明窗口。
2. 接入 wgpu X11 surface，按实际 capability 选择纹理格式与合成模式；重配保留选定模式。默认不透明路径不变。
3. 用透明清屏和正确的 alpha 混合绘制测试图，在桌面背景上确认全透明、半透明边缘和重叠区域，验证 resize 后仍正确。离屏像素检查不能替代桌面合成验证。
4. 在 Windows 实机独立验证透明合成路径。透明像素与鼠标穿透是两个能力；桌宠点击区域单独验收，不能以裁掉气泡或角色轮廓外的 UI 作为穿透实现。
