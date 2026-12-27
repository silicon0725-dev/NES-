NES-GUI-ARCHITECTURE

NES 游戏引擎 GUI 子系统架构设计

文档编号： NES-GUI-ARCHITECTURE
版本： v0.5
状态： Phase 0/1 implemented — framework-neutral host, input routing and overlay prototypes
适用项目： NES Game Engine
主要实现语言： Rust
兼容语言： C / C++
核心技术方向： Pluggable GUI Backend / Adapter Architecture

⸻


## 0.1 审校状态与现有基线

本文档定义 GUI 集成边界，不代表 egui、Slint、GPUI、Qt/QML 或 RmlUi 已接入 NES，也不批准同时引入多个 GUI 依赖。nes-gui-api、nes-gui、nes-gui-input 和 nes-gui-render 已有 NES-owned 原型；外部框架及窗口帧循环集成尚未验证。

当前仓库有场景 UI 状态、输入/渲染提取路径、通用 GUI backend host、输入桥接和 overlay renderer 原型；尚无外部框架插件或接入 NES 窗口的绘制循环。nes-render-api 保持独立契约，GUI 输入和 overlay 原型复用其类型，但不改写场景语义。窗口平台实现也不是跨平台统一抽象，Headless 与窗口编译仍需按目标平台验证。

Phase 0/1 实现状态（2026-12-27）：nes-gui-api/nes-gui 定义窗口上下文、类别化输入消费、多层生命周期、输入逆序路由与正序绘制合并。Host/Manager 拒绝非有限指针和滚轮值；backend render output 在合并前验证几何、颜色、圆角、文字和成对裁剪。初始化失败回滚、异常 shutdown 后终止关闭、动态增删 backend 与安全 Drop 均有覆盖。nes-gui-input 提供每窗口 InputBridge、ordered event route/dispatch、客户区像素位置、滚轮格数、UTF-16 文本码元配对和失焦清理；它复用 nes-render-api 输入类型，不修改事件定义。nes-gui-render 提供 Overlay 矩形、标签和裁剪原语，调用既有 RenderServer 控件接口，并有 headless 像素测试；目前没有圆角原语。GUI crates 各有独立测试，但尚未接入运行时窗口 surface、真实 GUI toolkit 或端到端交互；WGPU 像素验证需要匹配动态库。依赖方向守卫 15/15 通过。

GUI 集成必须先选择集成模式：

1. Overlay / draw-data：框架生成绘制数据，由 NES 转换并提交；适合调试 UI 原型。
2. Native surface / own renderer：框架拥有自己的渲染表面或提交路径；不应假设能共享 NES GPU 资源。
3. Editor process：编辑器独立进程，通过版本化协议访问运行时；这是编辑器隔离的首选候选，而不是把 Qt/GPUI 类型塞进 runtime。

“允许多框架共存”不表示同一窗口、同一输入事件或同一 GPU 资源可以无规则地被多个框架同时消费。必须定义输入优先级、焦点、消费/冒泡规则、DPI 坐标空间、帧阶段和资源所有者。

⸻
1. 项目背景

NES 是一个以 Rust 为主要架构语言，同时允许集成 C/C++ 原生能力的游戏引擎。

随着引擎功能逐步扩展，GUI 将成为 NES 的重要组成部分。

传统游戏引擎通常会提供一套自己的 UI 系统，但完整实现布局、字体、文本输入、控件、动画、事件路由、主题、DPI 适配和复杂编辑器交互，需要投入大量开发资源。

此前在 Godot 中进行 UI 开发时，实际工作流和界面组织方式并不完全符合预期。因此，NES 不应在早期就尝试从零构建完整 GUI 框架，而应该优先研究并集成成熟的外部 GUI 技术。

候选项目包括：

* egui
* Slint
* GPUI
* Qt / QML
* RmlUi

本方案的目标不是选择一个框架作为 NES 唯一的 GUI 实现，而是建立一套允许多个 GUI 框架共存、替换和独立演进的基础架构。

2. 设计目标

2.1 核心目标

