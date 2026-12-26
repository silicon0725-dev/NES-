# ARC-0002 | Polyglot Engine Architecture

| Field | Value |
| --- | --- |
| Project | NES Game Engine |
| Category | Architecture / Core |
| Status | **Proposed** — not an ABI release or dependency approval |
| Version | 0.2 (revision of 0.1) |
| License | Apache-2.0 (this document) |
| Depends on | ARC-0001 — Kernel Independence Contract (text not present in this checkout; conformance review pending) |

**核心原则：NES 定义对象的含义、身份和生命周期，Rust 持有权威状态，其他语言和库提供可替换的实现。**
现有依赖守卫和运行时契约继续有效。本提案不授权新增依赖、变更帧语义或发布二进制接口。

## 1. Abstract and scope

NES is a Rust-governed, language-agnostic engine. A backend can compute a simulation, decode a file or submit a frame. It cannot decide what a node means, which object survives a reload, or when a result becomes visible to scripts. Those decisions belong to NES.

Sections marked **baseline** describe the working tree based on `0263df3`. **Must** and **must not** define proposed acceptance criteria for new or changed integrations; **should** admits a documented trade-off; **may** identifies an option. Examples and the roadmap do not create public API. Existing contracts and dependency guards remain in force. Before acceptance, reconcile this proposal with ARC-0001 and resolve any conflicts explicitly.

## 2. Semantic ownership and replaceability

Rust holds authoritative engine state, validates inputs, coordinates execution and commits changes. C, C++, Rust or another implementation language may supply specialized capabilities. JavaScript can drive extensions through granted operations. A language neither grants authority nor limits the importance of a subsystem.

Distinguish three kinds of identity:

| Scope | Example | Rule |
| --- | --- | --- |
| Project / scene document | Node `uid`; resource declaration with local ID, path and kind | Persist the NES schema. Preserve compatibility and explicit migration rules. |
| Live NES context | `NodeId`, `AssetKey`; proposed `PhysicsBodyId` and `PhysicsShapeId` | Resolve in the owning tree, registry or world. A runtime slot is not a durable project reference. |
| Implementation | Temporary `NodeHandle`, GPU handle, native body, JS context | Keep local to its owner. Never serialize a pointer, backend index or function address as NES identity. |

See the [scene schema](nes-scene/src/scene_io.rs), [tree](nes-scene/src/tree.rs), [runtime identity](nes-scene/src/identity.rs) and [asset keys](nes-asset/src/key.rs). A native adapter maps identities; it does not replace them. A body is not a node: one node may own several shapes, and removing one shape must not invalidate the node.

**Replacement test:** for the same advertised capability set, changing a backend must not require a different scene file, script API, asset identity or unrelated subsystem. Adapter code, deployment and performance may change. Unsupported features must be declared and rejected or explicitly degraded, never silently reinterpreted. Equivalent semantics do not imply bit-identical numerical results.

## 3. Architectural principles

| ID | Review rule |
| --- | --- |
| ARC-0002-P1 | **Semantic independence.** Public engine contracts use NES-defined types and behavior, not vendor objects. |
| ARC-0002-P2 | **Language independence.** A subsystem may require a toolchain for its own build, not a rewrite of the engine. |
| ARC-0002-P3 | **Explicit boundaries.** Name the protocol and calling convention. Use a C-compatible ABI for independently built native extensions. |
| ARC-0002-P4 | **Ownership.** Specify owner, validity interval, thread, transfer and destruction for each resource and callback. |
| ARC-0002-P5 | **Adapter isolation.** Keep vendor bindings, conversions and unsafe operations in the integration layer. |
| ARC-0002-P6 | **Dependency direction.** Implementations depend on contracts. Only an authorized composition root selects concrete implementations. |
| ARC-0002-P7 | **Compatibility.** Distinguish semantic API, binary ABI and persisted format versions. Test every promised compatibility path. |
| ARC-0002-P8 | **Failure containment.** No unwinding across a foreign boundary. Report recoverable errors explicitly; use process isolation when required. |
| ARC-0002-P9 | **Measured performance.** Prefer coarse operations and bulk transfer where measurements justify them. |
| ARC-0002-P10 | **No speculative abstraction.** Introduce a shared interface only for a demonstrated shared contract. |

