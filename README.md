# NativeMetal · Adreno 830

本地源码审查候选，面向 SM8750。再分发许可仍在核对。这里保留 [NativeMetal 许可](LICENSE)、[Mesa 许可说明](patches/Mesa-license.rst) 和[逐文件来源](SOURCES.json)。

- [Sources](Sources/) 按上游目录组织改动的实现、头文件、工具和测试，方便直接审阅。基线未变的文件需从上游取得。
- [patches](patches/README.md) 包含 NativeMetal、Mesa 的完整审查差异、着色器 IR 和头文件生成器。补丁还原 46 和 22 份文件，另有两份着色器头文件从源码构建。基线和目标 SHA-256 见[清单](patches/inventory.json)。
- [离线测试](tests/check_gpu.py) 仅读取两个仓库的 Git 对象，在空临时目录重放，验证源码及着色器，编译运行批处理调度策略测试。

在 Linux 上准备 Python 3.11、Git、llvm-as 17.0.6、Clang++ 和 ASan、UBSan。将 NM 和 MESA 指向含有清单所列基线提交的本地 Git 仓库。无需切换分支。

```sh
python3 -B tests/check_gpu.py "$NM" "$MESA"
```

完整驱动需要配套的 Mesa 静态库、Rust nightly、自定义目标、SDK 与链接工具。没有包含系统组件、预编译着色器样本或可部署驱动。宿主测试未验证真机图形渲染。

This local source candidate contains selected Adreno 830 changes and their pinned replay inputs. Redistribution review is pending. Run the command above with local NativeMetal and Mesa repositories to verify the overlay and test the asynchronous batch policy. Full driver builds and on-device rendering remain unverified.
