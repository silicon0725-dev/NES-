# NES 3D v0.2：灯塔岛

从 NES 仓库根目录执行：

~~~sh
cargo run --locked --release --manifest-path nes-render-wgpu/Cargo.toml --example island -- --view
cargo run --locked --release --manifest-path nes-render-wgpu/Cargo.toml --example island -- --png island.png
cargo test --locked --manifest-path nes-render-wgpu/Cargo.toml --example island
~~~

窗口需要 Python 3、Tk 和桌面环境。左键拖动暂停自动旋转并环绕观察，滚轮缩放，空格切换自动旋转，Esc 退出。离屏 PNG 和单测无需 Python。默认使用 CPU 光栅器，不需要动态库。

这是独立示例，不改动 2D RenderServer 或场景格式。Rust 生成三角网格，以右手系、Y 向上、垂直视场角 0.78 弧度投影，使用近面裁剪、倒数深度缓冲和逐面漫反射。窗口以每行 yaw、pitch（弧度）、distance 请求一帧，Rust 返回 800×600 RGB8。Tk 只处理输入和显示。当前没有模型导入、投影阴影或纹理。

## wgpu 路径

使用 [wgpu-native v29.0.1.1](https://github.com/gfx-rs/wgpu-native/releases/tag/v29.0.1.1) 对应平台的动态库。若不在后端默认搜索目录，先设置 NES_RENDER_WGPU_LIB 为动态库绝对路径。Linux 示例：

~~~sh
export NES_RENDER_WGPU_LIB=/absolute/path/libwgpu_native.so
cargo run --release --locked --manifest-path nes-render-wgpu/Cargo.toml --example island -- --wgpu --view
cargo run --release --locked --manifest-path nes-render-wgpu/Cargo.toml --example island -- --wgpu --png island-wgpu.png
cargo test --locked --manifest-path nes-render-wgpu/Cargo.toml --example island -- --include-ignored --nocapture
~~~

两条路径共享三角形、相机和方向光。wgpu 路径首次上传静态网格，每帧更新 64 字节的相机与光照参数，使用 WGSL 和 Depth32Float 完成不透明绘制。窗口仍通过离屏读回显示，不是直接交换链呈现。指定 --wgpu 时初始化失败会报错，不会自动改用示例的 CPU 光栅器。启动信息中的 Vulkan / CPU 表示驱动使用软件适配器，不能作为硬件性能证据。

差异测试在同一管线上连续绘制三个视角，每帧 320×240。允许任一通道误差超过 2 的像素占比小于 0.5%，覆盖边缘填充与量化差异。此测试需要原生库与可用适配器，默认忽略。
