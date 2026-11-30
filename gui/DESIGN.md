---
version: alpha
name: Mirrorage GUI
description: Dark Windows Acrylic desktop console with warm orange accents, system wallpapers, and MingCute icons.
colors:
  primary: "#FB923C"
  orange-highlight: "#FDBA74"
  orange-ink: "#C2410C"
  orange-mist: "#431D0D"
  night: "#141313"
  ink: "#1C1917"
  surface: "#242120"
  surface-elevated: "#2E2925"
  well: "#171514"
  line: "#3B332E"
  rim: "#685950"
  text-primary: "#F5F7FA"
  text-secondary: "#A8A29E"
  success: "#22C55E"
  success-mist: "#123824"
  error: "#F87171"
  error-mist: "#451418"
typography:
  title:
    fontFamily: Microsoft YaHei UI
    fontSize: 22px
    fontWeight: 700
    lineHeight: 1.25
  section:
    fontFamily: Microsoft YaHei UI
    fontSize: 14px
    fontWeight: 600
    lineHeight: 1.35
  body:
    fontFamily: Microsoft YaHei UI
    fontSize: 14px
    fontWeight: 400
    lineHeight: 1.4
  caption:
    fontFamily: Microsoft YaHei UI
    fontSize: 12px
    fontWeight: 400
    lineHeight: 1.3
  mono-metric:
    fontFamily: Consolas
    fontSize: 11px
    fontWeight: 400
    lineHeight: 1.2
rounded:
  micro: 4px
  field: 8px
  card: 12px
  pill: 9999px
spacing:
  micro: 4px
  base: 8px
  row: 10px
  control: 16px
  gutter: 36px
components:
  sidebar-item:
    backgroundColor: "{colors.night}"
    textColor: "{colors.text-primary}"
    rounded: "{rounded.field}"
    height: 36px
  sidebar-item-selected:
    backgroundColor: "{colors.surface-elevated}"
    textColor: "{colors.primary}"
    rounded: "{rounded.field}"
    height: 36px
  content-pane:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.text-primary}"
    rounded: "{rounded.card}"
    padding: "{spacing.gutter}"
  hero-card:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.text-primary}"
    rounded: "{rounded.card}"
  hero-cta:
    textColor: "{colors.text-primary}"
    height: 38px
  setting-row:
    backgroundColor: "{colors.surface-elevated}"
    textColor: "{colors.text-primary}"
    height: 60px
    rounded: "{rounded.card}"
    padding: "{spacing.control}"
  quick-zone:
    backgroundColor: "{colors.well}"
    textColor: "{colors.text-secondary}"
    rounded: "{rounded.card}"
    padding: "{spacing.control}"
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.night}"
    height: 36px
    rounded: "{rounded.pill}"
  button-lip:
    backgroundColor: "{colors.orange-ink}"
    height: 1px
  card-outline:
    backgroundColor: "{colors.line}"
    height: 1px
  card-rim:
    backgroundColor: "{colors.rim}"
    height: 1px
  button-secondary:
    backgroundColor: "{colors.surface-elevated}"
    textColor: "{colors.text-primary}"
    height: 36px
    rounded: "{rounded.pill}"
  text-input:
    backgroundColor: "{colors.well}"
    textColor: "{colors.text-primary}"
    height: 38px
    rounded: "{rounded.field}"
  combo-box:
    backgroundColor: "{colors.well}"
    textColor: "{colors.text-primary}"
    height: 34px
    rounded: "{rounded.field}"
  status-online:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.text-primary}"
    rounded: "{rounded.pill}"
  status-info:
    backgroundColor: "{colors.orange-mist}"
    textColor: "{colors.orange-highlight}"
    rounded: "{rounded.field}"
  status-success:
    backgroundColor: "{colors.success-mist}"
    textColor: "{colors.success}"
    rounded: "{rounded.field}"
  status-warning:
    backgroundColor: "{colors.orange-mist}"
    textColor: "{colors.primary}"
    rounded: "{rounded.field}"
  status-error:
    backgroundColor: "{colors.error-mist}"
    textColor: "{colors.error}"
    rounded: "{rounded.field}"
---

# Mirrorage GUI

## Overview

