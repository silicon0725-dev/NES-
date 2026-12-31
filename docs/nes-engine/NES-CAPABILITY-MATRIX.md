NES-CAPABILITY-MATRIX

NES 2D / 3D Engine Capability Integration Plan

Document ID: NES-CAPABILITY-MATRIX
Version: 0.2
Status: Proposed — review revision; not an implementation commitment
Category: Engine Architecture / Capability Integration
Project: NES Game Engine
License: Apache-2.0

Related Documents:

* ARC-0001 | Kernel Independence Contract
* ARC-0002 | Polyglot Engine Architecture

⸻


## 0.1 Review status and repository baseline

本文件是能力评估矩阵，不是 crate 创建清单、依赖准入或已完成能力的声明。候选项目、优先级和许可证字段必须在目标版本、目标平台和实际构建配置下复核。

截至本修订，仓库的已验证基础仍是：

* nes-scene、nes-asset、nes-render-api、nes-render-extract、nes-render-wgpu、nes-runtime、nes-audio、nes-media、nes-extension-api、nes-extension-js。
* G1–G15 依赖方向守卫通过；核心契约层和渲染后端的零第三方依赖纪律不能因候选库而放宽。
* 当前不是完整 3D 引擎：Node3D、Camera3D、3D 物理、完整 glTF/Assimp 管线和通用 GUI 后端都应标为候选，不得写成现有能力。
* 当前 nes-media 使用 image/symphonia，nes-runtime/src/video.rs 已有 AMV/AVI 视频路径和音频时钟同步；这不等于已有通用 FFmpeg、VLC、硬件解码或 GPU 零拷贝。
* 现有 NES 音频混音器和设备路径继续是基线。引入 miniaudio、VLC 或 FFmpeg 前，必须比较生命周期、时钟、分发和许可证成本。

本文件与 ARC-0002 冲突时，以 ARC-0002 的语义所有权、依赖方向和适配器规则为准；与实际代码冲突时，必须先更新矩阵状态，不能用目标架构冒充实现状态。

⸻
1. Overview

1.1 Purpose

本文档用于规划 NES 游戏引擎未来的 2D、3D 及通用底层能力建设。

NES 不计划从零实现所有游戏引擎功能，而是采用自主引擎架构与成熟第三方技术相结合的方式。

NES 自己负责：

* 引擎核心与运行时。
* 场景系统与对象生命周期。
* 资源身份与资源管理。
* 渲染协议与渲染调度。
* 物理、动画、音频等系统的语义定义。
* 第三方库的适配与生命周期管理。

第三方项目负责提供经过验证的底层实现，例如物理模拟、模型解析、Mesh 优化、字体处理和音视频解码。

核心原则：

NES owns the architecture. External libraries provide capabilities.

1.2 Design Goals

1. 建立完整的 2D 游戏开发能力。
2. 建立逐步完善的 3D 游戏开发能力。
3. 尽可能复用成熟的 C、C++、Rust 原生项目。
4. 避免重复实现已经成熟的底层算法。
5. 保持 NES 自己的场景、资源和运行时语义。
6. 所有外部能力均通过明确的适配层集成。
7. 支持未来更换底层实现。
8. 兼顾桌面平台与移动平台。
9. 控制第三方依赖数量、构建复杂度和维护成本。

⸻

2. Integration Architecture

2.1 Overall Architecture

目标架构：

NES
│
├── Core
│   ├── nes-core
│   ├── nes-protocol
│   ├── nes-project
│   └── nes-module
│
├── Scene
│   └── nes-scene
│       ├── Node2D
│       ├── Node3D
│       ├── Camera2D
│       ├── Camera3D
│       ├── RigidBody2D
│       ├── RigidBody3D
│       └── MeshInstance3D
│
├── Rendering
│   ├── nes-render-api
│   ├── nes-render-extract
│   └── nes-render-wgpu
│
├── Physics
│   ├── nes-physics-api
│   ├── nes-physics-2d
│   ├── nes-physics-3d
│   ├── nes-physics-box2d
│   └── nes-physics-jolt
│
├── Animation
│   ├── nes-animation
│   ├── nes-animation-2d
│   └── nes-animation-3d
│
├── Audio
│   ├── nes-audio-api
│   └── nes-audio-miniaudio
│
├── Geometry
│   ├── nes-geometry
│   ├── nes-mesh-processing
│   └── nes-geometry-manifold
│
├── Navigation
│   ├── nes-navigation-api
│   └── nes-navigation-recast
│
├── Importers
│   ├── nes-import-gltf
│   └── nes-import-assimp
│
├── Media
│   ├── nes-media
│   └── nes-media-ffmpeg
│
└── Native Integration
    ├── nes-native
    └── Native Adapters

