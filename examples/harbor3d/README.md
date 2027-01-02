# NES 3D · 港湾场景示例

## v0.40 · 混合渲染：延迟陆地与前向水面

在本目录运行。--hybrid 隐含 --deferred；Rust 使用 PostProcess3D { deferred: true, hybrid: true, ..Default::default() }。默认仍走 Forward；纯 --deferred 仍拒绝水面。混合路径仅支持单采样，不能与 --msaa4 或非零 --gbuffer 诊断同用，可选 FXAA 或 TAA。

~~~sh
cargo run --locked -- --scene assets/water.scene --wgpu --instances --gpu-cull --csm --sky 14 --post --hybrid --refraction --ssr --foam --ssao 1 --fxaa --graph --time 1 --png hybrid-lake.png
cargo run --locked -- --scene assets/foam.scene --wgpu --instances --gpu-cull --shadows --forward-plus --sky 16.8 --post --hybrid --refraction --foam --ssr --taa --view
cargo test --locked hybrid_water -- --ignored --test-threads=1
~~~

GBuffer 排除水面，DeferredLighting 合成陆地。ForwardWater 复用同一批可见几何，在顶点阶段裁掉非水面，按已有深度测试并覆盖可见水面。复用陆地颜色、深度、间接光与运动附件，仅清空专用反射附件；随后执行可选 SSAO、SSR、透明混合与时序后处理。折射或泡沫仍需要独立 WaterBed 提供未加雾的水底颜色和深度。这意味着需要额外提交几何，现阶段没有按材质单独压缩水面批次。DrawStats3D 的三角形计数是相机可见集合，并非每个渲染阶段相加的工作量。

## v0.39 · 可选 G-Buffer 与延迟光照

![同一机位下的延迟光照、基础色、世界空间法线及金属度／粗糙度／AO](../../docs/images/harbor3d/deferred-gbuffer.png)

上图使用同一组陶瓷模型。对照右上角的基础色和左下角的法线，可以看到中间花瓶的纵向凹槽来自法线贴图。

在 --wgpu --post 后添加 --deferred。不透明与 MASK 材质先写入 G-Buffer，再在全屏三角形上计算光照。现有 Forward / Forward+ 默认行为保持不变。BLEND 透明物体继续在光照合成后排序并用 Forward 绘制。

~~~sh
cargo run --locked -- --scene assets/relief.scene --wgpu --shadows --environment --post --deferred --fxaa --graph --png deferred-relief.png
cargo run --locked -- --scene assets/prism.scene --wgpu --instances --gpu-cull --csm --post --deferred --ssao 1 --taa --view
cargo run --locked -- --scene assets/relief.scene --wgpu --environment --post --gbuffer 2 --png world-normals.png
cargo test --locked deferred_ -- --ignored --test-threads=1
~~~

Rust 通过 PostProcess3D { deferred: true, ..Default::default() } 开启。gbuffer 为 0 时显示光照，1 显示基础色，2 显示世界法线，3 显示金属度／粗糙度／AO。--gbuffer 1..3 隐含 --deferred；这些诊断图仍经过曝光、色调映射和 sRGB 编码，不能当作原始数据贴图导出。

| 附件 | RGB | Alpha |
|---|---|---|
| GBase · RGBA16Float | 线性基础色 | 金属度或材质模式 |
| GNormal · RGBA16Float | 世界空间着色法线 | 粗糙度 |
| GEmission · RGBA16Float | 自发光，含旧材质 emission 项 | PBR 为 AO，旧材质为分离间接光所需的标量 |
| Depth · Depth32Float | 由深度重建世界位置 | — |

三张新增 G-Buffer 附件共 24 字节/像素，800×600 约 10.99 MiB，1920×1080 约 47.46 MiB，不含已有深度、HDR、AO、历史、运动附件和驱动开销。启用 TAA 时在几何阶段另写运动附件，四张 RGBA16Float 输出恰好为 32 字节/采样。窗口尺寸固定时复用附件，每帧一个命令缓冲提交。CPU/GPU 实例剔除、LOD、蒙皮后的顶点、局部点光/聚光、集群光照、固定/级联阴影、环境光、天空、SSAO、雾、Bloom、FXAA、TAA 均沿用既有接口。

本版选择单采样的不透明延迟路径，MSAA4、水面、SSR、折射与泡沫组合会明确报错。动态更新也不能将普通几何切换为水面。Forward 保留这些功能。后续需要单独实现多采样材质解析和水面的混合调度。

延迟与 Forward 共用 PBR 材质解码和 BRDF。半精度缓存、深度重建、使用最终着色法线计算阴影斜率，以及 Lambert 日照改为逐像素计算，会产生数值或边缘差异。当前验证在 Vulkan CPU 软件适配器上进行，尚无独立显卡性能数据，不能据此宣称延迟路径比 Forward+ 更快。

## v0.38 · 独立物体运动向量

--wgpu --post --taa 自动使用运动向量。--motion-vectors 隐含 --taa，但显示诊断颜色。PNG 比较 max(0, t−1/30) 和 t 两个时刻，需指定正的 --time；--stream 和 --view 比较相邻绘制。首帧、重置帧和静止区域为黑；向右偏红、向左偏蓝、向上偏绿，向下偏蓝紫。颜色经过色调映射，不能从截图反推精确速度。

~~~sh
cargo run --locked -- --scene assets/clips.scene --wgpu --post --motion-vectors --time 0.42 --png motion-skin.png
cargo run --locked -- --scene assets/wave.scene --wgpu --instances --gpu-cull --csm --post --motion-vectors --time 1 --png motion-wave.png
cargo run --locked -- --scene assets/water.scene --wgpu --instances --gpu-cull --csm --sky 14 --msaa4 --post --refraction --ssr --foam --motion-vectors --graph --time 1 --png motion-lake.png
cargo test --locked motion_vectors_follow -- --ignored --test-threads=1
~~~

- Opaque 同时写 MotionVectors（RGBA16Float）。xy 是从当前像素回到上一帧的 UV 偏移，去除采样抖动；z 是预计上一帧视深；w 是有效覆盖率。TaaResolve 先处理 MSAA 覆盖率，再按历史深度和邻域颜色拒绝错误样本。单采样速度附件增加 8 字节/像素，MSAA 4× 另需多采样附件。
- CPU 与 GPU 剔除均以批次和源实例序号保留历史，再按当前可见顺序输出旧矩阵。GPU 在 scatter 时同步更新不可见物体；CPU 路径每帧另上传旧矩阵数组。实例模式复用静态局部顶点，非实例模式保留上一帧的 GPU 顶点（48 字节/顶点），首帧全量复制，后续只复制修改范围的包围区间。骨骼蒙皮复用变形后的顶点，水面按前一帧相位重新求位移。
- 仅追踪不透明和 MASK 的表面运动，不跟踪反射内容、移动阴影、折射或 BLEND 透明层的独立速度。透明层使用背景的运动。拓扑、顶点顺序或源实例身份改变时必须重建或重置历史。LOD 切换按当前局部形状近似上一帧形状。MSAA 边缘可能混合多个表面的速度。

## v0.37 · 相机重投影 TAA

在本目录运行。去掉 --taa 对比单帧基线。--taa 默认关闭，需要 --wgpu --post。

~~~sh
cargo run --locked -- --scene assets/arcade.scene --wgpu --instances --gpu-cull --csm --post --taa --graph --png arcade-temporal.png
cargo run --locked -- --scene assets/glass.scene --wgpu --shadows --environment --msaa4 --post --taa --ssao 1 --bloom 0.15 --view
cargo test --locked taa_accumulates -- --ignored --test-threads=1
~~~

- Rust：PostProcess3D { taa: true, ..Default::default() }。每个视图独占一个 MeshPass。连续 draw 每次推进一个子像素偏移；顺序固定，8 次循环。截取 PNG 时在相同的动画时间绘制 8 次（含读回，非单帧成本）。--stream 每行只绘制一次；预览相机和时间停下后补足采样。
- 透明混合后、Bloom 和色调映射前执行 TaaResolve。用场景深度和相邻两帧相机矩阵计算像素位移，按深度过滤四个历史采样点，在当前 3×3 邻域内裁剪 HDR 颜色，随运动和颜色差降低历史权重。StoreHistory 写回颜色与对数深度。两张额外的 RGBA16Float 附件合计约 16 字节/像素，800×600 约 7.32 MiB，不含驱动开销。
- 新视图、明显的镜头切换、预览倒放或跳进超过 0.75 秒会从首样本开始。应用切场景、传送、小幅切镜或突然换光时应主动调用 MeshPass::reset_history()。相机使用正交的视图基向量，投影抖动不改变用于剔除和阴影的相机行。
- v0.37 最初只重建相机运动，v0.38 起由上述运动附件提供位移。动态几何采用深度拒绝与颜色约束，快速运动、同深度变色和无独立深度的透明层仍可能拖影。支持与 MSAA、FXAA 叠加，但应先单独评估 TAA，避免额外开销和模糊。

