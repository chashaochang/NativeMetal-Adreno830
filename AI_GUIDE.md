# NativeMetal 开发与验证指南

[项目首页](README.md) · [逐文件来源](SOURCES.json) · [补丁与基线](patches/inventory.json) · [离线测试入口](tests/check_gpu.py)

适用于红魔 10 Pro（SM8750、Adreno 830）的 iOS 26.6.2 图形研究。以下步骤从本仓根目录执行。默认只在 Linux 上重放补丁、核对文件和运行宿主测试，无需手机、系统镜像或 Apple SDK。

## 1. 分清三个目录

| 目录 | 用途 | 如何核对 |
| --- | --- | --- |
| 当前候选仓 | 阅读 [Sources](Sources/) 下的改动，运行测试 | 记录 `git rev-parse HEAD`。如果同时使用设备主仓，将结果与主仓的 NativeMetal.lock 比较。 |
| `NM` | 本地上游 NativeMetal Git 仓库 | 需含基线 `9ab2d5afa41a32601cbdb9a6d870a22409c403e9` |
| `MESA` | 本地上游 Mesa Git 仓库 | 需含基线 `85fda3b36405bcaea8bffc64aa4f2651dc90770d` |

`Sources/` 只收录部分文件，不能充当 `NM`。上游 NativeMetal 经补丁恢复的目标为 `613e34c8ad63e5735a767e51fcd8d2e9529e0f8f`，它与主仓锁定的候选仓提交号含义不同。先运行 `git status --short --branch`，保留现有修改。不要把补丁直接应用到日常开发树。

## 2. 按症状定位

| 现象 | 第一处检查 | 继续追踪 |
| --- | --- | --- |
| 横竖屏切换后画面错位、视频色偏 | [Metal 接口与提交](Sources/objc/NativeAdrenoMetalV2/NativeAdrenoMetalV2.mm) | [颜色转换参数](Sources/objc/NativeAdrenoMetalV2/nm_ycbcr_convert_params.h) 与 [着色器源码](patches/shaders/) |
| 异步提交后闪烁或掉帧 | [异步调度条件](Sources/objc/NativeAdrenoMetalV2/nm_bb_async_policy.h) | [策略测试](Sources/objc/NativeAdrenoMetalV2/test_bb_async_policy_host.cpp) 和 [批次构造](Sources/rust/metal-plan/src/batch_builder.rs) |
| 着色器编译失败 | [AIR 到 NIR](Sources/cpp/air-to-nir/src/air_to_nir.cpp) | [IR3 编译流程](Sources/cpp/air-to-nir/src/ir3_pipeline.cpp) 与 [Mesa 差异](patches/Mesa.patch) |
| 渲染目标丢失或内容异常 | [资源布局](Sources/rust/metal-plan/src/layout.rs) 与 [资源同步](Sources/rust/metal-plan/src/sync.rs) | [GMEM](Sources/cpp/pm4-a740/src/gmem_a740.cpp)、[命令生成](Sources/cpp/pm4-a740/src/emitter.cpp) 和 [后端传输](Sources/rust/backend-xnu-adreno/src/transport.rs) |

先把具体现象与触发条件写清楚。例如横屏异常需区分旋转过程中、旋转完成后和应用重新进入前台三种情况。没有设备证据时，只报告源码推断。

## 3. 复现基线

Linux 环境准备 Python 3.11、Git、LLVM 的 llvm-as 17.0.6、支持 C++17 的 Clang++ 及 ASan、UBSan。将 `NM`、`MESA` 分别设为上表两个本地仓库的绝对路径。下面的检查读取指定 Git 对象，当前分支无需切换。

```sh
(
  set -eu
  git -C "${NM:?missing NativeMetal repository}" cat-file -e '9ab2d5afa41a32601cbdb9a6d870a22409c403e9^{commit}'
  git -C "${MESA:?missing Mesa repository}" cat-file -e '85fda3b36405bcaea8bffc64aa4f2651dc90770d^{commit}'
  llvm-as --version
  clang++ --version
  python3 -B tests/check_gpu.py "$NM" "$MESA"
)
```

检查退出码和下列四项结果。子进程输出可能先出现。

| 输出 | 能证明什么 |
| --- | --- |
| `NativeMetal 46 files verified` | 指定基线加补丁恢复了 46 个文件，非 Markdown 文件也与 Sources 对照过 |
| `Mesa 22 files verified` | 22 个文件与目标哈希一致，包括本地编译器改动 |
| `Shader headers verified` | 从 LLVM IR 重新生成的两个头文件与清单一致 |
| `BB_ASYNC_POLICY_HOST_TESTS_OK` | 批处理调度策略的宿主用例通过 |

测试读取当前仓的补丁，在临时目录还原代码。**只编辑 Sources 后，测试会检查出不一致，实际编译的仍是补丁恢复的版本。** 修改实现时先在独立工作副本验证，再同步审查副本、补丁和清单。不要为消除错误直接重写预期哈希。

## 4. 按第一条错误排查

- Git 找不到对象时，核对仓库顺序、浅克隆范围和基线提交。不要用当前 HEAD 替换清单里的基线。
- `SHA-256 mismatch` 时，先看报错文件属于补丁、还原源码还是生成文件。依次比对清单中的 `files_sha256`、`replayed_sha256`、`regenerate_sha256`。保留原始差异。
- 单独检查着色器时，将[生成器](patches/shaders/build_headers.py)的输出指向尚不存在的子目录。若遇到 FileExistsError，保留原目录并换一个新路径。哈希变化时先查 llvm-as 版本和 IR 的 source_filename。

```sh
(
  set -eu
  work=$(mktemp -d)
  python3 -B patches/shaders/build_headers.py "$work/headers"
  sha256sum "$work"/headers/*.h
  printf 'Generated files in %s\n' "$work/headers"
)
```

[历史手工重放步骤](patches/README.md)会改写传入的两个检出目录，仅适合一次性副本。日常验证优先使用第 3 节的脚本。

## 5. 完整驱动还需要什么

完整交叉构建需另备 Mesa 静态库、Rust nightly 与 rust-src、自定义 arm64e 目标、SDK、链接工具、ldid 和配套构建脚本。[现有构建工具](Sources/tools/build_ios_bundle.py)面向 macOS 工具链，不能直接用作 Linux 上的 iOS 26.6.2 构建入口。仓外构建结果不能算作本仓独立复建成功。

若另有构建产物，记录工具版本、输入提交、文件大小、SHA-256、签名命令、导入导出符号和动态依赖。用 otool -L 检查私有框架依赖。相同的符号清单不能证明像素、性能或功耗一致。真机画面、崩溃和帧时间需要分别验收。

交接时注明改动文件、通过与跳过的步骤、首个失败点、仍缺的输入。不要附带 SDK、固件、预编译驱动或含个人路径的日志。保留 [NativeMetal 许可](LICENSE) 和 [Mesa 许可说明](patches/Mesa-license.rst)，逐文件授权仍待复核。
