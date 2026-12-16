# wezterm1ms

[English](README.md) | **繁體中文** | [简体中文](README.zh-CN.md)

基於 [WezTerm](https://github.com/wezterm/wezterm) 的改良版，支援 Windows 與 macOS。完整保留原版功能與設定，以下僅列出我們額外加入的改進。

![wezterm1ms](docs/screenshots/wezterm1ms.png)

## 安裝

| 系統 | 支援 | 不支援 |
|---|---|---|
| Windows | x64，Windows 10 1809 以上 | ARM |
| macOS | Apple 晶片（M 系列），macOS 11 以上 | Intel |

只提供以上兩種版本，沒有 Linux 版。

### Windows（x64）

到 [Releases](https://github.com/Ray7Hwang/wezterm1ms/releases/latest) 下載，二選一：

- **[WezTerm-windows-x64-setup.exe](https://github.com/Ray7Hwang/wezterm1ms/releases/latest/download/WezTerm-windows-x64-setup.exe)**：安裝檔，附開始選單、右鍵選單和 `wezterm` 指令
- **[wezterm-gui.exe](https://github.com/Ray7Hwang/wezterm1ms/releases/latest/download/wezterm-gui.exe)**：免安裝，點兩下即可使用（檔名請勿更改）

程式沒有購買數位簽章憑證，首次開啟若出現「Windows 已保護您的電腦」，點「其他資訊」→「仍要執行」。

### macOS（Apple 晶片）

打開系統內建的「終端機」，貼上這一行：

```bash
curl -fsSL https://raw.githubusercontent.com/Ray7Hwang/wezterm1ms/custom/install-macos.sh | bash
```

- **升級**：先結束 WezTerm，再執行一次同一行
- 請用上面的指令安裝，不要用瀏覽器下載：App 沒有經過 Apple 公證，瀏覽器下載的會被 macOS 擋下。已經被擋的，執行 `xattr -dr com.apple.quarantine /Applications/WezTerm.app`
- 指令稿會核對 SHA-256；想先看內容，見 [install-macos.sh](install-macos.sh)

裝過原版 WezTerm 的會直接被取代，`~/.wezterm.lua` 不會更動。各版本都由 [GitHub Actions](.github/workflows/wezterm1ms-release.yml) 從這裡的原始碼自動編譯；GitHub 排不到 macOS 機器時（v20261215、v20261216），macOS App 是在我們自己的 Mac 上用同一個提交編譯的，每一版的發行說明都寫明了檔案從哪裡來。

## 分頁像瀏覽器一樣好用

- 拖曳分頁排序；拖出成為新視窗，拖進其他視窗即可合併，多螢幕與 Retina 混用也不會跑位
- 分頁採用卡片樣式，平分標籤列寬度，標題過長自動加上「…」
- 右鍵分頁提供專屬選單，會依分頁內容動態變化（例如 Claude Code 分頁可直接複製工作階段恢復指令）
- 關閉鈕需雙擊才關閉，避免誤觸；程式可透過 OSC 7501 回報狀態（Claude Code、Codex、pi、agy 都支援），分頁上直接顯示圖示

## 簡潔的介面

- 終端與側邊欄是同一片底色上的兩張卡片，細線條，只用一種強調色
- 8 套主題：松煙（預設）、石墨、系統、靛夜、Termius、Tokyo Night、GitHub、Catppuccin，都有深淺兩色，在設定裡切換
- 介面支援 English、繁體中文、简体中文。預設為英文，到側邊欄的設定（最下面的齒輪）→ Appearance → Language 切換

## 右側邊欄

- **檔案**：目前分頁所在資料夾的檔案樹，附帶 Git 狀態
- **AI**：支援任何 OpenAI 相容服務，聊天內容可選取複製，指令卡片一鍵執行
- **指令庫、主機、設定**：常用指令隨點隨用，SSH 主機一覽無遺，設定可直接在介面中修改

## 開箱即用

- 內建 CJK 等寬字型（Maple Mono NF），中英文等寬對齊，無需另外安裝字型；macOS 可在設定裡換成系統已安裝的字型
- 首次開啟自動產生 `~/.wezterm.lua`，預設字級 13，深淺色隨系統自動切換
- 視窗依上次的大小開啟，上次最大化就最大化；首次開啟為半個螢幕寬、黃金比例（1.618 : 1）
- Claude Code 的輸入框與選擇題具備獨立配色，視覺更清晰

## Windows 特別最佳化

- 單一執行檔，複製過去即可執行
- 預設使用 ANGLE 繪圖，關閉視窗即釋放記憶體，整體更省資源
- 新視窗於滑鼠位置開啟、支援最小視窗尺寸，中文輸入法候選框不再亂跳

---

原版文件：<https://wezterm.org/>　授權：MIT（見 [LICENSE.md](LICENSE.md)）
