# NES 3D 渲染系统演进方案

| 字段 | 内容 |
|---|---|
| 文档编号 | NES-3D-RENDERING-STRATEGY |
| 版本 | v0.2（评审修订稿） |
| 状态 | Proposal；尚非依赖准入、实现承诺或 API/ABI 冻结 |
| 项目 | NES Game Engine |
| 范围 | NES 3D 渲染能力的候选演进路线；与现有 2D 渲染栈并行，不替代其契约 |

> 本文用于评审方向与验证顺序，不授权新增 crate、第三方依赖、Godot 分支或 ABI。正式采用前须遵守仓库当前依赖守卫、ARC-0002 及其他有效契约；若有冲突，以现行契约和守卫为准并先提交裁决。

## 1. 背景与问题定义

NES 目前已有 Rust 渲染 API、场景提取层及 wgpu 后端，主要形成现有 2D 渲染路径。扩展 3D 能力不是“从零建立 NES Rendering API”，而是在保留既有边界的基础上，评估 3D 场景语义、资产导入、GPU 数据路径、材质/光照和运行时接入所需的最小增量。

完整实时 3D 渲染涉及几何与资源管理、材质和着色、光照阴影、相机与深度、动画、后处理、跨平台能力差异，以及性能和正确性验证。若一开始承诺自研全部高级管线，成本和风险都难以控制；若把第三方引擎的对象模型直接变成 NES 公共语义，又会削弱可替换性。

本方案建议以需求驱动的小型验证开始：先盘点现有能力与缺口，再选择一条最小可行路径；只有在真实需求和测量支持时，才增加通用抽象或更高级渲染能力。Godot 是候选参考/适配对象，不是既定过渡后端，也不是永久依赖。

## 2. 目标与非目标

### 2.1 目标
- 明确现有 2D 渲染栈与未来 3D 能力的边界，不破坏已冻结契约。
- 让 NES 保持场景/资源身份、语义、生命周期和调度的权威所有权。
- 用可重复样例验证 3D 网格、相机、深度、基础材质/光照及目标平台部署。
- 以真实工作负载和平台能力决定选用现有 wgpu 路径、外部库适配，或后续自研模块。
- 以明确的能力声明、错误和降级规则支持后端替换；不承诺不同后端逐像素相同。

### 2.2 非目标
- 当前即承诺实现 Forward+、Deferred、Hybrid、GPU-driven、通用 Render Graph 等全部能力。
- 将 Godot 的 Node、RID、ObjectID、资源生命周期或场景格式变为 NES 公共契约。
- 为采用 Godot 而重写或替换现有 2D 渲染路径。
- 未经平台、许可证、维护状态、性能和依赖审查，直接引入第三方 renderer 或修改 Godot 源码。
- 预先设计覆盖所有图形 API 和所有渲染管线的庞大通用接口。

## 3. 当前架构基线与技术核查

### 3.1 NES 现状
仓库已有 nes-render-api、nes-render-extract、nes-render-wgpu 等 crate 和依赖方向守卫。当前渲染契约与后端以既有工作树和 ARC-0002 为准。新增 3D 能力应先确认现有类型、资源键、场景模型及平台支持是否可扩展；不得把“建立 Rendering API”作为重复造轮子的 Phase 1，也不得仅凭本提案推定现有 2D 接口已经适用于 3D。

设计任何新增边界前，应列出最小需求及差距：3D Transform/相机/网格与顶点属性、索引、深度与剔除、纹理/材质输入、动画/蒙皮、灯光、资产导入和平台窗口/表面。缺少的语义先在 NES 侧定义，必要时通过独立 RFC/契约修订；所有权、线程、有效期、错误和销毁规则需明确。

### 3.2 Godot 4 事实与边界
Godot 4 提供 Forward+、Mobile 和 Compatibility 渲染器。Forward+ 是 clustered forward 路线；Mobile 面向移动设备的前向路线；Compatibility 面向较广的图形兼容性，具体 API 与平台能力随版本和目标而异。Godot 4 的标准渲染器列表不包含可直接切换的传统 Deferred Renderer。故 Godot 可作能力对照或候选实现，但不能据此推断 NES 可直接获得任意管线。

Godot 渲染器依赖其场景、资源、RenderingDevice/驱动、着色器和效果设施。renderer_scene_render_rd.cpp 等单个源码文件不是独立可移植 Renderer。源码级集成会有版本耦合、构建与分发、窗口/设备所有权及维护成本；必须用具体版本、目标平台和原型验证，不能预设为静态库或独立模块。

建议研究 Godot 官方仓库中的 servers/rendering/、servers/rendering/renderer_rd/、servers/rendering/renderer_rd/storage_rd/、servers/rendering/renderer_rd/shaders/、drivers/vulkan/、drivers/gles3/，并追踪完整依赖与许可证；研究不等于复制代码或批准依赖。

