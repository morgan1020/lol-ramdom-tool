<img src="public/dice-128.png" width="64" alt="骰子圖示" />

# 英雄聯盟抽籤工具

五個人開黑，只有一個人想走中路？先幫他指定中路，其他四人按一次就能抽完。想碰運氣，也可以讓全隊隨機。

**[線上使用](https://lol-ramdom-tool.pages.dev/)** · [Windows 下載](#網站與-windows-app) · [操作說明](docs/guide.md) · [抽籤機率](docs/draw-rules.md)

![新版網站以三人隊伍示範主位、副位、指定位置與分享結果](docs/images/web-draw.png)

## 開一場

1. 在網站連續輸入玩家名稱，按 Enter 加入。Windows App 也能跟隨 LoL 組隊大廳。
2. 確認 1～5 人的名單。可在個別玩家下方指定主位，其餘玩家維持隨機。
3. 按「開始抽籤」。滿五人時每人一條路，未滿五人時每人多一個副位。結果可複製，也可用自己的 Discord Webhook 分享。

每輪獨立抽籤，可能連續抽到同一路。歷史統計顯示各分路的點數與比例，不影響下一輪。想隨機決定要玩誰，切到「抽英雄」即可。

## 網站與 Windows App

| 功能 | 網站 | Windows App Beta 4 |
| --- | --- | --- |
| 手動名單、抽分路與抽英雄 | ✓ | ✓ |
| 統計、備份、Discord 分享 | ✓ | ✓ |
| 跟隨 LoL 大廳、選擇性套用自己的分路 | — | ✓ |
| 好友同步、記住裝置、縮至系統匣 | — | 需相容的房間服務才能同步 |

**Windows x64 v1.5.0-beta.4**　[安裝版](https://github.com/morgan1020/lol-ramdom-tool/releases/download/v1.5.0-beta.4/LOL-Random-Tool-1.5.0-beta.4-Windows-Setup.exe) · [免安裝版](https://github.com/morgan1020/lol-ramdom-tool/releases/download/v1.5.0-beta.4/LOL-Random-Tool-1.5.0-beta.4-Windows.exe) · [更新說明與 SHA-256](https://github.com/morgan1020/lol-ramdom-tool/releases/tag/v1.5.0-beta.4)

**穩定版 v1.4.3**　[安裝版](https://github.com/morgan1020/lol-ramdom-tool/releases/download/v1.4.3/LOL-Random-Tool-1.4.3-Windows-Setup.exe) · [免安裝版](https://github.com/morgan1020/lol-ramdom-tool/releases/download/v1.4.3/LOL-Random-Tool-1.4.3-Windows.exe) · [版本紀錄](https://github.com/morgan1020/lol-ramdom-tool/releases)

Beta 4 下載檔已內建新版好友同步服務。Beta 4 沿用 Beta 3 的房間服務，Beta 2 及更早的測試版請先更新。穩定版 v1.4.3 不含好友同步。Windows 版手動更新，無需另裝 Node.js。網站與 App 的資料各自保存在裝置上，可用統計備份搬移。

平常只要一個人開 App 就能替全隊抽。想讓部分朋友自行套用分路，再開啟[好友同步](docs/multiplayer-cloud.md)。沒裝 App 的朋友仍能參加，手動換路即可。

## 參與開發

使用 React、Vite 和 Electron。請使用 Node.js 22.12 以上。

```sh
npm ci
npm run dev
```

一個人也能試玩多人同步。執行 `npm run room:sandbox`，在[多人測試沙盒](docs/guide.md#多人測試沙盒)控制 1～5 位模擬玩家、切換換路方式或測試斷線重連。想從頭手動建房、核准隊友，可執行 `npm run room:demo`。開發、測試與打包方式見[開發說明](docs/guide.md#開發)與[協作規範](AGENTS.md)。

## 授權與致謝

本專案可授權的程式碼與原創文件採用 [MIT License](LICENSE)。Riot Data Dragon、CommunityDragon 素材及第三方套件保留各自條款，詳見[第三方聲明](THIRD_PARTY_NOTICES.md)。

本工具為非官方玩家專案，未獲 Riot Games 贊助或認可。客戶端介面可能隨遊戲更新而變動。[Riot 產品登記紀錄](docs/riot-registration.md)記載的是當時的申請進度。跨電腦、真實多人遊戲與乾淨 Windows 安裝仍需另行驗收。