## v0.36 · 距离雾、高度雾与大气透视

在本目录运行。下例为 17:00 的湖谷，近处 6 个世界单位保留清晰，高于世界 Y=2.6 的空气逐渐变稀。移除所有 --fog 开头的参数即可对照无雾基线。改为 --sky 17 --day-seconds 60 并把 --png valley.png 换为 --view，可观察昼夜变化。

~~~sh
cargo run --locked -- --scene assets/water.scene --wgpu --instances --gpu-cull --csm --sky 17 --post --foam --refraction --ssr --fxaa --fog 0.058 --fog-base 2.6 --fog-falloff 0.6 --fog-start 6 --png valley.png
cargo run --locked -- --scene assets/glass.scene --wgpu --shadows --environment --msaa4 --post --fog-start 3 --fog-end 14 --ssao 1 --png glass-fog.png
cargo test --locked fog_distance -- --ignored --test-threads=1
~~~

| 参数（放在 --post 后） | 说明 |
|---|---|
| --fog D | 指数雾消光系数，每世界单位 0–1000。D=0 且无终点时关闭。 |
| --fog-start S | 从相机沿视线跳过的无雾距离，默认 0。 |
| --fog-end E | 线性雾的终点；非零时必须比 S 至少大 0.000001，不能同时指定正的 D。 |
| --fog-base H | 世界 Y 高度，低于此值保持最大密度，默认 0。 |
| --fog-falloff K | 高度衰减系数 0–1000；0 表示均匀雾，正数表示密度随高度按指数下降。 |

Rust 入口为 PostProcess3D { fog: Fog3D { density: 0.058, start: 6., base: 2.6, falloff: 0.6, ..Default::default() }, ..Default::default() }。旧的完整初始化器需补 fog: Default::default()。

- 对视线上的高度密度做解析积分，线性和指数模式均使用积分后的等效距离。开启高度衰减后，高处的线性雾可能在实际距离超过 E 时仍未达到完全遮蔽。
- 在线性 HDR 材质阶段合成，不增加全屏附件或额外绘制。程序化天空提供随太阳变化的雾色，环境贴图使用模糊的地平线颜色，其他场景根据环境光和方向光估计。天空本身不再覆盖雾色。
- 透明物体按各自片元距离加雾后混合。WaterBed 不重复加大气雾，水面透射和反射按水面位置处理。SSR 反射源仍来自当前相机看到的带雾画面，并非沿反射路径重新积分。
- 这是解析雾，不是体积光追；不包含局部雾团、云层或体积阴影。

## v0.35 · 岸线与物体接触泡沫

在本目录运行。场景中两块礁石固定，橙色浮标按 4 秒周期升降。去掉 --foam 得到同机位基线，或把 --png foam-view.png 换成 --time 1 --png lifted.png 查看浮标离水。使用 --view 时为可旋转的交互相机。

~~~sh
cargo run --locked -- --scene assets/foam.scene --wgpu --instances --sky 14 --post --refraction --ssr --foam --fxaa --png foam-view.png
cargo run --locked -- --scene assets/water.scene --wgpu --instances --gpu-cull --csm --sky 14 --post --foam --graph --view
cargo test --locked water_ -- --ignored --test-threads=1
~~~

- --foam 默认关闭，需要 --wgpu --post，可独立于 --refraction 和 --ssr 使用。Rust：PostProcess3D { foam: true, ..Default::default() }。旧的完整字面量需补 foam: false。
- 按水面与无水背景的深度差估计接触带，叠加世界空间噪声和周期波纹。复用 12 秒水面时钟；低角度做了距离限制。泡沫受环境光、日照和阴影影响，并按覆盖率减弱透射和倒影。
- 与折射共用 WaterBed；两者同时开启只进行一次背景预渲染，不新增纹理。只开启泡沫仍需该阶段的几何和附件成本。细节见下文。
- 这是当前帧的屏幕空间近似。非常浅的水底也会产生泡沫，遮挡、低视角和细薄模型可能导致局部缺失。它不是流体模拟，没有惯性尾流、粒子飞溅或物理浮力。浮标运动由场景动画驱动。

## v0.34 · 水面折射与水下吸收

在本目录运行。--refraction 与 --ssr 是独立的 --post 开关：前者显示水下物体，后者显示水面倒影。只观察折射时去掉 --ssr；将 --png lake-bed.png 换成 --view 可移动相机。

~~~sh
cargo run --locked -- --scene assets/water.scene --wgpu --instances --gpu-cull --csm --sky 14 --post --ssr --refraction --fxaa --graph --png lake-bed.png
cargo test --locked water_ -- --ignored --test-threads=1
~~~

- 默认关闭。Rust 使用 PostProcess3D { refraction: true, ..Default::default() }。完整手写的初始化器需要补 refraction: false。
- WaterBed 在主不透明阶段之前，复用同一相机、可见列表、光照和阴影，裁掉水面顶点，记录其余不透明和通过 MASK 测试的片元。主阶段使用单独的纹理绑定读取这张背景，不需要 CPU 回读。BLEND 透明层仍在水面后绘制，不参与折射。
- 从空气向水面看，折射率取 1.333。依据波纹法线投射透射线，最多 24 次步进和 8 次二分。每世界单位 RGB 消光系数为 (1.65, 0.76, 0.54)，按 Beer–Lambert 计算透射率；水越深，红色衰减越快。吸收只作用于透射光，不会给太阳高光或倒影染色。
- 这是单层屏幕空间近似。越界和不可靠的交点退回原像素的水底颜色；原像素也看不到水底时保留水体底色。遮挡和视口边缘可能出现断续，不支持水下相机、多层水体或体积散射。
- 代价为额外一次不透明几何提交，以及可复用的单采样 RGBA16Float 和 Depth32Float 两张纹理（合计 12 字节/像素，800×600 约 5.49 MiB，不计驱动开销）。即使没有水，显式开启仍会执行预渲染。DrawStats3D 的主视图计数不含这次重复提交。

## v0.33 · 水面屏幕空间反射（SSR）

在本目录运行；去掉 `--ssr` 即为同一镜头的天空反射基线。把最后的 `--png lake-ssr.png` 换成 `--view` 可以绕湖观察，或在 --graph 后加 --time 0.25 对比波纹。

~~~sh
cargo run --locked -- --scene assets/water.scene --wgpu --instances --gpu-cull --csm --sky 14 --post --ssr --fxaa --graph --png lake-ssr.png
cargo test --locked water_ssr_reflects -- --ignored --test-threads=1
~~~

- 默认关闭；要求 --wgpu --post。Rust 入口是 PostProcess3D { ssr: true, ..Default::default() }。手工列出全部字段的旧初始化器需补 ssr: false。
- WaterSsr 在 Opaque 和可选的 ApplyAo 之后、Transparent 和 Bloom 之前运行。沿波纹反射方向在当前帧深度图上追踪，最多 72 次步进和 5 次二分。只替换命中的天空反射项，不覆盖太阳高光、直接光或浅水颜色。
- 只反射当前镜头可见的不透明物体和通过测试的 MASK 片元。不反射 BLEND 透明层或水面本身。屏幕外、深度不匹配、部分覆盖的多采样岸线和未命中区域保留环境反射。边缘和远距离渐隐。没有历史帧或离屏场景信息，细小物体和遮挡交界处可能断续。
- 单采样时，在已有 HDR 场景外需要间接光、天空贡献和反射结果三张全分辨率 RGBA16Float 纹理（约 24 字节/像素；SSAO 已开时复用间接光）。4× MSAA 还为前两张分配多采样附件；仅后续有透明物体时保留逐样本颜色并再次解析。用 --graph 查看实际顺序。

## v0.32 · 动态湖面

在本目录运行。静态对照仍是 `alpine.scene`，动态版为 `water.scene`。两者由同一脚本生成，不需要额外的水面纹理。

~~~sh
cargo run --locked -- --scene assets/water.scene --wgpu --instances --gpu-cull --csm --sky 14 --post --fxaa --png lake-view.png
cargo run --locked -- --scene assets/water.scene --wgpu --instances --sky 16.8 --post --fxaa --view
~~~

在 terrain 参数后附加 water 和局部空间水位；不要再手工添加同高的平面。示例：

~~~text
terrain root alpine.png 32 11 200 126 water 1.95
~~~

- 水位取值 (0, 最大高度]，必须覆盖至少一个高度样本。自动创建与地形同父节点的 lake 网格。建议用水平、单位缩放的地形；波幅、波长与水深按局部单位设计。水深是静水位与原始高度图之差，不是屏幕空间深度；粗 LOD 的岸线可能略有偏差。
- 按最粗的 4×4 格范围剔除完全干燥区域，保留共享边界。三组 Gerstner 波在顶点阶段计算，近岸减弱；片元阶段叠加细波、菲涅耳反射、太阳高光和浅水颜色。水面接收阴影但不写入阴影深度；提交统计仍包含被裁掉的投影三角形。
- 依赖 wgpu；软件光栅路径仅显示静态基色。复用 --time、--stream、--view 的秒数，不需要重传几何。固定天空和镜头时每 12 秒重复。可将第一条命令中的 --png 替换成 --time 0.25 --png 比较波形。使用 Rust API 时，普通 Vertex3D 的 water_depth 设为 None，水面三顶点均填 Some(有符号深度)，绘制前调用 MeshPass::set_water_time。
- 水面是写深度的不透明近似。默认只反射天空或 HDR 环境；场景物体倒影需开启上面的 SSR。自 v0.34 起可单独启用折射；尚不支持浮力或水下视角。

