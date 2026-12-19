# YouZiPet 移植：首个可交互切片

首批目标为 Linux（先 X11/XWayland）和 Windows。先在 NES 跑起角色，不以一次移完 Godot 功能为目标。

| 能力 | YouZiPet 现状 | NES 首批验收 |
|---|---|---|
| 逐像素透明 | `YouziPet/project.godot:24-27` 同时启用无边框、置顶、透明及逐像素透明 | 先用 X11 示例确认透明背景、低 alpha 和重叠，调整尺寸后仍正确；Windows 必须独立验证 |
| 置顶、隐藏与恢复 | `YouziPet/src/Main.cs:333-352` 通过最小化隐藏，恢复时重申无边框和置顶；换装时暂时隐藏主窗 | 窗口选项与显示状态独立于渲染；首个角色原型先保留普通边框与任务切换能力，避免无恢复入口 |
| 拖动 | `YouziPet/src/Main.cs:563` 和 `:601` 以屏幕鼠标位置和拖动偏移计算新位置 | 先验证桌面拖动；后续将原生移动或拖动委托给平台层，不把屏幕坐标写进游戏逻辑 |
| 托盘 | `YouziPet/src/Main.cs:129-142` 按 `NativeTray` 单例是否存在接入菜单和左键 | 独立于首个角色切片；没有托盘时保留退出及恢复入口 |
| 鼠标穿透 | `YouziPet/src/Main.cs:662` 记录现有多边形穿透停用，原因是 Windows 的 `SetWindowRgn` 会裁剪渲染区域 | 首版不穿透；后续单独做输入命中区域。验收时需证明角色外的气泡和交互 UI 不会被裁掉，并明确哪些区域接收输入 |

## 运行 NES 桌宠原型

```sh
NES_RENDER_WGPU_LIB=/absolute/path/libwgpu_native.so \
  cargo run --manifest-path nes-render-wgpu/Cargo.toml --example x11_desktop_pet
```

在 X11/XWayland 上打开 `NES Desktop Pet Prototype`。角色使用程序生成的图层，带待机浮动和一条气泡；按住角色主体可尝试拖动，用窗口关闭按钮退出。已确认实际呈现 6 个精灵图层和 13 个字形。此版本仍保留窗口装饰，没有接入置顶、托盘或鼠标穿透，也未导入 YouZiPet 素材。

## 首个真实角色姿态：晴蓝日常

已只读核对 YouZiPet 的 `data/character_catalog.json` 和 `assets/parts/`：首个预设「晴蓝日常」加上 `skinIds` 基础件后共有 18 件装备、23 个精灵图层，23 个 PNG 引用在本地均可解析。原画布为 1525×2048；静态图层矩形的合并范围是 `(242, 148)` 到 `(1283, 1693)`（右下不含）。这是目录矩形范围，不是逐像素可见轮廓。

首版先按目录的 `(x, y, w, h)` 从左上角放置图层，按 `order` 稳定排序（同序保留装备目录顺序及其内部精灵顺序），然后统一缩放和居中；不要用 PNG 自身尺寸替换目录矩形。静态层序验证后，再接首个预设的调色、双眼拆分和骨骼动画。源项目 README 要求未经许可不得二次分发或商用；原始图片不复制到 NES 仓库，后续原型应从用户已有的本地 checkout 加载。

## 运行本地素材预览

需要 Python 3 和 Pillow。将下面的目录参数改为本地 YouZiPet 中包含 `data/` 和 `assets/` 的目录：

```sh
NES_RENDER_WGPU_LIB=/absolute/path/libwgpu_native.so \
  python3 nes-render-wgpu/tools/preview_youzipet.py /absolute/path/YouziPet
```

脚本把预览尺寸的 RGBA 图层写入临时目录，正常退出后清理；不修改 YouZiPet，也不把素材加入 NES 仓库。默认打开 `NES YouZiPet Leg Motion Preview`，预览包含预设配色、左右眼眨动、整身轻摆，以及按原版枢轴和顺序叠加的头部与头发轻摆。手臂绕左右肩部轻摆，下肢按原版画布枢轴依次应用髋部、膝部和整身变换。气泡不随角色转动。23 个源图层拆分为 24 个可绘制角色图层；已在真实 XWayland 会话中验证首帧呈现 26 个精灵图层（含气泡底和尾巴）及 13 个字形。

若要和 Godot 原版对照，在上面的命令中加入 `--static`（放在目录参数之前）。此模式打开 `NES YouZiPet Still Reference`，保持睁眼并关闭浮动和轻摆；两次相隔一秒的 XWayland 抓帧逐字节一致。静态部件对齐已通过用户现场验收；髋膝变换顺序已通过几何测试，腿部摆动时的关节衔接仍需目视核对；尚未与 Godot 逐像素对照。

## 建议执行顺序

1. 按 [Linux 透明窗口验证说明](LINUX-TRANSPARENCY.md) 先跑离屏像素测试，再在真实桌面运行透明色块演示。两者分别验证 GPU 像素和桌面合成，不能互相替代。
2. 新增独立 NES 桌宠示例，先用许可明确的测试素材验证单角色、多层精灵和一条气泡；无须改动 YouZiPet 项目，也不先移植面捕、换装、托盘和脚本。记录静置、拖动、窗口恢复时的表现。
3. 将成熟的窗口能力接入 NES 应用宿主；平台层分别报告透明、置顶、拖动、输入区域支持情况。Windows 的 HWND 普通交换链不等于逐像素透明，需单独选择合成路径并在 Windows 实机回归。
4. 首个桌宠切片通过后，再整理实际角色素材、层顺序和动画状态，逐项迁移交互。验收至少包含正常退出、透明边缘、气泡完整和缩放/移动后画面正常。