## 4. System architecture — baseline and possible evolution

### 4.1 Current build graph

Here `A -> B` means **A declares a direct Cargo dependency on B**, not that data flows from A to B. This table covers the ten engine crates, not application targets or dynamically loaded libraries.

| Consumer | Direct project dependencies | Direct registry dependencies |
| --- | --- | --- |
| `nes-asset`, `nes-render-api`, `nes-audio`, `nes-extension-api` | None | None |
| `nes-scene` | `nes-asset` | None |
| `nes-render-extract` | `nes-scene`, `nes-render-api` | None |
| `nes-render-wgpu` | `nes-render-api` | None |
| `nes-media` | `nes-audio` | `image`, `symphonia` |
| `nes-extension-js` | `nes-extension-api` | `rquickjs` |
| `nes-runtime` | All nine above | None directly; adapter dependencies are transitive |

[Dependency guards G1–G15](check_dependency_direction.py) constrain this graph. Zero direct registry dependencies does **not** mean zero native code:

- [wgpu bindings](nes-render-wgpu/src/ffi.rs) resolve wgpu-native symbols at runtime. Platform window bindings include [X11](nes-render-wgpu/src/x11.rs) and [Win32](nes-render-wgpu/src/window.rs). [Windows audio](nes-audio/src/device.rs) calls waveOut on a device thread.
- [JS execution](nes-extension-js/Cargo.toml) uses QuickJS-NG through rquickjs. The [JsRuntime trait](nes-extension-api/src/runtime.rs) is a Rust source contract, **not** a stable binary interface. The [host bridge](nes-runtime/src/extension.rs) exposes capabilities through snapshots and queued writes.
- [Media decoding](nes-media/Cargo.toml) and JS execution are the current registry allowlist exceptions. Neither grants a general exception for native dependencies.

### 4.2 Candidate responsibilities, not a crate creation plan

Keep existing crates where their responsibilities fit. Possible future boundaries include core/protocol/project definitions (`nes-core`, `nes-protocol`, `nes-project`), modules (`nes-module`), physics contracts and domain adapters, asset import/optimization adapters, native extension hosting (`nes-extension-native`) and an outward-facing SDK (`nes-ffi`). These names do not imply implementation, dependency permission or a requirement for a common `nes-native` layer. A public SDK exports NES operations; a vendor binding imports library operations. Keep these directions distinct.

## 5. Integration models

| Model | Choose when | Boundary and cost |
| --- | --- | --- |
| A. Internal library | A known implementation ships with or is selected by the build/runtime | NES subsystem → adapter → vendor API. Static linking, dynamic linking and explicit symbol resolution are all possible. Pin compatible headers, binaries and platform ABI. |
| B. Native extension | An independently distributed component needs host discovery and registration | Host → versioned module entry point; module → negotiated host capabilities. Requires initialization, rollback, shutdown and compatibility tests. |
| C. External process | A build tool, importer or service needs independent deployment or fault isolation | Versioned messages over IPC or sockets. Specify framing, size bounds, timeouts, cancellation, restart and partial-result policy. Avoid per-frame round trips without latency evidence. |

Dynamic loading alone does not make A into B. Loading wgpu-native is A. A Rust plugin compiled with the host can use Rust contracts. A JS extension uses the script host. Neither requires exporting a C ABI. An internal C++ library may use a private C shim; its vendor API need not implement NES version negotiation.

In-process native code runs with the host's privileges. Capability tables constrain **supported operations**, not arbitrary native memory access. Load only trusted modules from approved locations; loading itself can execute code before negotiation. For untrusted input processors or extensions requiring containment, use an appropriately restricted process and validate its messages. A separate process alone is not a permissions policy.