## v0.31 · 高度图地形与雪山湖谷

在本目录运行。示例资源已生成，无需安装 Python；如需重建原始高度图、松树、湖面与场景，运行 `python3 make_alpine.py`（需要 Pillow）。

~~~sh
cargo run --locked -- --scene assets/alpine.scene --wgpu --instances --gpu-cull --csm --sky 14 --post --fxaa --png alpine-view.png
# 关闭 LOD，保持同一相机和光照
cargo run --locked -- --scene assets/alpine.scene --wgpu --instances --full-detail --csm --sky 14 --post --fxaa --png alpine-full.png
~~~

场景指令示例：

~~~text
terrain root alpine.png 32 11 200 126
~~~

依次为已声明的父节点、场景目录内的高度图、局部空间边长、最大高度、两档投影尺寸阈值（像素，严格递减）。一个场景可声明一张地形，图片必须为 8 位灰度 PNG，最多 1 MiB，正方形边长 16n+1，范围 17–257。中心在 XZ 原点，图片向右为 +X、向下为 +Z；灰度 0–255 线性映射到 0–最大高度。可通过父节点平移整块地形。保留生成节点名 `tile_X_Z`。

- 每块 16×16 格，三档分别为 512、216、104 个三角形。所有层级都保留完整的外边顶点，过渡单元从中心连接到外边，避免不同 LOD 交界处裂缝。全图差分计算法线，按海拔、坡度烘焙草地、岩石与雪的基色，所有块共用一张带 mip 的纹理。
- 启用 --instances 才按投影跨度选 LOD 并逐块剔除；--gpu-cull 将选择移到计算着色器。未启用实例时按全精度烘焙。全部层级预加载，节省的是可见三角形，不是常驻几何内存。
- 这是 Harbor3D 示例层的静态地形，不提供地形碰撞、编辑、流式加载或动态水体。松树位置由生成脚本按全精度高度采样，湖面为独立的静态 PBR 网格。

## v0.30 · 程序化天空与昼夜循环

在本目录运行。固定相机朝向日落，比较同一组灯塔与船只在不同太阳高度下的表现：

~~~sh
cargo run --locked -- --scene assets/sunset.scene --wgpu --shadows --sky 17.6 --post --bloom 0.15 --fxaa --png sunset.png
cargo run --locked -- --scene assets/sunset.scene --wgpu --csm --sky 12 --day-seconds 60 --post --fxaa --view
~~~

- --sky HOUR 放在光照选项之后、抗锯齿和后处理之前，取值 [0,24)，17.6 即 17:36。与 --environment、--hdr 互斥。不指定则沿用原场景。仅限 wgpu。
- 可选 --day-seconds N 用 N 秒走完一天，N 必须有限且大于零。复用预览、--stream 或 --time 的场景秒数；第二条命令改用 --time 15 --png dusk.png 即可重放 18:00。未指定周期则太阳位置固定。
- MeshPass::draw_sky 仅在当帧替换太阳方向、直射和环境光，保留点光与聚光。朝 +Z 日出、−Z 日落；太阳轨迹同步驱动阴影，日落后直射归零。星点和月盘仅为背景。天空复用不透明阶段的全屏三角形，不需要每帧烘焙贴图。
- 使用风格化散射近似，不模拟地理纬度、天气或体积云。PBR 使用去掉日月盘的天空近似反射，随粗糙度混入环境色，不等价于 HDR 贴图的 GGX 预过滤。

## v0.29 · 4× MSAA 几何抗锯齿

在本目录运行。将 `--msaa4` 放在阴影、光照和环境选项之后，`--post` 或输出选项之前。它默认关闭，只要求 `--wgpu`，不要求开启后处理。

~~~sh
# 观察瓶肩、瓶口与柱子轮廓；去掉 --msaa4 即为单采样
cargo run --locked -- --scene assets/arcade.scene --wgpu --instances --gpu-cull --csm --msaa4 --post --graph --png arcade-msaa.png
# 透明场景：保留多采样至透明混合结束，再做 Bloom、色调映射和 FXAA
cargo run --locked -- --scene assets/glass.scene --wgpu --shadows --hdr assets/twilight.hdr --ev -1 --msaa4 --post --bloom 0.45 --ssao 1.5 --fxaa --graph --png glass-msaa.png
~~~

- Rust 调用 `MeshPass::with_effects` 时设 `MeshEffects3D { msaa4: true, ..Default::default() }`。旧的完整结构体字面量需补 `msaa4: false`。
- 主场景颜色和深度各用四个样本，不是四倍分辨率。图中标记 `MSAA×4 resolve` 的最后一个场景颜色写入阶段（Opaque、ApplyAo 或 Transparent）负责将样本合并到单采样目标。阴影、Bloom、ToneMap、FXAA 和读回保持单采样。未启用时不分配多采样附件。
- SSAO 用四个深度中的最近值重建表面；间接光附件在 Opaque 后单独解析。遮蔽按像素估计，细轮廓处只是近似，不是逐样本遮蔽。
- 相比单采样，额外附件约为每像素 28 字节（RGBA8）或 44 字节（HDR）；启用 SSAO 再加 32 字节。按未压缩格式计算，实际分配取决于驱动。MSAA 平滑几何边界，不处理材质内部的高频图案，也未开启 alpha-to-coverage；需要时可以叠加 FXAA。

## v0.28 · FXAA 空间抗锯齿

在本目录运行以下命令，去掉 `--fxaa` 即可对照。观察近处瓶口的弧线、瓶肩轮廓与柱顶斜边。

~~~sh
cargo run --locked -- --scene assets/arcade.scene --wgpu --instances --gpu-cull --csm --post --fxaa --graph --png arcade-fxaa.png
~~~

- `--fxaa` 默认关闭，放在 `--post` 后、`--graph` 或输出参数前，可同 Bloom、SSAO 一起使用。Rust 端设 `PostProcess3D { fxaa: true, ..Default::default() }`；原先列全字段的调用方需补 `fxaa: false`。
- 开启时图尾为 `ToneMap → Fxaa → Readback`。先完成透明混合、可选泛光、曝光与 sRGB 编码，再按亮度对比筛选边缘，沿切线双向各搜索最多 8 像素，沿法向混合邻接颜色。不会重复进行 gamma 转换。
- 新增一次全屏绘制和一张复用的全分辨率 RGBA8 中间纹理（800×600 约 1.83 MiB，不含驱动开销），不增加队列提交。关闭时不分配该纹理，ToneMap 直接写输出。
- 单帧滤镜也会柔化纹理中的高反差细线。它不能恢复未被采样的几何细节，也不解决运动中的时域闪烁。

## v0.27 · 方向光级联阴影（CSM）

[日照长廊](assets/arcade.scene)沿相机视线排列十对石柱和八只花瓶。用同一机位对照远处路面：单图只覆盖原点附近，三级阴影跟随相机。以下命令都在 examples/harbor3d 下运行。

~~~sh
# 固定单图基线
cargo run --locked -- --scene assets/arcade.scene --wgpu --instances --gpu-cull --shadows --post --png arcade-fixed.png
# 三级 CSM；省略 --shadow-distance 36 也是 36 个场景单位
cargo run --locked -- --scene assets/arcade.scene --wgpu --instances --gpu-cull --csm --shadow-distance 36 --post --graph --png arcade-csm.png
# 同样使用 wgpu 绘制，改用 CPU 剔除；可把 --png PATH 换成 --view 交互检查
cargo run --locked -- --scene assets/arcade.scene --wgpu --instances --csm --post --png arcade-cpu.png
# 原生回归：遮挡物跨两处分界、末端淡出、相机离开及返回、CPU/GPU 剔除对比
cargo test --locked cascades_ -- --ignored --test-threads=1
~~~

