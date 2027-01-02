# NES 2.0

NES 是用 Rust 编写的引擎，以场景树、渲染命令和契约测试为核心。除 2D 精灵、文本和控件外，独立示例 [Harbor3D](examples/harbor3d/README.md) 还展示了基于 wgpu-native 的 3D 渲染管线。

[运行 YouZiPet（Linux）](#在-linux-上运行-youzipet) · [Harbor3D 使用指南](examples/harbor3d/README.md) · [架构文档](#文档)

## 3D 渲染画廊

| 高山湖泊 · 混合渲染与级联阴影 | 水面近景 · 反射、折射与接触泡沫 |
| :---: | :---: |
| [![山林倒映在湖面，岸线泛起白色泡沫](docs/images/harbor3d/hybrid-lake.png)](docs/images/harbor3d/hybrid-lake.png) | [![礁石周围的泡沫与红球的水面倒影](docs/images/harbor3d/hybrid-foam.png)](docs/images/harbor3d/hybrid-foam.png) |
| **陶瓷与金属 · 延迟光照与法线贴图** | **环形展台 · 64 盏局部灯与集群光照** |
| [![蓝釉金边花瓶与纵向浮雕纹理](docs/images/harbor3d/deferred-relief.png)](docs/images/harbor3d/deferred-relief.png) | [![彩色灯阵照亮中央球体和环形立柱](docs/images/harbor3d/deferred-prism.png)](docs/images/harbor3d/deferred-prism.png) |

点击图片查看 800 × 600 原图。以上画面由 Harbor3D 使用 Vulkan 软件适配器离屏渲染。默认路径为 Forward；用 `--deferred` 分离材质与光照，用 `--hybrid` 在延迟光照后绘制水面。透明物体仍由前向管线绘制。

<details>
<summary>从仓库根目录复现高山湖泊截图</summary>

准备 Rust、Cargo 和 wgpu-native 29.0.1.1。以下为 Linux 示例，请替换动态库路径。

~~~bash
cd examples/harbor3d
NES_RENDER_WGPU_LIB=/absolute/path/libwgpu_native.so cargo run --locked -- \
  --scene assets/water.scene --wgpu --instances --gpu-cull --csm --sky 14 \
  --post --hybrid --refraction --ssr --foam --ssao 1 --fxaa --time 1 --png hybrid-lake.png
~~~

</details>

## 在 Linux 上运行 YouZiPet

![YouZiPet Beta 宣传图](docs/images/youzipet-banner.jpg)

宣传图由项目维护者提供。平台支持与下载以文档说明为准，当前 NES 桌宠客户端提供 Linux X11/XWayland 实现，尚无 macOS 发行包。

**[下载 YouZiPet Linux 0.1.1（x86-64）](https://github.com/silicon0725-dev/NES-/releases/tag/youzipet-linux-v0.1.1-r2)** · [安装与升级](youzipet-linux/README.md) · [功能指南](youzipet-linux/FEATURES.md)

最新源码已统一衣橱和三个创作工具的下拉菜单，修复黑条、长列表高度及少选项空白，支持随明暗主题切换。此项更新尚未重新打包到文中链接的 0.1.1 R2 发行包，获取更新请使用源码安装。

预编译包自带 wgpu-native，无需 Rust、Cargo 或 Godot，需准备本地角色素材。衣橱新增音乐与音效工作台、Meme PNG/GIF 编辑和自定义多分片部件。以下为源码运行方法。

[YouZiPet Linux](youzipet-linux/README.md) 直接使用 NES 渲染接口，无需 Godot；内置简体中文、日本語、English，含 22 种舞步与 GTK 换装器。需要带合成器的 X11 或 XWayland、Rust/Cargo、X11/Xrender/Xext 开发库、Python 3、Pillow 和 wgpu-native 29.0.1.1。完整操作见[功能指南](youzipet-linux/FEATURES.md)。

在 NES 仓库根目录执行，替换动态库和 [YouziPet](https://github.com/silicon0725-dev/YouziPet) 本地目录的绝对路径：

```bash
cargo build --release --locked --manifest-path youzipet-linux/Cargo.toml
NES_RENDER_WGPU_LIB=/absolute/path/libwgpu_native.so python3 youzipet-linux/launch.py /absolute/path/YouziPet
```

素材目录应包含 `data/character_catalog.json` 和 `assets/parts/`。NES 不附带角色素材，请遵守原作者的授权要求。换装、语言、托盘、省电与当前暂时隐藏的面捕入口见[使用说明](youzipet-linux/README.md)，逐项功能见[功能指南](youzipet-linux/FEATURES.md)，与 Android 的差异见[移植进度](youzipet-linux/PORTING-STATUS.md)。

## Crate 地图（G1–G15）

渲染后端通过手写 C ABI 动态加载 wgpu-native。引擎核心不依赖第三方 crate，媒体解码与 JavaScript 扩展通过独立适配层接入。GUI host、输入桥接与 Overlay crate 现提供独立 Phase 0/1 原型，尚未连接 NES 窗口循环或外部 GUI toolkit；详见 [NES-GUI-ARCHITECTURE](docs/nes-engine/NES-GUI-ARCHITECTURE.md)。

```text
nes-asset ──▶ nes-scene ──▶ nes-render-extract ──▶ nes-render-api ──▶ nes-render-wgpu
     └────────────┴──────────────┴────────────────────┴──────────────┘
                        全部被 nes-runtime 消费（顶端叶子）
```

| Crate | 职责 |
|---|---|
| `nes-asset` | 资产身份（AssetKey：槽位+代际+类别）、磁盘加载（FsLoader）、内容戳热重载 |
| `nes-scene` | 场景树（延迟结构变更 + 命令缓冲）、schema 属性、tick 生命周期（enter/ready/process、暂停/时间缩放）、RON 序列化（含子场景嵌套与实例级覆盖） |
| `nes-render-extract` | 语义 -> 渲染物的唯一翻译点（每帧提取，方案 D） |
| `nes-render-api` | 渲染命令契约（RenderServer trait、DrawKey 全序、I1~I10 不变量） |
| `nes-render-wgpu` | wgpu-native 后端：图集、精灵、文本、控件、3D 网格与渲染图 + Win32 / X11 窗口与 Surface（手写 FFI） |
| `nes-runtime` | 组装层：场景树 + 磁盘资产驱动整条帧循环（离屏与窗口共用一条绘制路径） |
| `nes-gui-api` / `nes-gui` | NES-owned GUI 后端契约、共享帧上下文和多层生命周期/输入/绘制编排原型 |
| `nes-gui-input` | 框架无关输入分发与消费路由原型（含指针坐标及 UTF-16 文本事件） |
| `nes-gui-render` | headless Overlay 绘制数据与 WGPU 像素回归原型（矩形、文字和裁剪） |
| `nes-audio` | 离线混音与 WAV 解码；实时设备使用 Windows waveOut，其他平台打开设备返回 `NoDevice` |
| `nes-media` | 图像、音频与视频解码 |
| `nes-extension-api` / `nes-extension-js` | 扩展契约与 QuickJS 后端 |

## 验证

```bash
# 从仓库根目录运行，各 crate 有独立工作区
python3 check_dependency_direction.py
for crate in nes-asset nes-scene nes-render-api nes-render-extract nes-render-wgpu nes-audio nes-media nes-extension-api nes-extension-js nes-runtime nes-gui-api nes-gui nes-gui-input nes-gui-render; do
    cargo test --locked --manifest-path "$crate/Cargo.toml" || exit 1
done
```

GUI host、input bridge 和 overlay 是独立原型，尚未连接 NES 窗口循环或外部 GUI toolkit；Overlay 复用 `nes-render-api` 控件调用并拒绝非零圆角。WGPU 像素测试需要匹配的动态库。Linux 桌宠可另行执行 `cargo test --locked --manifest-path youzipet-linux/Cargo.toml`，其 GTK 和共享预览测试命令见[功能指南](youzipet-linux/FEATURES.md)。场景树的[结构回归测试](nes-scene/tests/tree_mutations.rs)覆盖重复挂载、按索引插入和退出回调。

## 演示（Windows）

```bash
cd nes-runtime
cargo run --example engine_window      # 真窗口帧循环 + 动画（SceneObserver）+ 热重载
cargo run --example script_panel       # 编辑器脚本面板（窗口键入 -> 提交 -> 热重载 -> 同帧像素）
cargo run --example first_game        # 首个真实游戏 Dodge（方向键走位，场景+行为全在 first_game.ron）
cargo run --example dungeon_game      # 移植压力测试 Mini Dungeon（走位+射击+拾取+门）
cargo run --example editor_shell      # Editor Shell（S9-3b：层级/检查器/视口/选择/undo）
cargo build -p nes-runtime --release --bin nes   # headless CLI
./target/release/nes.exe --headless scene.ron --frames 300   # 逐帧状态哈希（确定性）
cargo run --example scene_disk         # 磁盘场景 -> 渲染 -> 回存
cargo run --example subscene_reload    # 子场景热重载（改文件 -> 整树重载）
```

## 文档

长期架构提案：[ARC-0002｜多语言引擎架构（Polyglot Engine Architecture）](docs/nes-engine/ARC-0002-polyglot-engine-architecture.md)（Proposed）。区分现有依赖与运行时契约、原生适配层和未来扩展 ABI。

能力规划：[NES-CAPABILITY-MATRIX](docs/nes-engine/NES-CAPABILITY-MATRIX.md)（Proposed，候选能力与验证优先级，不代表已实现）；GUI 架构与实现状态：[NES-GUI-ARCHITECTURE](docs/nes-engine/NES-GUI-ARCHITECTURE.md)（Phase 0/1 原型；尚未接入 egui、RmlUi 或现有 NES 渲染契约）。

里程碑交付文档在 `docs/nes-engine/`（`NES2.0_*.md`）：接口草案、M4 渲染接入各阶段、
M5 引擎组装层、S6 系列（窗口/Surface、tick 接线、序列化闭环、暂停与时间
缩放、子场景嵌套/热重载/实例级覆盖/diff 回写/结构性覆盖）。每份文档含
出口准则、语义裁决记录与遗留清单。

*（内容由AI生成，仅供参考）*