1. GUI 框架可替换：NES 不应依赖某个第三方 GUI 框架的具体类型。
2. 多框架共存：允许不同 GUI 框架服务于不同应用场景。
3. 复用现有基础设施：优先复用 NES 的 Window、Input、Asset 和 Render 系统。
4. 跨语言集成：允许 Rust、C 和 C++ 实现的 GUI 框架接入。
5. 保持渲染自主权：NES 控制最终的窗口和渲染生命周期，不强制所有 GUI 框架使用同一套渲染实现。
6. 编辑器与运行时分离：游戏运行时不应被迫携带编辑器专用 GUI 框架。
7. 长期可扩展：为未来的游戏 UI、编辑器、调试工具和可视化开发工具提供基础设施。

2.2 非目标

第一阶段不计划：

* 从零实现完整 GUI 框架。
* 将所有第三方 GUI 框架统一成完全相同的控件 API。
* 强制所有 GUI 框架使用 NES 的内部绘制数据结构。
* 将 Qt、GPUI 等编辑器依赖全部打包进游戏运行时。
* 立即开发完整的可视化 UI 编辑器。

3. 核心架构原则

3.1 NES Owns Architecture, External GUI Provides Implementation

NES 拥有 GUI 子系统的架构定义、生命周期和集成协议。

外部 GUI 框架负责具体的：

* 布局计算。
* 控件与组件。
* 文本输入与编辑。
* UI 状态管理。
* 样式和主题。
* 交互逻辑。
* 绘制数据生成。

NES 负责：

* 窗口生命周期。
* 输入事件分发。
* GUI Context 管理。
* 渲染资源管理。
* GPU 资源同步。
* GUI 与游戏场景的交互。
* GUI Backend 生命周期管理。

第三方 GUI 类型不应直接进入 NES 核心公共 API。

3.2 不统一编程模型，统一集成边界

不同 GUI 框架有不同的设计理念：

类型	代表项目	特点
Immediate Mode	egui	每帧执行 UI 描述
Retained / Component	GPUI	组件树与状态管理
Declarative UI	Slint	声明式界面描述
DOM / CSS	RmlUi	文档、样式与事件
Declarative Desktop UI	Qt/QML	成熟的桌面应用 UI

这些模型不适合被强制统一。

NES 应统一生命周期、输入、窗口关联、资源和渲染接入协议，而不是试图把它们包装成相同的 Button、Panel、Layout API。

4. GUI 子系统整体架构

NES
│
├── NES Core
│
├── NES Window
│   ├── Window Lifecycle
│   ├── Window Events
│   └── DPI / Surface
│
├── NES Input
│   ├── Keyboard
│   ├── Mouse
│   ├── Touch
│   └── Input Routing
│
├── NES GUI
│   │
│   ├── nes-gui-api
│   │   ├── GUI Lifecycle
│   │   ├── Backend Interface
│   │   ├── Input Interface
│   │   └── Output Interface
│   │
│   ├── nes-gui
│   │   ├── GUI Context Manager
│   │   ├── GUI Event Routing
│   │   ├── GUI Resource Registry
│   │   └── GUI Scheduling
│   │
│   ├── nes-gui-render
│   │   ├── Texture Management
│   │   ├── Draw Data
│   │   ├── Clip / Scissor
│   │   └── Render Integration
│   │
│   ├── nes-gui-egui
│   ├── nes-gui-rmlui
│   ├── nes-gui-slint
│   └── nes-gui-gpui
│
├── NES Render
│   ├── nes-render-api
│   ├── nes-render-extract
│   └── nes-render-wgpu
│
└── NES Runtime

编辑器应用单独组织：

NES Editor
│
├── GPUI Frontend
│
├── Qt/QML Frontend (Optional)
│
└── NES Editor Protocol
        │
        ▼
    NES Engine Services

编辑器可以独立运行，并通过 NES 自己的协议与引擎通信。

这意味着 NES Editor 的 GUI 技术选型不必直接影响游戏运行时。

5. 第三方 GUI 框架评估

5.1 egui

项目地址： https://github.com/emilk/egui
实现语言： Rust
UI 模型： Immediate Mode
推荐定位： 运行时调试 UI、开发者工具、Inspector

egui 是第一阶段最适合接入的 GUI 框架。

主要优势：