## 6. Native boundary requirements

### 6.1 Contract and representation

For model B, publish one authoritative C header and a supported target matrix **before** claiming binary compatibility. Define the symbol name, visibility, platform C calling convention, architecture, pointer width, endianness, alignment and packing. Rust mirrors use `#[repr(C)]` and matching foreign function types. C++ exports use C linkage and catch exceptions internally. Model A follows the actual vendor/system calling convention, including callbacks; it must not assume every platform function uses the same convention.

Use fixed-width integers, explicit flag bits and documented floating-point formats. A status is an `int32_t` with named constants, not a compiler-sized enum. Do not expose Rust references, slices, `String`, `Vec`, trait objects, C++ classes, STL containers, exceptions, bitfields or compiler-dependent booleans. Specify nullability, units, parameter direction, mutability and output state on failure. In-memory ABI layouts are not serialization formats.

### 6.2 Negotiation — illustrative, not a frozen header

The bootstrap must be callable **before** interpreting a version-dependent table. For example, a host can select an ABI-specific query symbol and request an exact API revision:

~~~c
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

typedef int32_t NesStatus;  /* 0 = success, nonzero = failure */
typedef struct NesHostApi NesHostApi;
typedef struct NesInstance NesInstance;

typedef struct NesExtensionApi {
    uint32_t struct_size;
    uint32_t abi_version;
    uint32_t api_version;
    uint32_t flags;
    NesStatus (*initialize)(const NesHostApi *host, NesInstance **out_instance);
    NesStatus (*shutdown)(NesInstance *instance);
} NesExtensionApi;

NesStatus nes_extension_query_v1(uint32_t requested_api,
                                 const NesExtensionApi **out_api);
#ifdef __cplusplus
}
#endif
~~~

1. Verify the target and resolve the agreed symbol. Here `_v1` fixes the bootstrap ABI, including its calling convention and fixed header prefix. A missing symbol or incompatible ABI fails **before initialization**. Never call an unknown signature to discover its version.
2. Query without registering callbacks or creating an instance. The caller passes a non-null output slot initialized to null. Failure leaves it null. Success returns a non-null, immutable, correctly aligned, module-owned table valid until unload. The caller never frees it.
3. Read `struct_size` in bytes first. Require the guaranteed prefix, then matching ABI, exact requested API, supported required features and all required non-null functions. A host may retry only a revision it actually implements. Validate host tables symmetrically before use. A higher version number is not evidence of compatibility.
4. Read a field only if its full extent fits the declared size. Within a compatible revision, append optional fields only; preserve offsets, meaning and defaults. Define feature bits and reserved bits explicitly. Ignore unknown optional tails, reject unknown requirements, and use a documented fallback for missing optional functions. Changes to binary layout or calling convention require a new ABI; semantic breaks require a new API. Some changes require both.
5. Initialize only after validation. The host table is borrowed through completed shutdown. Success yields one non-null module-owned instance per activation; failure leaves no instance, registrations, tasks or retained borrows. The creating module destroys the instance on successful shutdown. Do not retry destruction or unload on ambiguous failure; follow §8.1.

The example deliberately omits the host capability definitions, target export macros and numeric assignments other than success. These, plus a version matrix and independently compiled fixtures, are release prerequisites, not implied by document version 0.2.

### 6.3 Handles, memory and callbacks

- The creating allocator owns destruction. Pair every transferred allocation with its designated release function and allocator context. Never free across unrelated heaps or CRTs. Prefer caller-allocated output buffers for repeated queries.
- A native opaque pointer is a borrowed or owned implementation token, not a validated public ID. For externally supplied references use a checked registry scoped by context, kind, slot and generation (or equivalent). Reject wrong-context, stale, double-release and wrong-kind requests before accessing an object. Retire exhausted generations rather than aliasing live identities. Never promise to validate arbitrary foreign addresses.
- Default borrows end at return. Document exceptions such as the host table. For pointer/count pairs specify element type, alignment, count units, maximum, aliasing and capacity. Permit null for a zero count only where specified. Check size arithmetic and bounds before forming a slice. Define text encoding (normally UTF-8), byte length and embedded-NUL policy.
- For asynchronous use, copy, transfer ownership or retain via an explicit release protocol. Define completion, cancellation, synchronization and which thread may release. A callback registration records its user data, calling thread, reentrancy rules and unregister/drain operation. A callback cannot outlive its data or module. Avoid calling foreign code while holding locks required on reentry.