This is a proposed target structure. It does not require creating all crates immediately.

Existing crates should retain their current responsibilities unless a concrete architectural reason justifies restructuring.

2.2 Integration Layers

Every external capability should follow this conceptual structure:

NES Public API
      |
      v
NES Semantic Layer
      |
      v
NES Adapter
      |
      v
C ABI / Rust API
      |
      v
External Library

Responsibilities:

Layer	Responsibility
Public API	Exposes NES functionality
Semantic Layer	Defines NES-owned types and behavior
Adapter	Converts between NES and external representations
ABI	Defines language interoperability
External Library	Performs specialized computation

External library types must not leak into authoritative NES interfaces.

⸻

3. 2D Capabilities

3.1 Physics and Collision

Requirements

* 2D rigid bodies.
* Static, dynamic and kinematic bodies.
* Collision shapes.
* Collision filtering.
* Sensors.
* Joints and constraints.
* Ray casting.
* Shape casting.
* Continuous collision detection.
* Contact events.
* Character movement support.

Candidate Projects

Project	Language	License	Role
Box2D	C17	MIT	Primary 2D physics candidate
Chipmunk2D	C	MIT	Lightweight alternative
Rapier 2D	Rust	Apache-2.0 / MIT	Rust-native alternative

Recommendation

Primary evaluation candidate: Box2D (not selected)

Reasons:

* Mature 2D rigid-body implementation.
* C ABI integration is straightforward.
* Suitable for Rust FFI.
* Does not require replacing NES scene architecture.

Chipmunk2D should be retained as a comparison candidate.

Rapier is useful for evaluating a Rust-native alternative.

Proposed Integration

nes-scene
    |
    v
nes-physics-api
    |
    v
nes-physics-2d
    |
    v
nes-physics-box2d
    |
    v
Box2D

NES owns PhysicsBodyId, PhysicsShapeId, collision event semantics and scene synchronization.

Box2D owns the actual simulation implementation.

⸻

3.2 Vector Graphics and Geometry

Requirements

* Bézier curves.
* Path generation.
* Polygon triangulation.
* Stroke generation.
* SVG geometry.
* Dynamic 2D meshes.
* Complex UI shapes.

Candidate Projects

Project	Language	License	Role
Lyon	Rust	MIT / Apache-2.0	Path tessellation
Vello	Rust	Apache-2.0 / MIT	GPU vector rendering research

Recommendation

Primary evaluation candidate: Lyon (not selected)

Lyon provides path tessellation and converts vector geometry into vertex/index data.

It does not impose a specific GPU backend.

Potential applications:

* SVG rendering.
* Dynamic UI geometry.
* 2D polygon generation.
* Path-based effects.
* Vector-based collision shapes.

Vello should be studied as a GPU vector rendering reference, not immediately integrated as a second rendering backend.

⸻

3.3 Text and Font Rendering

Requirements

* Font loading.
* Glyph rasterization.
* Unicode support.
* Font fallback.
* Text shaping.
* Complex scripts.
* Bidirectional text.
* Multi-line layout.
* Glyph atlas management.

Candidate Projects

Project	Language	License	Role
FreeType	C	FreeType License	Font parsing and rasterization
HarfBuzz	C/C++	MIT	Text shaping
COSMIC Text	Rust	MIT / Apache-2.0	Text layout and shaping
Parley	Rust	MIT / Apache-2.0	Advanced text layout

Recommendation

Two possible approaches:

Native approach:

FreeType
   +
HarfBuzz
   |
   v
NES Text Layout
   |
   v
Glyph Atlas
   |
   v
NES Renderer

Rust approach:

Evaluate COSMIC Text and Parley.

Text rendering must be designed independently from the GPU backend.

NES should own its text resources, layout contracts and rendering representation.

Chinese, Japanese, Arabic, emoji and font fallback must be included in validation.

⸻

3.4 Audio

Requirements

* Audio playback.
* Audio decoding.
* Recording.
* Audio mixing.
* Audio buses.
* Effects.
* Volume automation.
* Spatial audio.
* Streaming audio.
* Multiple audio sources.

Candidate Projects

Project	Language	License	Role
miniaudio	C	Public Domain / MIT-0	Audio engine foundation
Kira	Rust	MIT / Apache-2.0	Game audio system reference

