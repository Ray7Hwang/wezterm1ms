# wezterm1ms

[English](README.md) | [繁體中文](README.zh-TW.md) | **简体中文**

基于 [WezTerm](https://github.com/wezterm/wezterm) 的改良版，支持 Windows 和 macOS。原版的功能和配置全部保留，下面只列出我们额外加入的改进。

![wezterm1ms](docs/screenshots/wezterm1ms.png)

## 安装

| 系统 | 支持 | 不支持 |
|---|---|---|
| Windows | x64，Windows 10 1809 以上 | ARM |
| macOS | Apple 芯片（M 系列），macOS 11 以上 | Intel |

只提供以上两种版本，没有 Linux 版。

### Windows（x64）

到 [Releases](https://github.com/Ray7Hwang/wezterm1ms/releases/latest) 下载，二选一：

- **[WezTerm-windows-x64-setup.exe](https://github.com/Ray7Hwang/wezterm1ms/releases/latest/download/WezTerm-windows-x64-setup.exe)**：安装程序，带开始菜单、右键菜单和 `wezterm` 命令
- **[wezterm-gui.exe](https://github.com/Ray7Hwang/wezterm1ms/releases/latest/download/wezterm-gui.exe)**：免安装，双击即可使用（请不要改文件名）

程序没有购买代码签名证书，第一次打开如果出现“Windows 已保护你的电脑”，点“更多信息”→“仍要运行”。

### macOS（Apple 芯片）

打开系统自带的“终端”，粘贴这一行：

```bash
curl -fsSL https://raw.githubusercontent.com/Ray7Hwang/wezterm1ms/custom/install-macos.sh | bash
```

- **升级**：先退出 WezTerm，再运行一次同一行
- 请用上面的命令安装，不要用浏览器下载：App 没有经过 Apple 公证，浏览器下载的会被 macOS 拦下。已经被拦的，运行 `xattr -dr com.apple.quarantine /Applications/WezTerm.app`
- 脚本会核对 SHA-256；想先看内容，见 [install-macos.sh](install-macos.sh)

装过原版 WezTerm 的会直接被替换，`~/.wezterm.lua` 不会改动。各版本都由 [GitHub Actions](.github/workflows/wezterm1ms-release.yml) 从这里的源代码自动编译；GitHub 排不到 macOS 机器时（v20261215、v20261216），macOS App 是在我们自己的 Mac 上用同一个提交编译的，每一版的发布说明里都写明了文件从哪里来。

## 标签像浏览器一样好用

- 拖动标签排序；拖出去成为新窗口，拖进别的窗口就合并，多屏幕和 Retina 混用也不会错位
- 标签是卡片样式，平分标签栏宽度，标题太长自动加上“…”
- 右键标签有专属菜单，随标签内容变化（例如 Claude Code 标签可以直接复制恢复会话的命令）
- 关闭按钮要双击才关闭，避免误触；程序可以通过 OSC 7501 报告状态（Claude Code、Codex、pi、agy 都支持），标签上直接显示图标

## 简洁的界面

- 终端和侧边栏是同一片底色上的两张卡片，细线条，只用一种强调色
- 8 套主题：松烟（默认）、石墨、系统、靛夜、Termius、Tokyo Night、GitHub、Catppuccin，都有深浅两色，在设置里切换
- 界面支持 English、繁體中文、简体中文。默认是英文，到侧边栏的设置（最下面的齿轮）→ Appearance → Language 切换

## 右侧边栏

- **文件**：当前标签所在文件夹的文件树，带 Git 状态
- **AI**：支持任何兼容 OpenAI 接口的服务，聊天内容可以选择复制，命令卡片一键运行
- **命令库、主机、设置**：常用命令随点随用，SSH 主机一目了然，设置可以直接在界面里修改

## 开箱即用

- 内置 CJK 等宽字体（Maple Mono NF），中英文等宽对齐，不用另外安装字体；macOS 可以在设置里换成系统里已安装的字体
- 第一次打开自动生成 `~/.wezterm.lua`，默认字号 13，深浅色跟随系统自动切换
- 窗口按上次的大小打开，上次最大化就最大化；第一次打开是半个屏幕宽、黄金比例（1.618 : 1）
- Claude Code 的输入框和选择题有独立配色，看得更清楚

## Windows 专门优化

- 单个可执行文件，复制过去就能运行
- 默认使用 ANGLE 绘图，关闭窗口就释放内存，整体更省资源
- 新窗口在鼠标位置打开，有最小窗口尺寸，中文输入法候选框不再乱跳

---

原版文档：<https://wezterm.org/>　许可证：MIT（见 [LICENSE.md](LICENSE.md)）