* 原生 Rust 生态。
* Immediate Mode，集成和开发调试面板比较直接。
* 支持自定义集成。
* 提供 egui-wgpu 等渲染接入方案。
* 不要求 NES 将整个窗口系统交给 egui。

适合实现：

* FPS 和性能监视器。
* 场景树检查器。
* 资源检查器。
* 运行时控制台。
* 调试菜单。
* 开发者工具窗口。

主要限制：

* Immediate Mode 不一定适合所有复杂 UI 组织方式。
* 正式游戏界面可能需要额外的状态和动画组织。
* 如果直接使用现成 Renderer，可能与 NES 自身的渲染资源管理产生重复。

集成建议：

优先复用 NES 的窗口和输入系统，验证 egui 绘制数据能否稳定进入 NES 的 wgpu 渲染流程。

不应直接将 egui 的内部类型暴露到 NES 公共接口。

5.2 RmlUi

项目地址： https://github.com/mikke89/RmlUi
实现语言： C++
UI 模型： DOM / CSS 风格
推荐定位： 游戏运行时正式 UI

RmlUi 是游戏引擎 GUI 集成中特别值得研究的项目。

它采用接近 HTML 和 CSS 的方式描述界面。

界面结构可以使用 RML 文档，样式可以使用 RCSS 文件。

主要优势：

* 适合游戏 HUD 和菜单。
* DOM 风格结构易于组织。
* CSS 风格样式可以降低界面设计门槛。
* UI 逻辑与游戏逻辑可以分离。
* 可以由宿主引擎负责窗口、输入和渲染接入。

适合实现：

* 主菜单。
* 游戏 HUD。
* 角色状态面板。
* 背包与物品界面。
* 游戏设置。
* 对话框。
* 任务和交互面板。

主要限制：

* C++ 集成需要维护稳定的 C ABI Adapter。
* 需要处理资源加载、字体、纹理和事件回调。
* 需要评估现有 Renderer 与 NES GPU 资源管理的兼容性。

集成建议：

RmlUi 应作为游戏运行时正式 UI 的重点候选。

优先研究其自定义 Render Interface，将其绘制请求转换为 NES 能够提交的渲染操作。

5.3 Slint

项目地址： https://github.com/slint-ui/slint
实现语言： Rust / C++ 等
UI 模型： Declarative UI
推荐定位： 声明式游戏界面、工具型 UI

Slint 采用独立的 .slint 文件描述 UI，业务逻辑可以通过 Rust 或其他语言连接。

主要优势：

* 声明式 UI。
* UI 描述与业务逻辑分离。
* Rust 生态支持。
* 支持自定义 Platform Backend。
* 具有桌面、移动端和嵌入式等应用场景。

适合实现：

* 游戏设置界面。
* 独立工具面板。
* 启动器。
* 游戏菜单。
* 资源管理工具。

主要限制：

* 自定义 Platform Backend 不等于自动复用 NES 的 GPU Renderer。
* 需要研究其绘制流程和 GPU 资源共享。
* 需要检查实际使用的授权方案。

集成建议：

将 Slint 作为声明式 UI 的重点预研对象。

第一阶段不应直接替换 egui 或 RmlUi，而是通过独立 Adapter 验证集成可行性。

5.4 GPUI

项目地址： https://github.com/zed-industries/zed
实现语言： Rust
UI 模型： Component / Retained UI
推荐定位： NES Editor

GPUI 是 Zed 编辑器所使用的 GPU 加速 UI 框架。

主要优势：

* Rust 原生。
* GPU 加速。
* Flexbox 风格布局。
* 适合复杂桌面应用。
* 组件和状态管理适合大型界面。

适合实现：

* 编辑器主窗口。
* Docking 面板。
* 资源浏览器。
* Inspector。
* 节点编辑器外围界面。
* 项目管理界面。

主要限制：

* API 和生态成熟度需要持续关注。
* 与 NES 窗口、渲染和输入系统的集成需要验证。
* 不宜在早期将其作为不可替换的基础依赖。

集成建议：

GPUI 主要服务于 NES Editor，而不是 NES Runtime。

编辑器最好与引擎 Runtime 保持进程和依赖边界，避免 GUI 框架影响游戏运行时部署。

5.5 Qt / QML

