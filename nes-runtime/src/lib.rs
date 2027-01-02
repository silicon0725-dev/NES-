//! NES 2.0 引擎组装层：把七个 crate 装配成一条帧循环。
//!
//! # 这一层是什么
//!
//! M1~M4 交付了五个各司其职的 crate，但至今"渲染"都由测试与示例**手工驱动**
//! 服务端。本 crate 补上最后一块拼图 —— **真实场景树驱动整条管线**：
//!
//! ```text
//! SceneTree（节点 + 属性 + 资源声明）
//!   └─ bind: ResourceTable -> AssetRegistry（FsLoader 从磁盘加载字节）
//!        └─ upload: BMP 解码 -> TextureRegistry（按键注册 GPU 纹理，键位 =
//!           AssetKey::as_render_key 的位镜像，与提取层 `render_key_of_bits` 同源）
//!        └─ register: WAV 解码 -> Mixer（S13 第 2 期；键 = 资源路径去扩展名，
//!           已开音频时随 bind 注册，脚本 `play` 按键引用）
//!   └─ frame: SceneTree::tick（结构落地 + enter/ready/process 生命周期 +
//!        变换冲洗，宿主行为经 SceneObserver 挂入）-> RenderExtractor::extract_into
//!        （语义 -> 渲染物的唯一翻译点，推给 WgpuRenderServer 并产出命令流）
//!        -> CommandConsumer::consume（命令 -> 清屏/精灵/控件/文本 -> 离屏读回）
//!   └─ audio: open_audio 一次装配（Mixer + waveOut 设备线程）；混音由设备
//!        线程自动跑（~10ms 一缓冲），帧循环只把脚本 `play` 落地的
//!        Cmd::PlaySound 键转交混音器 —— 音频不进语义状态与指纹。
//!   └─ video: Video 资源 bind 时经 nes-media 解析容器（S15），帧 0 先上传；
//!        运行中每帧把在播视频的当前帧经**同键覆写**注册进 GPU 注册表
//!        （`video` 模块）—— Sprite2D 引用该资源即播画面；脚本
//!        `video_play`/`video_stop` 经 Cmd 驱动，播放状态不进语义状态。
//!
//! # 不做什么（边界纪律）
//!
//! - **不实现语义**：变换、z 序、相机、锚点、排版的算式分别冻结在
//!   `nes-scene` / `nes-render-api`；音频的解码/混音/设备语义冻结在
//!   `nes-audio`；本层只搬运与组合；
//! - **不改上游**：七个 crate 一行不动（本层是它们之上的新叶子，G11 钉住）；
//! - **纹理解码口径**：资产以 **BMP** 交付（`nes-render-wgpu::bmp` 手写解析，
//!   零依赖纪律，快路径）；S14 起图片（PNG/JPEG/GIF/WebP…）与扩展音频
//!   （MP3/FLAC/OGG/M4A）经 **nes-media 适配层**解码（两个白名单适配层之一，允许第三
//!   方的 crate，G13 白名单：image 系 / symphonia 系）—— 解码产物映射到
//!   既有类型（RGBA8 -> 纹理注册表；`nes_audio::Wav` 同构 -> 混音器），
//!   装载序恒为 **手写快路径优先、适配层回落**（零解码开销者优先）。
//!
//! # 帧循环
//!
//! [`NesRuntime::frame`] 一帧做四件事：tick（结构落地 + 生命周期 + 变换冲洗，
//! [`NesRuntime::frame_with`] 可挂宿主行为观察者）-> 提取（含 `submit_into`）
//! -> GPU 消费。命令缓冲与提取缓冲跨帧复用（稳态零分配，方案 D 第三件套）。
//!
//! # 热重载
//!
//! [`NesRuntime::poll_reloads`] 轮询文件变化（内容戳判定），配合
//! [`NesRuntime::upload_pending_textures`] 把新版本字节重传 GPU —— 引擎侧
//! "改磁盘文件 -> 下一帧画面变化"的完整链路。

use std::collections::BTreeMap;
pub mod extension;
pub mod headless;
mod video;

use std::cell::RefCell;
#[cfg(target_os = "linux")]
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
#[cfg(target_os = "linux")]
use std::ffi::CString;
use std::sync::{Arc, Mutex};

use nes_asset::{AssetKey, AssetKind, AssetRegistry, FsLoader, ReloadReport};
use nes_render_api::input::{InputCollector, InputSnapshot};
use nes_render_api::{FrameInfo, RenderAssetKey, RenderCommand, Vec2};
use nes_render_wgpu::FrameStats;
use nes_render_extract::RenderExtractor;
use nes_render_wgpu::bmp;
use nes_render_wgpu::{
    BackendError, CommandConsumer, FrameOutcome, GpuContext, RenderTarget, SpriteAtlas,
    SurfaceTarget, WgpuRenderServer,
};
use nes_render_wgpu::input_queue::drain_input;
#[cfg(windows)]
use nes_render_wgpu::window::Window;
#[cfg(target_os = "linux")]
use nes_render_wgpu::x11::ArgbWindow;
use nes_scene::scene_io::{instantiate_doc_with_resources, parse_ron, write_ron_with_resources};
use nes_scene::{
    AdoptReport, BindReport, NoObserver, PackOptions, ResId, ResourceTable, SceneDoc, SceneObserver,
    SceneTree, ScriptVm, TableError, TeeObserver, TickStats, Value, UiVm};
use nes_audio::{AudioDevice, Mixer};

pub use extension::{
    nes_to_value, value_to_nes, ExtCapsState, ExtensionManager, ExtensionSignalObserver,
};
pub use headless::{run, HeadlessReport};

/// Runtime-side adapter over native window APIs.
enum PlatformWindow {
    #[cfg(windows)]
    Windows(Window),
    #[cfg(target_os = "linux")]
    X11 { native: Rc<ArgbWindow>, cached_size: Cell<(u32, u32)> },
}

impl PlatformWindow {
    fn open(title: &str, width: u32, height: u32) -> Result<Self, BackendError> {
        #[cfg(windows)]
        { return Ok(Self::Windows(Window::open(title, width, height)?)); }
        #[cfg(target_os = "linux")]
        {
            let title = CString::new(title).map_err(|_| BackendError::X11Window("window title contains NUL".into()))?;
            let native = Rc::new(ArgbWindow::open(&title, width, height)?);
            if width >= 384 && height >= 240 {
                native.set_min_size(384, 240)?;
            }
            native.show();
            let cached_size = Cell::new(native.client_size()?);
            return Ok(Self::X11 { native, cached_size });
        }
        #[allow(unreachable_code)]
        Err(BackendError::ConfigMismatch("windowed Runtime is supported on Windows and Linux/X11 only".into()))
    }