Mirrorage GUI 是基于 iwmeiUI 原生静态框架构建的 Windows 远程桌面控制台。深色 Windows Acrylic 半透底板承载主机导航、桌面预览、快捷工具和设置。进入桌面后，原生 D3D11 播放窗口独立运行，主界面可自动最小化停绘。全界面矢量图标统一选用 [mingcute-icons](https://github.com/mingcute-design/mingcute-icons)。

## Colors

深色 Acrylic 底板采用暖中性灰。橙色（`#FB923C`）用于主操作、选中图标和页签下划线，亮橙（`#FDBA74`）用于文字入口的悬停和键盘焦点。正文使用近白色，副文本使用暖灰色，状态继续使用语义色。

## Typography

主界面沿用 `Microsoft YaHei UI`，遵循克制简洁的四档字阶：右区主机/子页大标题 22 DIP（字重 700）、主动作与设置行主标题 14 DIP（字重 600）、侧栏与列表文字 14 DIP（字重 400）、工具条标签与状态胶囊 12 DIP（字重 400）。地址、端口、指纹前缀与会话日志统一使用等宽字体 `Consolas`（11 DIP），确保对齐精度且杜绝正文长段说明文字出现在主画面或子页行内。

## Layout

沿用现有窗口尺寸、栏宽与边距：

- **总窗口尺寸**：`920 × 680 DIP`（最小 `860 × 620 DIP`），无边框圆角亚克力窗体。
- **顶部标题栏（48 DIP）**：左侧放 MingCute 品牌图标与「Mirrorage」字标；右侧仅排布 4 枚精简 MingCute 图标按钮（状态探测、会话日志、凭据信任、全局菜单）、1px 竖向分隔线与最小化/最大化/关闭按钮。
- **左侧导航栏（240 DIP）**：上段为可折叠分组「我的主机」（状态圆点、20 DIP 图标、主机短名和「全部主机」）与「临时直连」（「临时直连」「信任主机」）；底端固定「设置」。
- **右侧工作区（680 DIP，左上角 12 DIP 圆角，左右留白 36 DIP，核心列宽 608 DIP）**：
  - **主机首页**：顶部放主机标题和更多菜单，中段放桌面预览、「进入桌面」文字入口和工具条，下段放快速启动。地址在主机配置和悬浮提示中查看，「仅探测」通过短提示反馈结果。
  - **子页与设置页**：顶部 22 DIP 标题与橙色下划线页签（显示、交互、音频、文件、安全、诊断，Windows 会话另设 RDP 页），下方为单层 60 DIP 圆角条目行。设置页标明当前主机，暂不可用的控件以降低不透明度提示，说明文案收进悬浮提示。

## Elevation & Depth

全窗运行于 `ui_window_set_background_mode(1)` + `DXGI_ALPHA_MODE_PREMULTIPLIED` DirectComposition 透明画布之上，配合 Windows 11 `DWMWA_SYSTEMBACKDROP_TYPE(3)` Acrylic 毛玻璃与全客户区 `DwmExtendFrameIntoClientArea` 透出用户桌面与后方内容：

- **非平面玻璃材质**：侧栏保持较低不透明度突出通透感，右侧内容面配 1.5 DIP 内侧亮顶缘与柔和双层阴影。
- **机械触感按钮与开关**：主按钮与 4+1 工具条具备悬停提亮、按下 1 DIP 下沉及清晰交互反馈。
- **后台零重绘**：窗口最小化或隐藏时立即停用动画、跳过 D2D 提交，并触发 DXGI `Trim` 与工作集裁剪保持极低后台 CPU 与内存占用。

## Shapes

微圆角基准为 `4px`。侧栏选中行、输入框与下拉选择采用 `8px`，预览主卡、设置条目和快速启动区采用 `12px`，状态徽标和开关保留胶囊形。侧栏图标直接使用图形填色，「进入桌面」为无框的可点击文字。

## Components

全部矢量图标统一引用 [mingcute-icons](https://github.com/mingcute-design/mingcute-icons) `24×24` SVG 路径（内嵌无运行时外部文件损耗），涵盖核心组件：

- **顶部无边框标题栏（48 DIP）**：品牌标识、4 个 MingCute 功用图标与系统三键。
- **侧栏导航条（36 DIP）**：状态圆点、图标、单行名称与左侧橙色选中指示条。圆点表示真实在线状态：在线实心绿、离线空心灰、未探测不显示。图标默认为暖灰，选中时直接填橙色。
- **主预览卡片（288 DIP）**：AppleVNC 主机使用 macOS 27 Golden Gate 壁纸，RDP 主机使用 Windows 11 Bloom 壁纸。两张壁纸都以 `768 × 432` JPEG 内嵌，构建前下采样并做高斯模糊，绘制时复用图片控件缓存。卡片底部保留文字入口和工具条。Windows 素材来自系统自带的 `Web/Wallpaper/Windows/img0.jpg`。[macOS 壁纸来源](https://basicappleguy.com/haberdashery/macosgoldengate)
- **虚线快速启动区**：圆角虚线边框容器，内含圆形 `+ 添加` 入口与轻量快捷启动磁贴。
- **子页单层设置/设备条（60 DIP）**：左侧 MingCute 图标、单行短标题（≤13 字）、右侧单一开关/紧凑选择器/铅笔与文件夹图标按钮。
- **悬浮提示 Tooltip 与模态框**：所有解释性文本、延迟与编解码明细统一放于 `Widget::tooltip`；危险操作与指纹确认走 `ui_msgbox_ex` 模态框。

### 会话设置

- 档案和快速直连均可选 AppleVNC 或 RDP，默认端口分别为 5900 和 3389。旧档案缺少协议字段时按 AppleVNC 读取。设置随当前档案切换，共用诊断页。
- RDP 会话页管理桌面缩放（动态分辨率／等比适配／原始大小可滚动）、固定分辨率、窗口模式、呈现帧率上限、音频播放、麦克风、剪贴板、本地目录映射、按键和 TCP。动态分辨率下分辨率与窗口尺寸不生效。RDP 探测显示证书指纹，用户核对后可填入档案。留空时使用系统证书校验。
- RDP 不覆盖 AppleVNC 的 CLI 默认配置，启动时也不继承该配置。发布的 Rust 后端可与 GUI 放在同一目录。

- 显示页区分登录会话、远端显示源和初始窗口尺寸。显示源为「跟随Mac／现有显示器／新建虚拟屏」三选一；现有显示器只显示显示器ID，新建虚拟屏显示初始窗口尺寸与「缩放倍率」（0.5x/0.8x/1.0x/2x HiDPI），画布尺寸=窗口尺寸×倍率。帧率请求仅适用于高清虚拟屏。像素格式合并 HDR 档位（SDR 4:2:0 8bit、4:4:4 8bit、4:4:4 10bit、HDR 4:4:4 10bit）。幕帘遮挡本机播放画面。
- 交互页提供指针绘制方式、本机光标样式、主题导入、系统快捷键转发、键位交换、剪贴板和仅观看。无边框或独占全屏的高清会话可以转发系统快捷键。键位交换依赖快捷键转发。
- 音频页使用 Windows 活动播放端点或系统默认设备，可选随音频时钟提交视频。传输页管理文件拖放、下载目录、重连及控制台自动最小化。
- 安全页用于 Apple 屏幕共享服务器的身份验证。诊断页提供后端和桥接库路径、离线解码及运行日志。
- 全局选项、当前主机选项及当前不可用的已选值保存在 `gui_profiles.ini`。GUI 继续同步 CLI 兼容默认项。快捷键转发与键位交换由 GUI 按会话传参，避免 CLI 使用默认窗口模式时发生参数冲突。

## Do's and Don'ts

- **图标来源唯一**：全部 UI 图标必须使用 [mingcute-icons](https://github.com/mingcute-design/mingcute-icons) 真实 SVG，禁止任何 emoji 或手绘歪斜替代图形。
- **主页与子页严禁文字堆砌**：首页零表单，设置与子页每条保持单行标题与单一右侧控件，纯解释性说明全部收入悬浮 Tooltip。
- **严格单层卡片**：严禁卡片内部再嵌套卡片；功能分隔靠背景层级透明度差与 1px 细线实现。
- **透明优先与规范对齐**：主窗口必须保持 Win11 Acrylic 透明透底，禁止退回大面积纯色死板底板。
- **文案与样式统一**：控件与按钮文案 ≤ 13 字，同页面不出现同义重复标签，中英文间不加空格且不混写，同组件全项目唯一样式。
- **交付验证标准**：完成后对所有可见元素对照本规范与交互可达性评分，低于 80 分必须返工修改。

待接播放器退出截图。首次成功串流在正常退出前，从该会话最后一个已呈现帧生成一张本地缩略图，按启动时的主机身份关联至卡片。会话期间无需周期抓帧，未出帧或写图失败时继续显示系统壁纸。