项目地址： https://www.qt.io/
实现语言： C++
UI 模型： Declarative UI
推荐定位： 独立桌面编辑器

Qt 是成熟的跨平台应用开发框架。

QML 提供声明式界面描述能力，Qt Quick 提供 GPU 加速的 UI 渲染能力。

主要优势：

* 成熟的桌面 UI 生态。
* 控件和应用组件丰富。
* QML 声明式开发。
* 丰富的桌面应用开发经验和资料。
* 可以通过 QQuickRenderControl 等机制研究自定义渲染流程。

适合实现：

* 完整的 NES Editor。
* 项目管理工具。
* 资源管理器。
* 属性编辑器。
* 独立的开发辅助工具。

主要限制：

* 运行时和构建系统相对复杂。
* 需要管理 Qt 运行库和部署。
* C++ 与 Rust 之间需要 Adapter。
* 不同 Qt 模块的许可证可能不同，需要逐模块审查。

集成建议：

Qt/QML 保留为 NES Editor 的独立技术方案，不建议为了游戏内 UI 将整个 Qt 引入 Runtime。

6. GUI 框架能力定位对比

评价项目	egui	RmlUi	Slint	GPUI	Qt/QML
Rust 原生程度	高	低	高	高	低
游戏运行时 UI	中	高	高	低	中
编辑器 UI	高	中	中	高	高
声明式 UI	低	高	高	中	高
CSS 风格	无	有	无	无	无
复杂桌面应用	中	低	中	高	高
自定义渲染接入	较好	较好	需验证	需验证	有专用机制
C ABI 集成需求	无	需要	视接入方式	无	需要
当前建议	P0	P0	P1	P1	P2

说明：表格为架构选型判断，不代表完成了所有框架的实际性能和兼容性测试。具体版本、平台和 Renderer 都需要通过原型验证。

7. NES GUI API 设计

7.1 基本原则

NES GUI API 不负责重新实现第三方 GUI 框架的全部能力。

它只提供统一的生命周期和集成边界。

建议初期设计如下：

pub trait GuiBackend {
    fn initialize(
        &mut self,
        context: &GuiContext,
    ) -> Result<(), GuiError>;
    fn handle_input(
        &mut self,
        input: &GuiInput,
    ) -> Result<GuiInputResponse, GuiError>;
    fn update(
        &mut self,
        context: &GuiContext,
        delta_time: f32,
    ) -> Result<(), GuiError>;
    fn prepare_render(
        &mut self,
        context: &GuiContext,
    ) -> Result<GuiRenderOutput, GuiError>;
    fn shutdown(
        &mut self,
    ) -> Result<(), GuiError>;
}

这只是接口草案。不同框架的实际执行时序可能不同，因此正式实现时需要允许 Backend 使用自己的内部状态和绘制提交机制。

7.2 GUI Context

pub struct GuiContext {
    pub window_id: WindowId,
    pub viewport: Rect,
    pub dpi_scale: f32,
    pub frame_index: u64,
}

GUI Context 负责描述当前 GUI 所关联的窗口和渲染环境。

它不应该持有第三方框架的 Context 类型。

7.3 输入事件

pub enum GuiInput {
    PointerMoved {
        position: Vec2,
    },
    PointerButton {
        button: PointerButton,
        pressed: bool,
        position: Vec2,
    },
    Keyboard {
        key: KeyCode,
        pressed: bool,
    },
    TextInput {
        text: String,
    },
    Scroll {
        delta: Vec2,
    },
    FocusChanged {
        focused: bool,
    },
}

输入系统需要处理：

* 键盘焦点。
* 鼠标焦点。
* 输入事件消费。
* IME 输入法。
* 文本输入。
* DPI 缩放。
* 多窗口输入隔离。

7.4 输入消费机制

GUI 必须能够告知 NES Input 系统某个输入是否已经被 UI 消费。

例如：

pub struct GuiInputResponse {
    pub consumed_pointer: bool,
    pub consumed_keyboard: bool,
    pub wants_text_input: bool,
}

这样可以避免点击 GUI 按钮时同时触发游戏世界中的操作。

需要注意，实际实现中应支持按事件或按输入类别进行消费，而不应只依赖全局布尔值。

8. GUI 渲染架构

8.1 不强制所有 Backend 使用统一 Renderer