    fn pump(&self) -> bool {
        match self {
            #[cfg(windows)] Self::Windows(window) => window.pump(),
            #[cfg(target_os = "linux")] Self::X11 { native, .. } => {
                if native.poll_close_requested() {
                    false
                } else {
                    native.discard_pointer_exposure_events();
                    true
                }
            }
        }
    }

    fn try_client_size(&self) -> Result<(u32, u32), BackendError> {
        match self {
            #[cfg(windows)] Self::Windows(window) => Ok(window.client_size()),
            #[cfg(target_os = "linux")] Self::X11 { native, cached_size } => {
                let size = native.client_size()?;
                if size.0 > 0 && size.1 > 0 {
                    cached_size.set(size);
                }
                Ok(size)
            }
        }
    }

    fn client_size(&self) -> (u32, u32) {
        match self {
            #[cfg(windows)]
            Self::Windows(window) => window.client_size(),
            #[cfg(target_os = "linux")]
            Self::X11 { cached_size, .. } => self.try_client_size().unwrap_or_else(|_| cached_size.get()),
        }
    }

    fn set_ime_caret(&self, x: i32, y: i32) {
        match self {
            #[cfg(windows)] Self::Windows(window) => window.imm_set_caret_point(x, y),
            #[cfg(target_os = "linux")] Self::X11 { .. } => { let _ = (x, y); }
        }
    }
}
/// 组装好的引擎帧循环。
///
/// 装配一次、逐帧推进；`tree_mut` / `resources_mut` / `registry_mut` 暴露给
/// 宿主做场景编辑与资产管理，`frame` 消费当前状态产出一帧像素。
pub struct NesRuntime {
    tree: SceneTree,
    table: ResourceTable,
    registry: AssetRegistry,
    extractor: RenderExtractor,
    server: WgpuRenderServer,
    /// 渲染消费端（GPU）。**headless 装配没有它**（[`Self::open_headless`]）——
    /// 渲染路径如实报错，语义路径（tick/输入/装载/指纹）完全同一套。
    consumer: Option<CommandConsumer>,
    commands: Vec<RenderCommand>,
    /// 资产根（场景文件与资源路径都相对它解析；`load_scene`/`save_scene` 用）。
    root: std::path::PathBuf,
    /// 已声明的纹理槽位（上传遍历用，声明序确定）。
    texture_slots: Vec<ResId>,
    /// 槽位 -> 已上传的资产版本（热重载判定：版本变化才重传）。
    uploaded_version: BTreeMap<ResId, u32>,
    /// 窗口模式（`open_windowed` 装配；析构序在消费器之后）。
    window: Option<PlatformWindow>,
    /// 窗口呈现目标（窗口模式）。
    surface: Option<SurfaceTarget>,
    /// 当前场景的磁盘来源（`load_scene` 记录、`instantiate_scene` 清除）——
    /// 子场景热重载的入口：任一 Scene 类资产变化 -> 从来源整树重载。
    scene_source: Option<String>,
    /// 输入折叠器（S7.2：平台事件流 -> 帧快照）。
    input_collector: InputCollector,
    /// 输入快照共享槽（键探针读它 —— `mount_key_probe` 接线）。
    input_state: Rc<RefCell<InputSnapshot>>,
    /// UI 交互状态机（S12.1）：每帧在 simulate 与 extract 之间更新，
    /// 状态表经 `RenderExtractor::attach_ui` 共享给提取层做四态着色。
    ui_vm: UiVm,
    /// 固定模拟步长（S8.1；`None` = 宿主纪律模式：帧 delta 原样一步）。
    fixed_step: Option<f32>,
    /// 蓄步器余量（fixed_step 模式下跨帧携带）。
    step_remainder: f32,
    /// 螺旋钳制丢弃的模拟步累计数（S8.1 如实计数）。
    steps_dropped: u64,
    /// 扩展运行时（S17 第 2 期；`None` = 未开扩展 —— 与音频面同一纪律，
    /// 不开扩展的路径零开销）。只持 JS 侧 + 快照/队列；树的真身仍在本
    /// 结构体，经 `update_extensions` 的字段级借用拆分桥接。
    extensions: Option<extension::ExtensionManager>,
    /// 混音器（S13 第 2 期；`None` = 未开音频）。与设备线程共享同一份
    ///（`Arc<Mutex>`：设备填充线程每 ~10ms 锁一次做 mix_into；宿主侧
    /// 注册/播放走同一把锁，毒化容忍 —— 音频不因别处 panic 哑掉）。
    /// **不开音频的路径完全不构造它** —— 逐位同基线。
    mixer: Option<Arc<Mutex<Mixer>>>,
    /// waveOut 输出设备（`open_audio` 打开；STOP/编辑不关 —— 幂等无害，
    /// 空混音器静音填充）。设备线程自动跑混音，帧循环**不做**每帧混音。
    device: Option<AudioDevice>,
    /// 已声明的声音槽位（上传遍历用，声明序确定；与 `texture_slots` 同构）。
    sound_slots: Vec<ResId>,
    /// 槽位 -> 已注册进混音器的资产版本（热重载重注册判定）。
    registered_version: BTreeMap<ResId, u32>,
    /// 已声明的视频槽位（S15；bind 解析遍历用，声明序确定 —— 与
    /// `texture_slots` / `sound_slots` 同构）。
    video_slots: Vec<ResId>,
    /// 视频运行表（S15）：槽位 -> 解析容器 + 渲染键 + 播放状态。**渲染侧
    /// 状态** —— 不进树、不进语义指纹（确定性裁决，见 `video` 模块文档）。
    videos: BTreeMap<ResId, video::VideoEntry>,
    /// 视频换页累计数（含 bind 首帧上传；诊断/测试观测面）。
    video_swaps: u64,
}

impl NesRuntime {
    /// 装配（离屏目标 `width` x `height`，资产根 = 当前目录）。
    pub fn open(width: u32, height: u32) -> Result<Self, BackendError> {
        Self::open_with_root(Path::new("."), width, height)
    }

    /// 装配（资产根目录指定；场景文件的相对资源路径都在该根内解析）。
    pub fn open_with_root(
        root: &Path,
        width: u32,
        height: u32,
    ) -> Result<Self, BackendError> {
        Self::assemble(root, width, height)
    }

    /// 窗口模式装配（资产根 = 当前目录）。
    pub fn open_windowed(
        title: &str,
        width: u32,
        height: u32,
    ) -> Result<Self, BackendError> {
        Self::open_windowed_with_root(Path::new("."), title, width, height)
    }

    /// 窗口模式装配（资产根目录指定），帧循环走 [`Self::frame_windowed`]。
    ///
    /// 离屏目标仍按客户区尺寸装配（`frame()` 可照常用于断言/截图），
    /// 窗口路径与离屏路径共用同一条提取/命令/渲染语义。
    /// 装配序：GPU/离屏目标先就位（失败时不闪窗口），再开窗口、再建表面。
    pub fn open_windowed_with_root(
        root: &Path,
        title: &str,
        width: u32,
        height: u32,
    ) -> Result<Self, BackendError> {
        let mut rt = Self::assemble(root, width, height)?;
        let window = PlatformWindow::open(title, width, height)?;
        let Some(consumer) = &rt.consumer else {
            return Err(BackendError::ConfigMismatch(
                "窗口模式需要 GPU 装配（此处不可达：assemble(true)）".into(),
            ));
        };
        let surface = match &window {
            #[cfg(windows)]
            PlatformWindow::Windows(native) => SurfaceTarget::new(consumer_ctx(consumer), native)?,
            #[cfg(target_os = "linux")]
            PlatformWindow::X11 { native, .. } => SurfaceTarget::new_x11(consumer_ctx(consumer), Rc::clone(native))?,
        };
        rt.window = Some(window);
        rt.surface = Some(surface);
        Ok(rt)
    }

    /// 公共装配：场景树/资产表/提取器/服务端/消费器（窗口与表面留空）。
    fn assemble(
        root: &Path,
        width: u32,
        height: u32,
    ) -> Result<Self, BackendError> {
        Self::assemble_with(root, width, height, true)
    }

    /// headless 装配：**同一运行时、同一 tick 语义，无 GPU/窗口**。
    ///
    /// 架构口径（S7.3）：headless 不是"窗口关掉继续跑"，也不是第二套
    /// 运行时 —— 只是不装配渲染端。`frame*`/`upload_pending_textures`
    /// 如实报错；装载/输入/tick/指纹与窗口模式逐字节同路径。
    pub fn open_headless(root: &Path) -> Result<Self, BackendError> {
        Self::assemble_with(root, 0, 0, false)
    }

    fn assemble_with(
        root: &Path,
        width: u32,
        height: u32,
        gpu: bool,
    ) -> Result<Self, BackendError> {
        let consumer = if gpu {
            let ctx = GpuContext::open()?;
            let target = RenderTarget::with_size(&ctx, width, height)?;
            let atlas = SpriteAtlas::new(&ctx)?;
            Some(CommandConsumer::new(ctx, target, atlas)?)
        } else {
            None
        };
        let mut rt = Self {
            tree: SceneTree::new("root"),
            table: ResourceTable::new(),
            registry: AssetRegistry::new(FsLoader::new(root)),
            extractor: RenderExtractor::new(),
            server: WgpuRenderServer::new(),
            consumer,
            commands: Vec::new(),
            root: root.to_path_buf(),
            texture_slots: Vec::new(),
            uploaded_version: BTreeMap::new(),
            window: None,
            surface: None,
            scene_source: None,
            input_collector: InputCollector::new(),
            input_state: Rc::new(RefCell::new(InputSnapshot::default())),
            ui_vm: UiVm::new(),
            fixed_step: None,
            step_remainder: 0.0,
            steps_dropped: 0,
            extensions: None,
            mixer: None,
            device: None,
            sound_slots: Vec::new(),
            registered_version: BTreeMap::new(),
            video_slots: Vec::new(),
            videos: BTreeMap::new(),
            video_swaps: 0,
        };
        rt.extractor.attach_ui(rt.ui_vm.states_rc());
        // S12.1：UI 状态机的输入读面在装配处直接挂上 —— 输入视图只共享
        // `input_state` Rc，不依赖宿主调用 `mount_input_view`。这样任何
        // 宿主（包括不用 ScriptVm/NoObserver 的示例）都能驱动 UiVm 的
        // 悬停/按下命中；之后每帧 `collect_input` 自动刷新读数。
        rt.ui_vm
            .set_input_view(Rc::new(SnapshotView(rt.input_state.clone())));
        Ok(rt)
    }