### 6.4 Failures

Map recoverable failures to named statuses such as invalid argument, stale handle, unsupported version, insufficient capacity, busy, allocation failure where recoverable, and internal error. Unknown nonzero codes are failures. Define output validity, diagnostic lifetime, retryability and whether the context remains usable. Invalid input must not trigger an assertion in an exported entry point.

Contain C++ exceptions and unwinding Rust panics **inside each entry point and callback**. A caught panic does not prove state consistency: roll back or disable the affected instance. Do not use process exit as a normal error path. Rust panic catching cannot recover from abort builds, fatal allocator failures, memory corruption or a crashing library. If the host must survive such faults, model B is insufficient.

## 7. Performance and data transfer

Prefer one world step and bulk result reads over one foreign call per object. Keep frequently reused scratch buffers on the appropriate side. A batch contract specifies snapshot identity, element layout, order, capacity, count written and overflow behavior. For example, a caller may request transforms for a completed step into a contiguous array of NES body IDs, positions and rotations. If space is insufficient, report the required count without consuming the snapshot; retry the read, **not the simulation**. An event queue must not silently lose contacts on a short read.

Choose copies, bounded borrows, owned buffers or synchronized shared storage according to measured cost and lifetime. Zero-copy is optional. Benchmark equal workloads and build settings, recording platform and versions, object counts, crossings, bytes copied, allocations, synchronization stalls, native work and end-to-end frame time. Compare a native baseline and an adapter path; do not attribute the entire difference to the call instruction. Report tail latency as well as typical cost for frame-critical work.

## 8. Runtime, plugins and scheduling

### 8.1 Proposed lifecycle

A compiled-in plugin registers systems, resources, events or lifecycle hooks through a scoped registrar. It is not synonymous with a JS extension or a dynamically loaded library. A native extension receives only negotiated host operations, not a mutable engine pointer. Registration must declare required capabilities, dependencies, phase, ordering constraints, thread affinity and ownership of registrations.

1. **Plan:** validate configuration, missing dependencies, duplicate identities and cycles before activation. Use a stable tie-breaker for independent systems.
2. **Start:** initialize core, services, scene and optional editor in dependency order. Publish registrations only after their owner succeeds. On failure, the failing component cleans partial state; unwind successfully started components in reverse dependency order.
3. **Run:** read snapshots and queue mutations where direct access would violate scheduling or borrowing rules. Define a commit point and deterministic conflict order. Do not let extensions drive an independent scene clock.
4. **Quiesce:** stop new work, revoke dispatch, unregister callbacks, cancel or finish tasks, join workers and drain in-flight calls. Release outstanding buffers and resources while their destructors and required services are still available.
5. **Shut down:** destroy each successfully initialized instance once, then invalidate its handles and tables. Tear down dependents before providers. Unload a module only after its last instance, task, callback, thread-local destructor and code/data reference are gone. If drainage or shutdown cannot be proven, disable further dispatch, keep the module and required state resident, report failure and require restart as needed. Hot unload is optional.

A scene change may destroy scene-owned objects without destroying an engine-wide service. The service must discard obsolete mappings and reject late results from the old scene. Reload creates a new generation; it does not revive old handles.

### 8.2 Frame semantics — baseline

The [runtime](nes-runtime/src/lib.rs) already has a simulation clock. Windowed, offscreen and `step_headless` paths share `simulate`. The lower-level [`tick_headless`](nes-runtime/src/headless.rs) is a separate raw single-step operation, not an alias for a complete host frame.

