# NES 3D · 港湾场景示例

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

纹理面必须为每个面角提供 UV（如 f 15/1 16/4 17/2），坐标在 [0,1] 内。导入时翻转 V，将 OBJ 左下原点转换到图像左上。材质按纹理 RGB × 实例乘色 × 漫反射计算，不使用透明度。两条路径按纹素中心映射、最近邻采样，不平铺，无 mipmap。软件路径在近面裁剪时插值 UV，再按倒数深度校正；原生路径复用 TextureRegistry，三角形 UV 单独存储，动画不会重复上传贴图。

示例仅面向可信本地素材。每场景最多 64 张不同图片，单张 PNG/JPEG 不超过 4 MiB，解码后不超过 256×256。相同规范路径复用图像；不同材质可指向同一图片。图像由示例应用调用 nes-media 解码，渲染后端不依赖媒体层。

## 方向光阴影（可选）

~~~sh
cargo run --locked --manifest-path examples/harbor3d/Cargo.toml -- --wgpu --shadows --view
cargo run --locked --manifest-path examples/harbor3d/Cargo.toml -- --wgpu --shadows --time 1 --png harbor-shadow.png
~~~

去掉 --shadows 可对照同一时刻的无阴影版本。仅支持 wgpu 路径，软件光栅器收到该标志会报错。当前每帧先从 sun 方向绘制不含天空的 1024×1024 Depth32Float 深度图，再对主视角做 3×3 深度比较过滤，遮蔽直射分量，保留环境光。光源正交范围固定在世界原点附近（光空间 XY 各 ±6，深度 ±10），超出范围不接收阴影。面向此小场景调节了偏移，不是级联阴影或大世界方案。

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

## 实现范围

这是独立应用，不改变引擎的 2D 契约和正式场景格式。应用组合 nes-scene 和 nes-render-wgpu，以 SceneTree 的普通 Node 承载层级，三维局部变换与网格引用按 NodeId 存储。建树提交后，按前序提取静态世界空间网格。同路径的实例共享源网格，展开上传并非 GPU 硬件实例化。运行时更新相机与已配置的动画；编辑场景后重新启动。当前不提供编辑器、热重载或正式的 NodeKind::Node3D。