    /// 窗口模式推进一帧（无行为代码）：泵消息 -> tick -> 提取 -> 渲染到表面 -> 呈现。
    ///
    /// 返回 `Ok(None)` 表示窗口已关闭（帧循环应停止）；`Ok(Some(stats))`
    /// 为本帧统计。**注意**：场景相机的视口应与窗口客户区一致（由宿主在
    /// 搭场景时设置），本方法不代改相机。
    pub fn frame_windowed(
        &mut self,
        frame: &FrameInfo,
    ) -> Result<Option<FrameStats>, BackendError> {
        self.frame_windowed_with(frame, &mut NoObserver)
    }

    /// 窗口模式推进一帧（宿主行为经 [`SceneObserver`] 挂入），阶段序同
    /// [`Self::frame_with`]，仅消费端换成窗口表面。
    ///
    /// 帧首（泵后、模拟前）自动做一次 [`Self::sync_surface_to_window`]：
    /// 客户区变化（拖拽/最大化）当帧把表面重配到新尺寸 —— 交换链像素
    /// 与客户区 1:1，不再经合成器把旧尺寸的画面拉伸铺满窗口（S12-4
    /// "最大化横向拉长"的根修）。视图/相机的重绑属宿主（壳层）职责。
    pub fn frame_windowed_with(
        &mut self,
        frame: &FrameInfo,
        obs: &mut dyn SceneObserver,
    ) -> Result<Option<FrameStats>, BackendError> {
        let Some(window) = &self.window else {
            return Err(BackendError::ConfigMismatch(
                "非窗口模式运行时（用 open_windowed 装配）".to_string(),
            ));
        };
        if !window.pump() {
            return Ok(None);
        }
        if self.surface.is_none() {
            return Err(BackendError::ConfigMismatch("窗口模式缺少表面".to_string()));
        }
        self.sync_surface_to_window()?;
        let _steps = self.simulate(frame.delta, obs);
        // S15：视频逐帧推进（在 GPU 提取前换页 —— 当帧像素即当前帧；
        // 帧解码失败如实上抛，与纹理解码失败同律）。
        self.advance_videos(frame.delta)?;
        // S12.1：UI 状态机在 simulate 后、提取前更新（看到当帧终值；
        // 提取层随即读状态表做四态着色）。鼠标按 视图/客户区 折算
        //（渲染把视图空间拉伸铺满表面 —— 窗口缩放后错位的根修）。
        let scale = self.mouse_view_scale((frame.viewport.x, frame.viewport.y));
        self.ui_vm
            .update(&self.tree, (frame.viewport.x, frame.viewport.y), scale);
        self.extractor.extract_into(
            &mut self.tree,
            &self.table,
            &mut self.server,
            frame,
            &mut self.commands,
        );
        let Some(consumer) = &mut self.consumer else {
            return Err(BackendError::ConfigMismatch(
                "headless 运行时没有渲染端（用 open_windowed 装配窗口模式）".into(),
            ));
        };
        // 表面借用放在 simulate/extract 之后（整 self 可变借用的墙后面）。
        let surface = self.surface.as_ref().expect("上面已判存在");
        let stats = consumer.consume_to_surface(&self.commands, surface)?;
        Ok(Some(stats))
    }

    /// 场景树（宿主在此搭节点、写属性、改变换）。
    pub fn tree_mut(&mut self) -> &mut SceneTree {
        &mut self.tree
    }

    /// 资源声明表。
    pub fn resources_mut(&mut self) -> &mut ResourceTable {
        &mut self.table
    }

    /// 资产注册表（加载状态、事件订阅、重试等）。
    pub fn registry_mut(&mut self) -> &mut AssetRegistry {
        &mut self.registry
    }

    /// GPU 消费器（设置默认字体、注册表诊断等宿主侧操作）。
    /// headless 装配如实报 `None`（不装渲染端就没有消费器）。
    pub fn consumer_mut(&mut self) -> Option<&mut CommandConsumer> {
        self.consumer.as_mut()
    }

    /// 声明一张纹理资源（记录槽位，供 [`Self::upload_pending_textures`] 遍历）。
    pub fn declare_texture(&mut self, path: &str) -> Result<ResId, TableError> {
        let id = self.table.declare(path, AssetKind::Texture)?;
        self.texture_slots.push(id);
        Ok(id)
    }

    /// 声明一张**图片**资源（S14：经 nes-media 适配层解码 —— PNG/JPEG/
    /// GIF/WebP 等白名单格式；格式按文件头内容探测，不看扩展名）。
    ///
    /// 与 [`Self::declare_texture`] 同一条纹理通道：kind = Texture
    /// （`AssetKind` 没有 Image 变体 —— 图片与 BMP 纹理是同一渲染面的两种
    /// 交付格式），槽位进同一上传队列；上传时解码序为 **BMP 快路径优先、
    /// nes-media 回落**（见 [`Self::upload_pending_textures`]）。解码失败
    /// 与既有纹理契约同律：指名路径如实报错，不静默跳过（BMP 与适配层
    /// 两路原因都带上 —— 编辑器按行展示，不崩帧）。
    ///
    /// 返回 `Err` 仅当路径本身非法/与既有声明冲突（[`TableError`]，与
    /// [`Self::declare_texture`] 同口径换成 [`BackendError::Io`] 承载）。
    pub fn declare_image(&mut self, rel: &str) -> Result<ResId, BackendError> {
        let id = self
            .table
            .declare(rel, AssetKind::Texture)
            .map_err(|e| BackendError::Io(format!("声明图片 {rel} 失败：{e}")))?;
        self.texture_slots.push(id);
        Ok(id)
    }

    /// 从磁盘加载场景文件（相对资产根的 RON），实例化并**替换**当前树与资源表。
    ///
    /// `sub_scene` 引用（子场景嵌套，草案 §10）在实例化前**递归展开**：被引
    /// 场景文件相对资产根读取、槽位重编号合并（父子文件槽位号各管各的）。
    /// 展开失败（文件缺失/解析失败/循环引用）如实报错并指名路径。
    /// 返回资源体检报告（悬垂引用 / 类别冲突如实暴露，是否接受由宿主裁决，
    /// [`AdoptReport::is_clean`] 可作门槛）。纹理槽位按文档声明序重建上传
    /// 队列，上传账目清零；之后宿主照常 `bind_assets` + `upload_pending_textures`。
    /// 替换是全量的：当前树/表被丢弃 —— 场景文件是事实来源。
    pub fn load_scene(&mut self, rel_path: &str) -> Result<AdoptReport, BackendError> {
        let full = self.root.join(rel_path);
        let text = std::fs::read_to_string(&full)
            .map_err(|e| BackendError::Io(format!("读场景 {} 失败：{e}", full.display())))?;
        let doc = parse_ron(&text)
            .map_err(|e| BackendError::Io(format!("场景 {} 解析失败：{e}", full.display())))?;
        // 子场景展开：文件读取经闭包注入（相对资产根）。
        let root = self.root.clone();
        let expanded = nes_scene::expand_subscenes(&doc, &mut |rel| {
            let child = std::fs::read_to_string(root.join(rel)).map_err(|e| e.to_string())?;
            parse_ron(&child).map_err(|e| e.to_string())
        })
        .map_err(|e| BackendError::Io(format!("场景 {rel_path} 子场景展开失败：{e}")))?;
        let report = self.instantiate_scene(expanded)?;
        self.scene_source = Some(rel_path.to_string());
        Ok(report)
    }