- **开关**：选用 `--csm [--shadow-distance D]` 代替 `--shadows`，放在实例选项之后、光照模式与环境之前。要求 wgpu，不要求开启后处理、实例化或 GPU 剔除。D 是沿相机前方的深度，不是离世界原点的半径。API 用 `MeshPass::with_effects` 配合 `MeshEffects3D { cascade_distance: Some(D), ..Default::default() }`；D 必须有限、大于 1.01 倍近裁面且不超过 10⁶。旧构造器和固定阴影路径保留。
- **分段与过滤**：按线性 38% 和对数 62% 混合划分，近裁面 0.1、D=36 时，三级止于约 5.03、12.27、36。每段末 12% 平滑混合至下一级，最后一级淡出。按重叠后的视锥段拟合包围球，光空间 XY 对齐整纹素，沿向阳方向额外覆盖 D；每级独立的斜率偏移和 3×3 加权 PCF 只影响方向光直射。MASK 参与投影，BLEND 只接收阴影。
- **开销**：渲染图的 Shadow 节点编码三次深度绘制，复用三张 1024² Depth32Float（共 12 MiB，单图 4 MiB）。刚性实例逐级剔除，按最高细节投影；非实例几何会向每级提交全部不透明与遮罩三角形。GPU 剔除共用三次计算派发，按 Y 维度区分级联，只有第一行更新相机 LOD 历史。仍受 128 MiB 压紧缓冲限制。
- **诊断**：`cascade_splits` 是各级结束深度，`casters_per_map` 是每张深度图的投影实例数；重叠实例会重复计入 `shadow_instances`。GPU 计数需开启回读（示例 PNG 自动开启），非实例请看 `shadow_triangles`。在长廊默认机位，110 个实例分别提交 18、62、110 次，共 141,888 个阴影三角形，较三级全量绘制的 246,528 个少约 42%。这不是与固定单图相比的加速比。扩大 D 会降低远处细节；不包含点光源、聚光灯阴影或超大世界浮点精度补偿。

## v0.26 · Forward+ 分簇光照

[棱镜展台](assets/prism.scene)使用 60 盏点光和 4 盏聚光，另有一盏方向光。可用 [make_prism.py](make_prism.py) 重建。在 examples/harbor3d 下运行：

~~~sh
# 自动选择 Forward+；同时验证实例剔除、方向光阴影、SSAO 和 Bloom
cargo run --locked -- --scene assets/prism.scene --wgpu --instances --gpu-cull --shadows --post --bloom 0.24 --ssao 1.5 --graph --png prism-auto.png
# 相同场景和参数，跳过分簇，每个受光片元依次计算所有局部光源
cargo run --locked -- --scene assets/prism.scene --wgpu --instances --gpu-cull --shadows --all-lights --post --bloom 0.24 --ssao 1.5 --graph --png prism-reference.png
# 少量光源也可以显式使用分簇模式
cargo run --locked -- --scene assets/night.scene --wgpu --forward-plus --graph --png night-plus.png
~~~

- **模式选择**：示例在 0–2 盏局部灯时沿用双槽 Forward，3–256 盏时自动走 Forward+。可在可选的 `--shadows` 后、环境和后处理参数前指定 `--forward-plus` 或 `--all-lights`，二选一，均要求 `--wgpu`。软件光栅仍用逐灯 Lambert，不支持 PBR。分簇需要计算管线和片元只读存储缓冲；逐灯对照也需要后者。
- **接口变化**：实验性 `Lighting.local` 改为 `Vec<LocalLight>`，不再补空槽，Lighting 不再是 Copy。直接使用后端时在 `MeshOptions3D.lighting` 选择 `LightMode3D::Clustered { measure: false }` 或 `Reference`，默认 Forward 收到第三盏灯会报错。draw_lit 每帧可接收不同的光源列表；示例本身使用固定灯组。
- **计算路径**：[ClusterLights](../../nes-render-wgpu/src/mesh3d_cluster.wgsl) 按 32×32 像素和 24 层深度划分视锥；从近裁面开始，每层远近比为 √2，末层延伸至无穷。每簇检查所有光源的影响球，用 8 个 u32 表示全部 256 个槽，避免密集处截断。每帧重写全部掩码；[片元阶段](../../nes-render-wgpu/src/mesh3d_lights.wgsl)按场景顺序只遍历命中的灯，再检查精确距离和聚光锥。透明层按自身深度查表，局部灯仍不投射阴影。
- **如何读统计**：仅在分簇模式同时指定 `--graph --png 路径` 时读回实际掩码；预览与流式输出不读回。800×600 下共 25×19×24 = 11,400 簇，掩码占 364,800 字节。该机位实测 1,377 个非空簇（occupied），共 10,519 个候选灯记录（memberships），平均每个非空簇约 7.64 盏，峰值（peak）25 盏。这是视锥内的空间统计，不按实际着色片元加权，也不是帧率提升倍数。

## v0.25 · 屏幕空间环境遮蔽（SSAO）

在 examples/harbor3d 下运行。用[叠塔场景](assets/contact.scene)对比各层接缝、球体底部和托盘边缘。两张图都启用方向光阴影，第二张才开启 SSAO。

~~~sh
cargo run --locked -- --scene assets/contact.scene --wgpu --shadows --post --png stack-off.png
cargo run --locked -- --scene assets/contact.scene --wgpu --shadows --post --ssao 2 --ao-radius 1 --graph --png stack-on.png
cargo run --locked -- --scene assets/glass.scene --wgpu --shadows --environment --post --ssao 2 --bloom 0.25 --view
~~~

- 在 `--post` 后、`--graph` 或输出选项前设置 `--ssao 强度`（0–4，默认 0）和 `--ao-radius 半径`（0.001–1000 场景单位，默认 0.65）。两者都必须是有限值。半径只改变采样范围，不会自动开启遮蔽。
- 通过 `MeshPass::with_ssao` 传入 `Ssao3D { strength: 2., radius: 1. }`，并在 `MeshOptions3D.post` 中启用线性后处理。已有构造函数仍默认关闭，不创建遮蔽附件，不增加渲染节点。开启时新增一张全分辨率和两张宽高各减半、向上取整的 RGBA16Float 附件；800×600 约多 5.49 MiB，不含驱动对齐。
- Opaque 同时写入 HDR 颜色、深度和可被遮蔽的间接光。之后是 `Ssao → Bilateral → ApplyAo`，再执行透明绘制、可选 Bloom 和色调映射。合成时只减去被挡住的环境光或 IBL，保留材质自发光、直射光、天空和无光照材质。glTF 材质 AO 已作用在间接光上，叠加过暗时降低强度。MASK 只在通过测试的像素写深度，BLEND 不参与估计，但能透出已遮蔽的背景。
- [着色器](../../nes-render-wgpu/src/mesh3d_ssao.wgsl)由深度和相机投影重建视空间位置、几何法线。每个半分辨率像素探测 8 个方向，每方向 4 个距离，投影半径上限 128 像素；5×5 双边滤波后按深度、切平面和法线引导上采样。只使用当前帧可见的最前层，无法恢复屏外或被挡住的几何，细边和运动中可能漏遮或闪烁，不能代替光源阴影。

## v0.24 · 线性 HDR、Bloom 与相机曝光

在 examples/harbor3d 下运行。前两张图只有 Bloom 强度不同；把最后的 `--png 文件名` 换成 `--view` 可交互查看。轨道场景使用程序化圆环 `@ring`、共享的 [plasma 材质](assets/plasma.mat3d) 和按时间旋转的父节点。

~~~sh
cargo run --locked -- --scene assets/orbit.scene --wgpu --shadows --hdr assets/twilight.hdr --ev -2 --post --exposure -0.6 --png orbit-tone.png
cargo run --locked -- --scene assets/orbit.scene --wgpu --shadows --hdr assets/twilight.hdr --ev -2 --post --exposure -0.6 --bloom 0.25 --graph --png orbit-bloom.png
cargo run --locked -- --scene assets/glass.scene --wgpu --shadows --hdr assets/twilight.hdr --ev -1 --post --bloom 0.45 --graph --png glass-post.png
~~~

`--post` 放在阴影、环境设置之后，`--graph`、时间和输出之前。以下三个参数可在 `--post` 后任意排序，不接受非有限值。

| 参数 | 默认 | 范围及作用 |
| --- | ---: | --- |
| `--exposure` | 0 | −16 至 16 EV，合成后全画面乘 2 的 EV 次方。与仅影响环境贴图烘焙的 `--hdr FILE --ev EV` 独立。 |
| `--bloom` | 0 | 0 至 4，线性加法光晕增益。0 跳过高光提取和两次模糊，不创建两张中间纹理。 |
| `--threshold` | 1 | 0 至 65504，曝光前最大 RGB 通道的线性阈值；保留超出部分并保持色相。 |

