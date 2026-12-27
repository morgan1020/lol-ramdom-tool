# 授權範圍與第三方聲明

本專案的原始程式碼及原創文件採用根目錄的 [MIT License](LICENSE)。以下第三方遊戲素材、資料、商標與軟體套件不因收錄於此專案而改採本專案的 MIT 授權，各自依原權利人條款使用。

## Riot Games 與 CommunityDragon

League of Legends、英雄名稱、英雄圖片、遊戲分路圖示及相關遊戲素材與商標的權利屬 Riot Games 或其各自權利人。CommunityDragon 提供資料整理與存取服務，不代表將 Riot 素材重新授權為 MIT。原始素材、遊戲資料及衍生快照皆排除於本專案 MIT 授權範圍之外。

| 檔案／資源 | 來源與處理方式 | 本專案使用情形 |
| --- | --- | --- |
| `src/data/champions.json` | [Riot Data Dragon](https://developer.riotgames.com/docs/lol#data-dragon)，由 `scripts/update-champions.mjs` 取得並整理 `zh_TW` 英雄資料；版本及更新時間保留於 JSON | 英雄資料快照隨網站與 App 打包 |
| 英雄圖片（`https://ddragon.leagueoflegends.com/cdn/<版本>/img/champion/<ID>.png`） | Riot Data Dragon CDN；網址由英雄資料快照指定 | 執行時由 CDN 載入；圖片本身未下載至此儲存庫 |
| `src/data/champion-positions.json` | [CommunityDragon 英雄統計來源](https://raw.communitydragon.org/latest/plugins/rcp-fe-lol-champion-statistics/global/default/rcp-fe-lol-champion-statistics.js)，由 `scripts/update-champion-positions.mjs` 整理；來源 URL、SHA-256 及對應 Data Dragon 版本保留於 JSON | 英雄分路快照隨網站與 App 打包 |

適用政策與來源：[Riot Developer Policy](https://developer.riotgames.com/docs/lol#developer-api-policy)、[Riot Legal Jibber Jabber](https://www.riotgames.com/en/legal)、[CommunityDragon](https://www.communitydragon.org/)。使用者與再散布者須自行遵守適用條款；本聲明不代表已取得 Riot 審核、登記或個別授權。

LOL Random Tool is not endorsed by Riot Games and does not reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games and all associated properties are trademarks or registered trademarks of Riot Games, Inc.

## 專案骰子圖示

`public/favicon-dice.png` 由專案擁有者使用 ChatGPT Image 文生圖產生（擁有者於 2026-10-29 確認），非取自 Riot／CommunityDragon。`public/dice-128.png` 取自此原圖打包為 Windows 圖示時產生的 128 × 128 PNG，用於網站與 App 介面。兩者皆隨本專案以 MIT 條款提供。

## GitHub、Discord 與平台圖示

`src/components/UiIcon.jsx` 的 GitHub SVG path 取自 [Simple Icons 16.0.0 的 github.svg](https://github.com/simple-icons/simple-icons/blob/16.0.0/icons/github.svg)，依 [該版本 CC0 1.0 Universal](https://github.com/simple-icons/simple-icons/blob/16.0.0/LICENSE.md) 提供，內嵌後使用目前文字色呈現。GitHub 商標權仍屬原權利人。

下載箭頭與四格視窗平台示意由本專案以 SVG 幾何圖形繪製，隨 MIT 條款提供。Windows 名稱及商標仍屬 Microsoft；平台標示不表示獲得官方認可。

`src/components/UiIcon.jsx` 的 Discord SVG path 取自 [Simple Icons 的 discord.svg](https://github.com/simple-icons/simple-icons/blob/develop/icons/discord.svg)，以 JSX 內嵌並使用目前文字色呈現。Simple Icons 依 [CC0 1.0 Universal](https://github.com/simple-icons/simple-icons/blob/develop/LICENSE.md) 提供；此部分保留 CC0，不因所在程式檔案採 MIT 而改變原條款。Discord 品牌與商標權利仍屬原權利人；CC0 不授予商標權。

CSS 使用裝置上已安裝的字型與系統替代字型。Segoe UI、Microsoft JhengHei、Inter、Noto Sans TC 等名稱出現在字型清單，建置未隨附這些字型檔，也沒有從外部字型服務載入。

## 第三方軟體

以下為此版本 lockfile／本機安裝所記錄的主要套件，版本更新時應同步檢查。完整相依關係見 `package-lock.json`；此表不是完整的遞迴相依套件清單。

| 套件／元件 | 目前版本 | 授權與原始來源 |
| --- | --- | --- |
| React、React DOM | 19.2.7 | MIT；[React](https://github.com/facebook/react) |
| scheduler | 0.27.0 | MIT；[React scheduler](https://github.com/facebook/react/tree/main/packages/scheduler) |
| Electron | 45.0.0 | MIT；[Electron](https://github.com/electron/electron) |
| Chromium、Node.js 及 Electron 內含元件 | 隨 Electron 版本 | 各自授權；以 Electron 隨附的 `LICENSES.chromium.html` 與原授權檔為準，不全屬 MIT |
| Vite | 7.3.7 | MIT；[Vite](https://github.com/vitejs/vite)；建置工具 |
| @vitejs/plugin-react | 5.2.0 | MIT；[Vite React plugin](https://github.com/vitejs/vite-plugin-react)；建置工具 |
| electron-builder | 26.18.0 | MIT；[electron-builder](https://github.com/electron-userland/electron-builder)；打包工具，其 NSIS 等工具及其他相依元件各有自己的條款 |
| ws | 8.22.2 | MIT；[ws](https://github.com/websockets/ws)；Electron 版 LCU 事件監聽、本機多人同步服務與整合測試使用，完整授權見安裝套件的 `LICENSE` |
| Wrangler | 4.160.0 | MIT 或 Apache-2.0；[Cloudflare Workers SDK](https://github.com/cloudflare/workers-sdk)；雲端服務建置與部署工具，不隨桌面 App 打包 |
| Miniflare | 5.20261110.0-beta | MIT；[Cloudflare Miniflare](https://github.com/cloudflare/workers-sdk/tree/main/packages/miniflare)；與本次 Wrangler 相容的本機測試 runtime，不隨桌面 App 打包 |
| workerd | 1.20261110.1 | Apache-2.0；[Cloudflare workerd](https://github.com/cloudflare/workerd)；Miniflare 使用的 Workers runtime，不隨桌面 App 打包 |

Windows 產物的執行檔旁提供本聲明與 `LICENSE`。Electron 版的 React、React DOM、scheduler 原授權保留於 `resources/app.asar` 的對應 `node_modules/<套件>/LICENSE`。Electron 桌面版及選配的設定移轉工具保留 `LICENSE.electron.txt` 和 `LICENSES.chromium.html`。以下另附前端 bundle 使用的 React／React DOM／scheduler 完整 MIT 聲明，方便網站與 App 再散布時一併保留。

### React／React DOM／scheduler

```text
MIT License

Copyright (c) Meta Platforms, Inc. and affiliates.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## 原生抽籤主畫面原型

`prototypes/native/` 僅供本機比較。圖示由 `icons.mjs` 將既有五個分路 SVG 的深色配色固定，原始素材權利同上。兩個原型均未整合至正式 Electron 發佈流程。

- WinUI 3 使用 [Microsoft Windows App SDK](https://github.com/microsoft/WindowsAppSDK) 及 Windows SDK BuildTools，版本列於 `winui/Draw.csproj`，依各 NuGet 套件的 Microsoft 授權及第三方聲明使用。
- [GPUI 0.3.0](https://crates.io/crates/gpui/0.3.0) 及 gpui_platform 採 Apache-2.0。`gpui/src/input.rs` 改自該版的 `examples/input.rs`，保留輸入與選取功能，調整深色樣式和 Windows 快捷鍵。Copyright 2022–2025 Zed Industries, Inc.，見 [GPUI 授權](prototypes/native/gpui/LICENSE-GPUI)。其餘 Rust 依賴包含 [rand](https://crates.io/crates/rand) 及 [unicode-segmentation](https://crates.io/crates/unicode-segmentation)，完整版本見 `gpui/Cargo.lock`。
- 測試工具使用 [psutil](https://github.com/giampaolo/psutil)、[pywin32](https://github.com/mhammond/pywin32) 與 [Pillow](https://github.com/python-pillow/Pillow)，未打包進原型。對外發佈前需另行整理各相依套件的授權附件。

## Tauri 2 Windows 桌面版

`src-tauri/` 使用 [Tauri](https://github.com/tauri-apps/tauri)、[serde_json](https://github.com/serde-rs/json)、[reqwest](https://github.com/seanmonstar/reqwest)、[tungstenite](https://github.com/snapview/tungstenite-rs)、[ed25519-dalek](https://github.com/dalek-cryptography/curve25519-dalek)、[windows-rs](https://github.com/microsoft/windows-rs) 等 Rust 套件。完整相依版本見 `src-tauri/Cargo.lock`。封裝時從 Cargo 的 Windows 相依清單產生 `RUST_NOTICES.txt`，列出各版本、來源及對應授權，並包含建置工具。免安裝版再散布時請一併提供此檔。

部分 crate 的授權檔位於上游專案根目錄。封裝腳本另附 [alloc-stdlib 的 BSD-3-Clause 授權](https://github.com/dropbox/rust-alloc-no-stdlib/blob/0a81fd6928ea3b33c8cd484aa4575d50ffb98012/LICENSE) 及 [webview2-rs 的 MIT 授權](https://github.com/wravery/webview2-rs/blob/edc2caf886175ccaebe86078c9cfe1ae2a187328/LICENSE)。MPL-2.0 套件使用相同版本的 Mozilla Public License，相關原始碼可由各套件的版本連結取得。

程式圖示取自專案既有的 `public/dice-128.png`。Windows 使用系統的 Microsoft Edge WebView2 Runtime，未附帶 Runtime 安裝程式。安裝版使用 electron-builder 提供的 NSIS 與 WinShell 外掛，封裝驗證使用 7-Zip。記憶體測試使用 psutil，未隨程式打包。

## 英雄聯盟抽籤工具 Windows 版

`src-gpui/` 採用 [GPUI Kit 1.1.0](https://crates.io/crates/gpui-kit/1.1.0)、[GPUI 0.3.0](https://crates.io/crates/gpui/0.3.0) 及 [GPUI Component 1.1.0](https://crates.io/crates/gpui-component/1.1.0)，三者均採 Apache-2.0。預設圖示來自 [gpui-kit-assets 1.1.0](https://crates.io/crates/gpui-kit-assets/1.1.0)，隨附的 `LICENSE-LUCIDE` 包含 Lucide 的 ISC 聲明與源自 Feather 的圖示適用的 MIT 聲明。

原生介面沿用上列英雄資料、五個分路 SVG，以及由 `src/components/UiIcon.jsx` 轉換的介面圖示。原始素材、遊戲及品牌標誌仍適用前述各自條款。

完整相依版本見 `src-gpui/Cargo.lock`。`scripts/package-gpui.mjs` 依 Windows x64 的 Cargo 相依清單產生 `RUST_NOTICES.txt`，收錄各版本來源、授權識別和套件隨附的授權文字。測試包限本機驗證，對外散布前須另核對未隨套件附上授權檔的項目。

## 再散布

再散布本專案原始碼或建置產物時，請一併保留 `LICENSE`、本聲明及相關第三方原授權。MIT 僅授予本專案有權授權的部分，不授予 Riot 商標、遊戲素材或第三方套件超出其原條款的權利。