Recommendation

Evaluation candidate: miniaudio (not selected; compare with existing nes-audio)

Reasons:

* Small integration footprint.
* C ABI.
* Audio device abstraction.
* Mixing and effects.
* Spatial audio support.
* Suitable for a native adapter.

Kira should be evaluated as a Rust-native alternative and as a reference for higher-level game audio features.

Proposed architecture:

NES Audio API
      |
      v
NES Audio Runtime
      |
      v
Audio Adapter
      |
      v
miniaudio
      |
      v
Audio Device

The audio device, mixer and NES AudioResource system must remain separate concepts.

⸻

3.5 2D Rendering and Effects

Research Candidates

Project	Language	Role
Vello	Rust	GPU vector rendering
Comfy	Rust	2D rendering and game feature reference

Recommended NES-Owned Features

* Sprite batching.
* Sprite animation.
* 2D lighting.
* Normal mapping.
* Particle systems.
* Trails.
* Camera effects.
* Bloom.
* Blur.
* Color grading.
* Screen-space effects.

These features are closely related to NES rendering and scene semantics.

They should generally be implemented within NES rather than introduced as independent external rendering systems.

⸻

4. 3D Capabilities

4.1 3D Physics

Requirements

* 3D rigid bodies.
* Static, dynamic and kinematic bodies.
* Collision shapes.
* Convex hulls.
* Triangle mesh collision.
* Heightfield collision.
* Joints and constraints.
* Continuous collision detection.
* Ray casting.
* Shape casting.
* Character controllers.
* Multithreaded simulation.

Candidate Projects

Project	Language	License	Role
Jolt Physics	C++	MIT	Primary production candidate
Box3D	C17	MIT	Box ecosystem candidate
Rapier 3D	Rust	Apache-2.0 / MIT	Rust-native alternative

Recommendation

Do not immediately freeze the 3D physics implementation.

Conduct a comparison between Jolt Physics and Box3D.

Rapier should be included as a Rust-native benchmark.

Evaluation criteria:

* Simulation stability.
* Performance.
* Multithreading.
* Collision query capabilities.
* Character controller quality.
* Memory usage.
* Integration complexity.
* Platform support.
* License compatibility.
* Development maturity.

Proposed Architecture

nes-physics-api
       |
       +-- PhysicsWorld2D
       |       |
       |       +-- Box2D Adapter
       |
       +-- PhysicsWorld3D
               |
               +-- Jolt Adapter
               +-- Box3D Adapter

2D and 3D physics should share lifecycle and scheduling conventions without forcing identical internal representations.

⸻

4.2 Model Import and Resource Processing

Requirements

* glTF / GLB.
* OBJ.
* FBX.
* Scene hierarchy.
* Mesh extraction.
* Material extraction.
* Texture references.
* Skeleton extraction.
* Animation extraction.
* Resource conversion.

Candidate Projects

Project	Language	License	Role
fastgltf	C++20	MIT	Primary glTF parser candidate
Assimp	C++	BSD-3-Clause	Multi-format importer
cgltf	C	MIT	Lightweight glTF parser

Recommendation

Use a two-layer import pipeline.

             Model Import
                  |
         +--------+--------+
         |                 |
      glTF/GLB          Other Formats
         |                 |
      fastgltf           Assimp
         |                 |
         +--------+--------+
                  |
                  v
          NES ModelResource
                  |
        +---------+---------+
        |         |         |
       Mesh    Material  Skeleton
        |         |         |
        +---------+---------+
                  |
                  v
             GPU Resources

glTF/GLB should be the preferred standard 3D interchange format.

Assimp provides additional format compatibility.

Third-party scene structures must be converted into NES-owned resources.

⸻

4.3 Mesh Optimization and LOD

Candidate Project

meshoptimizer

* Language: C/C++
* License: MIT

Capabilities

* Vertex cache optimization.
* Overdraw optimization.
* Vertex fetch optimization.
* Mesh simplification.
* Mesh compression.
* Progressive and continuous LOD.
* Meshlet-related processing.

Recommendation

High-priority integration.

Mesh optimization should become part of the NES asset processing pipeline.

Proposed pipeline:

Model Import
     |
     v
NES MeshResource
     |
     v
Mesh Validation
     |
     v
Mesh Optimization
     |
     v
LOD Generation
     |
     v
Mesh Compression
     |
     v
Runtime Asset