### 3.3 候选集成模型
- 内部库/适配器：NES 选定实现，适配层调用其 API；需锁定版本、二进制、目标平台 ABI、分发清单和生命周期。
- 外部进程：只有确有故障隔离、独立部署或工具链需求时考虑。必须定义版本化消息、帧格式、尺寸上限、超时、取消、重启和部分失败处理；逐帧 IPC 必须测量。
- 源码级集成/扩展接口：明确是内部定制构建还是正式扩展机制，分析源码维护分支、构建系统、窗口/设备所有权、许可证和升级成本。Rust trait 不是稳定跨语言 ABI。

这些是备选模型，不是先后阶段承诺。优先对比现有 wgpu 后端扩展与一个独立原型，再决定是否需要 Godot。

## 4. 设计约束与候选分层

1. NES 管理场景对象、资源身份、序列化、生命周期和调度；后端句柄仅是实现内部令牌。
2. 提取/适配层将 NES 3D 场景数据转换为后端可消费的批量帧输入；明确排序、快照一致性、资源引用和异步完成语义。
3. 渲染执行由现有 wgpu 后端的扩展或候选外部实现承担；不得反向依赖场景层。
4. 由 NES 组合根选择后端和能力集，不把厂商类型泄漏到公共契约。

必须遵守 ARC-0002：依赖方向不因本提案豁免；不共享接口就不先抽象；新增 crate、registry dependency 或原生二进制均需单独审查；不支持能力必须显式报错或声明降级；资源创建、上传、销毁、设备丢失、线程访问、帧同步和关闭顺序均要定义；性能决策必须依据测量。

## 5. 3D 能力数据面（候选，不是冻结 API）

最小试验可能需要 Mesh/顶点布局、材质参数、纹理、Camera、Light、Transform、DrawItem、Environment、RenderTarget 和 RenderSettings。它们是否成为公共对象、资源类型或帧数据字段，须从当前渲染和场景契约评估后再定。

资源标识使用 NES 自有身份；后端映射到 GPU 资源。不得暴露 Godot RID、GPU 原生指针或临时索引。句柄要有 kind/context 校验、失效规则、代际/不复用约束（若适用）以及唯一销毁者。

概念性后端操作应覆盖初始化/能力查询、资源创建与更新、批量帧提交、尺寸变化和关闭；资源销毁与异步上传不能遗漏。示意接口不构成正式 Rust API：

    trait RendererBackend {
        fn capabilities(&self) -> RendererCapabilities;
        fn initialize(&mut self, config: &RendererConfig) -> Result<(), RenderError>;
        fn submit_frame(&mut self, frame: &RenderFrame) -> Result<FrameToken, RenderError>;
        fn resize(&mut self, width: u32, height: u32) -> Result<(), RenderError>;
        fn shutdown(&mut self) -> Result<(), RenderError>;
    }

正式契约还需规定资源销毁、异步完成/取消、设备丢失、帧并发、线程亲和、缓冲复用、错误后对象状态及关闭失败策略。独立二进制扩展还须按 ARC-0002 另行设计和审核 C ABI；不得把 Rust trait 当 ABI。

## 6. 渲染策略与图形抽象

### 6.1 分阶段能力
- 基础前向渲染：首个自研原型候选，先证明几何、深度、相机和资源生命周期闭环。
- Forward+ / clustered lighting：仅当动态光源规模和实测瓶颈证明有必要时评估，并验证目标设备能力。
- Deferred / Hybrid：在显存带宽、MSAA、透明物体和移动目标约束得到验证后评估，不是必做路线。
- 阴影、PBR、HDR、IBL、后处理、动画、实例化、LOD、GPU culling、GPU-driven：按游戏需求拆项，逐项给出平台、质量、性能、内存和验收指标。
- 自定义渲染：有明确消费者后再定义扩展点，不为假设场景提前引入插件系统。

### 6.2 Render Graph 与 RHI
Render Graph 用于管理 pass 依赖、资源有效期、临时资源与同步，但不是当前前置条件。先用最小帧图验证确有重复、资源别名或调度需求，再决定是否建设通用图。

RHI 不应做成 Vulkan/DirectX/Metal 的逐项镜像。当前 NES 已使用 wgpu 相关路径，先判断现有 wgpu 后端能否满足功能和平台目标；NES 额外层应表达 NES 资源模型和实际调度需求。Vulkan、wgpu、D3D12、Metal 均只是候选，选型要比较平台覆盖、功能限制、部署、调试、生态、许可证和维护成本。

## 7. 开发路线与阶段门

