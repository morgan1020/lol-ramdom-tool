# LoL 抽籤工具 1.6.0-beta.1

## Windows 試用

請先閱讀[更新紀錄與升級注意事項](release-notes-1.6.0-beta.1.md)。安裝版與免安裝版沿用原本的 Windows App 資料。先匯出統計，完全結束舊版後再開啟新版。若要從獨立的 LOL-Draw-v2-Preview 移入試玩統計，請使用 JSON 匯出、預覽、匯入。不要搬移加密檔案。

單機抽籤、抽英雄與手動名單不需要同步服務。開啟自動套用會修改本機 LoL 偏好，唯讀試用請保持關閉。同步與套用各自確認。未設定 Discord 時不發送。

- 右上角關閉按鈕預設詢問，可記住選擇。在「設定 → 一般 → 關閉視窗時」可改回每次詢問。
- 縮至系統匣會銷毀視窗。單擊、雙擊、右鍵選單或再啟動可還原。名單、指定、分路結果、英雄選擇保存在主程序記憶體，完全退出後只保留原本的持久資料與設定。
- 遊戲階段不會主動開關視窗。收到背景結果時只在本機顯示分路與套用狀態。Windows 通知權限或勿擾模式可能阻擋通知。
- 新版群組不需要房碼。本次 Beta 候選安裝版及免安裝版已內建獨立的 1.6 Beta 服務。自行執行一般建置指令時不會內建位址。不要將 Beta 指向正式服務測試。

## 同機試玩與安全限制

執行 `npm run room:demo` 可開兩個隔離 App、合成大廳及本機伺服器。兩邊都開啟「好友自動同步」並確認。示範環境已預填模擬套用，所有寫入都是替代操作。要結束示範可在啟動終端按 Ctrl+C。

真實 App 先在 LoL 大廳開啟跟隨，再到「設定 → 好友同步」啟用。若曾設定其他位址，請先在「進階同步設定」核對。啟用時會讀取當前帳號，切換帳號後須重新授權。只有 localhost、127.0.0.1 或 ::1 可使用 ws。僅連線到你信任的服務，服務可以看到同步 Riot ID、裝置公鑰、群組摘要與抽籤結果。

主程序用 partyId、模式、地圖及自訂旗標雜湊定位群組。缺少可用識別會暫停自動群組。路由摘要不能證明成員身分。裝置需簽署一次性挑戰，每個帳號與服務分開保存金鑰。隊長首次核准前請透過語音核對對方顯示的裝置指紋，確認是本人再勾選記住。成員也須核對並記住隊長才能接受自動套用。再次同隊時，現有方向的信任配合本機帳號、玩家識別及完整 Riot ID 才可自動核准。未信任的接任者仍需核對。沒有可信的 Riot 伺服器成員證明，無法保證改造過的客戶端如實陳述所在大廳。未經配對的任意新裝置不會自動取得套用授權。

停用自動同步後，舊版服務可使用「舊版服務與手動配對」。舊版只支援手動房間規則，舊房碼不能加入自動群組。舊雙向授權不會變成新的無條件核准權。

## 背景與協定

- `lcuEvents.js` 在 127.0.0.1 訂閱大廳、遊戲階段、當前召喚師。40 ms 合併事件，事件只觸發重新讀取。HTTPS 定期複查，連線失效則退避重試。無法確認伺服器接受特定事件時，變動可能要等下一次複查。非 Lobby 階段先查階段即停止。程序不存在時用 tasklist，必要時才啟動 PowerShell。
- `background.js` 維持大廳與群組並保存畫面快照。`roomResults.js` 依帳號處理多人抽籤結果、回報套用、排程 Discord 和通知。`windowTray.js` 管理關閉與重建，`syncRoomLifecycle.js` 只在整個 App 結束時清理連線。網站與單機操作仍共用 React 和純 JS 領域規則。原有統計規則不變，多人只由該輪隊長確認抽籤後計分與傳送。
- `syncRoom.js` 共用規則，Node 服務序列化指令，Worker 使用同一 Durable Object 與 alarm。新版分組採用固定路由及完整摘要比對。起初讓 LoL 隊長提早嘗試，服務以第一個成功建立者為準。此機制在高延遲下無法保證 LoL 隊長一定先到。遲到、LoL 隊長變更均不接管。隊長可轉交在線成員。正常離開隨機交接，異常中斷自服務偵測起保留 15 秒。無人接任則結束。
- 指定位置以服務確認的版本為準。成員只能改自己，隊長可改全員。名單變動有既有指定或結果時仍須確認。結果由群組、建立時間和輪次識別。失效或未確認的結果不重送遊戲寫入。若斷線時無法確認操作，請自行檢查遊戲或 Discord。
- 群組協定的 v2 識別與 App 版本號分開管理。上線前需確認對應 Worker、連線限制、隱私告知、Riot 合規性及 Windows 簽章。