Optimization should occur primarily during import or asset building.

Runtime LOD selection should remain an NES responsibility.

⸻

4.4 Skeletal Animation

Candidate Project

ozz-animation

* Language: C++
* License: MIT

Capabilities

* Skeleton processing.
* Animation loading.
* Animation sampling.
* Animation blending.
* Pose evaluation.
* Runtime animation processing.

Recommendation

Use ozz-animation as a specialized animation computation backend.

NES should own:

* AnimationPlayer.
* AnimationStateMachine.
* AnimationBlendTree.
* SkeletonResource.
* AnimationResource.
* Animation lifecycle.
* Scene synchronization.

Proposed architecture:

AnimationPlayer
      |
AnimationStateMachine
      |
AnimationBlendTree
      |
ozz-animation Adapter
      |
Skeleton Pose
      |
NES Render Extract

Do not expose ozz internal structures through NES public APIs.

⸻

4.5 Navigation and Pathfinding

Candidate Project

Recast Navigation

* Language: C++
* License: Zlib

Capabilities

* Navigation mesh generation.
* Navigation mesh queries.
* Dynamic tile cache.
* Crowd simulation.
* Agent avoidance.
* Pathfinding.

Recommendation

High-priority candidate once NES has a usable 3D scene and mesh pipeline.

Proposed integration:

nes-navigation-api
        |
        v
nes-navigation-recast
        |
        v
Recast / Detour

Navigation and physical collision must remain separate subsystems.

Navigation describes traversable space, while physics describes physical interaction.

⸻

4.6 Geometry Processing and CSG

Candidate Projects

Project	Language	License	Role
Manifold	C++	Apache-2.0	Manifold mesh operations and CSG
libigl	C++	MPL-2.0 / optional GPL components	Advanced geometry processing

Recommendation

Manifold should be the primary candidate.

Potential applications:

* Boolean operations.
* Procedural modeling.
* Mesh cutting.
* Geometry generation.
* Model editing.
* CSG workflows.

libigl should be evaluated only when specific advanced geometry algorithms are required.

Avoid introducing an entire geometry framework merely for one feature.

⸻

4.7 Voxel and Volumetric Data

Candidate Project

OpenVDB

* Language: C++
* License: MPL-2.0

Capabilities

* Sparse voxel structures.
* Volumetric data processing.
* Volume filtering.
* Voxelization.
* Volume conversion.
* Volumetric operations.

Recommendation

Optional advanced capability.

OpenVDB should not replace NES’s own block and chunk system.

For Minecraft-style worlds, NES should own:

* Block representation.
* Chunk storage.
* Chunk streaming.
* Block interaction.
* Terrain meshing.
* LOD.
* World serialization.

OpenVDB may be introduced for advanced volumetric workflows, such as:

* Volume sculpting.
* Sparse volumetric terrain.
* Volumetric fog.
* Volume simulation.
* Voxel-based Boolean operations.

⸻

5. Shared 2D / 3D Capabilities

5.1 Media and Audio

Project	Language	License	Purpose
miniaudio	C	Public Domain / MIT-0	Audio subsystem
FFmpeg	C	LGPL/GPL depending on build configuration	Audio/video decoding
FreeType	C	FreeType License	Font processing
HarfBuzz	C/C++	MIT	Text shaping
stb	C	MIT / Public Domain components	Lightweight image and utility functions

FFmpeg requires particular attention to build configuration and distribution licensing.

It should be integrated through the existing NES media subsystem rather than becoming a dependency of the engine core.

5.2 Texture and GPU Asset Processing

Project	Language	License	Purpose
Basis Universal	C++	Apache-2.0	Texture compression
KTX-Software	C/C++	Apache-2.0	KTX / KTX2 resource processing

These projects should be evaluated as part of the NES asset pipeline.

The runtime renderer should consume NES-owned texture resources rather than expose external compression library types.

⸻

6. Capability Priority Matrix

The following priorities represent architectural integration value, not guaranteed implementation readiness.