- 不加 `--post` 保留原 RGBA8 路径。开启后天空、PBR、传统材质都写 RGBA16Float，BLEND 用线性颜色做 source-over。最终在 ToneMap 中叠加 Bloom、应用曝光、ACES 风格近似曲线和 sRGB 编码。输出仍是 SDR PNG 或 RGB 流，不是 HDR 显示输出，也不会解除环境图 RGBM 的范围限制。
- [渲染图](../../nes-render-wgpu/src/mesh3d_graph.rs)在最后一个场景颜色写入者后插入 BloomExtract → BlurX → BlurY → ToneMap，再执行 Readback。先逐像素提取再对 4×4 区域求均值，边缘按实际像素数处理。低分辨率下横纵各做 17 点高斯模糊，合成时双线性放大。半径固定在像素空间，不做自动曝光、镜头模拟或时域滤波。
- [后处理实现](../../nes-render-wgpu/src/mesh3d_post.rs)按 MeshPass 生命周期缓存管线和附件；两张宽高各向上取整至原尺寸四分之一的浮点纹理交替读写。图编译器检查高光与纵向模糊结果的使用区间不重叠。800×600 下额外纹理净数据量约 3.66 MiB，开启 Bloom 后约 4.12 MiB，不含驱动对齐。单帧仍只提交一次。
- 宿主使用 `MeshPass::with_options` 和 `MeshOptions3D { post: Some(PostProcess3D { exposure: -0.6, bloom: 0.25, threshold: 1.0 }), ..Default::default() }`。尺寸或设置改变需重建 MeshPass，模型和相机更新不需要。设备须支持 RGBA16Float 渲染、采样与所需混合；CPU 光栅路径不支持此开关。

## v0.23 · 原生 3D 渲染图

在 examples/harbor3d 下运行。wgpu 离屏路径默认使用渲染图；`--graph` 只打印编译结果，不改变画面。参数放在环境设置之后、时间和输出之前：

~~~sh
cargo run --locked -- --scene assets/wave.scene --wgpu --instances --gpu-cull --hysteresis --shadows --environment --graph --time 1 --png wave-graph.png
cargo run --locked -- --scene assets/glass.scene --wgpu --shadows --hdr assets/twilight.hdr --ev -1 --graph --png glass-graph.png
~~~

| 场景 | 节点执行顺序 | 主深度附件 |
| --- | --- | --- |
| 千实例 | Cull → Shadow → Opaque → Readback | 主通道清除，用完丢弃 |
| 彩窗 | Prepare → Shadow → Opaque → Transparent → Readback | 不透明阶段保存，透明阶段加载、测试后丢弃 |

- [图编译器](../../nes-render-wgpu/src/mesh3d_graph.rs)按资源的读写声明稳定拓扑排序。缺少生产者、重复写入、循环依赖和覆盖仍在使用的颜色版本都会在编码前报错。创建 MeshPass 时编译，启用 GPU 剔除时替换计划，之后逐帧复用。宿主可用 `pass.render_graph()` 显示节点和资源使用区间，编号从 0 开始、两端均包含。
- Prepare 负责 CPU 可见性或非实例的单位变换。Cull 将三个计算 dispatch 封装为一个节点，产生压紧的矩阵和间接命令。阴影可选，透明仅在有 BLEND 时启用；MASK 仍在不透明队列。透明阶段在同一颜色目标上混合，不额外复制整张图。刚性实例和 BLEND 仍不能混用。
- [三维编码器](../../nes-render-wgpu/src/mesh3d.rs)将绘制和最终像素拷贝放在同一个命令缓冲区，每帧仅调用一次 queue_submit；提交后仍需等待映射与去除行填充。PNG 模式的可选剔除计数拷贝在 Cull 内部。--graph 输出到标准错误，不污染 --stream 的 RGB 数据。
- 合并提交后，画面映射的等待时间包括绘制。在 CPU 软件适配器上首次编译着色器或绘制可能超过 10 秒，因此仅该适配器的 3D 整帧映射允许等待至多 180 秒；物理 GPU、2D 读回和间接计数映射仍为 10 秒。超时仍会返回错误。
- 当前只调度固定的离屏节点。帧内生命周期指内容的有效区间，底层纹理和缓冲区仍跨帧复用；没有通用显存别名分配器、异步多队列或外部自定义通道。资源状态转换由 wgpu 管理。本改动不更改场景层、二维绘制接口或 CPU 光栅器。

## v0.22 · GPU 剔除、间接绘制与阴影可见性

在 examples/harbor3d 下运行。前两行除剔除路径外设置一致；第三行可用鼠标拉近、拉远观察细节切换。

~~~sh
cargo run --locked -- --scene assets/wave.scene --wgpu --instances --shadows --environment --time 1 --png cpu-cull.png
cargo run --locked -- --scene assets/wave.scene --wgpu --instances --gpu-cull --shadows --environment --time 1 --png gpu-cull.png
cargo run --locked -- --scene assets/wave.scene --wgpu --instances --gpu-cull --hysteresis --shadows --environment --view
~~~

- 参数顺序为 `--wgpu --instances [--full-detail] [--gpu-cull] [--hysteresis] [--shadows]`，之后接环境和输出。默认仍由 CPU 剔除；两种路径都用 wgpu 绘制。需要支持计算和间接绘制的设备，不支持时请去掉 --gpu-cull。仅覆盖刚性实例，不做遮挡剔除。
- 两条路径都独立测试相机视锥和定向光正交体（`--shadows` 固定在世界原点，横纵 ±6，沿光轴 ±10；`--csm` 逐级跟随相机）。画外投影仍参与阴影，阴影固定用最精细一级。--hysteresis 按原始实例槽记忆上一次可见的等级，首次按原阈值选择；112 px 的边界在退远时低于 100.8 才降级，靠近时达到 123.2 才升级。离开视锥不清空历史；确定性跳帧对照请关闭滞回。
- 计算模式按 64 个实例分块，三次 dispatch 依次完成分类与块内扫描、批次前缀和与间接命令计数、按源槽顺序写出矩阵。每个有效等级和阴影各预留独立输出段，firstInstance 固定为 0。最多 65,535 块，压紧输出缓冲上限 128 MiB。首次上传所有模型矩阵，随后合并连续变动槽，单纯转动相机不重传矩阵。宿主仍然提取场景和动画，未把整个帧循环迁移至 GPU。
- 宿主可在第一次绘制前调用 MeshPass::set_lod_hysteresis(0.1)，然后 enable_gpu_culling(measure)。PNG 模式开启 measure，在绘制后读取间接参数；--view / --stream 不读回计数（counts_available=false），但离屏预览仍需读回图像。indirect_commands 包含零实例命令；draws / shadow_draws 只统计非空绘制。instance_bytes 不含静态计算元数据及内部缓冲写入。
- Vulkan 软件适配器，800×600、第 1 秒：两条路径与 v0.21 的 PNG 逐字节相同。主视图保留 459/1025 个实例，LOD 为 19/62/378；阴影保留 699 个，提交 628968 个三角形（原 922368）。这些是提交量，不是物理显卡的帧率测量。

## v0.21 · 动态实例和按屏幕尺寸切换的 LOD

在 examples/harbor3d 下运行，第一条打开可交互预览，后两条固定时间与相机，仅改变 LOD：

```sh
cargo run --locked -- --scene assets/wave.scene --wgpu --instances --shadows --environment --view
cargo run --locked -- --scene assets/wave.scene --wgpu --instances --shadows --environment --time 1 --png wave-lod.png
cargo run --locked -- --scene assets/wave.scene --wgpu --instances --full-detail --shadows --environment --time 1 --png wave-full.png
```

示例有 32 × 32 个花瓶，其中 352 个随 11 个父节点运动，其余静止。运行 python3 make_vase.py 可重建模型和场景。在场景中首次引用原模型之后声明低精度替代资产；每行格式为 lod 原模型键 像素阈值 替代模型。示例：

```text
lod vase30.glb 112 vase16.glb
lod vase30.glb 68 vase10.glb
```

- 替代资产应为场景目录内、具有相同原点与单位的刚性 glTF/GLB。最多两条，阈值为正、严格递减；三角形数也须逐级减少。按各级联合 AABB 的八角投影取最大像素跨度；≥112 px 使用 900 三角形，68 至不足 112 px 使用 480，低于 68 px 使用 300。穿过近面时保留最高精度。默认不做滞回或淡化。
- 只在 --instances 模式启用，--full-detail 紧跟 --instances，用于跳过替代几何上传和切换。主画面按等级分组，阴影仍用完整精度，从 v0.22 起按光源体积筛选。不同 GLB 内相同尺寸和内容的纹理按颜色空间共享图集页，保留各自的采样状态。
- 按原始槽号更新实例，整组校验成功才应用，变换同步刷新世界包围盒。CPU 剔除模式每帧在排好序的变换缓冲中只写首尾差异之间的一段，因此相隔较远的修改或重新分桶可能连同中间未变的实例一起上传。网格、材质或拓扑变化需重建。
- 上述 PNG 对照在 800×600、1 秒时同为 459 个可见对象（含底座）。LOD 分布 19/62/378，主画面三角形 412968 → 160128，几何载荷 320256 → 470016 字节，绘制 2 → 4 次。阴影另计，不能从这些数字直接推断帧率。

## v0.20 · 实例化基础与视锥剔除

在 examples/harbor3d 下对照运行（也可把最后两个参数换成 --view）：

```sh
cargo run --locked -- --scene assets/array.scene --wgpu --shadows --environment --png baseline.png
cargo run --locked -- --scene assets/array.scene --wgpu --instances --shadows --environment --png array.png
```