    /// 场景文档 -> 当前运行时（树/表/纹理槽位/上传账目全量替换）。
    ///
    /// 文档里的 `Resource(n)` 槽位号原样复原 —— 属性引用、资源表、GPU 注册
    /// 表三处的身份位在磁盘往返后保持同源（M3 埋的线，这里接通到文件）。
    /// 文档直入没有磁盘来源：`scene_source` 清空（子场景热重载随之停摆，
    /// 直到下次 `load_scene`）。
    pub fn instantiate_scene(&mut self, doc: SceneDoc) -> Result<AdoptReport, BackendError> {
        let (tree, table, report) = instantiate_doc_with_resources(&doc)
            .map_err(|e| BackendError::Io(format!("场景实例化失败：{e}")))?;
        self.tree = tree;
        self.texture_slots = table
            .iter()
            .filter(|e| e.kind() == Some(AssetKind::Texture))
            .map(|e| e.id())
            .collect();
        // 声音槽位同理重建（S13 第 2 期）：声明序确定，注册遍历不依赖表序。
        self.sound_slots = table
            .iter()
            .filter(|e| e.kind() == Some(AssetKind::Audio))
            .map(|e| e.id())
            .collect();
        // 视频槽位同理重建（S15）：声明序确定；运行侧视频表一并清零
        //（bind 的解析步会按新表重记 —— 与上传/注册账目同一家法）。
        self.video_slots = table
            .iter()
            .filter(|e| e.kind() == Some(AssetKind::Video))
            .map(|e| e.id())
            .collect();
        self.videos.clear();
        self.video_swaps = 0;
        self.table = table;
        self.uploaded_version.clear();
        self.registered_version.clear();
        self.scene_source = None;
        // 加载习语收口（S8.2 实证缺口）：整表替换后新表槽位**没有键** ——
        // 不 bind 则提取层拿不到 RenderAssetKey，场景里的纹理精灵整个
        // 静默消失（Mini Dungeon 窗口实测：HUD 文字在、精灵不在）。
        // 与 `poll_scene_reload` 同一口径：load = 替换 + bind。GPU 侧键
        // 按路径派生、同路径同键，早前上传仍有效（uploaded_version 清空
        // 只影响热重载重传账目）。
        let _ = self.bind_assets();
        Ok(report)
    }

    /// 热重载轮询（场景侧，S6.7）：轮询资产注册表，任一 **Scene 类**资产
    /// （子场景文件，展开时已作为资源声明并绑定）内容变化时，从
    /// [`Self::load_scene`] 记录的来源**整树重载**：重新解析根文件、重新展开
    /// 子场景（读到新内容）、全量替换并重新绑定 —— 纹理重传账目随替换清零。
    ///
    /// 返回 `Ok(Some(来源路径))` 表示树已重建，宿主应接着
    /// [`Self::upload_pending_textures`]；`Ok(None)` 表示无场景变化。
    ///
    /// # 语义口径
    /// - **与 [`Self::poll_reloads`] 二选一**：本方法内部就做了一次全量轮询
    ///   （纹理变化也被消耗掉 —— 版本照常递增，随后的上传照常工作）；
    /// - 整树重载 = 场景文件是事实来源：**加载之后的宿主侧树编辑会被丢弃**；
    /// - 生命周期重放：下一 tick 全部节点重新 enter/ready；
    /// - 旧 `NodeId` 全部失效（新树新 arena），观察者持有的句柄需重新寻址；
    /// - **根场景文件自身的变更不在检测范围**（它不是自己 resources 段里的
    ///   资产条目）—— 宿主改根文件后重调 `load_scene` 即可；
    /// - `instantiate_scene` 直入的树没有来源：有变化也不重载（返回 `None`）。
    pub fn poll_scene_reload(&mut self) -> Result<Option<String>, BackendError> {
        let report = self.registry.poll_reloads();
        let scene_changed = report.reloaded.iter().any(|(key, _)| {
            self.table
                .iter()
                .any(|e| e.key() == Some(*key) && e.kind() == Some(AssetKind::Scene))
        });
        if !scene_changed {
            return Ok(None);
        }
        let Some(source) = self.scene_source.clone() else {
            return Ok(None); // 无磁盘来源：如实不重载（见语义口径）
        };
        self.load_scene(&source)?;
        let _ = self.bind_assets(); // 重载 = load_scene + bind（加载习语）
        Ok(Some(source))
    }

    /// 把当前树 + 资源表打包写成场景文件（相对资产根的 RON）。
    ///
    /// 与 [`Self::load_scene`] 互逆：树中属性引用的已声明槽位写进
    /// `resources` 段，悬垂槽位不写（它们是编辑器要修的缺口，不是文件事实）。
    /// **注意**：序列化的是**已落地**的结构 —— `add_node` 是延迟队列操作，
    /// 程序化搭树后须先 `tree_mut().apply_pending()`（或推进一帧）再保存，
    /// 否则新节点还挂在 pending 里，不会出现在文件中。
    pub fn save_scene(&self, rel_path: &str) -> Result<(), BackendError> {
        let text = write_ron_with_resources(&self.tree, &self.table, &PackOptions::verbose());
        let full = self.root.join(rel_path);
        std::fs::write(&full, text)
            .map_err(|e| BackendError::Io(format!("写场景 {} 失败：{e}", full.display())))
    }

    /// diff 式回写（S6.9）：把运行时对实例内部节点的编辑**烘焙**成包装节点的
    /// 覆盖记录。对每个绑定了 `sub_scene` 的包装节点：读当前磁盘上的子场景
    /// 文件（含其内部子场景的展开）-> 独立实例化作**参照** -> 与当前树 diff
    /// -> 记录全量重生成。返回更新的包装节点数。
    ///
    /// 之后 [`Self::save_scene`] 写出的覆盖即包含运行时编辑（存->载 复现
    /// 当前树）。保存本身保持纯读（S6.3 先例）—— 烘焙是显式动作：宿主也
    /// 可以**不**同步就保存 = 显式丢弃运行时对实例内部的编辑。
    ///
    /// 口径：结构差异（实例内增删节点）不产生记录（覆盖语义只管字段）；
    /// 参照取当前磁盘内容，见 `nes_scene::diff_instance_overrides` 文档。
    pub fn sync_overrides(&mut self) -> Result<usize, BackendError> {
        let wrappers = self.tree.preorder();
        let mut synced = 0usize;
        for wrapper in wrappers {
            // 绑定的 sub_scene 槽位（未绑定/无属性 -> 跳过）。
            let slot = match self
                .tree
                .props(wrapper)
                .and_then(|p| p.get(nes_scene::PROP_SUB_SCENE))
            {
                Some(nes_scene::Value::Resource(n)) if *n != 0 => *n,
                _ => continue,
            };
            let entry = self
                .table
                .iter()
                .find(|e| e.id().get() as u64 == slot)
                .cloned();
            let Some(entry) = entry else {
                continue; // 悬垂：加载侧已如实报告，烘焙跳过
            };
            if entry.kind() != Some(AssetKind::Scene) || entry.path().is_none() {
                continue;
            }
            let rel = entry.path().unwrap().as_str().to_string();
            // 参照 = 当前磁盘子场景（读 -> 展开 -> 独立实例化）。
            let text = std::fs::read_to_string(self.root.join(&rel))
                .map_err(|e| BackendError::Io(format!("读子场景 {rel} 失败：{e}")))?;
            let doc = parse_ron(&text)
                .map_err(|e| BackendError::Io(format!("解析子场景 {rel} 失败：{e}")))?;
            let root_dir = self.root.clone();
            let expanded = nes_scene::expand_subscenes(&doc, &mut |child| {
                let text = std::fs::read_to_string(root_dir.join(child))
                    .map_err(|e| e.to_string())?;
                parse_ron(&text).map_err(|e| e.to_string())
            })
            .map_err(|e| BackendError::Io(format!("展开子场景 {rel} 失败：{e}")))?;
            let (ref_tree, ref_table, _report) = instantiate_doc_with_resources(&expanded)
                .map_err(|e| BackendError::Io(format!("实例化参照 {rel} 失败：{e}")))?;
            let records = nes_scene::diff_instance_overrides(
                &self.tree,
                wrapper,
                &self.table,
                &ref_tree,
                &ref_table,
            );
            self.tree.set_instance_overrides(wrapper, records);
            synced += 1;
        }
        Ok(synced)
    }