### Phase 0：基线盘点与垂直切片定义
记录现有契约和守卫，确定首个 3D 用例与目标平台，列出语义/资产/窗口/部署缺口，评估 wgpu 后端扩展和 Godot 原型。出口是差距表、平台矩阵、最小样例规格、依赖/许可证评估和量化验收项；不创建通用抽象。

### Phase 1：单一 3D 垂直原型
在单一实现中完成静态网格、相机、深度、基础材质/光照和可重复场景，验证加载、运行、关闭和错误路径。优先试验现有 wgpu 路线；若选 Godot，记录实际集成模型和数据/窗口交换路径。出口是声明平台上可重复运行、NES 仍管理身份、具备自动化/截图基线，并记录能力、性能、内存、拷贝和部署限制。

### Phase 2：稳定最小 3D 契约（仅当原型证明需要）
基于原型和第二个实际用例修订场景/资源/提取/渲染契约，定义能力、所有权、批处理、错误、线程、同步和兼容策略。出口是两个用例共享 NES 语义，替换实现不要求改场景文件或游戏逻辑，负向和销毁测试通过。

### Phase 3：面向产品的缺口扩展
逐项实现确有需求的导入、动画、阴影、PBR、HDR、后处理、实例化等能力，每项有平台、质量/性能预算和验收。Render Graph、Forward+ 或 Deferred 另立决策。

### Phase 4：多实现或高级管线（可选）
只有出现实际第二后端或产品需求时，才做多后端一致性、不同渲染路径或自定义 pass；阶段可以不启动。

### Phase 5：候选后端退出（条件性）
若曾引入临时后端，只有目标平台、资源迁移、功能覆盖、性能、回归和发布资产均验收后才移除；若没有临时后端，此阶段不适用，不预设必须移除 Godot。

## 8. 验收、风险与控制

验收至少覆盖目标平台构建/启动/关闭、模型/纹理失败、资源释放与场景替换、尺寸变化、深度/透明、稳定帧输入和图像回归、依赖守卫、发行包原生依赖与许可证。性能对比固定场景、设备、构建、分辨率及物体/光源规模，记录 CPU/GPU 帧时、尾延迟、分配、显存和传输成本。

风险控制：Godot 耦合要用完整集成原型和维护估算验证；外部进程要测量往返、复制和同步；抽象由至少两个真实消费者证明后再引入；统一坐标、深度、材质输入和能力声明；逐目标验证图形 API、表面、驱动、特性与打包；高级管线和 GPU-driven 技术均可取消，不影响基础 3D 成功标准。

## 9. 参考项目

Godot、Bevy、Fyrox、kast、renderling、rend3、three-d 仅用于比较架构或功能，不是既定依赖。评估前核对维护状态、许可证、目标平台、API 能力、原生分发要求和依赖守卫兼容性。优先学习取舍，不拼接多个项目的内部实现。

- Godot: https://github.com/godotengine/godot
- Bevy: https://github.com/bevyengine/bevy
- Fyrox: https://github.com/FyroxEngine/Fyrox
- kast: https://github.com/mirged/kast
- renderling: https://github.com/schell/renderling
- rend3: https://github.com/BVE-Reborn/rend3
- three-d: https://github.com/asny/three-d

## 10. 最终原则

1. NES 是架构与语义所有者；第三方实现可替换且不拥有 NES 身份。
2. 现有 2D 渲染契约继续有效；3D 是增量演进，不默认替换现有系统。
3. 不将 Godot 或任何候选项目写成已批准依赖或确定路线。
4. 不新增重叠 API、crate、ABI 或通用抽象，除非有需求、评审和守卫依据。
5. 先实现可验证的 3D 垂直切片，再由实际用例决定高级能力。
6. 能力、平台、错误、生命周期、性能和分发限制必须明示。
7. 目标是 NES 在声明的平台和能力范围内自主完成所需 3D 渲染，不是实现所有渲染方案。

## 附录 A：本次校订摘要

- 将“从零建立 NES Rendering API”改为在现有 2D API、提取层和 wgpu 后端之上评估 3D 增量。
- 将“Godot Runtime → 源码集成 → Native Renderer”的确定路线改为候选模型和阶段门；外部进程不默认适合逐帧渲染。
- 将 Godot Forward+ 修正为 clustered forward 路线，并说明没有可直接切换的传统 Deferred Renderer。
- 将 Rendering API、Render Graph、RHI、多管线和 GPU-driven 从预设必做改为按证据选择。
- 加入 ARC-0002 对身份、生命周期、依赖方向、ABI、性能测量、平台验证与许可审查的约束。
- 将“移除 Godot”从硬性终点改为条件适用，允许经评估保留或不采用 Godot。