| Event | Existing behavior to preserve |
| --- | --- |
| Host frame through `simulate` | Emit the built-in `tick` signal once, even when the accumulator produces zero steps. Do not emit it again per subsystem. |
| No fixed step configured | One scene step using the frame delta. |
| `set_fixed_step` configured | Carry fractional time; execute 0–5 steps per frame. Drop excess whole steps and count them in `steps_dropped`. Setting the step resets the remainder. |
| Each simulation step | Run the tree tick, apply queued extension hat writes and consume audio/video commands. |
| Presented frame | After simulation, advance video and update UI before extraction and command consumption. Headless simulation does not require presentation. |

The [headless regression suite](nes-runtime/tests/criterion_headless.rs) pins the distinction. This baseline is not a promise that all future configurations must use a five-step limit; changing observable timing requires an explicit contract revision.

### 8.3 Proposed scheduling extension

Organize work around the existing clock rather than replacing it:

~~~text
Host frame: input snapshot → frame signal → simulation steps → post-update
            → [render extraction → render] → cleanup
Physics within each step: prepare commands → step worlds → synchronize results and events
~~~

The last line describes **physics work within a step**, not a replacement for the tree tick. Before wiring it in, specify its order relative to scene mutation, script callbacks, extension writes, animation and transform propagation. Preserve existing script cadence. Do not run gameplay twice by adding a second variable-rate update. Any new frame-only system must opt into frame cadence explicitly.

A fixed-rate physics configuration must use an explicit fixed-step policy. If the host has not configured it, require configuration or reject activation; do not silently change existing scenes. A zero-step frame does not advance physics. A catch-up frame synchronizes each completed step before the next one. Define pause, time scale, input-edge consumption, dropped steps and event visibility in tests. Presentation interpolation must not overwrite authoritative state. Parallel execution requires declared read/write sets, barriers and a reproducible commit order.

## 9. Rendering

The existing 2D split remains authoritative. Scene semantics are translated by `nes-render-extract` into the `nes-render-api` contract. The backend consumes commands and owns GPU details. Resource keys cross the extraction boundary through `RenderKeySource`, not a direct asset dependency. Neither vendor handles nor backend-specific passes belong in scene documents.

A future 3D path must define its own extraction and command semantics before sharing backend services. Do not add 3D-only fields to the frozen 2D contract for convenience. Share pass orchestration, resources or synchronization only where the invariants actually match. A renderer never owns the scene graph.

## 10. Physics

2D and 3D are different semantic domains. Candidate contracts such as `PhysicsWorld2D` and `PhysicsWorld3D` may share lifecycle, scheduling, diagnostics and event conventions. They need not share vectors, rotations, constraints or a universal world trait. A future `nes-physics-api` is justified only by real contracts. Box2D and Box3D are candidates for separate evaluations, not selected dependencies or a claim of equal maturity.

| NES responsibility | Backend responsibility |
| --- | --- |
| Body/shape identity, units, coordinate conventions, materials, filtering, event meaning, lifetime, synchronization and serialization | Broadphase, collision detection, constraint solving, numerical integration and internal simulation storage |

Before enabling a world, define which side writes each transform at each phase. For example, a kinematic target can flow from scene to world before stepping; a dynamic pose flows back after stepping. Teleportation, reparenting, nonuniform scale and destruction require explicit policies. Never feed a presentation-only pose back into the solver.

Translate contacts to NES identities while mappings are valid. Specify pair ordering, begin/end behavior on removal, event timestamps or step numbers, and when handlers may enqueue changes. Reject stale results after world teardown. Tests must state the scope of determinism (backend version, target, build and settings); fixed timesteps alone do not guarantee cross-platform or cross-backend bitwise equality.

## 11. Resources and assets

NES owns resource identity, validation, publication, dependencies and invalidation. Importers and optimizers provide data, not the project schema. A possible **data flow**, not a Cargo graph:

~~~text
GLB / FBX / OBJ → importer adapter → validated NES mesh and material data
                → optional optimization adapter → validated NES resource → GPU registration
~~~

Assimp, meshoptimizer, Manifold and media libraries such as libVLC are examples for evaluation. A future `MeshResource` or `MaterialResource` must have a NES definition independent of those libraries. Validate counts, index ranges, attribute correspondence, units, bounds and resource budgets. Convert or explicitly retain borrowed data before releasing the importer. Publish only complete results for the current asset generation; on failure discard partial output and follow the registry's reload policy. Backend caches are rebuildable, not the only copy of project data.

## 12. Dependency policy

The composition root may know concrete adapters to construct them. Core semantics, scene and public protocols must not depend on those adapters, directly or through re-exports, generated types, feature flags or build scripts. An adapter consumes the NES contract it implements. For example, a proposed importer may depend on the crate defining the NES mesh data; `nes-scene` must not depend on Assimp. Event/data flow in the opposite direction is not a reverse build dependency.

- Preserve G1–G15, including the zero-dependency contracts, extraction isolation, the wgpu backend's no-build-script rule, and the runtime's direct path allowlist. Do not introduce a registry package just to hide a native dependency behind a new name.
- Before adding a crate or new edge, document why an existing boundary cannot serve, which target builds it, and who owns its tests and licensing. Review and extend the guard's crate coverage, positive allowlist and reverse-dependency checks in the same change. Include a negative case demonstrating that the forbidden edge fails.
- Cargo metadata cannot see every dynamically loaded binary, linked system library or external tool. Review these separately. A successful guard run is not proof of ABI safety or license compliance.

## 13. Licensing and distribution

Review each external dependency before integration and again when versions, features, linking or distribution change. Maintain an inventory covering transitive libraries, bundled native binaries, separately loaded components, build tools and modifications. Record at least:

| Inventory field | Required evidence |
| --- | --- |
| Identity | Library, language, exact version or revision, origin, enabled features, target and responsible adapter |
| Legal basis | License expression and selected option, license text, copyright, notices, patches and modification status |
| Delivery | Build-only, system-provided or shipped; static, dynamic or service; source/binary distribution and commercial constraints |
| Obligations | Compatibility review, attribution, source or relinking obligations where applicable, artifact locations and reviewer |

Dynamic linking does not by itself remove obligations. The repository [license](LICENSE) is Apache-2.0; engine manifests such as [nes-asset](nes-asset/Cargo.toml) declare `MIT OR Apache-2.0`. This document does not relicense any crate, settle package metadata discrepancies or grant rights to vendor binaries or game assets. Verify actual license texts and notices before distribution.

## 14. Testing and acceptance

Each integration must identify applicable checks, supported targets, fixtures and expected failure behavior. Record any non-applicable check with a reason. The following are acceptance criteria, **not** a claim that all suites already exist.

| Area | Evidence required |
| --- | --- |
| Layout and calls | Compare size, alignment, field offsets, widths and callback conventions against the authoritative header on each supported target. Exercise calls in both directions with separately compiled fixtures, not just two copies of the same Rust definitions. |
| Negotiation | Test a compatible prefix with extra tail, a short table, missing symbol, null required entry, unknown required feature, mismatched ABI and unsupported API. Rejected modules must not initialize. |
| Ownership and lifecycle | Test partial startup, rollback, repeated create/destroy, stale and wrong-world IDs, buffer release, late callbacks, scene replacement, cancellation and refused unload with outstanding work. Verify resources are released exactly once. |
| Error paths | Exercise recoverable errors and boundary translation, including callback failures. Run intentional fatal-fault tests only in a disposable process. |
| Scheduling | Compare headless and rendered simulation traces under identical inputs. Include zero-step, catch-up, clamp, pause, time scale, command and contact ordering. Check no duplicate signal or write delivery. |
| Differential behavior | Compare declared invariants with reference fixtures. Use tolerances for poses and contact geometry; check event semantics separately. For meshes, allow legitimate reordering while verifying topology, attributes and valid indices. |
| Performance | Compare representative workloads against a recorded baseline and an agreed budget using §7. Include failure and overflow paths where they affect frame latency. |
| Packaging | Test supported deployments with the correct binary, missing or incompatible dependencies and optional features disabled. Verify inventory and notices against shipped artifacts. |