    /// 把资源表接到资产注册表（注册 -> 加载 -> 场景持有；幂等）。
    ///
    /// 音频面（S13 第 2 期）：已开音频时，紧接着把就绪且版本变化的
    /// Sound 类资源解码注册进混音器；解码失败按槽位进 `report.failed`
    /// 缺口清单（与装载失败同一家法：编辑器红条、不阻塞场景）。未开音频
    /// 时零动作 —— **不开音频的路径逐位同基线**。
    pub fn bind_assets(&mut self) -> BindReport {
        let mut report = self.table.bind(&mut self.registry);
        if self.mixer.is_some() {
            report.failed.extend(self.register_sounds_collecting());
        }
        // 视频步（S15）：解析就绪且版本变化的 Video 资源进运行侧表
        //（GPU 在场时连首帧一起上传）；解析失败按槽位进 `report.failed`
        // 缺口清单 —— 一个坏视频不挡场景（与声音解码缺口同律）。
        report.failed.extend(self.parse_videos_collecting());
        report
    }

    // ---------- 音频（S13 第 2 期：runtime ──▶ nes-audio 正向装配）----------

    /// 打开音频：构造混音器 + waveOut 设备（48000 Hz / 2 声道），随后把
    /// 已就绪的 Sound 资源注册进混音器。**幂等**：已开返回 `Ok(())`。
    ///
    /// 失败纪律与 GPU 用例同家法：无设备（`waveOutGetNumDevs() == 0`）、
    /// 打开失败一律返回 `Err`，**不 panic、不静默换路**；调用方（编辑器
    /// PLAY、游戏宿主）决定报行还是降级。headless 也能开（同一运行时），
    /// 但通常不开 —— 不开时脚本 `play` 的 Cmd 落地后被静默丢弃。
    ///
    /// 混音由**设备线程**自动驱动（nes-audio 第 1 期设计：线程每 ~10ms
    /// `mix_into` 一缓冲）；帧循环**不做**每帧混音 —— 全链只有这一处填充，
    /// 无双重填充。单条解码失败不阻塞开音频（返回 `Ok`，失败清单进
    /// 下一次 `bind_assets` 的缺口口径 —— 与"部分成功如实上报"同律）。
    pub fn open_audio(&mut self) -> Result<(), BackendError> {
        if self.device.is_some() {
            return Ok(()); // 幂等：同一时刻只允许一个设备（nes-audio 纪律）
        }
        let mixer = self
            .mixer
            .get_or_insert_with(|| Arc::new(Mutex::new(Mixer::new())));
        let device = AudioDevice::open(Arc::clone(mixer), 48_000, 2)
            .map_err(|e| BackendError::Io(e.to_string()))?;
        self.device = Some(device);
        // 晚开音频（PLAY 时场景早已 bind）：已就绪的声音此刻一次性注册；
        // 失败（坏 WAV）不阻塞开音频 —— 键未注册，play 时按未注册键静默丢弃。
        let _ = self.register_sounds_collecting();
        Ok(())
    }

    /// 混音器访问器（宿主直接注册声音/调音量用）。
    ///
    /// 设备**未开**时返回 `Some`（`Arc` 独占 —— 直接可变借用）；设备**已开**
    /// 时如实返回 `None`（填充线程持有 `Arc` 克隆、每个 tick 锁一次，
    /// Rust 无法证明无别名 —— 不假装能给出 `&mut`）。已开设备的宿主走
    /// 场景装载链（`bind_assets` / `declare_sound`）注册声音。
    pub fn audio(&mut self) -> Option<&mut Mixer> {
        // Arc 独占（设备未开）→ &mut Mutex；`Mutex::get_mut` 是安全 API
        //（&mut Mutex 即已证明无并发持有），不走 lock、不留毒化窗口。
        // 锁中毒（混音中 panic 过）如实 None —— 不假装健康。
        let mutex = Arc::get_mut(self.mixer.as_mut()?)?;
        mutex.get_mut().ok()
    }

    /// 声明一个声音资源（记录槽位，供注册遍历；与 [`Self::declare_texture`]
    /// 同构）。
    pub fn declare_sound(&mut self, path: &str) -> Result<ResId, TableError> {
        let id = self.table.declare(path, AssetKind::Audio)?;
        self.sound_slots.push(id);
        Ok(id)
    }