Capability	Candidate	Priority	Integration Model
2D Physics	Box2D	P0	C FFI
2D Vector Geometry	Lyon	P0	Rust dependency
Audio	Existing nes-audio; miniaudio evaluation	P1	Adapter evaluation
glTF Import	fastgltf	P0	C++ Adapter
Mesh Optimization	meshoptimizer	P0	C/C++ Adapter
3D Physics	Jolt / Box3D	P1	C ABI Adapter
Text Shaping	HarfBuzz	P1	C ABI
Font Rasterization	FreeType	P1	C FFI
Skeletal Animation	ozz-animation	P1	C++ Adapter
3D Navigation	Recast	P1	C++ Adapter
General Model Import	Assimp	P1	C++ Adapter
CSG	Manifold	P2	C++ Adapter
Video Decoding	FFmpeg / LibVLC	P2	C FFI
GPU Texture Compression	Basis Universal	P2	C++ Adapter
Volumetric Data	OpenVDB	P2	C++ Adapter
Advanced Geometry	libigl	P3	C++ Adapter
GPU Vector Rendering	Vello	P3	Research

Priority definitions:

* P0: Foundational capabilities that should be investigated early.
* P1: Important capabilities for a complete 3D and multimedia engine.
* P2: Advanced capabilities introduced when concrete use cases emerge.
* P3: Experimental or specialized capabilities.

⸻

7. NES-Owned Systems

Not every capability should be outsourced.

The following systems should remain under NES architectural ownership.

7.1 Scene System

* Node identity.
* Scene graph.
* Node lifecycle.
* Scene serialization.
* Scene transitions.
* Transform hierarchy.
* Scene-to-runtime synchronization.

7.2 Resource System

* AssetKey.
* Resource identity.
* Resource lifecycle.
* Resource loading contracts.
* Hot reload.
* Resource dependency tracking.
* GPU resource registration.

7.3 Rendering System

* Render API.
* Render extraction.
* Render scheduling.
* Render pass coordination.
* NES-owned materials.
* Camera semantics.
* GPU resource ownership.

7.4 Animation System

* AnimationPlayer.
* AnimationStateMachine.
* AnimationBlendTree.
* Animation event semantics.
* Scene synchronization.

External libraries may provide animation calculations but must not own NES animation semantics.

7.5 Effects and Gameplay-Oriented Systems

NES should implement its own:

* Particle system.
* Sprite animation.
* Gameplay-oriented animation.
* 2D lighting.
* 3D material semantics.
* Post-processing coordination.
* Camera effects.

Specialized external algorithms may be integrated where useful.

⸻

8. FFI and Native Integration Requirements

All native integrations must follow ARC-0002.

8.1 ABI

* Prefer C ABI.
* C++ libraries must expose C-compatible wrappers.
* Use explicit API versioning.
* Use opaque handles.
* Define calling conventions.
* Define structure layout and alignment.

8.2 Memory Ownership

* Explicit allocation ownership.
* Explicit destruction functions.
* No arbitrary cross-language deallocation.
* No dangling borrowed pointers.
* Documented buffer lifetimes.

8.3 Performance

Prefer coarse-grained operations.

Example:

Rust
  |
  | physics_world_step()
  v
Native Physics Engine
  |
  | Simulate Entire World
  v
Return

Avoid unnecessary per-object FFI calls.

Use batch data transfer for:

* Body transforms.
* Collision events.
* Mesh buffers.
* Animation poses.
* Particle data.

FFI overhead must be measured separately from the native operation itself.

8.4 Error Handling

* No Rust panic across ABI.
* No C++ exception across ABI.
* Use explicit status codes.
* Validate all handles.
* Contain native failures.
* Define shutdown behavior.

8.5 Build Integration

Each native dependency must document:

* Supported platforms.
* Compiler requirements.
* Static or dynamic linking.
* Build configuration.
* SIMD requirements.
* Threading requirements.
* Runtime dependencies.
* License requirements.

⸻

9. Platform Strategy

NES should prioritize a common semantic API while allowing platform-specific implementations.

Platform	Priority	Considerations
Windows	High	Native libraries, desktop rendering
Linux	High	GCC/Clang, shared libraries
macOS	Medium	Apple platform compatibility
Android	Medium	ARM64, mobile memory and performance
iOS	Medium	Static linking and platform restrictions
Web	Future	WASM-compatible alternatives

Native dependencies must not automatically become mandatory dependencies for every target.

Where a native library cannot be used on a platform, NES should consider:

1. An alternative implementation.
2. A WASM-compatible implementation.
3. A reduced feature set.
4. A platform-specific capability declaration.

The engine must not silently claim support for unavailable functionality.

⸻

10. Licensing and Dependency Governance

NES currently uses Apache-2.0.

Every external library must undergo a license and distribution review.

The review must consider:

* License type.
* Static linking.
* Dynamic linking.
* Source redistribution.
* Binary redistribution.
* Modification requirements.
* Required notices.
* Optional build components.
* Transitive dependencies.