不同 GUI 框架的渲染方式差异较大。

因此 NES 需要支持两类集成方式。

方案 A：Draw Data Integration

第三方 GUI 输出顶点、索引、纹理引用、裁剪区域和绘制批次。

NES 将其转换为自身的渲染提交。

适合研究：

* egui
* RmlUi

示意结构：

pub struct UiDrawData {
    pub vertices: Vec<UiVertex>,
    pub indices: Vec<u32>,
    pub batches: Vec<UiBatch>,
}
pub struct UiBatch {
    pub texture: UiTextureId,
    pub index_start: u32,
    pub index_count: u32,
    pub clip_rect: Rect,
}

该数据结构属于 NES 的可选内部绘制协议，不应要求所有第三方框架都必须输出它。

方案 B：External Renderer Integration

第三方框架使用自己的 Renderer，但与 NES 共享窗口、Surface 或 GPU 资源。

适合研究：

* Slint
* GPUI
* Qt Quick

实际接入方式可能包括：

* 离屏渲染。
* 共享 GPU 纹理。
* 外部渲染设备接入。
* 渲染命令协调。
* 资源同步和 Fence 管理。

具体能力必须逐个框架验证。

8.2 GUI 与 Render 的关系

GUI 不应该绕过 NES Render 系统随意访问 GPU。

建议由 NES 统一协调：

NES Runtime Frame
        │
        ▼
Input Processing
        │
        ▼
GUI Update
        │
        ▼
Scene Update
        │
        ▼
Render Preparation
        │
        ├── World Rendering
        │
        ├── GUI Rendering
        │
        └── Post Processing
        │
        ▼
Present

实际渲染顺序需要支持不同 GUI 层级，例如：

* 世界空间 UI。
* 屏幕空间 UI。
* 调试 UI。
* 编辑器叠加层。

不能将所有 GUI 固定在最终 Post Processing 之后，否则部分 UI 无法参与 HDR、Bloom 或其他渲染效果。

8.3 世界空间 UI

未来应支持：

* UI 渲染到 Texture。
* UI 贴附到 3D Mesh。
* 3D 空间中的交互面板。
* Raycast 输入转换。
* 世界空间 UI 的遮挡和深度测试。

第一阶段不需要实现，但架构不能阻止未来加入。

9. 资源管理

GUI 子系统需要处理独立的资源类型：

Gui Resources
│
├── Fonts
├── Textures
├── Icons
├── UI Documents
├── Stylesheets
└── Themes

建议建立 NES 自己的资源标识和生命周期管理。

第三方 GUI 的纹理句柄、字体句柄和内部对象不能直接作为 NES AssetKey 的替代品。

需要考虑：

* 字体热重载。
* UI 文档热重载。
* 图片资源更新。
* 纹理释放。
* DPI 变化。
* 多窗口资源共享。
* 资源加载失败处理。

10. 编辑器 UI 与游戏运行时 UI 分离

这是本架构最重要的决策之一。

10.1 Runtime GUI

负责游戏本身需要的界面。

包括：

* 主菜单。
* HUD。
* 背包。
* 角色状态。
* 对话。
* 设置。
* 交互面板。

建议使用 RmlUi 和 egui 进行第一阶段验证。

10.2 Editor GUI

负责游戏开发过程中的工具界面。

包括：

* 场景树。
* Inspector。
* 资源浏览器。
* 节点编辑器。
* 动画编辑器。
* 材质编辑器。
* 项目管理。
* 调试工具。

建议优先研究 GPUI。

如果未来需要成熟、丰富的桌面应用能力，可以使用 Qt/QML。

10.3 Editor 与 Runtime 通信

不建议让编辑器 GUI 直接操作 Runtime 内部对象。

建议通过 NES 自有协议通信：

NES Editor
    │
    ▼
NES Editor Protocol
    │
    ▼
NES Engine Services
    │
    ├── Scene Service
    ├── Asset Service
    ├── Resource Service
    ├── Runtime Service
    └── Debug Service

这样未来可以替换编辑器 GUI，而不必重写引擎核心服务。

11. Crate 规划

建议初期采用以下结构：