    /// 把就绪且**版本变化**的 Sound 资源解码并注册进混音器。
    ///
    /// * 返回本次注册数；解码失败**不中断**，指名路径的失败清单交调用方
    ///   （`bind_assets` 挂进缺口、`open_audio` 忽略）—— 一个坏文件不挡
    ///   其他声音（与脚本装载的 issues 通道同律）；
    /// * 解析序（S14）：手写 WAV 快路径优先，失手回落 nes-media 适配层
    ///   （MP3/FLAC/OGG/M4A 通吃；两路原因都进失败清单 —— 编辑器红条
    ///   如实指名）；
    /// * 键约定：**资源路径去扩展名**（`Audio/beep.wav` -> `Audio/beep`）
    ///   —— 脚本 `play "Audio/beep"` 按此引用；路径键无碰撞、随场景文件
    ///   稳定；
    /// * 热重载按版本重注册（同键覆盖，正在播的旧 `Arc` 声部继续播完
    ///   —— nes-audio 既有语义）；解码失败时版本不记账（修复后下次重试）。
    pub fn register_pending_sounds(&mut self) -> (usize, Vec<(ResId, String)>) {
        let Some(mixer) = &self.mixer else {
            return (0, Vec::new()); // 未开音频：零动作（逐位同基线）
        };
        let mut registered = 0;
        let mut failures: Vec<(ResId, String)> = Vec::new();
        let slots: Vec<ResId> = self.sound_slots.clone();
        for id in slots {
            let (path_text, version, bytes) = {
                let Some(entry) = self.table.entry(id) else {
                    continue;
                };
                let Some(key) = entry.key() else {
                    continue; // 未绑定（还没 bind）
                };
                let Some(loaded) = self.registry.loaded(key) else {
                    continue; // 未就绪 / 加载失败（状态留在表里，宿主可重试）
                };
                let path_text = entry
                    .path()
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| format!("slot {}", id.get()));
                (path_text, loaded.version, loaded.bytes.clone())
            };
            if self.registered_version.get(&id).copied() == Some(version) {
                continue; // 版本没变（热重载判定，与纹理上传同构）
            }
            // 解析序（S14）：**手写 WAV 快路径优先**（几个块头读取，零解码
            // 开销），失手再回落 nes-media 适配层（symphonia 全量解码 ——
            // MP3/FLAC/OGG/M4A 通吃；8-bit/float WAV 等原生解析器拒收的
            // 变体也顺带被接住）。快路径在前是纯开销排序：绝大多数声音
            // 资产就是 16-bit PCM WAV，不该为它们付一次 symphonia probe。
            match nes_audio::wav::parse(&bytes) {
                Ok(wav) => {
                    // 键 = 路径去扩展名；毒化容忍与设备线程同一把锁。
                    let mut guard =
                        mixer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    guard.register(sound_key_of(&path_text), Arc::new(wav));
                    drop(guard);
                    self.registered_version.insert(id, version);
                    registered += 1;
                }
                Err(wav_err) => match nes_media::decode_audio(&bytes) {
                    Ok(wav) => {
                        let mut guard =
                            mixer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        guard.register(sound_key_of(&path_text), Arc::new(wav));
                        drop(guard);
                        self.registered_version.insert(id, version);
                        registered += 1;
                    }
                    Err(media_err) => {
                        failures.push((
                            id,
                            format!(
                                "声音 {path_text} 解码失败：WAV：{wav_err}；nes-media：{media_err}"
                            ),
                        ));
                    }
                },
            }
        }
        (registered, failures)
    }

    /// [`Self::register_pending_sounds`] 的收集式内用形态（开音频与
    /// bind 复用；签名面向调用方便利）。
    fn register_sounds_collecting(&mut self) -> Vec<(ResId, String)> {
        self.register_pending_sounds().1
    }

    /// 把脚本 `play` 落地的声音键转交混音器（tick 后的 Cmd 消费点）。
    ///
    /// 消费纪律：
    /// - **每次 tick 后取走**（`simulate` 与 `tick_headless` 两处入口）——
    ///   缓冲即取即清，不跨帧积压；
    /// - 未开音频：照常取走**直接丢弃** —— headless 确定性的音频面语义
    ///   （指纹不采样缓冲，取走与否不影响语义输出）；
    /// - 未注册的键：静默丢弃（音频不是语义状态，坏键不崩帧；与
    ///   `SetProp` 写错属性名的静默口径同家法）。
    fn consume_played_sounds(&mut self) {
        let keys = self.tree.take_played_sounds();
        if keys.is_empty() {
            return;
        }
        let Some(mixer) = &self.mixer else {
            return; // headless / 未开音频：静默丢弃（确定性不受影响）
        };
        let mut guard = mixer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for key in keys {
            // 音量 1.0、播一遍（循环播归后续里程碑，见 S13 文档 §5）。
            let _ = guard.play(&key, 1.0, false);
        }
    }

    /// 音频是否已开（诊断/测试用）。
    pub fn audio_open(&self) -> bool {
        self.device.is_some()
    }

    // ---------- 宿主直注声音（S14：编辑器音乐预览等宿主级装配）----------

    /// 把解码完成的 PCM 按键**直注**进混音器（S14 编辑器音乐预览用）。
    ///
    /// 与场景装载链（[`Self::declare_sound`] -> bind -> 注册）平行：宿主
    /// 已在手里持有解码产物（例如经 nes-media 解码的用户实测音乐），无需
    /// 走磁盘资产面即可登记。未开音频也登记（混音器 Arc 惰性构造 ——
    /// 设备打开前静默，打开后 [`Self::play_host_sound`] 即可播放）；同键
    /// 覆盖（与 [`Mixer::register`] 同语义）。
    ///
    /// 键空间与场景声音键（路径去扩展名）共享：宿主键请用不会与资源路径
    /// 相撞的命名（编辑器用 `music` / `music2`）。
    pub fn register_host_sound(&mut self, key: &str, wav: Arc<nes_audio::Wav>) {
        let mixer = self
            .mixer
            .get_or_insert_with(|| Arc::new(Mutex::new(Mixer::new())));
        let mut guard = mixer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.register(key, wav);
    }

    /// 宿主播放一个已登记键（S14 预览；未开音频先开 —— 幂等）。
    ///
    /// 无 waveOut 设备 / 键未注册如实报 `Err`（宿主决定报行还是降级，
    /// 不 panic 不静默）。`looped = true` 即背景音乐循环语义。
    pub fn play_host_sound(&mut self, key: &str, volume: f32, looped: bool) -> Result<(), BackendError> {
        self.open_audio()?;
        let mixer = self.mixer.as_ref().expect("open_audio 已构造混音器");
        let mut guard = mixer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .play(key, volume, looped)
            .map_err(|e| BackendError::Io(e.to_string()))
    }

    /// 宿主停声（S14 预览）：停掉全部声部（声音库保留；未开音频零动作）。
    pub fn stop_host_sounds(&mut self) {
        if let Some(mixer) = &self.mixer {
            let mut guard = mixer.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.stop_all();
        }
    }

    // ---------- 游戏节拍（S8.1：内建 tick + 固定步长蓄步）----------

    /// 固定模拟步长上限保护（一帧至多补 5 步 —— 螺旋死亡钳制）。
    const MAX_STEPS_PER_FRAME: usize = 5;

    /// 设置固定模拟步长（S8.1）。设置后帧路径按蓄步器分步：
    /// `every`（process）的 delta **恒等于 step**（确定性模拟口径），
    /// 与渲染帧率解耦；未设置（缺省）保持宿主纪律模式（帧 delta 原样
    /// 一步 —— 既有宿主都传固定 1/60，行为不变）。
    pub fn set_fixed_step(&mut self, step: f32) {
        assert!(step.is_finite() && step > 0.0, "固定步长须为正有限值");
        self.fixed_step = Some(step);
        self.step_remainder = 0.0;
    }

    /// 螺旋钳制累计丢弃的模拟步数（如实观测）。
    pub fn steps_dropped(&self) -> u64 {
        self.steps_dropped
    }

    /// 推进一帧的模拟（**帧路径与 headless 共用的唯一节拍实现**）：
    ///
    /// 1. 发射**内建 `tick` 信号**（每帧恰一次，载荷 = 树帧号 ——
    ///    宿主级确定性事件；宿主不得再手发 `tick`，否则双交付）；
    /// 2. 按 `fixed_step` 蓄步分步调用 [`Self::tick_tree`]（未设置则
    ///    帧原样一步）：快帧可为 0 步（余量跨帧携带），慢帧补步
    ///    （上限 5，超限丢弃并计数）。
    ///
    /// 返回本帧执行的模拟步数。`tick_headless` 是不含内建 tick 的
    /// 裸单步（高级用途）；常规宿主走这里。
    fn simulate(&mut self, frame_delta: f32, obs: &mut dyn SceneObserver) -> usize {
        let (steps, delta) = match self.fixed_step {
            None => (1, frame_delta),
            Some(step) => {
                self.step_remainder += frame_delta.max(0.0);
                let n = (self.step_remainder / step).floor();
                self.step_remainder -= n * step;
                let n = n as usize;
                if n > Self::MAX_STEPS_PER_FRAME {
                    self.steps_dropped += (n - Self::MAX_STEPS_PER_FRAME) as u64;
                    (Self::MAX_STEPS_PER_FRAME, step)
                } else {
                    (n, step)
                }
            }
        };
        let frame_no = self.tree.frame() as i64;
        self.tree.emit_signal("tick", Value::I64(frame_no));
        for _ in 0..steps {
            self.tick_tree(delta, obs);
            // S17.2：泵内 hat 写队列当步落地（与 update 期 apply 同一落地
            // 函数 —— 提交序一致；下一帧 refresh 不会把它当残留清掉）。
            self.apply_extension_ops();
            // Cmd::PlaySound 的消费点（S13 第 2 期）：每步 tick 后取走 ——
            // 未开音频时即取即弃（headless 确定性；缓冲不跨帧积压）。
            self.consume_played_sounds();
            // Cmd::VideoPlay/VideoStop 的消费点（S15）：同一时点取走转交
            // 渲染侧播放状态机（headless 消费即弃 —— 缓冲不进指纹）。
            self.consume_video_cmds();
        }
        steps
    }

    /// 树推进一帧的**唯一咽喉**（S17.2 hat 接线）：有扩展订阅过信号 hat
    /// 时，把帧观察者与扩展信号观察者组合（[`TeeObserver`]，宿主在前、
    /// 扩展在后 —— 派发序即注册序）；**无订阅时不组装** —— tick 路径与
    /// S17.1 基线逐位一致（零开销，T-HAT-06）。字段级拆借：
    /// `extensions` 与 `tree` 是不相交字段。
    fn tick_tree(&mut self, delta: f32, obs: &mut dyn SceneObserver) -> TickStats {
        let has_hats = match &self.extensions {
            Some(mgr) => mgr.has_signal_hats(),
            None => false,
        };
        if !has_hats {
            return self.tree.tick(delta, obs);
        }
        let Some(mgr) = self.extensions.as_mut() else {
            return self.tree.tick(delta, obs); // 上面刚判过 Some —— 防御口径
        };
        let mut ext_obs = extension::ExtensionSignalObserver::new(mgr);
        let mut tee = TeeObserver::new(obs, &mut ext_obs);
        self.tree.tick(delta, &mut tee)
    }

    /// 扩展写队列的当步落地（S17.2）：hat 在泵内的 setPos 等写与 update
    /// 期写走同一条提交序队列（[`ExtCapsState::apply`]）—— 泵一收步就
    /// 落地（与 `consume_played_sounds` 的消费点同一家法），同帧后续阶段
    /// 与下一帧 refresh 都看得见。
    fn apply_extension_ops(&mut self) {
        let Some(mgr) = &mut self.extensions else {
            return;
        };
        mgr.apply_writes(&mut self.tree);
    }

    /// headless 宿主的帧步进（含内建 tick 与蓄步；与窗口帧路径同一
    /// `simulate` 实现 —— 节拍语义无宿主分支）。返回本帧模拟步数。
    pub fn step_headless(&mut self, frame_delta: f32, obs: &mut dyn SceneObserver) -> usize {
        self.simulate(frame_delta, obs)
    }

    // ---------- 输入（S7.2：平台事件 -> 帧快照 -> 标准信号/探针）----------

    /// 收集本帧输入：排空平台事件队列 -> 折叠成快照（边缘 + 按住态）。
    ///
    /// 每帧调用一次（`frame*` 之前）；同时更新共享快照（键探针读它，
    /// 见 [`Self::mount_key_probe`]）。离屏模式同样可用 —— 无真实消息
    /// 时快照为空，`inject_input` 注入的事件照常折叠（自动化/headless）。
    pub fn collect_input(&mut self) -> InputSnapshot {
        for ev in drain_input() {
            self.input_collector.push(ev);
        }
        let snap = self.input_collector.frame();
        *self.input_state.borrow_mut() = snap.clone();
        snap
    }

    /// 把快照的**边缘**发射成标准 `input/*` 信号（宿主预发纪律：在
    /// `frame*` 之前调用，信号当帧入泵 —— S7.1 黄金帧序）。返回发射数。
    ///
    /// 信号名契约（载荷）：
    /// - `input/key_down` / `input/key_up`（Str 键名，[`Key::name`] 口径）
    /// - `input/mouse_move`（Vec2 位置；仅本帧有位移时）
    /// - `input/mouse_down` / `input/mouse_up`（Str "left"/"right"/"middle"）
    /// - `input/text`（Str 本帧提交的字符 —— 非 UTF-16 合法标量的单元
    ///   被丢弃并如实计数在返回值外不装；一次一条整帧文本）
    /// - `input/window/resized`（Vec2 新客户区尺寸）
    ///
    /// 按住态（轮询）不走信号 —— 脚本用 `key("名")` 探针读。
    pub fn emit_input_signals(&mut self, snap: &InputSnapshot) -> usize {
        let mut n = 0usize;
        let emit = |tree: &mut SceneTree, name: &str, v: Value| {
            tree.emit_signal(name, v);
        };
        for k in &snap.pressed {
            emit(self.tree_mut(), "input/key_down", Value::Str(k.name()));
            n += 1;
        }
        for k in &snap.released {
            emit(self.tree_mut(), "input/key_up", Value::Str(k.name()));
            n += 1;
        }
        if snap.mouse_delta != Vec2::new(0.0, 0.0) {
            emit(
                self.tree_mut(),
                "input/mouse_move",
                Value::Vec2(nes_scene::Vec2::new(snap.mouse.x, snap.mouse.y)),
            );
            n += 1;
        }
        for (i, name) in ["left", "right", "middle"].into_iter().enumerate() {
            if snap.buttons_pressed[i] {
                emit(self.tree_mut(), "input/mouse_down", Value::Str(name.into()));
                n += 1;
            }
            if snap.buttons_released[i] {
                emit(self.tree_mut(), "input/mouse_up", Value::Str(name.into()));
                n += 1;
            }
        }
        if !snap.text.is_empty() {
            let text: String = snap
                .text
                .iter()
                .filter_map(|&c| char::from_u32(c))
                .collect();
            emit(self.tree_mut(), "input/text", Value::Str(text));
            n += 1;
        }
        if let Some((w, h)) = snap.resized {
            emit(
                self.tree_mut(),
                "input/window/resized",
                Value::Vec2(nes_scene::Vec2::new(w as f32, h as f32)),
            );
            n += 1;
        }
        n
    }

    /// 给脚本 VM 接输入读面（S8.2b-3；S7.2 键探针的扩面）：`key()/
    /// mouse_x()/mouse_y()/mouse_dx()/mouse_dy()/button()/text_len()`
    /// 全部读同一份同帧快照 —— 只读、零信号消费（v1.2 冻结链路）。
    ///
    /// 装一次即可（共享槽：之后每帧 `collect_input` 自动刷新读数）。
    /// VM 不碰平台 —— 与文件读取器同一注入纪律（S6.33/S7.2）。
    pub fn mount_input_view(&mut self, vm: &mut ScriptVm) {
        let state = self.input_state.clone();
        vm.set_input_view(Rc::new(SnapshotView(state.clone())));
        // S12.1：同一快照源一并挂给 UI 状态机（悬停/按下命中）。
        self.ui_vm.set_input_view(Rc::new(SnapshotView(state)));
    }

    /// UI 交互状态机（注册激活钩子等宿主接线用）。
    pub fn ui_vm_mut(&mut self) -> &mut UiVm {
        &mut self.ui_vm
    }

    /// 鼠标 客户区像素 -> 视图空间 的折算比（无窗口/零尺寸 = 1:1）。
    ///
    /// 帧内 UiVm `update` 用同一口径折算命中；宿主自查控件命中（如
    /// editor_shell 护住检查器输入框的按压点）也用这份折算 —— 窗口
    /// 缩放后不错位（S12-2）。
    pub fn mouse_view_scale(&self, viewport: (f32, f32)) -> (f32, f32) {
        let Some(w) = &self.window else {
            return (1.0, 1.0);
        };
        let (cw, ch) = w.client_size();
        if cw == 0 || ch == 0 {
            return (1.0, 1.0);
        }
        (viewport.0 / cw as f32, viewport.1 / ch as f32)
    }

    /// 把窗口呈现表面同步到当前客户区尺寸（S12-4）。
    ///
    /// 窗口模式：实测平台窗口客户区，与表面当前配置不同则
    /// [`SurfaceTarget::reconfigure`] 并返回 `Ok(true)`（同步过）；相同
    /// （含客户区为 0 的最小化帧 —— 0 尺寸不可配置，保持旧配置）返回
    /// `Ok(false)`。无窗口（离屏/headless 装配）恒 `Ok(false)`。
    ///
    /// [`Self::frame_windowed_with`] 每帧帧首已自动调用；本方法公开给
    /// 需要在帧外显式对账的宿主（返回值即"本帧表面是否换了尺寸"，
    /// 可用作重绑相机视口/布局的信号）。离屏路径（[`Self::frame_with`]
    /// 的像素读回）不经表面，不受影响。
    pub fn sync_surface_to_window(&mut self) -> Result<bool, BackendError> {
        let Some(window) = &self.window else {
            return Ok(false);
        };
        let (cw, ch) = window.try_client_size()?;
        let Some(surface) = &mut self.surface else {
            return Ok(false);
        };
        if cw == 0 || ch == 0 || (cw, ch) == surface.size() {
            return Ok(false);
        }
        surface.reconfigure(cw, ch)?;
        Ok(true)
    }

    /// 窗口客户区尺寸（像素；宿主布局/相机重绑的基准）。
    ///
    /// 窗口模式 = 当前客户区实测值（随拖拽/最大化实时变化）；离屏/headless
    /// 装配没有窗口 —— 返回**装配时配置的离屏目标尺寸**（[`Self::open`]
    /// 的 width/height；headless 装配为 (0,0)）。
    pub fn window_client_size(&self) -> (u32, u32) {
        if let Some(w) = &self.window {
            return w.client_size();
        }
        self.consumer
            .as_ref()
            .map(|c| c.target().size())
            .unwrap_or((0, 0))
    }

    /// IME 组合窗（预编辑/候选窗）定位到**客户区**指定点（IME 第 1 期，
    /// 平台适配层的直通包装）。
    ///
    /// 离屏/headless 装配无窗口 —— no-op（软契约：定位尽力而为，不报
    /// 错；无 IME 上下文时窗口侧同样静默）。
    pub fn imm_set_caret_point(&self, x: i32, y: i32) {
        if let Some(w) = &self.window {
            w.set_ime_caret(x, y);
        }
    }

    /// 轮询文件变化（内容戳判定）。变化后调用 [`Self::upload_pending_textures`] 重传。
    pub fn poll_reloads(&mut self) -> ReloadReport {
        self.registry.poll_reloads()
    }

    /// 把已就绪且**版本变化**的纹理上传到 GPU 注册表，返回本次上传张数。
    ///
    /// 键位衔接：`AssetKey::as_render_key().to_bits()` 与提取层
    /// `render_key_of_bits` 是同一位镜像 —— 场景节点引用的槽位、提取层推出的
    /// `RenderAssetKey`、GPU 注册表里的纹理，三者由同一组位对齐。
    /// 解码序（S14）：**BMP 快路径优先**（`nes-render-wgpu::bmp` 手写解析，
    /// 零解码开销），失手再回落 **nes-media 适配层**（PNG/JPEG/GIF/WebP…
    /// 白名单格式，产物 RGBA8 同形直通）—— 既有 BMP 资产零行为变化。
    /// 两路全失手如实报错并指名路径（两路原因都带上），不静默跳过。
    pub fn upload_pending_textures(&mut self) -> Result<usize, BackendError> {
        let mut uploaded = 0;
        let slots: Vec<ResId> = self.texture_slots.clone();
        for id in slots {
            let (key, path_text, version, bytes) = {
                let Some(entry) = self.table.entry(id) else {
                    continue;
                };
                let Some(key) = entry.key() else {
                    continue; // 未绑定（还没 bind）
                };
                let Some(loaded) = self.registry.loaded(key) else {
                    continue; // 未就绪 / 加载失败（状态留在表里，宿主可查询重试）
                };
                let path_text = entry
                    .path()
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| format!("slot {}", id.get()));
                (key, path_text, loaded.version, loaded.bytes.clone())
            };
            if self.uploaded_version.get(&id).copied() == Some(version) {
                continue; // 版本没变（热重载判定）
            }
            let Some(view) = key.as_render_key() else {
                continue; // 非渲染类（本方法只管纹理）
            };
            // 解码分发：手写 BMP 快路径 -> nes-media 适配层回落（S14）。
            let (w, h, rgba) = match bmp::load_rgba(&bytes) {
                Ok(wh) => wh,
                Err(bmp_err) => {
                    let img = nes_media::decode_image(&bytes).map_err(|media_err| {
                        BackendError::Io(format!(
                            "纹理 {path_text} 解码失败：BMP：{bmp_err}；nes-media：{media_err}"
                        ))
                    })?;
                    (img.width, img.height, img.rgba)
                }
            };
            let Some(consumer) = &mut self.consumer else {
                return Err(BackendError::ConfigMismatch(
                    "headless 运行时没有渲染端（纹理无需上传）".into(),
                ));
            };
            consumer.register_texture(
                RenderAssetKey::from_bits(view.to_bits()),
                w,
                h,
                &rgba,
            )?;
            self.uploaded_version.insert(id, version);
            uploaded += 1;
        }
        Ok(uploaded)
    }

    /// 推进一帧（无行为代码）：tick（结构落地 + 生命周期 + 变换冲洗）->
    /// 提取（含命令流生成）-> GPU 消费。
    ///
    /// 与 [`Self::frame_with`] 走同一条 tick 路径 —— 不接观察者时生命周期
    /// 仍照常推进（enter/ready 标志照置），只是没有监听者。
    pub fn frame(&mut self, frame: &FrameInfo) -> Result<FrameOutcome, BackendError> {
        self.frame_with(frame, &mut NoObserver)
    }

    /// 推进一帧（宿主行为经 [`SceneObserver`] 挂入）。
    ///
    /// 帧内阶段序：**tick**（apply_pending -> enter_tree -> ready -> process
    /// -> 变换冲洗）-> 提取 -> 消费。回调里经 [`nes_scene::NodeCtx`] 发出的
    /// `SetLocal`/`SetProp` 命令立即生效（本帧像素可见）；结构变更（`Tree`/
    /// `Spawn`）延迟到下一帧帧首落地 —— 与场景层草案的生命周期语义一致。
    pub fn frame_with(
        &mut self,
        frame: &FrameInfo,
        obs: &mut dyn SceneObserver,
    ) -> Result<FrameOutcome, BackendError> {
        let _steps = self.simulate(frame.delta, obs);
        // S15：视频逐帧推进（在 GPU 提取前换页 —— 当帧像素即当前帧；
        // 帧解码失败如实上抛，与纹理解码失败同律）。
        self.advance_videos(frame.delta)?;
        // S12.1：同窗口路径 —— simulate 后、提取前更新 UI 状态
        //（离屏目标与视口同尺寸，鼠标 1:1）。
        self.ui_vm
            .update(&self.tree, (frame.viewport.x, frame.viewport.y), (1.0, 1.0));
        self.extractor.extract_into(
            &mut self.tree,
            &self.table,
            &mut self.server,
            frame,
            &mut self.commands,
        );
        let Some(consumer) = &mut self.consumer else {
            return Err(BackendError::ConfigMismatch(
                "headless 运行时没有渲染端（用带 GPU 的装配跑帧）".into(),
            ));
        };
        consumer.consume(&self.commands)
    }
}