## 含服務位址的候選包

建置輸出放在 `release/1.6.0-beta.1-configured/`，與未設定服務的本機包分開。用該目錄的 `build-config.json` 指定 `extraResources`，將只含 `url` 的 `room-service.json` 放入 App 的 resources。設定檔、私人網址及驗證資料不加入 Git。以 `node scripts/v2-verify-package.mjs --configured` 比對封裝內容，再用 `python scripts/v2-verify-package.py --configured` 啟動免安裝版。交付目錄 `Windows-x64/` 只放兩個 EXE、更新紀錄和 SHA-256 清單。

## 後續維護

- 同步入口和「設定 → 好友同步」共用 `GroupSettings`。在兩處修改服務位址都只更新畫面草稿，啟用成功才儲存。自動同步與自動套用分路各自取得同意。轉交抽籤隊長前先核對完整 Riot ID，確認時沿用開啟對話框那一刻的房間版本。
- 主程序收到抽籤成功回覆才記錄多人統計與分享。React 的 `useRoomApplication` 只訂閱狀態及要求重送回報。勿在畫面重新掛載、還原或收到房間廣播時再次計分、分享或套用分路。
- 手動房間仍支援既有邀請與雙向信任配對。新版群組使用大廳識別，兩種配對都由同一套主程序處理抽籤結果。停止跟隨時清除舊大廳快照，下一次跟隨需重新讀取。
- 修改背景或同步流程後，先跑 `npm run room:test`。介面操作用 `npm run room:ui-smoke`，本機多席位、離線與模擬失敗可用 `npm run room:sandbox -- --check`。主程序的視窗與退出測試分別在 `tests/windowTray.test.js`、`tests/syncRoomLifecycle.test.js`。

## 開發及驗證

使用 Node 24 及既有 lockfile。依序執行 `npm ci`、`npm test`、`npm run ui:smoke`、`npm run storage:smoke`、`npm run room:ui-smoke`、`npm run room:cloud:ui-smoke`、`npm run room:cloud:check`。最後一項只做 dry-run。本機 Beta 建置使用 `npm run desktop:build -- --publish never --config.electronDist=node_modules/electron/dist --config.directories.output=release/1.6.0-beta.1`。若需要獨立測試資料目錄，可另用 `npm run v2:preview`，驗證時在下列指令後加上 `--preview`。執行 `node scripts/v2-verify-package.mjs` 核對 ASAR，Windows 安裝 psutil 和 pywin32 後可用 `python scripts/v2-verify-package.py` 做免安裝啟動檢查。

效能對照使用保留於 `release/v2/base` 的舊版 src、dist、package.json。另建 `release/lcu-bench` 並放入本機測試用的 key.pem、cert.pem。請勿提交私鑰或測試 profile。執行 `node scripts/v2-lcu-bench.mjs mock 1`，再換編號 2 和 3。接著 `python scripts/v2-bench.py base1 new1 new2 base2 base3 new3` 及 `python scripts/v2-report.py`，結果在 `release/v2/performance.md`。

本機合成測試無法替代實機驗證。待驗證項目涵蓋不同電腦的 partyId 一致性、增減隊員及換隊長時的穩定性、事件涵蓋、實際重新登入、睡眠喚醒、Windows 通知點擊、跨網路斷線與長時間記憶體趨勢。真實分路及 Discord 傳送須另行授權。

技術調查參考 [League Link 事件路徑範例](https://docs.rs/league-link/latest/league_link/websocket/fn.connect_filtered.html)、[社群 LCU API 索引](https://lcu.kebs.dev/)及 [Riot 開發者文件](https://developer.riotgames.com/docs/lol)。這些資料無法替代實機一致性測試。
