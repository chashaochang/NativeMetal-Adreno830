# NativeMetal · Adreno 830

[AI 协作指南](AI_GUIDE.md) · [源码目录](Sources/) · [改动记录](patches/README.md) · [来源清单](SOURCES.json) · [许可声明](NOTICE.md)

红魔 10 Pro 上的 iOS 应用通过 Metal 绘图。这份源码记录了让 Adreno 830 处理这些绘图任务所做的改动。

如果你想了解横屏时画面怎样旋转、视频颜色怎样转换，先看[画面处理](Sources/objc/NativeAdrenoMetalV2/)。想了解多个绘图任务怎样安排执行，可以从[任务调度](Sources/rust/metal-plan/src/)开始。

**这里能下载驱动吗？** 当前提供改动源码、补丁和离线测试。完整构建需要另备上游源码与工具链，仓库没有可直接安装的驱动。离线测试也无法判断游戏是否流畅、画面是否正确。

## 想验证这些改动？

请让 AI 助手先读 [AI_GUIDE.md](AI_GUIDE.md)，再用你本地的 NativeMetal 和 Mesa 源码验证补丁。整个检查无需连接手机，也无需切换原仓库的分支。

反馈画面问题时，请附应用版本、屏幕方向、出现问题的操作和脱敏截图。再分发许可仍在核对，参见 [NativeMetal 许可](LICENSE) 和 [Mesa 许可说明](patches/Mesa-license.rst)。

**English** · This repository contains selected Adreno 830 graphics changes for the RedMagic 10 Pro. See the [AI guide](AI_GUIDE.md) for offline checks with local NativeMetal and Mesa sources. No installable driver is included. Redistribution review is pending.