--instances 紧跟 --wgpu。只合并相邻且 mesh_key、颜色和材质一致的刚体，保持批次顺序。支持 OPAQUE、MASK 和正行列式变换；材质动画、蒙皮、BLEND 请去掉该选项，继续走世界空间烘焙路径。实例模式不接受局部顶点更新，模型改变需重建。场景读取仍按展开后的三角形数执行百万上限。

主相机在 CPU 上用世界 AABB 检查近面与四个侧面（无限远投影），将可见实例排在批次前部；阴影通道不复用相机的剔除结果，避免丢失画外投影。变换记录每个 48 字节，另有天空单位矩阵；矩阵和排列均未变时不重传。PNG 模式在 stderr 输出 DrawStats3D，geometry_bytes 是一次性顶点与 UV 有效载荷，不含天空、纹理、帧常量及读回；instance_bytes 是本帧变换写入量。draws 不单计天空，triangles 不含阴影。非实例模式 instances 和 visible 记为零。

固定机位下，135 个花瓶与底座共 136 个对象，55 个通过测试。唯一几何从 195168 降至 2208 个三角形，主画面提交 78528 个；原版已将全场景烘焙成一次绘制，按两个批次提交不会减少调用数。此结果不代表帧率提升。

## 基本示例

从 NES 仓库根目录运行：

~~~sh
cargo run --locked --release --manifest-path examples/harbor3d/Cargo.toml -- --view
cargo run --locked --release --manifest-path examples/harbor3d/Cargo.toml -- --scene examples/harbor3d/assets/harbor.scene --wgpu --png harbor.png
cargo test --locked --manifest-path examples/harbor3d/Cargo.toml
~~~

参数顺序：[--scene 场景路径] [--wgpu [--shadows]] [--view 或 [--time 秒数] --png 图片路径]。默认载入 [港湾](assets/harbor.scene)。窗口需要 Python 3 和 Tk；拖动旋转、滚轮缩放、空格暂停或恢复自动旋转、Esc 退出。省略 --wgpu 使用 CPU，原生库配置见[灯塔岛说明](../../nes-render-wgpu/examples/island/README.md)。

## 放入自己的模型

复制场景文件，把 OBJ 放在副本同目录或子目录，添加一行。例如将帆船放在水面上：

~~~text
# 名称 父节点 模型  平移 XYZ   旋转 XYZ   缩放 XYZ   RGB 乘色
boat root sailboat.obj  1.25 -0.5 3.96   0 10 0   1 1 1   ffdfb0
~~~

- 名称唯一，父节点先定义；root 为内建根。用 - 创建空节点，@island 引用程序化岛屿。路径不含空格，按场景文件目录解析。# 后为注释。sun x y z 表示指向光源的方向。
- 右手系，Y 向上。局部先正缩放，再按 X、Y、Z 轴依次旋转（度），再平移；世界变换由父节点左乘。相机围绕 (0,1,0) 旋转，不自动适配模型尺寸。
- [OBJ 示例](assets/sailboat.obj) 使用 v 和 f，支持正、负位置索引和凸多边形扇形三角化。支持 vt 和每个面角独立的正负 UV 索引，法线从变换后三角形重算；忽略输入法线和外部 MTL。usemtl rgb_RRGGBB 为示例的纯色约定，未绑定的其他材质名使用浅灰色。建议先三角化凹面。单 OBJ 最大 16 MiB、50 万三角形，场景展开后最多 100 万三角形。

## 不透明基础色贴图

在第一个网格节点前声明材质名和场景目录下的图片路径。OBJ 中用同名 usemtl 选取贴图。例如[帆船特写](assets/showcase.scene)：

~~~text
texture canvas canvas.png
texture hull hull.jpg
~~~

~~~sh
cargo run --locked --manifest-path examples/harbor3d/Cargo.toml -- --scene examples/harbor3d/assets/showcase.scene --wgpu --view
~~~

纹理面必须为每个面角提供 UV（如 f 15/1 16/4 17/2），坐标在 [0,1] 内。导入时翻转 V，将 OBJ 左下原点转换到图像左上。材质按纹理 RGB × 实例乘色 × 漫反射计算，不使用透明度。小型 OBJ 贴图（两边均 ≤256）沿用最近邻采样；更大贴图在 WGPU 上使用三线性过滤与 Repeat。软件路径在近面裁剪时插值 UV，再按倒数深度校正；原生路径复用 TextureRegistry，三角形 UV 单独存储，动画不会重复上传贴图。

示例仅面向可信本地素材。每场景最多 64 张不同图片，单张 PNG/JPEG 不超过 4 MiB，解码后不超过 2048×2048。相同规范路径复用图像；不同材质可指向同一图片。图像由示例应用调用 nes-media 解码，渲染后端不依赖媒体层。

## v0.12：环境背景和 IBL

在展台命令中加入 `--environment`，位置在 `--wgpu` 和可选的 `--shadows` 之后：

~~~sh
cargo run --locked --manifest-path examples/harbor3d/Cargo.toml -- --scene examples/harbor3d/assets/studio.scene --wgpu --shadows --environment --png studio-ibl.png
~~~

移除该参数即可在相同机位和直接光下对照基础 PBR。也可改用 `--view`，转动视角观察背景和金属反射。内置环境使用程序生成的暖主光板、冷补光板和渐变天光，不依赖外部图片。

- `EnvironmentMap::bake` 接收返回线性辐射的方向采样函数。CPU 预计算六档 GGX 镜面反射和一档余弦加权漫反射，之后以 RGBM 上传一次。GPU 在解码后做双线性过滤、经纬度接缝回绕和粗糙度档位插值。镜面 BRDF 使用解析分裂求和近似，不依赖 BRDF LUT。
- 启用时，IBL 取代 PBR 的常量环境项；方向光、点光、聚光和方向阴影仍按原规则工作。Lambert 和 Unlit 材质不受环境照明影响，但会显示同一张天空背景。
- 当前仅为低分辨率静态全局环境，没有局部反射探针或独立 HDR 帧缓冲。

### v0.19 · glTF 镂空、透明与双面材质

在本示例目录运行：

~~~sh
cargo run --locked -- --scene assets/glass.scene --wgpu --shadows --hdr assets/twilight.hdr --ev -1 --png glass.png
~~~

将 `--png glass.png` 换成 `--view` 可绕到背面检查。[日轮彩窗](assets/glass.scene) 的三个实例共用 [glass.gltf](assets/glass.gltf) 和三张 512² RGBA 贴图。金色边框和日轮使用 MASK，底下两层彩色玻璃使用 BLEND，近层刻意先提交且反转绕序。可用 Python 3 标准库运行 [make_glass.py](make_glass.py) 重建资产。

| glTF alphaMode | 主通道 | 方向光阴影 |
|---|---|---|
| OPAQUE（默认） | 忽略基础色和纹理的 alpha，写深度 | 实心投影 |
| MASK | 纹理 alpha × baseColorFactor.a ≥ alphaCutoff 时保留并写深度；默认阈值 0.5 | 使用同样的阈值裁剪 |
| BLEND | 在实心物体之后，开启深度测试、关闭深度写入，按直通 alpha 做源覆盖混合 | 接收阴影，不投射阴影 |

- glTF 默认仅显示正面。doubleSided 为 true 时保留背面，翻转背面的 PBR 着色法线。主通道与阴影通道都按各自视角判断正反面。OBJ 和程序网格保留原有行为。
- 无基础色贴图时，同一资产共享一张白色 1×1 贴图，不额外要求 UV。纹理 alpha 始终按线性值采样，生成 Mipmap 时独立平均，不应用 sRGB 转换。
- 每帧按透明三角形中心的相机空间深度降序绘制，同深度按源序号排列。局部更新会刷新对应中心，不重排顶点或重复上传贴图。每个透明三角形一次绘制，适合小规模原型；相交面和大面积重叠可能排序不准。当前在色调映射后的 RGBA8 目标上混合，尚无顺序无关透明、线性 HDR 合成、折射或彩色透射阴影。上述路径需要 WGPU。

### v0.18 · glTF 骨骼动画片段

在示例目录运行：

~~~sh
cargo run --locked -- --scene assets/clips.scene --wgpu --shadows --hdr assets/twilight.hdr --ev -1 --view
~~~

可将 `--view` 替换为 `--time 2.5 --png mix.png` 检查混合中点。[片段示例](assets/clips.scene) 左侧播放 Sway，右侧双速播放 Spring，中间在第 2 秒开始用 1 秒从前者过渡到后者。模型由 [make_bloom.py](make_bloom.py) 生成。

~~~text
play 实例名 片段序号 倍速 初始片段秒数 loop|once [to 目标序号 开始秒数 过渡秒数]
play center 0 1 0 loop to 1 2 1
~~~