Current baseline checks, run from the repository root. The second command targets the current Windows runtime build:

~~~sh
python3 check_dependency_direction.py
cargo test --locked --manifest-path nes-runtime/Cargo.toml --test criterion_headless
~~~

These check dependency direction and runtime behavior, not the proposed native extension ABI.

**Platform limitation at this baseline:** headless operation avoids opening a window, but is not build-independent of the window backend. On Linux the test cannot compile: [runtime assembly](nes-runtime/src/lib.rs) and [headless input](nes-runtime/src/headless.rs) use `nes_render_wgpu::window`, which the [backend](nes-render-wgpu/src/lib.rs) exports only on Windows. [Surface creation](nes-render-wgpu/src/gpu.rs) also differs (`new` vs `new_x11`). Require a target-specific build and test before claiming support; the dependency guard cannot establish it.

## 15. Architectural references

Piston illustrates backend modularity; Godot's GDExtension illustrates extension lifecycle and negotiation; Bevy illustrates plugin registration and scheduling; Goud Engine illustrates cross-language handles and SDKs. These are design references, not normative specifications, source-code imports or mandatory dependencies. Evaluate each idea against NES contracts.

## 16. Implementation roadmap and exit criteria

Phases are incremental review points, not a commitment to ship every candidate. Internal library integration need not wait for a dynamic extension loader.

| Phase | Scope | Exit evidence |
| --- | --- | --- |
| 0. Architecture review | Record existing boundaries, verify ARC-0001 and reconcile guards, timing and licensing assumptions. | Reviewed dependency map, native inventory and explicit disposition of conflicts. Proposal acceptance is a separate decision. |
| 1. Native foundation | Prove ownership, error translation, handle validation, target layouts and version rules with a small fixture. | Paired host/library tests including rejection and cleanup; no production loader required. |
| 2. Physics pilot | Define the minimum 2D semantics, evaluate Box2D, use existing fixed steps, batch transforms and translate events. Evaluate 3D and Box3D separately. | Headless fixtures, synchronization and removal tests, performance and license review. No 3D prerequisite for 2D. |
| 3. Runtime plugins | Add registration, initialization ordering and scheduling dependencies where needed. | Demonstrate rollback, reverse shutdown and equivalent existing frame traces with no new plugins. |
| 4. SDK | Publish a reviewed C surface, C++ shim rules and JS capability mappings. Generate bindings only from authoritative definitions where practical. | Independent client builds and compatibility fixtures for declared targets. |
| 5. Dynamic extensions | If independent distribution warrants it, add trusted discovery, loading, negotiation and instance management. | Version matrix, failure recovery and verified unload or explicit resident-only policy. |
| 6. Advanced runtime | Evaluate parallel scheduling, multiple contexts, optional services, editor separation and process isolation. | Separate decisions supported by workload measurements, ownership analysis and regression tests. |

## 17. Non-goals

- Replacing Rust as the primary implementation language, the scene tree with ECS, or the existing 2D renderer with a third-party scene model.
- Turning every library into a plugin, requiring every language to share a memory layout, or creating a universal abstraction over unrelated domains.
- Guaranteeing replacement without adapter changes, numerical identity across solvers, safe in-process execution of untrusted code or mandatory hot unload.
- Weakening existing dependency, safety, licensing or performance requirements to increase the number of supported languages.

## 18. Final architectural principle

**NES owns the architecture. Languages and libraries are implementation choices.** A proposed integration is ready when its owner can explain what NES guarantees, how the implementation can be replaced, and what happens to every object and pending operation when it fails or stops.
