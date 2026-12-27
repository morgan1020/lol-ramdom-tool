# Morgan UI

Windows 桌面元件庫，使用 GPUI Kit 1.1.0。Gallery 與抽籤工具編譯時共用同一份 Rust 原始碼。Gallery 只有記憶體內的示範資料，沒有儲存偏好、讀取遊戲、呼叫同步服務或傳送訊息的功能。

## 如何描述要改的地方

可以直接用「頁面、元件、動作、感受」說明。例如「圖示動態的隨機，展開時兩支箭頭分不太清楚」或「深色模式的次要文字看不清楚」。如果只希望改某個產品，說明「只有抽籤工具」即可。

| Gallery 位置或需求 | 共用實作 | 驗收重點 |
| --- | --- | --- |
| 圖示動態的輪廓、筆畫 | src/art.rs | 同一個圖形在深淺色、17 至 26 px 都能辨識 |
| 圖示速度、方向與收尾 | src/motion.rs 的 Icons、duration | 只動圖形，保持文字與點擊區固定 |
| 按鈕層級、欄位、開關、導覽 | src/lib.rs 的 Button、input、switch_row、pill、nav | 主要操作突出，停用保持中性，移除採警示文字 |
| 下拉選單 | dropdown_state、dropdown | Gallery 第三頁可試選排序方式，選完收合，Esc 取消 |
| 選單、卡片、對話框與訊息 | menu_surface、card、workspace、dialog、toast、enter | 開啟時 180 ms 淡入上移，同一個操作只有一個主要入口 |
| 日夜模式、色彩與文字 | ThemeColors、FONT、txt、label、section | 內文與底色對比至少 4.5 比 1，顏色之外保留文字提示 |
| 統計長條 | chart_color、meter | 依序展開，總長 460 ms，值限制在 0 至 1 |
| 標題列、縮小、還原、關閉 | src/chrome.rs 的 caption_buttons | Windows 負責原生按鈕行為，宿主決定關閉偏好 |

圖示頁提供 14 個懸停與點擊動態。齒輪用八個等角齒，860 ms 轉一圈，沒有輔助定位點。加號繞中心轉 90 度。隨機箭頭以水平軸作雙股翻轉，波形往右推進，箭頭維持朝右。月亮只做輕微傾斜，紙飛機以版面位移往右上飛。Discord、文字、勾號及鎖定保持靜止。每個控制項各自使用穩定的識別碼。懸停中點擊不重播，同畫面不同控制項可以同時動。宿主在每次渲染呼叫 Icons::tick，僅在仍有動畫時要求下一幀，停用動態時傳入 false。

## 引用與驗證

套件可整個目錄移出，未依賴抽籤工具。宿主以 Cargo 相對路徑引入，並使用同版 GPUI Kit。

```toml
[dependencies]
morgan-ui = { path = "../morgan-ui", version = "=0.1.0" }
gpui-kit = "=1.1.0"
```

在本目錄執行下列命令。

```sh
cargo run --release --locked --example gallery
cargo test --release --locked --all-targets
```

完整視窗、主題初始化、欄位狀態及事件接線參考 examples/gallery.rs。新增共用元件時同步加入對應展示頁，並保留精簡的深淺色及減少動態效果驗證。產品專用命令、商業規則、儲存、網路及圖像素材留在宿主。共用外觀更動需分別重建宿主與 Gallery，既有安裝程式不會隨原始碼變動。跨專案需要固定不同版本時，改用各自鎖定的原始碼版本。