- 每个已声明的蒙皮实例最多一条 play。序号从 glTF animations 数组的 0 开始。源时间为初始秒数加宿主时间乘倍速；负数倒放，0 固定在初始采样点。loop 循环，once 在端点保持。未指定 play 时保持原有行为。
- 可选一次切换：目标在指定的宿主时间从零开始，沿用倍速和循环模式；过渡长度也按宿主秒计算，0 表示立即切换。倍速为零不会冻结宿主的过渡计时。先混合局部 TRS，再叠加 bend，最后计算父子层级和蒙皮。缺失通道回退到节点默认值。
- 读取单个 skin 的关节和祖先 TRS 轨道，支持 STEP、LINEAR（旋转取最短弧 SLERP）和 CUBICSPLINE（按键间隔缩放切线，旋转结果归一化）。时间和 TRS 采用浮点访问器。拒绝矩阵目标、影响已烘焙刚性网格的目标、形态键、重复通道及非递增时间。每资产最多 100 万行通道输出（含切线）。
- [动画模块](src/animation.rs) 位于示例层，按宿主绝对时间求值，不新增计时线程。不包含状态机、运行时逐实例控制面板或根运动提取。

### v0.17 · glTF 骨骼与 CPU 线性混合蒙皮

在本示例目录运行：

~~~sh
cargo run --locked -- --scene assets/bloom.scene --wgpu --shadows --hdr assets/twilight.hdr --ev -1 --time 1 --png bloom.png
~~~

把 `--time 1 --png bloom.png` 换成 `--view` 可进入交互预览。[风中花朵](assets/bloom.scene) 共用一个 [四关节模型](assets/bloom.gltf)，中间保持绑定姿态，左右镜像摆动，4 秒一周期。运行 [make_bloom.py](make_bloom.py) 可重建网格和权重。

- 指令 `bend 实例名 关节槽位 振幅角 周期秒 相位角` 写在实例声明后。槽位从 0 开始，按 skin.joints 顺序而非节点编号。沿局部 Z 轴后乘正弦旋转，角度为度，周期必须大于 0，同一实例的每个关节最多一条。沿用主机传入的时间，可跳转和回放。
- 支持每资产一个 skin、1–256 个关节、可选浮点 MAT4 逆绑定矩阵（缺省单位阵），每顶点最多 4 个影响。JOINTS_0 为无符号 8/16 位，WEIGHTS_0 为 float 或归一化无符号 8/16 位。拒绝全零权重及越界索引。节点必须位于默认场景。
- RenderFrame3D 的每个 draw 拥有独立关节矩阵数组（关节全局变换 × 逆绑定矩阵），刚性实例为空。CPU 从原始绑定顶点混合矩阵，按逆转置处理平滑法线，再应用 NES 实例变换。只更新动态实例的三角形区间，不会因骨骼变化重传纹理。
- 此场景只使用程序驱动的姿态，不启用模型内的片段。未实现 GPU 蒙皮或独立骨骼编辑器。骨架解析与变形实现位于示例，公共渲染接口只承载矩阵数据。

### v0.16 · 高清纹理和 glTF 采样器

~~~sh
cargo run --locked -- --scene assets/sampler.scene --wgpu --shadows --hdr assets/twilight.hdr --ev -1 --png sampler.png
~~~

[高清对照场景](assets/sampler.scene) 的两个花瓶共用同一张 2048×1024 织纹。左侧最近邻、无 mip，右侧三线性；观察瓶肩上的摩尔纹。用 [生成脚本](make_sampler.py) 可从原始花瓶资产重建。

- WGPU 按通道读取 glTF sampler：wrapS/T 分别支持 Repeat、Clamp to Edge、Mirrored Repeat，放大支持最近邻、双线性，缩小支持 glTF 全部六种 minFilter。未指定时取 Repeat、线性放大、三线性缩小，因此旧 glTF 图片可能更平滑。OBJ 的 UV 限制仍为 [0,1]。
- 3D 纹理池将各级 mip 连续存入 256² 分页，复用底层上传接口，不改变 2D 瓦片大小。基础色和自发光在线性空间求均值后编码为 sRGB，数据图直接平均。着色器根据屏幕 UV 导数计算 LOD，在各级内逐纹素寻址，不会跨图串色。不支持各向异性过滤。
- 共享范围为当前 MeshPass 内的相同图片引用及颜色空间。不同采样器共用一条 mip 链；创建时预分配，释放 MeshPass 时整体回收，不支持逐图驱逐。每个 pass 最多 4096 条材质描述，整个图集最多 1024 页（含元数据与环境图）。
- 启动输出 TextureStats3D：images 是图像链数，base_bytes 和 mip_bytes 为表面纹理有效负载，atlas_bytes 是分配的 RGBA8 图集容量估计（含空页与其他图集数据），不代表实际显存读数，不含 CPU 副本、深度、帧缓冲及驱动开销。

### v0.15 · glTF 多通道 PBR

在示例目录执行（测试资产已提供；可用 `make_relief.py` 从原版花瓶重新生成）：

~~~sh
cargo run --locked -- --scene assets/relief.scene --wgpu --shadows --hdr assets/twilight.hdr --ev -1 --png relief.png
~~~

中间的花瓶使用新材质，左右保留原材质。几何与 gallery.scene 相同。金属度取 B、粗糙度取 G，分别乘材质因子；遮蔽取 R，按 strength 混合且仅作用于间接光。两项可以共享 ORM 图片。自发光纹理按 sRGB 解码后乘线性 emissiveFactor（默认黑），在色调映射前相加，不照亮邻近物体。

法线图为线性 RGB、+Y，scale 调整 XY。由世界位置和 UV 的屏幕导数重建切线，退化 UV 回退到原法线；不读取预烘焙 TANGENT，不能保证与 MikkTSpace 一致。各图可用不同尺寸，但共用 TEXCOORD_0，分辨率与过滤规则见 v0.16。软件预览只采基础色；多通道着色需要 WGPU。材质表与图像在创建 MeshPass 时上传，改变贴图需重建该 pass。

### v0.14 · 外部 Radiance HDR

~~~sh
cargo run --locked --manifest-path examples/harbor3d/Cargo.toml -- --scene examples/harbor3d/assets/gallery.scene --wgpu --shadows --hdr examples/harbor3d/assets/twilight.hdr --ev -1 --png gallery-hdr.png
~~~

使用 --hdr FILE 替代 --environment；可将末尾的 --png PATH 换成 --view。FILE 相对当前工作目录，支持 2:1 经纬全景 Radiance RGBE（-Y +X），最大 4096×2048、48 MiB，不支持 EXR。测试图是合成的，可用 python3 examples/harbor3d/make_hdr.py 重新生成。

线性 RGB32F 双线性采样，中心 +X、上方 +Y、向右转向 +Z，-X 处水平环绕。可选 --ev 紧跟文件，范围 -16 到 16，默认 0。按 2 的 EV 次方缩放环境辐亮度，不调直接光或相机曝光。沿用 RGBM 烘焙，每通道在预过滤前截到 0–8，强光过亮时请降低 EV；每层仅 64×32，不是原分辨率背景。

## v0.11：PBR 材质展台

从仓库根目录运行[展台](assets/studio.scene)，从左到右为金属、瓷器与粗糙蓝塑料。可把 --png studio.png 换为 --view 进入交互视图。

~~~sh
cargo run --locked --manifest-path examples/harbor3d/Cargo.toml -- --scene examples/harbor3d/assets/studio.scene --wgpu --shadows --png studio.png
~~~

示例：`mat3d-v1 pbr ffb848 0 1 0.29`。最后两项为金属度、感知粗糙度，各在 0–1 内，上传时量化到 8 位，着色时粗糙度下限为 0.08。仅支持 --wgpu，包括可选的方向光阴影；CPU 光栅器遇到 PBR 会报错。@sphere 使用平滑法线，@plinth 是圆形展台。OBJ 仍使用面法线。

PBR 将基础色与纹理的组合从 sRGB 转到线性空间，使用 GGX、Smith 和 Schlick 计算直接光，沿用示例灯光的有限范围衰减。未指定 --environment 或 --hdr 时，环境项为常量近似。片元内以浮点数累加光照，再执行 Reinhard 映射与 sRGB 编码；不是独立 HDR 帧缓冲或全屏后处理。

## 共享材质与脉冲自发光

[信号船场景](assets/signals.scene) 在模型行的 RGB 乘色后追加可选材质路径。两艘侧船引用同一份 [lantern.mat3d](assets/lantern.mat3d)，前景船用 [signal.mat3d](assets/signal.mat3d) 演示无光照模式。省略路径保持原有效果。

~~~sh
cargo run --locked --manifest-path examples/harbor3d/Cargo.toml -- --scene examples/harbor3d/assets/signals.scene --wgpu --shadows --view
~~~

材质文件是单条记录（最大 4 KiB，限场景目录内），顺序为版本、模式、基础色、发光倍数、金属度、粗糙度：

~~~text
mat3d-v1 lit ffe7b4 0.85 0 0.8
~~~