Crate	职责
nes-gui-api	GUI 生命周期、输入和 Backend 接口
nes-gui	Context、调度、事件和资源管理
nes-gui-render	GUI 与 NES Render 的集成
nes-gui-egui	egui Adapter
nes-gui-rmlui	RmlUi Adapter
nes-editor	编辑器应用层，独立于 Runtime

后续根据实际需求再增加：

* nes-gui-slint
* nes-gui-gpui
* nes-gui-qt
* nes-gui-theme
* nes-gui-document

不建议为了每个第三方 GUI 框架都提前创建一层空壳 Crate。

12. FFI 与原生库集成

RmlUi 和 Qt 需要重点考虑 Rust/C++ 交互。这里的 Rust trait 只能作为进程内实现草案；独立编译的 GUI backend 必须另行定义稳定的 C ABI，不能把 Rust trait 当成二进制插件接口。

建议采用：

NES Rust Core
      │
      ▼
NES GUI Adapter
      │
      ▼
C ABI Boundary
      │
      ▼
C/C++ Wrapper
      │
      ▼
External GUI Library

设计要求：

1. 不允许 C++ 异常跨越 C ABI。
2. 不允许 Rust Panic 跨越 FFI 边界。
3. 所有句柄必须有明确生命周期。
4. 尽可能使用批量调用，减少跨语言细粒度调用。
5. 所有字符串和数组必须明确所有权。
6. GUI Backend 必须支持安全销毁。
7. 线程亲和性必须在接口层明确。
8. C ABI 结构体使用 struct_size 和 api_version 进行版本控制。

对于 Rust 原生框架，不需要为了形式统一而额外绕一层 C ABI。

13. 性能与线程模型

GUI 本身通常不是游戏中最重的系统，但复杂界面、文本布局、大量控件和高频状态更新仍可能造成明显开销。

需要重点测试：

* UI Update 耗时。
* Layout 耗时。
* Draw Call 数量。
* 顶点和索引上传量。
* 纹理更新次数。
* GPU 同步开销。
* UI 输入延迟。
* 多窗口开销。

线程模型建议：

Main / UI Thread
    │
    ├── Input
    ├── GUI Events
    ├── GUI Update
    └── Layout
         │
         ▼
Render Thread
    │
    ├── Upload UI Data
    ├── GUI Render
    └── Present

但不能强制所有 GUI 框架使用这一模型。

有些框架要求特定线程执行更新、布局或渲染，因此 Adapter 必须声明并遵循对应的线程约束。

14. 平台支持

第一阶段优先支持：

* Windows
* Linux

后续考虑：

* macOS
* Android
* iOS

平台适配需要验证：

* Window Backend。
* GPU Backend。
* DPI。
* 字体回退。
* IME。
* 多窗口。
* 输入事件。
* 触控。
* GPU 资源共享。

GUI 框架本身支持某个平台，并不代表 NES 的集成方案已经支持该平台。

15. 许可证治理

NES 主体使用 Apache-2.0。

第三方 GUI 依赖需要逐项审查：

项目	主要许可证方向	注意事项
egui	MIT / Apache-2.0	检查实际依赖版本
Slint	GPLv3 / 商业授权等方案	依据具体版本和授权方式审查
GPUI	Apache-2.0	检查实际仓库和依赖许可证
Qt	LGPL / GPL / 商业授权	按模块审查
RmlUi	MIT	检查依赖和资源许可证

不能仅凭框架主体许可证判断整个集成产物的许可证义务。

尤其需要审查：

* 静态链接与动态链接方式。
* 第三方依赖。
* 字体许可证。
* 图标和主题资源。
* 发布包中的动态库。
* 商业发行要求。

16. 开发路线图

Phase 0：架构准备

目标：明确 GUI 与 NES 现有基础设施的边界。

工作内容：

* 研究现有 Window 生命周期。
* 研究 Input 事件分发。
* 研究 Render 提交流程。
* 明确 GUI Context 生命周期。
* 定义 Backend 接口草案。
* 确定纹理和字体资源管理方案。

验收条件：

* GUI 架构不依赖某个特定框架。
* 输入、渲染和窗口职责明确。
* 不破坏现有 2D Render 契约。

Phase 1：单一 GUI 原型（优先 egui）

