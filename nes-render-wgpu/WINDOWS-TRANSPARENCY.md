# Windows 逐像素透明验收

在 Windows 桌面、NES 仓库根目录，用 PowerShell 运行：

```powershell
$env:NES_RENDER_WGPU_LIB = 'C:\path\to\wgpu_native.dll'
cargo run --manifest-path nes-render-wgpu/Cargo.toml --example windows_transparent
```

使用与后端 ABI 匹配的 wgpu-native 29.0.1.1。示例以 321×192 渲染一帧，先检查透明角落、红蓝色块及重叠的预乘 RGBA，再转为 BGRA 交给 Win32 分层窗口；只有提交成功才显示窗口。

1. 在有明显背景细节的桌面或窗口前运行。检查矩形外没有底色，红、蓝及交叠区都能看到背景，且红蓝没有互换。
2. 点击有色区域激活窗口后按 Alt+F4，确认程序退出；未手动关闭时程序 20 秒后自行退出。
3. 确认终端输出 `Presented 321x192`，且没有像素断言或 Win32 错误。若失败，保留完整错误、Windows 版本及显示缩放比例。

当前仅支持固定尺寸。这是同步 GPU 读回加 CPU 像素上传的基线路径，不是普通 HWND 交换链，不代表动态缩放、帧率或 DPI 已验收。Linux 上的 Windows GNU `cargo check --all-targets` 不执行链接和桌面合成；实机验收仍待进行。