- lit 使用现有漫反射光照，unlit 使用恒定亮度 1，仍写深度和投射方向光阴影。两种模式都把发光倍数（0–16）加到照明系数上，再乘以网格颜色、实例乘色、材质基础色和原 OBJ 纹理。发光不会照亮邻近物体，不包含泛光。这两种旧模式忽略金属度与粗糙度。
- 场景指令 `pulse lantern.mat3d 3` 让使用该资源的所有网格按 3 秒周期同步调节发光，从峰值降到 0 再恢复。对比截图可把 --view 换成 --time 0 --png bright.png 或 --time 1.5 --png dim.png。
- Material3D 复用 Data 资源槽。MeshInstance3D.material 存储 ResId，0 表示未绑定；同一路径只解析一次。用 write_ron_with_resources 保存槽位与路径，材质内容保留在外部文件中。pulse 和 motion 是港湾示例指令，不写入引擎 RON。修改外部文件需要重新加载。

## 彩色光照与夜景

~~~sh
cargo run --locked --manifest-path examples/harbor3d/Cargo.toml -- --scene examples/harbor3d/assets/night.scene --wgpu --shadows --png night.png
~~~

[夜景](assets/night.scene) 与日景使用同一相机和模型。省略 --wgpu 和 --shadows 可用软件光栅器渲染。

~~~text
ambient RRGGBB 强度
sun x y z [RRGGBB 强度]
point x y z 半径 RRGGBB 强度
spot x y z 半径 RRGGBB 强度 俯仰 偏航 半角
~~~

- ambient 是应用环境参数；sun 指向光源（非零），默认白色。默认环境和方向光强度各 0.55。颜色按通道除以 255 后乘强度（0–100），不做 HDR 或伽马校正。
- 支持一个方向光和至多 256 个局部光（模式见 v0.26）；半径 0.01–100000，聚光灯朝本地 -Z 发光，角度单位为度，半角 1–89。按 Lambert 漫反射、半径内 (1−距离²/半径²)² 衰减及平滑锥边计算。局部光不投影，可能穿墙。
- 光源是根级三维节点，名称前缀 __light_ 保留。light_rgb、energy、visible 及适用的 range、cone_deg 可保存到 RON。示例启动时提取一次灯光，不随 motion 更新。方向光阴影不遮蔽环境和局部光。

## 方向光阴影（可选）

~~~sh
cargo run --locked --manifest-path examples/harbor3d/Cargo.toml -- --wgpu --shadows --view
cargo run --locked --manifest-path examples/harbor3d/Cargo.toml -- --wgpu --shadows --time 1 --png harbor-shadow.png
~~~

去掉 --shadows 可对照同一时刻的无阴影版本。仅支持 wgpu 路径，软件光栅器收到该标志会报错。固定单图模式下，每帧先从 sun 方向绘制不含天空的 1024×1024 Depth32Float 深度图，再对主视角做 3×3 深度比较过滤，遮蔽直射分量，保留环境光。光源正交范围固定在世界原点附近（光空间 XY 各 ±6，深度 ±10），超出范围不接收阴影。面向此小场景调节了偏移，不是级联阴影或大世界方案。

## 动态节点与回放

港湾默认固定相机，船队每 30 秒环绕小岛一圈。P 暂停或继续动画，左右方向键暂停并前后跳转 1 秒，R 回到第 0 秒并暂停。空格单独切换相机旋转。示例预览以窗口单调时钟提供绝对秒数，不为引擎新增模拟时钟。

在目标节点声明后添加一条 motion 指令：

~~~text
# motion 名称 每秒绕Y轴角度 上下振幅 绕Z轴摆幅(度) 周期(秒) 相位(度)
motion fleet 12 0 0 1 0
motion coral 0 0.028 4 2.5 0
~~~

周期必须为正，每个节点最多一条。动画在初始局部变换右侧叠加，父节点运动传给子树。没有 motion 的场景仍采用静态预览。指定秒数导出可重复的单帧（不指定时为 0 秒）：

~~~sh
cargo run --locked --manifest-path examples/harbor3d/Cargo.toml -- --wgpu --time 7.5 --png quarter.png
cargo test --locked --manifest-path examples/harbor3d/Cargo.toml -- --include-ignored --nocapture
~~~

原生测试需要可用的 wgpu-native。动态预览使用相同的网格拓扑和绘制顺序，拓扑变化需重新构建。每帧只重算运动子树的顶点，合并相邻三角形区间并更新已有 wgpu 缓冲；岛屿仍参与绘制，但不随船队重复上传。静止时间下仅相机运动不触发网格更新。

## 三维节点与相机

空组使用 Node3D，模型使用 MeshInstance3D。每个实例从 mesh_key 解析已装入的共享网格；改变绑定时需要重建绘制列表和材质映射。三种节点均继承 Node3D 的九个变换属性（Node3D 本身直接声明它们）。

港湾场景可选一台根级 Camera3D 用于 PNG 输出：

~~~text
# camera 名称 x y z 俯仰角 偏航角 垂直视场角
camera overlook 3 4.2 11 -16 15 45
~~~

角度单位为度，初始朝向 -Z，世界上方 +Y。俯仰角在 (-90,90) 内，视场角在 [1,175] 内。没有相机或 active 为 false 时回退到默认视角。交互式 --view 保留鼠标轨道相机，不读取这台拍摄相机。

## 场景树三维变换

宿主调用 `SceneTree::set_local3d(id, [x,y,z, rx,ry,rz, sx,sy,sz])` 安装组件。单节点查询用 `local3d` / `world3d`，整帧按前序组合。未安装的节点只传递父变换，不借用二维位置。局部数据走原有 RON 扩展属性，九个字段为 pos3、rot3、scale3 分别加 _x、_y、_z。脚本可写已安装的字段，例如：

~~~text
on "move" { pivot.pos3_x = pivot.pos3_x + arg }
~~~

这是引擎 ScriptVm 的示例，不是港湾自定义场景语法。港湾仍用 motion 叠加动画，不自动挂载脚本。示例以载入时属性版本为基准，编辑过的子树在后续更新中保守重算。RON 可往返变换和脚本，不包含示例私有网格与动画。

## 实现范围

### v0.10：三维帧提取

提交场景变更后调用 `extract_frame3d(&tree, &source, ambient)`。场景只依赖自身数据；nes-render-extract 一次前序遍历生成 nes-render-api 的 RenderFrame3D，不修改 2D 命令流。无动画、无外部材质时可用 &() 作为 source。宿主负责资源解析与时钟；Source3D 提供局部动画增量和材质采样。场景变换、mesh_key、tint_rgb 和材质槽可随场景保存，源网格和动画配置仍由应用管理。

- 隐藏祖先会隐藏整棵子树。取第一个可见且激活的相机；预览使用 +Y 向上，不支持垂直俯视。可见平行光最多一盏，可见局部光最多 256 盏，超限返回错误。
- 空网格键跳过；材质槽 0 使用默认值，非零槽解析失败时报错。帧拥有绘制参数，不复制网格顶点或纹理。当前仍逐次构建帧并复制键名。
- 港湾启动时从首帧设置相机与灯光；交互相机由查看器控制。动画采样只刷新固定布局中的动态三角形区间，非硬件实例化。修改层级、可见性或资产绑定后请重启示例，不支持热重载。

## v0.13 · 静态 glTF 2.0 / GLB

从仓库根目录运行（参数顺序固定）：

~~~sh
cargo run --locked --manifest-path examples/harbor3d/Cargo.toml -- --scene examples/harbor3d/assets/gallery.scene --wgpu --shadows --environment --png gallery.png
~~~

画廊左侧使用 vase.gltf + vase.buf + wave.png，中间和右侧使用内嵌几何与 PNG 的 vase.glb。用 Python 3 运行 examples/harbor3d/make_vase.py 可再生成两套资产。将场景中所有 vase.glb 换成 vase.gltf 可在同一适配器上对比输出。

- 在 .scene 的网格列填写模型相对路径，保留实例变换与 RGB，不追加 .mat3d。刚性网格将默认场景（未指定时为第一个）中的矩阵或 TRS 层级烘焙为单个静态 Mesh，不生成可单独编辑的子节点。每个 primitive 使用自己的 Material3D 参数，WGPU 显示 PBR，软件预览不做 PBR。
- TRIANGLES，可无索引或使用 u8/u16/u32；POSITION、可选 NORMAL 和 TEXCOORD_0 使用浮点属性，可交错。贴图 UV 左上为原点，允许平铺（绝对值 ≤65536）。基础色因子转 sRGB8；金属度、粗糙度支持标量及贴图（见 v0.15）。WGPU 支持独立的 glTF 采样器，软件预览只做最近邻与边界钳制。
- 仅使用模型目录内本地相对路径或 GLB BIN，不支持网络、data URI、稀疏访问器、刚性节点动画、形态键和材质扩展。相机和灯光由 .scene 提供。这是示例导入器，不是通用格式校验器。
- 主文件 ≤16 MiB，声明缓冲区合计 ≤64 MiB，每模型 ≤50 万三角形，最多 64 张 PNG/JPEG（每张 ≤4 MiB、≤2048×2048，单模型解码图像总计 ≤128 MiB）。