目标：完成第一个 Rust GUI Backend。

工作内容：

* 接入 egui。
* 接收 NES Input。
* 完成窗口和 DPI 适配。
* 将 egui 绘制结果接入 NES Render。
* 实现调试面板。
* 实现性能监视器。

验收条件：

* 不需要额外创建独立窗口系统。
* UI 可以与 NES 场景同时运行。
* 输入消费机制有效。
* 窗口销毁时 GUI 资源可以正确释放。
* 不影响现有渲染和帧循环。

Phase 2：RmlUi 可行性对照（不与 egui 并行接入）

目标：完成正式游戏 UI 的候选实现。

工作内容：

* 构建 C++ Wrapper。
* 建立稳定 C ABI。
* 实现 RmlUi Render Interface Adapter。
* 实现 RML/RCSS 资源加载。
* 实现输入事件转换。
* 实现基础 UI 文档热重载。

验收条件：

* 能够显示游戏 HUD。
* 能够响应鼠标和键盘事件。
* 能够加载字体、图片和样式。
* 不需要 RmlUi 直接控制 NES Window。
* 可以与 egui 同时运行。

Phase 3：声明式 UI 预研

目标：验证 Slint。

工作内容：

* 建立独立测试项目。
* 研究自定义 Platform Backend。
* 研究 GPU 资源共享。
* 测试窗口和输入接入。
* 测试渲染性能。

验收条件：

* 能够稳定运行独立 UI。
* 能够与 NES 窗口生命周期协调。
* 不影响 NES Render 的资源管理。

Phase 4：Editor GUI 预研

目标：研究 GPUI 和 Qt/QML。

工作内容：

* 构建独立编辑器窗口。
* 实现基础 Docking 和 Panel。
* 实现资源浏览器原型。
* 实现 Inspector 原型。
* 建立 Editor Protocol 通信。

验收条件：

* 编辑器与 Runtime 具有独立生命周期。
* 编辑器 GUI 框架可以替换。
* 不需要让第三方 GUI 框架直接访问 Runtime 内部对象。

Phase 5：长期完善

目标：形成完整的 NES GUI 生态。

可能的功能：

* GUI Theme System。
* UI Document Hot Reload。
* UI Animation。
* UI Data Binding。
* UI Localization。
* World Space UI。
* UI Editor。
* 自定义 GUI Backend 插件。

这些功能应根据实际需求逐步实现，不应提前全部加入核心架构。

17. 最终技术决策建议

第一阶段采用以下技术组合：

系统	技术方案	定位
GUI 基础设施	NES 自有	生命周期、输入、资源、调度
调试 GUI	egui	首个原型候选
游戏 UI	RmlUi	原型验证；不预选为正式依赖
声明式 UI	Slint	第二阶段预研
Rust 编辑器 GUI	GPUI	编辑器技术预研
桌面应用 GUI	Qt/QML	长期备选

核心决策：

NES 不应该绑定某个 GUI 框架，而应该拥有一套自己的 GUI 集成架构。

外部 GUI 框架负责界面实现，NES 负责窗口、输入、资源、生命周期和渲染协调。

游戏运行时 UI 和编辑器 UI 保持独立。必要时允许它们使用完全不同的技术栈。

⸻

18. 参考项目

项目	官方仓库 / 网站
egui	https://github.com/emilk/egui
Slint	https://github.com/slint-ui/slint
GPUI / Zed	https://github.com/zed-industries/zed
Qt	https://www.qt.io/
RmlUi	https://github.com/mikke89/RmlUi

19. 架构总结

NES 的 GUI 子系统应当成为一个独立、可扩展的基础设施，而不是简单地把某个 GUI 框架包装成引擎模块。

最终形成：

* NES 拥有 GUI 生命周期和集成协议。
* GUI Backend 可以由 Rust、C 或 C++ 实现。
* 游戏运行时和编辑器拥有独立 GUI 技术选型。
* GUI 可以复用 NES 的 Window、Input 和 Render。
* 第三方 GUI 类型不会污染 NES 核心公共 API。
* 未来可以替换 GUI 框架，而不需要重构引擎核心。

这与 NES 整体架构的核心方向保持一致：

NES Owns Architecture. External Libraries Provide Capabilities.