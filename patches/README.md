# Adreno 830 图形源码复现记录

本地审查材料，不含系统镜像、SDK、编译器、着色器二进制或设备数据。补丁仍须核对逐文件许可和归属。完整驱动尚未从空白环境复建。

| 组件 | 固定基线 | 额外输入 |
| --- | --- | --- |
| UniXNU/NativeMetal | `9ab2d5afa41a32601cbdb9a6d870a22409c403e9` | 到本地 `bad4c04190ce36f03ecf6a882677ee69464178e1` 共 87 个提交（`bad4c04` Wave 4 暂未真机验证）。48 个文件由补丁恢复，另 2 个头文件从源码生成 |
| Mesa | `85fda3b36405bcaea8bffc64aa4f2651dc90770d` | 此版本对应树 `b72ff1eb2138026ed6aba524770899faabf7d7c8`。开发版另有 22 个跟踪文件的本地修改 |
| LLVM | `llvm-as 17.0.6` | 旋转和两种 YCbCr 转换的 LLVM IR 源码。模块中的 source_filename 保留原始逻辑文件名，生成器不写这些路径 |

## 从导出的审查目录复测

在 Linux 上使用 Python 3、Git、LLVM 和具备 ASan、UBSan 的 Clang++。准备两个全新的临时检出，分别位于上述基线。将 NM、MESA 指向这两个目录，勿使用在用开发树。先核对 inventory.json 的 files_sha256，再从审查包根目录执行以下命令。

```bash
(
  set -eu
  pkg=$PWD
  : "${NM:?provide NativeMetal checkout}" "${MESA:?provide Mesa checkout}"
  test "$(git -C "$NM" rev-parse HEAD)" = 9ab2d5afa41a32601cbdb9a6d870a22409c403e9
  test "$(git -C "$MESA" rev-parse HEAD)" = 85fda3b36405bcaea8bffc64aa4f2651dc90770d
  test -z "$(git -C "$NM" status --porcelain)"
  test -z "$(git -C "$MESA" status --porcelain)"
  git -C "$NM" apply --check "$pkg/NativeMetal.patch"
  git -C "$MESA" apply --check "$pkg/Mesa.patch"
  work=$(mktemp -d)
  echo "$work"
  python3 -B shaders/build_headers.py "$work/headers"
  git -C "$NM" apply "$pkg/NativeMetal.patch"
  git -C "$MESA" apply "$pkg/Mesa.patch"
  cp "$work"/headers/*.h "$NM/objc/NativeAdrenoMetalV2/"
  python3 -B "$NM/tools/verify_mesa_pin.py"
  clang++ -std=c++17 -Wall -Wextra -Werror -fsanitize=address,undefined \
    "$NM/objc/NativeAdrenoMetalV2/test_bb_async_policy_host.cpp" -o "$work/bb"
  "$work/bb"
)
```

`inventory.json` 的 replayed_sha256 对应补丁恢复后的文件，regenerate_sha256 对应两个生成文件。Mesa 寄存器检查只覆盖 13 个 XML 生成头文件，不检查 IR3 编译器的本地修改。宿主策略测试不代表设备上的画面或帧率。

## 仍缺少的构建条件

Stage3 使用独立的 Mesa 静态库、Rust nightly 和自定义 arm64e 目标、交叉编译用 sysroot 与链接工具。现有构建缓存不能替代这些输入的版本和生成说明。复现完整工具链之前，不要宣称已复建可安装的 GPU 驱动。
