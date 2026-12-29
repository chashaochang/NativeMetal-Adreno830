# NativeMetal · Adreno 830

![GPU](https://img.shields.io/badge/GPU-Adreno%20830%20(0x44050001)-0EA5E9?style=flat-square)
![SoC](https://img.shields.io/badge/SoC-SM8750-E11D48?style=flat-square)
![iOS](https://img.shields.io/badge/iOS-26.6.2%20(23G90)-111827?style=flat-square)
![GMEM](https://img.shields.io/badge/GMEM-12%20MiB%20%7C%20UBWC4-4F46E5?style=flat-square)
![Upstream](https://img.shields.io/badge/Upstream-UniXNU%2FNativeMetal%20%2B%20Mesa-16A34A?style=flat-square)

[chashaochang/nx789j-hackios](https://github.com/chashaochang/nx789j-hackios) 的图形伴生仓，收录红魔 10 Pro（`NX789J` / SM8750 / Adreno 830）在 iOS 26.6.2 上的 Metal V2 补丁、Mesa IR3 改动和 Linux `arm64e` 交叉编译脚本。

[English](README_EN.md) · [更新说明](#更新说明) · [实机截图](#实机截图) · [相对上游改了什么](#相对上游改了什么) · [实测数据](#实测数据) · [更新日志](CHANGELOG.md) · [目录结构](#目录结构) · [离线验证](#离线验证和交叉构建) · [上游和致谢](#上游和致谢) · [AI 指南](AI_GUIDE.md) · [许可说明](NOTICE.md)

基于 [UniXNU/NativeMetal](https://github.com/UniXNU/NativeMetal)（`9ab2d5a`）和 [Mesa Freedreno / IR3](https://gitlab.freedesktop.org/mesa/mesa)（`85fda3b`）。`NativeMetal V2` 直接走 `Metal -> AIR -> NIR/IR3 -> Adreno PM4` 原生硬件命令提交，不经过 Vulkan 或 Turnip 运行时。测试机为 256 GB / 12 GiB 红魔 10 Pro（Slot B 为第三方 Android 17 HyperOS 底包，非红魔官方系统）。仓里包含 49 个 NativeMetal 改动文件的补丁、22 个 Mesa 文件差异、3 份 LLVM IR 着色器源、Linux 交叉构建工具和离线校验脚本；不包含 Apple SDK、Mesa 静态库、Rust 工具链、预编译驱动或 `ldid`。

## 更新说明

- **2026-12-29（Wave 8 `061ff44` — 已真机验证）**：合入上游 PR `#152`（进程内有界 `NMV2AirMemCache` IR3 LRU 缓存：512 条目 / 16 MiB，避免沙盒进程重复冷编译）与 PR `#149`（`metal-plan` `O(1)` pass hoist 首槽表、收窄 Clean 态缓存维护并同步 schema `visibility_flags::NO_CPU_MAP = 1 << 7`）。`metal-plan` `56/56` 通过，真机 `16,279,088 B`（`cksum 3365659286 16279088`、shared inode `6166953`）隔离门禁 `Test1..Test6` 全 `PASS`、`FAULTS_AFTER=0 (delta=0)`、`ZERO_IPS`。
- **2026-12-28（Wave 7A/7B/7C `0199bfb` — 已真机验证）**：Wave 7A（`2a6c77c`，PR `#137`）引入统一 Seatbelt `air-v3` 着色器缓存与持久化 `pso-v1` Render PSO 缓存（新增 `NativeMetalPsoCache.hpp` 与 `test_air_cache.cpp`）；Wave 7B（`4b5590b`，PR `#137`）合入 Camera/AIR 升级（LUT 预算、浮点原子、`imageblock`、`shuffle_and_fill`、`block_read`）；Wave 7C（`0199bfb`，PR `#145` 第一部分）保护外部持有中的 UBWC4 companion publisher 不被 `1.5 s` TTL / 内存压力 / LRU 提前驱逐，并将非 WindowServer 空闲预算提升至 `256 MiB`、钳位过期扫表 deadline 防止 0 ms 空转。已真机通过 Stage-3 `Test1..Test6`、`FAULTS_AFTER=0`、0 崩溃。
- **2026-12-25（Waves 5–6 `4a61012` — 已真机验证）**：Wave 5（`faf0ca6`，PR `#124/#126` 净差）在 `air-to-nir` 跳过无变化的 `pre_hoist_nir`/`try_mid_budget`/`pre_global_ir3_nir` 重试克隆；Wave 6（`4a61012`）在 `descriptors_a740.cpp` 编译期直出 Gen8 A8XX 描述符、在 `ib_writer.cpp` 补齐 Gen8 `VPC_ATTR_BUF` 状态缓存、在 `NativeAdrenoMetalV2.mm` 修复 YCbCr 回退 CPU 写回竞态、新增 4 项默认关闭的 Tier-B A/B 环境变量开关（`NM_A830_TILED_MIPS`、`NM_A830_SMART_VSC_GMEM`、`NM_A830_STORAGE_UBWC`、`NM_A830_SMALL_CS_TILE63`），并附 `test_a830_wave6_opt_host.cpp`（2,149 组逐比特一致）。Waves 4–6（`4a61012`）已**真机验证通过**（`pre_flt=0 iocoher=1 sp=0 storm=0`，电池页与相机界面正常，0 崩溃）。
- **2026-12-25（Wave 4 `bad4c04` — 已包含于 `4a61012` 并真机验证）**：合入上游 PR `#128`（iOS 按 euid 隔离 `/var/tmp` 着色器缓存与 `com.apple.metalfe` 命名）、`#121` Parts 2–3（IR3 循环强度削减标量通道 0 累乘、`mark_nonuniform_bindless_accesses` `nir_progress`）与 `#122`（计算 workgroup barrier 驻留可行性检查去 `exit(1)` 与派发保护），着色器缓存修订升至 `v40`。
- **2026-12-25（Waves 1–3 `b0e5dfa` — 已真机验证）**：合入 PR `#114/#115/#96/#95/#100/#84/#92/#97/#108/#78`，并发编译去上限、单飞合并、`lto = "fat"`、`batch_builder` L1、空颜色附件丢弃、计算 SIMD32 与 IR3 优化（《王者荣耀》10 多分钟掉电约 `10% -> 7%`）。
- **2026-12-24（文档与合规整理）**：补充实机渲染截图、徽章、完整上游基线和许可文件（`MIT` / `Arcturus.MIT` / `Mesa-notices.txt`），修正原生 `Metal -> AIR -> NIR/IR3 -> PM4` 架构说明。
- **2026-12-23（首次公开发布 + Linux 交叉构建脚本）**：导出相对 `UniXNU/NativeMetal` `9ab2d5a`（48 文件）和 `Mesa` `85fda3b`（22 文件）的 Adreno 830 补丁集、3 份 LLVM IR 着色器源、`tests/check_gpu.py` 和 Linux `arm64e` 构建工具。

完整技术记录见 [`CHANGELOG.md`](CHANGELOG.md)。

## 实机截图

下面 4 张是从主仓摘过来的真机截图（约 259 KB），用来看横竖屏控制中心、半透明悬浮层和 120 帧游戏的渲染结果：

<table>
  <tr>
    <td align="center" width="50%"><img src="docs/assets/showcase/08_gamespace_hud.jpg" width="420" alt="双翼游戏空间 HUD"/><br/><sub>双翼游戏空间悬浮条叠加</sub></td>
    <td align="center" width="50%"><img src="docs/assets/showcase/09_gaming_120fps.jpg" width="420" alt="120 帧游戏"/><br/><sub>120 帧游戏（<code>FPS 120 / 10ms</code>）</sub></td>
  </tr>
  <tr>
    <td align="center" width="50%"><img src="docs/assets/showcase/18_cc_landscape.jpg" width="420" alt="横屏控制中心"/><br/><sub>横屏控制中心（修 `rot=3` 串色）</sub></td>
    <td align="center" width="50%"><img src="docs/assets/showcase/03_control_center.jpg" width="210" alt="竖屏控制中心"/><br/><sub>竖屏控制中心（Liquid Glass 模糊）</sub></td>
  </tr>
</table>

## 相对上游改了什么

从 `UniXNU/NativeMetal` `9ab2d5afa41a32601cbdb9a6d870a22409c403e9` 到 `061ff44` 一共 93 个提交（详细记录在 [`CHANGELOG.md`](CHANGELOG.md)）：

- **继承上游 Gen8 / A810 基础（40 个提交，`a3918f1..a238115`）**：`asteroids-a810` 早期路径、`air-to-nir` lowering、队列优先级和 `MTLBinaryArchive`。
- **Adreno 830 改动（53 个提交，`c9dc6a2..061ff44`）**：
  - 打开 Adreno 830（`0x44050001`）和 12 MiB GMEM，适配多 CCU PM4/GMEM 布局与 `RedwoodGPU` 传输，修 ASTC、`TILE6_3` D/S、arg encoder、YCbCr 和独立 `wait_fence` 连接。
  - 加 `CACHED_COHERENT`、`SYSMEM` clear、合并 G1/G2/G3 单 WFI 屏障、硬件 LRZ、Gen8 HW-VSC / AppEx、UBWC4、`XR10` 格式和 7-bit `branchstack=127`（Liquid Glass 模糊）。
  - 修横屏 `rot=3` 旋转 `IOSurface` 错绑逻辑缓冲区问题；加双平面 `420v`/`420f`/`x420`/`xf20` Compute 转换和 `16x17` LDS 转置；渲染中切 compute 强制 `STORE` 附件，解决相册视频角标白块。
  - 合并上游 `PR #71–#75`，摘取 `PR #80/#81/#84/#87/#88` 通用修复，并完成六波上游与 A830 改动（**Wave 1 `57963b1`**：`#114/#115/#96/#95` 并发编译去上限、单飞合并、跳过 `F_FULLFSYNC`、Rust `lto = "fat"`、单采样跳过 MSAA 预清；**Wave 2 `dddb726`**：`#100/#84/#92/#97` `batch_builder` 256 槽缓存、`ib_writer` 内联、空颜色附件丢弃、逐 draw 免清零；**Wave 3 `b0e5dfa`**：`#108/#78/#84` 计算内核虚拟 32 通道 SIMD-group 与物理波宽修正、IR3 `idiv_const`/LSR/4x 展开/`imul24`/SFU 下沉/零溢出回滚、`2500` 指令超大着色器保护，着色器缓存升至 `v116`/`v39`；**Wave 4 `bad4c04`**：`#121` Parts 2–3、`#122`、`#128` iOS 缓存路径按 euid 隔离与 barrier 驻留检查去 `exit(1)`，缓存修订升至 `v40`；**Wave 5 `faf0ca6`**：`#124/#126` 净差跳过无变化重试克隆；**Wave 6 `4a61012` [已真机验证]**：Gen8 A8XX 描述符直出、`VPC_ATTR_BUF` 缓存、YCbCr CPU 回退竞态修复、4 项默认关 A/B 热开关及 `test_a830_wave6_opt_host.cpp`；**Wave 7A/7B/7C `0199bfb` [已真机验证]**：PR `#137` 统一 Seatbelt `air-v3` 与 `pso-v1` Render PSO 缓存、Camera/AIR 升级、PR `#145` UBWC4 companion publisher 保护与 256 MiB 非 WindowServer 空闲预算）。
- **Mesa 改动（22 个文件）**：基于 `85fda3b36405bcaea8bffc64aa4f2651dc90770d`，覆盖 A830 设备参数、IR3 `preamble`/`waves32`/`ldga`/调度/RA/合并寄存器和 `meson.build`，见 [`patches/Mesa.patch`](patches/Mesa.patch)。
- **着色器源**：[`rotate_surface.ll`](patches/shaders/rotate_surface.ll)、[`ycbcr8_to_rgba8.ll`](patches/shaders/ycbcr8_to_rgba8.ll)、[`ycbcr10_to_rgba16f.ll`](patches/shaders/ycbcr10_to_rgba16f.ll) 和 [`build_headers.py`](patches/shaders/build_headers.py)，可重生成 2 份头文件。
- **Linux `arm64e` 构建脚本**：放在 [`tools/`](tools/)，含 Mesa cross 模板、`gen_syslibroot_stubs.py`、`arm64e-apple-ios-pauth.json` 和 `build_gpu_clean.sh`。

## 实测数据

| 场景 | 改前 | 改后 | 改了什么 |
| --- | --- | --- | --- |
| P0-2 锁屏上滑 | GPU 抢占均值 `1785–2016 us`，峰值 `5607–6209 us`，迟到 swap `17.9%` | 均值 `778–844 us`（`-58%`），峰值 `2491 us`（`-60%`），迟到 `4.1%–6.2%` | Ring-1 GMEM 瓦片上限 `262144 px` |
| P0-3 Step 1 切最近任务 | `newTexIOS 1087.6 us/f`，`88.4 fps`，迟到 `17.4%–18.0%` | `97.1 us/f`（`-91.1%`），`110.2 fps`，迟到 `5.6%` | 已映射 `IOSurface` 免锁直读 + 收窄 LRU 绕过 |
| P0-3 Step 2 GMEM v2 | `6.53 ms` / `3.57 ms`（v1 回退 `3.84 ms`） | `6.00 ms` / `3.32 ms`（66 pass 零误晋升） | `(1050 us, ttl=240, min_hits=2)` + draws/scissor 门槛 |
| P2-8 横屏控制中心 | `sid=2` 相对 `rot=0` `mean_diff = 23.34` | `mean_diff = 0.46` | 采样旋转表面时绑物理视图并延迟刷回 |
| 游戏大厅旋转 | `5.55–5.88 W`，SoC `71°C`，`122` dispatch/s | `4.33–4.62 W`（风扇关），`54.2°C`，`60/s` | 去掉多余 `isLoad:YES` + `16x17` LDS 转置 |
| 三波上游性能优化后（`b0e5dfa`） | 王者荣耀 10 多分钟掉电约 `10%` | 10 多分钟掉电降至约 `7%`（待长时复测） | PR `#95/#96/#100/#108/#114/#115` + `#78/#84` IR3 优化 |

`backboardd` 异步提交目前只开离屏表面（`offscreenEnabled=true, extSurfaceEnabled=false`），外部表面等补齐 `finishExternalUpdate` drain 后再开。

## 目录结构

| 路径 | 用途 |
| --- | --- |
| [`Sources/objc/NativeAdrenoMetalV2/`](Sources/objc/NativeAdrenoMetalV2/) | Metal V2 前端、异步策略、YCbCr 参数和宿主测试 |
| [`Sources/cpp/pm4-a740/`](Sources/cpp/pm4-a740/) | A8XX/A740 PM4、GMEM/UBWC4、描述符和 2 个 Mesa 寄存器头 |
| [`Sources/cpp/air-to-nir/`](Sources/cpp/air-to-nir/) | AIR → NIR → IR3 编译与缓存 |
| [`Sources/rust/`](Sources/rust/) | `metal-plan` 调度、`backend-xnu-adreno` 传输、`native-metal-v2-ffi` |
| [`Sources/schema/`](Sources/schema/) · [`Sources/manifests/`](Sources/manifests/) | 资源契约和 Mesa 版本清单 |
| [`patches/`](patches/) | `NativeMetal.patch`（49 文件）、`Mesa.patch`（22 文件）、`inventory.json`、LLVM IR |
| [`tools/`](tools/) | Linux `arm64e` 交叉编译包装脚本和 `build_gpu_clean.sh` |
| [`tests/check_gpu.py`](tests/check_gpu.py) | 离线补丁重放、哈希校验和策略单测 |
| [`LICENSES/`](LICENSES/) · [`NOTICE.md`](NOTICE.md) | `MIT`、`Arcturus.MIT`、`Mesa-notices.txt` 和来源声明 |
| [`AI_GUIDE.md`](AI_GUIDE.md) · [`CHANGELOG.md`](CHANGELOG.md) | 排查指南和更新日志 |

## 离线验证和交叉构建

Linux 下准备 Python 3.11、Git、`llvm-as 17.0.6` 和带 ASan/UBSan 的 Clang++，把 `NM`、`MESA` 指到本地包含对应基线提交的上游仓库：

```sh
python3 -B tests/check_gpu.py "$NM" "$MESA"
```

正常会打印 `NativeMetal 49 files verified`、`Mesa 22 files verified`、`Shader headers verified` 和 `BB_ASYNC_POLICY_HOST_TESTS_OK`。报错怎么查见 [`AI_GUIDE.md`](AI_GUIDE.md)。

[`tools/build_gpu_clean.sh`](tools/build_gpu_clean.sh) 和 [`tools/build_a830_ios_bundle.sh`](tools/build_a830_ios_bundle.sh) 是参数化的 Linux 构建入口，需要自己准备 Apple iPhoneOS SDK、Rust nightly + 自定义 `arm64e` 目标、Mesa 静态库和 `ldid`。干净构建出来的二进制尺寸（`15,891,024 B`）、符号（3955 导出 / 575 导入）和 9 项依赖（无 `PrivateFrameworks`）与真机在用版一致，但里面还有随机构建目录字符串，确定性哈希和真机等价性还没验收。

## 上游和致谢

核心代码来自 [UniXNU/NativeMetal](https://github.com/UniXNU/NativeMetal)、[Mesa Freedreno / IR3](https://gitlab.freedesktop.org/mesa/mesa)、[oosexgang/hakios-xnu-kernel](https://github.com/oosexgang/hakios-xnu-kernel)（Arcturus）和 [GIT-LINCC/nx789j-hakios-ios26](https://github.com/GIT-LINCC/nx789j-hakios-ios26)。

<details>
<summary>展开查看完整上游出处、基线提交和许可文件</summary>

<br/>

| 项目 / 作者 | 基线提交 / 引用 | 对应范围和许可 |
| --- | --- | --- |
| **[UniXNU/NativeMetal](https://github.com/UniXNU/NativeMetal)**（UniXNU contributors、`breezeczz`、`filipnavara` 等） | `9ab2d5afa41a32601cbdb9a6d870a22409c403e9`（含 `PR #71–#75`，另摘取 `#78/#80/#81/#84/#87/#88/#92/#95/#96/#97/#100/#108/#114/#115/#121/#122/#128`） | Metal V2、PM4/GMEM/UBWC4、AIR-to-NIR、Rust 调度。根许可 [`LICENSE`](LICENSE) / [`patches/NativeMetal.LICENSE`](patches/NativeMetal.LICENSE)（`BSD-2-Clause-Patent`）；`MetalSdk26Compat.h` 和 `build_ios_bundle.py` 标 [`LICENSES/MIT`](LICENSES/MIT)。 |
| **[Mesa Freedreno / IR3](https://gitlab.freedesktop.org/mesa/mesa)** | `85fda3b36405bcaea8bffc64aa4f2651dc90770d`（tree `b72ff1eb2138026ed6aba524770899faabf7d7c8`） | [`patches/Mesa.patch`](patches/Mesa.patch) 改了 22 个文件（21 个 `MIT`，`src/util/os_misc.c` 保留 VMware 原文），另有 2 个 A8xx XML 寄存器头。见 [`LICENSES/Mesa-notices.txt`](LICENSES/Mesa-notices.txt) 和 [`patches/Mesa-license.rst`](patches/Mesa-license.rst)。 |
| **[oosexgang/hakios-xnu-kernel](https://github.com/oosexgang/hakios-xnu-kernel)**（Arcturus / HakiOS 作者） | 许可核对版本 `af2c28996adea7dabcc63fe323a8170e1e8b9dd3`（实际改编源版本待确认） | `air_to_nir.hpp`、`air_to_nir_cabi.h`、`ir3_pipeline.cpp`、`NativeAdrenoMetalV2.mm` 中的 Arcturus 改编部分，保留 [`LICENSES/Arcturus.MIT`](LICENSES/Arcturus.MIT)。 |
| **[GIT-LINCC/nx789j-hakios-ios26](https://github.com/GIT-LINCC/nx789j-hakios-ios26)**（LINCC） | `v76`（`2399474bf91ca7bde0b535b628e609440dfd3cf6`） | 内核态 `RedwoodGPU` UAPI、`MiniIOSurface` 和设备端集成基线。 |
| **LLVM、Rust、`ldid`** | `llvm-as 17.0.6` 等 | LLVM IR 汇编、交叉编译和签名（用户自备）。 |

逐文件来源和 SHA-256 见 [`SOURCES.json`](SOURCES.json)，版权汇总见 [`NOTICE.md`](NOTICE.md)。

</details>