/// 写一张 32bpp BMP（测试与演示资产生成用；与 `nes-render-wgpu::bmp` 的
/// 解码器互为逆操作）。
pub fn write_bmp_rgba(
    path: &Path,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<(), BackendError> {
    let expected = (width * height * 4) as usize;
    if width == 0 || height == 0 || rgba.len() != expected {
        return Err(BackendError::PixelBufferSize {
            expected,
            actual: rgba.len(),
        });
    }
    let row = (width * 4) as usize;
    let data_size = row * height as usize;
    let mut out = Vec::with_capacity(54 + data_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + data_size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // 平面
    out.extend_from_slice(&32u16.to_le_bytes()); // 位深
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(data_size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    // 自底向上行序，RGBA -> BGRA。
    for y in (0..height).rev() {
        for x in 0..width {
            let at = (y * width + x) as usize * 4;
            out.extend_from_slice(&[rgba[at + 2], rgba[at + 1], rgba[at], rgba[at + 3]]);
        }
    }
    std::fs::write(path, &out)
        .map_err(|e| BackendError::Io(format!("写 {} 失败：{e}", path.display())))?;
    Ok(())
}

/// 声音键 = 资源路径去扩展名（`Audio/beep.wav` -> `Audio/beep`）。
///
/// 脚本 `play "…"` 按此约定引用；路径键无碰撞、随场景文件稳定（装载注册
/// 与 Cmd 转交两侧共用同一推导，不允许两套口径）。
fn sound_key_of(path: &str) -> String {
    match path.rsplit_once('.') {
        Some((stem, _ext)) if !stem.is_empty() => stem.to_string(),
        _ => path.to_string(),
    }
}

/// 从消费器借出 GPU 上下文引用（组装层内部用：表面创建需要 &GpuContext）。
/// 输入快照的脚本只读视图（S8.2b-3）：`mount_input_view` 的注入体。
struct SnapshotView(Rc<RefCell<InputSnapshot>>);

impl nes_scene::InputView for SnapshotView {
    fn key(&self, name: &str) -> bool {
        self.0.borrow().is_down(name)
    }
    fn mouse(&self) -> (f32, f32) {
        let s = self.0.borrow();
        (s.mouse.x, s.mouse.y)
    }
    fn mouse_delta(&self) -> (f32, f32) {
        let s = self.0.borrow();
        (s.mouse_delta.x, s.mouse_delta.y)
    }
    fn button(&self, name: &str) -> bool {
        let s = self.0.borrow();
        nes_render_api::input::MouseButton::from_name(name)
            .map(|b| s.buttons_held[b.index()])
            .unwrap_or(false)
    }
    fn text_len(&self) -> usize {
        self.0.borrow().text.len()
    }
    fn text(&self) -> Vec<u32> {
        // 快照存 UTF-16 码元序（u32 槽，S12-2 契约）；读面口径是
        // Unicode 标量值 —— 此处解码（BMP 直通；代理对按标准公式合成；
        // 孤立/悬挂代理被 filter_map 如实丢弃 —— 跨帧不拼，与场景层
        // UiVm 泵同口径）。IME 第 1 期起泵全收非控制标量：中文可入
        // 编辑器改名框（中文 IME 的 WM_CHAR 端到端链路见 s12 契约）。
        char::decode_utf16(self.0.borrow().text.iter().copied().map(|v| v as u16))
            .filter_map(|r| r.ok())
            .map(|c| c as u32)
            .collect()
    }
    fn wheel(&self) -> (f32, f32) {
        // S12-3：滚轮透传（格；+y=向上；一次性字段，快照口径原样）。
        let s = self.0.borrow();
        (s.wheel.x, s.wheel.y)
    }
}

fn consumer_ctx(consumer: &CommandConsumer) -> &GpuContext {
    consumer.ctx()
}

/// 已上传纹理数（诊断用）。
pub fn uploaded_texture_count(runtime: &NesRuntime) -> usize {
    runtime.uploaded_version.len()
}

/// 已注册进混音器的声音槽位数（诊断用；与纹理上传账目同构 —— 装载链
/// 注册后非零，场景替换清零重记）。
pub fn registered_sound_count(runtime: &NesRuntime) -> usize {
    runtime.registered_version.len()
}

/// 槽位当前绑定的资产键（诊断用；未绑定返回 `None`）。
pub fn asset_key_of(runtime: &NesRuntime, id: ResId) -> Option<AssetKey> {
    runtime.table.entry(id).and_then(|e| e.key())
}
