# NativeMetal · Adreno 830

![GPU](https://img.shields.io/badge/GPU-Adreno%20830%20(0x44050001)-0EA5E9?style=flat-square)
![SoC](https://img.shields.io/badge/SoC-SM8750-E11D48?style=flat-square)
![iOS](https://img.shields.io/badge/iOS-26.6.2%20(23G90)-111827?style=flat-square)
![GMEM](https://img.shields.io/badge/GMEM-12%20MiB%20%7C%20UBWC4-4F46E5?style=flat-square)
![Upstream](https://img.shields.io/badge/Upstream-UniXNU%2FNativeMetal%20%2B%20Mesa-16A34A?style=flat-square)

Companion GPU repo for [chashaochang/nx789j-hackios](https://github.com/chashaochang/nx789j-hackios), holding the Metal V2 patches, Mesa IR3 changes, and Linux `arm64e` cross-build scripts for RedMagic 10 Pro (`NX789J` / SM8750 / Adreno 830) on iOS 26.6.2.

[中文](README.md) · [Recent Updates](#recent-updates) · [Screenshots](#screenshots) · [Changes From Upstream](#changes-from-upstream) · [Benchmarks](#benchmarks) · [Changelog](CHANGELOG.md) · [Layout](#repository-layout) · [Verification](#verification--cross-build) · [Upstream & Credits](#upstream--credits) · [AI Guide](AI_GUIDE.md) · [Notice](NOTICE.md)

Built on [UniXNU/NativeMetal](https://github.com/UniXNU/NativeMetal) (`9ab2d5a`) and [Mesa Freedreno / IR3](https://gitlab.freedesktop.org/mesa/mesa) (`85fda3b`). `NativeMetal V2` emits native hardware commands via `Metal -> AIR -> NIR/IR3 -> Adreno PM4` directly, with no Vulkan or Turnip runtime. Tested on a 256 GB / 12 GiB RedMagic 10 Pro (third-party Android 17 HyperOS port in Slot B, not stock RedMagic OS). Includes patches for 49 NativeMetal files, 22 Mesa diffs, 3 LLVM IR shaders, Linux cross-build scripts, and an offline verification runner. No Apple SDK, Mesa static libs, Rust toolchain, prebuilt driver, or `ldid` is included.

## Recent Updates

- **2026-12-29 (Wave 8 `061ff44` — live-verified on device)**: Ported upstream PR `#152` (bounded in-process `NMV2AirMemCache` IR3 LRU cache: 512 entries / 16 MiB for strict sandboxed processes) and PR `#149` (`metal-plan` `O(1)` pass hoist first-slot table, narrow Clean-state cache maintenance, and schema `visibility_flags::NO_CPU_MAP = 1 << 7`). `metal-plan` `56/56` PASS; live device `16,279,088 B` (`cksum 3365659286 16279088`, shared inode `6166953`) passed Stage-3 `Test1..Test6`, `FAULTS_AFTER=0 (delta=0)`, `ZERO_IPS`.
- **2026-12-28 (Wave 7A/7B/7C `0199bfb` — live-verified on device)**: Wave 7A (`2a6c77c`, PR `#137`) adds unified Seatbelt `air-v3` shader cache and persistent `pso-v1` Render PSO cache (`NativeMetalPsoCache.hpp` + `test_air_cache.cpp`). Wave 7B (`4b5590b`, PR `#137`) ports Camera/AIR upgrades (LUT budget, float atomics, `imageblock`, `shuffle_and_fill`, `block_read`). Wave 7C (`0199bfb`, PR `#145` part 1) protects live externally held UBWC4 companion publishers from `1.5 s` TTL / memory-pressure / LRU eviction, raises non-WindowServer idle budget to `256 MiB`, and clamps expiry scan deadlines. Live-verified on device via Stage-3 `Test1..Test6`, `FAULTS_AFTER=0`, 0 crashes.
- **2026-12-25 (Waves 5–6 `4a61012` — live-verified on device)**: Wave 5 (`faf0ca6`, PR `#124/#126` net diff) skips no-op `pre_hoist_nir`/`try_mid_budget`/`pre_global_ir3_nir` retry clones in `air-to-nir`. Wave 6 (`4a61012`) emits Gen8 A8XX descriptors directly in `descriptors_a740.cpp`, caches Gen8 `VPC_ATTR_BUF` state in `ib_writer.cpp`, fixes the YCbCr CPU fallback drain race in `NativeAdrenoMetalV2.mm`, adds 4 default-OFF Tier-B A/B env toggles (`NM_A830_TILED_MIPS`, `NM_A830_SMART_VSC_GMEM`, `NM_A830_STORAGE_UBWC`, `NM_A830_SMALL_CS_TILE63`), and includes `test_a830_wave6_opt_host.cpp` (2,149 bit-exact cases). Waves 4–6 (`4a61012`) are now **live-verified on device** (`pre_flt=0 iocoher=1 sp=0 storm=0`, Battery & Camera UI verified, 0 crashes).
- **2026-12-25 (Wave 4 `bad4c04` — now included & live-verified in `4a61012`)**: Ported upstream PR `#128` (per-euid `/var/tmp` shader cache & `com.apple.metalfe` naming on iOS), `#121` Parts 2–3 (`opt_loop_strength_reduction` scalar lane-0 products & `mark_nonuniform_bindless_accesses` `nir_progress`), and `#122` (infeasible compute barrier residency check without `exit(1)` plus dispatch guard); cache revision bumped to `v40`.
- **2026-12-25 (Waves 1–3 `b0e5dfa` — live-verified)**: Ported PR `#114/#115/#96/#95/#100/#84/#92/#97/#108/#78` — unlocked parallel compile, single-flight coalescing, `lto = "fat"`, `batch_builder` L1, nil-MRT drop, compute SIMD32, and IR3 opts (*Honor of Kings* drain dropped from ~`10%` to ~`7%` per 10+ min).
- **2026-12-24 (Docs & licensing cleanup)**: Added showcase captures, badges, complete upstream baselines and license texts (`MIT` / `Arcturus.MIT` / `Mesa-notices.txt`), and clarified the direct `Metal -> AIR -> NIR/IR3 -> PM4` architecture.
- **2026-12-23 (Initial public release + Linux cross-build scripts)**: Exported Adreno 830 overlays relative to `UniXNU/NativeMetal` `9ab2d5a` (48 files) and `Mesa` `85fda3b` (22 files), 3 LLVM IR shaders, `tests/check_gpu.py`, and Linux `arm64e` cross-build tools.

Full technical log: [`CHANGELOG.md`](CHANGELOG.md).

## Screenshots

4 captures reused from the main repo (~259 KB total) showing overlay compositing, 120 FPS gameplay, and landscape/portrait Control Center:

<table>
  <tr>
    <td align="center" width="50%"><img src="docs/assets/showcase/08_gamespace_hud.jpg" width="420" alt="Game Space HUD"/><br/><sub>Dual-wing Game Space overlay</sub></td>
    <td align="center" width="50%"><img src="docs/assets/showcase/09_gaming_120fps.jpg" width="420" alt="120 FPS gameplay"/><br/><sub>120 FPS gameplay (<code>FPS 120 / 10ms</code>)</sub></td>
  </tr>
  <tr>
    <td align="center" width="50%"><img src="docs/assets/showcase/18_cc_landscape.jpg" width="420" alt="Landscape CC"/><br/><sub>Landscape CC (<code>rot=3</code> bleed fixed)</sub></td>
    <td align="center" width="50%"><img src="docs/assets/showcase/03_control_center.jpg" width="210" alt="Portrait CC"/><br/><sub>Portrait CC (Liquid Glass blur)</sub></td>
  </tr>
</table>

## Changes From Upstream

93 commits from `UniXNU/NativeMetal` `9ab2d5afa41a32601cbdb9a6d870a22409c403e9` to `061ff44` (details in [`CHANGELOG.md`](CHANGELOG.md)):

- **Inherited Gen8 / A810 base (40 commits, `a3918f1..a238115`)**: `asteroids-a810` bring-up, `air-to-nir` lowering, queue priority plumbing, and `MTLBinaryArchive`.
- **Adreno 830 changes (53 commits, `c9dc6a2..061ff44`)**:
  - Enabled Adreno 830 (`0x44050001`) with 12 MiB GMEM, multi-CCU PM4/GMEM layout, `RedwoodGPU` transport, ASTC / `TILE6_3` D/S / arg encoder / YCbCr fixes, and dedicated `wait_fence` connections.
  - Added `CACHED_COHERENT`, `SYSMEM` generic clears, coalesced G1/G2/G3 single-WFI barriers, hardware LRZ, Gen8 HW-VSC / AppEx, UBWC4, `XR10` formats, and 7-bit `branchstack=127` (Liquid Glass).
  - Fixed rotated `IOSurface` (`rot=3`) shader reads binding the logical buffer; added bi-planar `420v`/`420f`/`x420`/`xf20` compute YCbCr and `16x17` LDS transpose; forced attachment `STORE` on mid-pass compute splits (fixes Photos video badge white blocks).
  - Merged upstream `PR #71–#75`, cherry-picked `PR #80/#81/#84/#87/#88`, and ported six upstream/A830 waves (**Wave 1 `57963b1`**: `#114/#115/#96/#95` unlocked parallel compile, single-flight coalescing, no `F_FULLFSYNC`, Rust `lto = "fat"`, skip single-sample MSAA pre-clear; **Wave 2 `dddb726`**: `#100/#84/#92/#97` 256-slot `batch_builder` L1 cache, inlined `ib_writer`, nil-MRT drop, zero-clear removal per draw; **Wave 3 `b0e5dfa`**: `#108/#78/#84` virtual 32-lane compute SIMD-group & physical wave width fix, IR3 `idiv_const`/LSR/4x unroll/`imul24`/SFU sink/zero-spill rollback, `2500`-instr oversized shader guard, cache revision `v116`/`v39`; **Wave 4 `bad4c04`**: `#121` Parts 2–3, `#122`, `#128` per-euid iOS cache isolation and barrier residency check without `exit(1)`, cache revision `v40`; **Wave 5 `faf0ca6`**: `#124/#126` net diff skipping no-op retry clones; **Wave 6 `4a61012` [live-verified]**: direct Gen8 A8XX descriptors, Gen8 `VPC_ATTR_BUF` cache, YCbCr CPU fallback drain race fix, 4 default-OFF Tier-B A/B toggles, and `test_a830_wave6_opt_host.cpp`; **Wave 7A/7B/7C `0199bfb` [live-verified]**: PR `#137` unified Seatbelt `air-v3` + `pso-v1` Render PSO cache, Camera/AIR upgrades, PR `#145` live UBWC4 companion publisher protection and 256 MiB non-WindowServer idle budget).
- **Mesa overlay (22 files)**: on `85fda3b36405bcaea8bffc64aa4f2651dc90770d`, covering A830 device info, IR3 `preamble`/`waves32`/`ldga`/scheduler/RA/merge-regs, and `meson.build` — see [`patches/Mesa.patch`](patches/Mesa.patch).
- **Shaders**: [`rotate_surface.ll`](patches/shaders/rotate_surface.ll), [`ycbcr8_to_rgba8.ll`](patches/shaders/ycbcr8_to_rgba8.ll), [`ycbcr10_to_rgba16f.ll`](patches/shaders/ycbcr10_to_rgba16f.ll), and [`build_headers.py`](patches/shaders/build_headers.py) regenerating 2 headers.
- **Linux `arm64e` scripts**: under [`tools/`](tools/), including the Mesa cross template, `gen_syslibroot_stubs.py`, `arm64e-apple-ios-pauth.json`, and `build_gpu_clean.sh`.

## Benchmarks

| Case | Before | After | Change |
| --- | --- | --- | --- |
| P0-2 Lock-screen swipe | Avg `1785–2016 us`, peak `5607–6209 us`, late `17.9%` | Avg `778–844 us` (`-58%`), peak `2491 us` (`-60%`), late `4.1%–6.2%` | Ring-1 GMEM tile cap `262144 px` |
| P0-3 Step 1 App Switcher | `newTexIOS 1087.6 us/f`, `88.4 fps`, late `17.4%–18.0%` | `97.1 us/f` (`-91.1%`), `110.2 fps`, late `5.6%` | Lock-free mapped `IOSurface` import + narrower LRU bypass |
| P0-3 Step 2 GMEM v2 | `6.53 ms` / `3.57 ms` (v1 regressed to `3.84 ms`) | `6.00 ms` / `3.32 ms` (0 false promotions / 66 passes) | `(1050 us, ttl=240, min_hits=2)` + draws/scissor gates |
| P2-8 Landscape CC | `sid=2` vs `rot=0` `mean_diff = 23.34` | `mean_diff = 0.46` | Bind physical view & lazy-flush on rotated shader reads |
| Lobby rotation power | `5.55–5.88 W`, SoC `71°C`, `122` dispatch/s | `4.33–4.62 W` (fan off), `54.2°C`, `60/s` | Drop redundant `isLoad:YES` + `16x17` LDS transpose |
| After Waves 1–3 (`b0e5dfa`) | *Honor of Kings* ~`10%` drain / 10+ min | ~`7%` drain / 10+ min (preliminary) | PR `#95/#96/#100/#108/#114/#115` + `#78/#84` IR3 opts |

`backboardd` async commit stays offscreen-only (`offscreenEnabled=true, extSurfaceEnabled=false`) until a `finishExternalUpdate` drain hook is added.

## Repository Layout

| Path | Purpose |
| --- | --- |
| [`Sources/objc/NativeAdrenoMetalV2/`](Sources/objc/NativeAdrenoMetalV2/) | Metal V2 frontend, async policy, YCbCr params, host tests |
| [`Sources/cpp/pm4-a740/`](Sources/cpp/pm4-a740/) | A8XX/A740 PM4, GMEM/UBWC4, descriptors, 2 Mesa register headers |
| [`Sources/cpp/air-to-nir/`](Sources/cpp/air-to-nir/) | AIR → NIR → IR3 compile & cache pipeline |
| [`Sources/rust/`](Sources/rust/) | `metal-plan` scheduler, `backend-xnu-adreno` transport, `native-metal-v2-ffi` |
| [`Sources/schema/`](Sources/schema/) · [`Sources/manifests/`](Sources/manifests/) | Resource contract & Mesa pin manifest |
| [`patches/`](patches/) | `NativeMetal.patch` (49 files), `Mesa.patch` (22 files), `inventory.json`, LLVM IR |
| [`tools/`](tools/) | Linux `arm64e` cross-build wrappers and `build_gpu_clean.sh` |
| [`tests/check_gpu.py`](tests/check_gpu.py) | Offline patch replay, SHA-256 checks & policy tests |
| [`LICENSES/`](LICENSES/) · [`NOTICE.md`](NOTICE.md) | `MIT`, `Arcturus.MIT`, `Mesa-notices.txt`, source notices |
| [`AI_GUIDE.md`](AI_GUIDE.md) · [`CHANGELOG.md`](CHANGELOG.md) | Troubleshooting guide & changelog |

## Verification & Cross-Build

On Linux (Python 3.11, Git, `llvm-as 17.0.6`, Clang++ with ASan/UBSan), point `NM` and `MESA` to local upstream repos containing the pinned commits:

```sh
python3 -B tests/check_gpu.py "$NM" "$MESA"
```

Expected output: `NativeMetal 49 files verified`, `Mesa 22 files verified`, `Shader headers verified`, `BB_ASYNC_POLICY_HOST_TESTS_OK`. See [`AI_GUIDE.md`](AI_GUIDE.md) for troubleshooting.

[`tools/build_gpu_clean.sh`](tools/build_gpu_clean.sh) and [`tools/build_a830_ios_bundle.sh`](tools/build_a830_ios_bundle.sh) expect you to supply Apple iPhoneOS SDK, Rust nightly + custom `arm64e` target, Mesa static libs, and `ldid`. Clean builds match the active local binary in size (`15,891,024 B`), symbols (3955 exports / 575 imports), and 9 dependencies (0 `PrivateFrameworks`), though build-dir strings still differ — deterministic hashing and live parity aren't verified yet.

## Upstream & Credits

Built on [UniXNU/NativeMetal](https://github.com/UniXNU/NativeMetal), [Mesa Freedreno / IR3](https://gitlab.freedesktop.org/mesa/mesa), [oosexgang/hakios-xnu-kernel](https://github.com/oosexgang/hakios-xnu-kernel) (Arcturus), and [GIT-LINCC/nx789j-hakios-ios26](https://github.com/GIT-LINCC/nx789j-hakios-ios26).

<details>
<summary>Show full upstream commits and license details</summary>

<br/>

| Project / Author | Baseline / Ref | Scope & License |
| --- | --- | --- |
| **[UniXNU/NativeMetal](https://github.com/UniXNU/NativeMetal)** (UniXNU contributors, `breezeczz`, `filipnavara`, et al.) | `9ab2d5afa41a32601cbdb9a6d870a22409c403e9` (incl. `PR #71–#75`, cherry-picked `#78/#80/#81/#84/#87/#88/#92/#95/#96/#97/#100/#108/#114/#115/#121/#122/#128`) | Metal V2, PM4/GMEM/UBWC4, AIR-to-NIR, Rust scheduler. Root [`LICENSE`](LICENSE) / [`patches/NativeMetal.LICENSE`](patches/NativeMetal.LICENSE) (`BSD-2-Clause-Patent`); `MetalSdk26Compat.h` & `build_ios_bundle.py` marked [`LICENSES/MIT`](LICENSES/MIT). |
| **[Mesa Freedreno / IR3](https://gitlab.freedesktop.org/mesa/mesa)** | `85fda3b36405bcaea8bffc64aa4f2651dc90770d` (tree `b72ff1eb2138026ed6aba524770899faabf7d7c8`) | [`patches/Mesa.patch`](patches/Mesa.patch) covers 22 files (21 `MIT`, `src/util/os_misc.c` retains VMware text), plus 2 A8xx XML register headers. See [`LICENSES/Mesa-notices.txt`](LICENSES/Mesa-notices.txt) and [`patches/Mesa-license.rst`](patches/Mesa-license.rst). |
| **[oosexgang/hakios-xnu-kernel](https://github.com/oosexgang/hakios-xnu-kernel)** (Arcturus / HakiOS authors) | Checked at `af2c28996adea7dabcc63fe323a8170e1e8b9dd3` (exact source revision pending confirmation) | Arcturus code in `air_to_nir.hpp`, `air_to_nir_cabi.h`, `ir3_pipeline.cpp`, `NativeAdrenoMetalV2.mm`; retains [`LICENSES/Arcturus.MIT`](LICENSES/Arcturus.MIT). |
| **[GIT-LINCC/nx789j-hakios-ios26](https://github.com/GIT-LINCC/nx789j-hakios-ios26)** (LINCC) | `v76` (`2399474bf91ca7bde0b535b628e609440dfd3cf6`) | Kernel `RedwoodGPU` UAPI, `MiniIOSurface`, device integration base. |
| **LLVM, Rust, `ldid`** | `llvm-as 17.0.6`, etc. | LLVM IR assembly, cross-compile & signing (user-supplied). |

Per-file provenance & SHA-256: [`SOURCES.json`](SOURCES.json) and [`NOTICE.md`](NOTICE.md).

</details>
