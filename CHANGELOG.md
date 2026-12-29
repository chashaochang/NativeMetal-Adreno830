# 更新日志（CHANGELOG）

> 本文件记录 **NativeMetal · Adreno 830** 伴生仓相比上游基线的阶段演进、正确性修复、性能优化、Mesa 改动与构建工具补充。
>
> - **NativeMetal 上游基线**：[`UniXNU/NativeMetal`](https://github.com/UniXNU/NativeMetal) `9ab2d5afa41a32601cbdb9a6d870a22409c403e9`（目标 `061ff44`，共 93 个提交，Waves 4–8 已真机验证）
> - **Mesa 上游基线**：[`Mesa` Freedreno / IR3](https://gitlab.freedesktop.org/mesa/mesa) `85fda3b36405bcaea8bffc64aa4f2651dc90770d`（22 个跟踪文件修改）
> - **配套主仓**：[`chashaochang/nx789j-hackios`](https://github.com/chashaochang/nx789j-hackios)（基于 `GIT-LINCC/nx789j-hakios-ios26` `v76`）

---

## 一、上游 Gen8 / A810 基础继承（40 个提交，`a3918f1..a238115`）

- 继承上游 `asteroids-a810` / Gen8 早期渲染路径：`SYSMEM` 回退、透明初始化、`air.[fast_]sincos` lowering、保守延迟槽与 scalar ALU / preamble 调试验证、队列 GPU 优先级透传、`MTLBinaryArchive` / `NMBA` 序列化及 `UniXNU` 启动日志计数器。
- 保留 2 个 Freedreno XML 生成头文件（`a8xx_descriptors.xml.h`、`a8xx_enums.xml.h`）及其原始版权说明。

## 二、Adreno 830 启用与多 CCU 带起（Stage 1B–4，`c9dc6a2..ab9aadb`）

- 启用 Adreno 830（`0x44050001`）芯片 ID 与 `12 MiB` GMEM 常量。
- 在 `air-to-nir` 解锁 A830 并适配多 CCU A8XX PM4/GMEM 布局。
- 打通 Stage 3 `RedwoodGPU` 用户态传输与 `NativeAdrenoMetalV2` 渲染启动；绑定 `kRedwoodSurface` 并修复非 manifest `cpu_tag` 缓存清理。
- Stage 4 单应用验证修复：ASTC、`TILE6_3` 深度/模板、`amp_id`、图形 VA 表、argument encoder 与 YCbCr 转换基础。

## 三、同步、UBWC4 与 iOS 26 Liquid Glass（Stage 5C–6，`bba49af..979124d`）

- **Stage 5C–5G**：支持 `CACHED_COHERENT`、`SUBMIT_MANIFEST_FLEX` 与 `backboardd` `RealtimeExecutor`；补齐 `ir3` A830 `preamble`/`waves32`/`ldga`、`FastSync`/`ubwc` quirk 与 `nm_perf_probe`；借鉴 Turnip 延迟 pass-end 同步思路、`SYSMEM` 通用 clear 与合并 G1/G2/G3 单 WFI 屏障。
- **Stage 6 Wave 2–3**：异步只读 shadow 回收、硬件 LRZ、MRT/动态脏域追踪、`96M` 池、只读深度模板快跳与选择性上游同步；修复非对称 `MUTABLEEN` 并恢复安全 A830 UBWC 白名单。
- **独立 fence 连接与 Apple3 / XR10**：将 `RedwoodGPU` fence 等待隔离至独立 `wait_connect`；允许 7-bit `branchstack` 至 `127`（修复 Apple3 Liquid Glass `fs_branchstack==64` 崩溃）；承载 GPU 持有 `XR10`（`550..577`）至 `RGBA16Float`；默认启用双平面 GPU YCbCr/XR10 路径并修复多平面 `IOSurface` root 复用。

## 四、上游 PR 合并与 Phase C（`b317b87..fb09a22`）

- 合并上游 `UniXNU/NativeMetal` `PR #71–#75`，同步 `wait_fence` 时钟至 `mach_continuous_time` 并修复 `RedwoodGPU` BO 泄漏。
- **A830 Phase C**：落地 `PC-0` Gen8 HW-VSC / AppEx 与 `PC-1..4b` WFI / 异步 / CB / UBO / UBWC4。
- 修复 A8XX B2T VA、`u8` buffer 描述符、计数器寄存器与 `PC-1` WAW/M2M 屏障（修复《金铲铲之战》等游戏文字异常）。
- 精选摘取上游 `PR #80/#81/#84/#87/#88` 共 8 个文件的 Gen 无关修复：open pass 提交保护、`ResourceLeaseSet::recent` `16 -> 64` 槽快速缓存、CoreImage HDR 超长函数名（`>255 B`）、`-[NMV2Texture gpuHandle]` Tier-2 bindless 槽位。

## 五、性能优化与渲染正确性修复（`7e4bca8..613e34c`）

- **P0-2 锁屏上滑抢占修复（`2d58dee`）**：`pm4-a740(a830)` Ring-1 GMEM 瓦片面积上限 `262144 px`（`<=12` 条带），GPU 抢占均值 **`-58%`**（`1785–2016 -> 778–844 us`），峰值 **`-60%`**（`5607–6209 -> 2491 us`），迟到 swap `17.9% -> 4.1%–6.2%`。
- **P0-3 Step 1 视频流应用 → 最近任务（`a93c846`）**：已映射 `IOSurface` 导入跳过冗余 `IOSurfaceLock` + 整块刷缓存，并将 `>=4 MiB` LRU 绕过收窄至 GPU 可写交换链。`newTexIOS` **`1087.6 -> 97.1 us/f`（`-91.1%`）**，`est_fps` **`88.4 -> 110.2 fps`**，迟到 swap **`17.4%–18.0% -> 5.6%`**。
- **P0-3 Step 2 自适应 GMEM 晋升 v2（`c5d981e`）**：采用 `(1050 us, ttl=240, min_hits=2)` 双命中迟滞与 draws/scissor 面积门槛（`BIG DUMP 1` `6.53 -> 6.00 ms`，`BIG DUMP 2` `3.57 -> 3.32 ms`，零误晋升）。
- **横屏控制中心与旋转表面（`7e4bca8`、`0c83352`、`61244bf`）**：增加横屏 Metal 目标 compute-rotated `IOSurface` twin；修复着色器采样 `rot=3` 旋转表面时错绑逻辑缓冲区（`mean_diff` **`23.34 -> 0.46`**）；消除冗余 `isLoad:YES` 并将 `rotate_surface` 升级为 `16x17` LDS 合并转置（配合主仓四档上限，游戏大厅功耗 `5.55–5.88 W -> 4.33–4.62 W`，SoC `71°C -> 54.2°C`）。
- **GPU Compute YCbCr 与白块修复（`a74f093`、`613e34c`）**：新增双平面 `420v`/`420f`/`x420`/`xf20` 计算着色器路径；渲染中切 compute 时强制 `STORE` 活跃颜色/深度/模板附件，消除相册视频角标白块；为全局 `/tmp/nm_prof_trigger` 增加按 `mtime` 单次触发防护。
- **`backboardd` 异步策略收紧（`b9fae6b`、`a99cc7f`）**：保留离屏异步提交（`offscreenEnabled=true, extSurfaceEnabled=false`），消除无 `finishExternalUpdate` drain 钩子时的 `SwapEnd` 闪屏竞态。

## 六、八波上游与 A830 性能优化及稳定修复（`57963b1..061ff44`）

- **Wave 1（`57963b1`，`PR #114/#115/#96` + Gen 无关 `#95`）**：`air_cache.cpp` 快速 `stat` 并跳过 iOS `F_FULLFSYNC`、Seatbelt 安全目录排序；`nm_air_shader_clone` + `_airInFlight` 单飞合并，移除 3 并发编译上限；`Cargo.toml` 开启 `lto = "fat"`；`metal-plan` 256 槽 `recent` 缓存、无锁 `dc cvac`、单采样跳过 MSAA 预清。
- **Wave 2（`dddb726`，`PR #100/#84/#92/#97`）**：`batch_builder.rs` 256 槽直接映射 L1 缓存与代际同步标记；`ib_writer.hpp` 热路径内联；`emitter.cpp` `pass_color_mask(rp)` 丢弃空颜色附件写入（防 SMMU 缺页/死机）；主设备无锁快缓存并消除逐 draw `NmV2DrawBundle` 栈清零。
- **Wave 3（`b0e5dfa`，`PR #108` + `PR #78/#84` `ir3_pipeline`）**：计算内核虚拟 32 通道 SIMD-group 与物理波宽（64/128）修复（避免 `maxTotalThreadsPerThreadgroup` 缩水 2–4 倍）；IR3 新增 `idiv_const(32)`、`ior->iadd`、循环强度削减、4x 部分展开、`imul24`、SFU 下沉、零溢出回滚、`lower_fs_deriv_to_shfl_xor` 与 `loop_iv_strength_reduce` 支配修复；对 `>2500` 指令超大非计算着色器跳过克隆双编译。修订号升至 `v116` / `v39`（`air_cache` 格式维持 `v22`）。
- **Wave 4（`bad4c04`，`PR #121/#122/#128` — 已随 `4a61012` 真机验证）**：合入 `PR #128`（iOS `com.apple.<progname>`、`com.apple.metalfe` 及按 euid 隔离 `/var/tmp` 着色器缓存）、`PR #121` Parts 2–3（`opt_loop_strength_reduction` 标量通道 0 累乘与 `mark_nonuniform_bindless_accesses` `nir_progress`）、`PR #122`（计算 workgroup barrier 驻留可行性检查去 `exit(1)` + wave-pair 上报 + `_dispatchInternalWithGrid:` 派发保护），修订号升至 `v40`。
- **Wave 5（`faf0ca6`，`PR #124/#126` 净差）**：`ir3_pipeline.cpp` 跳过无变化的 `pre_hoist_nir`、`try_mid_budget`、`pre_global_ir3_nir` 重试克隆，缩短着色器编译耗时。
- **Wave 6（`4a61012` — 已真机验证）**：① `ib_writer.cpp` 补齐 Gen8 `last_vpc_attr_gmem_` 状态缓存；② `descriptors_a740.cpp` 全 5 条描述符打包路径在 `kDescGen8` 下编译期直出 A8XX；③ `NativeAdrenoMetalV2.mm` 修复 `nm_v2_sync_ycbcr_iosurface_tex()` 回退 CPU 写回竞态；④ 新增 4 项默认关（`0`）的 Tier-B A/B 热开关（`NM_A830_TILED_MIPS`、`NM_A830_SMART_VSC_GMEM`、`NM_A830_STORAGE_UBWC`、`NM_A830_SMALL_CS_TILE63`）；⑤ 新增 `cpp/pm4-a740/tests/test_a830_wave6_opt_host.cpp`（ASan+UBSan `2,149` 组逐比特一致）。真机部署（`16,206,416 B`、`cksum 2042335230 16206416`、`pre_flt=0 iocoher=1 sp=0 storm=0`、电池页与相机界面核验通过、0 崩溃）。
- **Wave 7A/7B/7C（`2a6c77c..0199bfb` — 已真机验证）**：① **Wave 7A**（`PR #137`）：统一 Seatbelt `air-v3` 着色器缓存与持久化 `pso-v1` Render PSO 缓存（`NativeMetalPsoCache.hpp`、`test_air_cache.cpp`）；② **Wave 7B**（`PR #137`）：Camera/AIR 升级（LUT 预算、浮点原子、`imageblock`、`shuffle_and_fill`、`block_read`）；③ **Wave 7C**（`PR #145` 第一部分）：保护外部持有中的 UBWC4 companion publisher 不被 `1.5 s` TTL / 内存压力 / LRU 提前摘除，非 WindowServer 空闲预算 `128 -> 256 MiB`，钳位过期扫表 deadline 防 0 ms 空转。真机部署 `16,279,072 B`（`cksum 1155632520 16279072`、SHA-256 `67611a84...`），隔离门禁 `Test1..Test6` 全 `PASS`、`FAULTS_AFTER=0`、0 崩溃。
- **Wave 8（`061ff44` — 已真机验证）**：合入上游 PR `#152`（进程内有界 `NMV2AirMemCache` IR3 LRU 缓存：512 条目 / 16 MiB，避免 `WebKit.GPU` 等严沙盒进程重复冷编译）与 PR `#149`（`metal-plan` `O(1)` pass hoist 首槽表、收窄 Clean 态缓存维护、补齐 schema `visibility_flags::NO_CPU_MAP = 1 << 7`）。`metal-plan` `56/56` 通过，真机 `16,279,088 B`（`cksum 3365659286 16279088`、SHA-256 `4d101a5c...`、inode `6166953`）隔离门禁 `Test1..Test6` 全 `PASS`、`FAULTS_AFTER=0 (delta=0)`、`ZERO_IPS`。
- 实测（Waves 1–3 `b0e5dfa`）：Rust 宿主单测 136/136 通过，`NativeAdrenoMetal`（`16,206,416 B`）Stage 3 Test1–Test6 全过（`FAULTS_AFTER=0`），用户反馈《王者荣耀》10 多分钟掉电由约 `10%` 降至约 `7%`。

## 七、Mesa 22 文件改动、构建工具与许可声明

- [`patches/Mesa.patch`](patches/Mesa.patch)：覆盖 `meson.build`、`freedreno_dev_info.h`、`freedreno_devices.py`、18 个 `src/freedreno/ir3/*` 编译器文件及 `src/util/os_misc.c`。
- [`patches/shaders/`](patches/shaders/)：收录 3 份 LLVM IR 着色器源与 `build_headers.py`，可通过 `llvm-as 17.0.6` 离线重生成 2 份内嵌头文件。
- [`tools/`](tools/)：补入 Linux `arm64e` 交叉编译包装脚本、Mesa cross 模板、`gen_syslibroot_stubs.py`、`arm64e-apple-ios-pauth.json` 与 `build_gpu_clean.sh`（当前干净构建输出与开发机现役二进制同尺寸/符号/依赖，构建目录字符串差异与真机等价性仍待单独验收）。
- [`NOTICE.md`](NOTICE.md) / [`LICENSES/`](LICENSES/)：补齐 `MIT`、`Arcturus.MIT` 与 22 个 Mesa 文件及 2 个 XML 生成头的 `Mesa-notices.txt` 版权归属材料。