A dynamic library boundary does not automatically eliminate license obligations.

10.1 Dependency Inventory

Every integrated dependency should record:

Library Name
Version
Language
License
Upstream Repository
Integration Mode
Supported Platforms
Build Configuration
Distribution Model
Required Notices
Known Limitations

10.2 Version Management

* Pin production dependency versions.
* Record upstream revisions.
* Review breaking API changes.
* Maintain integration tests.
* Avoid untracked modifications to vendored code.
* Document patches and forks.

License labels in this document are preliminary selection information and must be revalidated against the exact version and build configuration before distribution.

⸻

11. Implementation Roadmap

Phase 0: Architecture Preparation

Goals:

* Review existing crate boundaries.
* Verify current FFI mechanisms.
* Establish native integration conventions.
* Establish dependency inventory.
* Confirm build targets.

Deliverables:

* ARC-0002.
* Native integration guidelines.
* Dependency inventory.
* Capability matrix.

Phase 1: 2D Foundation

Integrations:

* Evaluate Box2D against NES physics semantics.
* Evaluate Lyon only after a concrete vector workload exists.
* Preserve existing nes-audio; evaluate miniaudio as an alternative, not a replacement.

NES development:

* Physics API.
* Integrate physics with the existing runtime fixed-step policy; do not create a second clock.
* Evaluate an audio API against existing nes-audio.
* Audio resource lifecycle.
* Vector geometry integration.

Goal:

Establish the first complete external capability integration workflow.

Phase 2: 3D Resource Pipeline

Integrations:

* fastgltf.
* meshoptimizer.
* Assimp.

NES development:

* MeshResource.
* MaterialResource.
* ModelResource.
* GPU Buffer lifecycle.
* 3D scene representation.

Goal:

Establish a complete 3D model import and rendering resource pipeline.

Phase 3: 3D Physics and Animation

Integrations:

* Jolt or Box3D.
* ozz-animation.

NES development:

* RigidBody3D.
* CollisionShape3D.
* PhysicsWorld3D.
* SkeletonResource.
* AnimationPlayer.
* AnimationStateMachine.

Goal:

Establish basic 3D gameplay simulation.

Phase 4: Advanced 3D Systems

Integrations:

* Recast Navigation.
* Manifold.
* Basis Universal.
* FFmpeg.

NES development:

* Navigation API.
* CSG workflows.
* Advanced texture pipeline.
* Media resource integration.

Goal:

Expand NES into a more complete game development engine.

Phase 5: Advanced and Specialized Capabilities

Research:

* OpenVDB.
* libigl.
* Vello.
* Advanced GPU processing.
* Advanced audio spatialization.

These capabilities should only be integrated when concrete engine or game requirements justify them.

⸻

12. Evaluation Criteria

Every candidate library must be evaluated before integration.

Recommended criteria:

Category	Evaluation
Functionality	Does it solve a real NES capability gap?
Maturity	Is it production-ready?
Performance	Does it meet expected workloads?
Integration	Is FFI or Rust integration practical?
Architecture	Does it preserve NES semantic ownership?
Portability	Does it support target platforms?
Maintenance	Is upstream actively maintained?
Licensing	Is distribution compatible?
Dependencies	How much additional complexity does it introduce?
Replaceability	Can NES replace it without changing public semantics?

An external library should not be integrated merely because it is technically impressive.

It must provide meaningful value relative to maintenance cost.

⸻

13. Final Architectural Position

NES should not attempt to independently recreate every mature subsystem in the game engine industry.

Instead, it should build a strong architectural foundation and selectively integrate specialized external capabilities.

The long-term division of responsibility is:

NES owns:

* Engine semantics.
* Scene and resource models.
* Runtime and scheduling.
* Public APIs.
* Rendering coordination.
* Physics and animation semantics.
* Extension contracts.

External libraries provide:

* Physics simulation.
* Geometry processing.
* Model parsing.
* Mesh optimization.
* Font processing.
* Audio processing.
* Media decoding.
* Specialized mathematical algorithms.

Rust remains the primary architectural implementation language.

C and C++ provide access to mature native capabilities.

JavaScript and other languages provide scripting and extension possibilities.

The choice of implementation language must never determine ownership of engine semantics.

The objective is not to build an engine containing the largest number of libraries. The objective is to build an engine that can integrate the right capabilities without sacrificing architectural independence.

⸻

End of NES-CAPABILITY-MATRIX v0.1
