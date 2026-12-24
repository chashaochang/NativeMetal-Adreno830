# 源码来源与许可

NativeMetal 基线为 `9ab2d5afa41a32601cbdb9a6d870a22409c403e9`。[根许可](LICENSE)保留 UniXNU contributors 的 BSD-2-Clause-Patent 声明。第三方代码及单独标注的文件保留各自条款，源码和补丁中的同一段代码适用相同声明。

- `MetalSdk26Compat.h` 和 `build_ios_bundle.py` 标明 [MIT](LICENSES/MIT)。
- `air_to_nir.hpp`、`air_to_nir_cabi.h`、`ir3_pipeline.cpp` 和 `NativeAdrenoMetalV2.mm` 含 Arcturus 改编内容。保留 [HakiOS 作者的 MIT 声明](LICENSES/Arcturus.MIT)。已核对 [Arcturus 子目录许可](https://github.com/oosexgang/hakios-xnu-kernel/blob/af2c28996adea7dabcc63fe323a8170e1e8b9dd3/graphics/arcturus/LICENSE)，该版本用于核对条款，实际改编的源版本仍待确认。
- [Mesa 补丁](patches/Mesa.patch)基于 `85fda3b36405bcaea8bffc64aa4f2651dc90770d`。22 个目标中有 21 个标明 [MIT](LICENSES/MIT)，`src/util/os_misc.c` 保留 VMware 原文。[逐文件版权声明](LICENSES/Mesa-notices.txt)也收录了两个 A8xx 生成头对应的 Freedreno XML 作者和许可。其他 Mesa 组件须查阅[上游说明](patches/Mesa-license.rst)和各文件声明。

[来源清单](SOURCES.json)记录文件及其校验值。新增构建工具、改编部分和其他贡献的再分发权限仍在核对。Apple SDK 和系统组件需另行合法取得。
