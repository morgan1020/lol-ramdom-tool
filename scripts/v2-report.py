import json
from pathlib import Path
from statistics import median
root = Path('release/v2')
def load(p):
    return json.loads(p.read_text())
before, after = [[load(root / f'{key}{i}.json') for i in range(1, 4)] for key in ('base', 'new')]
lcu = sum([load(root.parent / 'lcu-bench' / f'integrated{i}.json') for i in range(1, 4)], [])
lines = ['# Windows x64 實測結果', '',
    '同一台電腦，Electron 45，1040 × 760，硬體加速。依序跑舊、新、新、舊、舊、新，每輪獨立資料，五人合成大廳。基準是改動前 1.5.0-beta.4 工作區副本。新版是重構過程的整合建置，後續又補了帳號綁定、離線清理和抽英雄狀態還原。', '',
    '使用 psutil 量整棵程序樹。一般情境等待 1.5 秒後採樣六次，每次間隔 0.3 秒。啟動情境從五人卡片就緒開始採樣。循環情境在縮入後等待至少 0.55 秒，確認舊 Renderer PID 消失，再取兩次短樣本。每輪記憶體取中位數，以下再取三輪中位數。記憶體及 GPU 欄為 MiB，私人提交為 Private Bytes，工作集加總含共享頁面。GPU 用 Windows PDH 讀取。CPU 是樣本期間 user + system 的毫秒及單核心百分比，短視窗、程序計時精度、控制腳本和同機其他測試會帶來雜訊，0 代表未量到增量。', '',
    '多人閒置使用同一程序內的本機服務與一個已連線 App、四個手動席位。遊戲中及未開 LoL 欄位用合成大廳回傳不同的不可用狀態，視窗仍開著。只代表 App 端模擬穩態，沒有實際遊戲、PowerShell 或 LoL 消耗。不能據此推算 FPS。', '',
    '|情境|版本|USS|私人提交|工作集|CPU ms|CPU %|GPU 專用|GPU 共用|程序|',
    '|---|---|---:|---:|---:|---:|---:|---:|---:|---:|']
for stage, label in [('startup','啟動'),('idle','主畫面'),('draw','五人結果'),('tray','系統匣'),('restore','還原'),('sync','多人連線'),('game','遊戲中模擬'),('offline','無 LoL 模擬'),('cycle1','循環 1'),('cycle10','循環 10'),('cycle20','循環 20'),('end','最後還原')]:
    for key, rows in [('舊',before), ('新',after)]:
        vals = [median(r[stage][k] for r in rows) for k in ['uss','commit','rss','cpuMs','pct','dedicated','shared','processes']]
        lines.append(f'|{label}|{key}|' + '|'.join(f'{v:.2f}' for v in vals)+'|')
lines += ['', '## 啟動與還原', '', '從啟動 Electron 到五人卡片就緒。還原從 second-instance 到視窗可見並讀回相同結果，不含免安裝包解壓。六輪皆驗證 20 次結果一致與結束後最後一組程序沒有殘留。', '']
for label, rows in [('舊',before),('新',after)]:
    values = [median(r[stage]['ms'] for r in rows) for stage in ['startup','restore']]
    times = median(median(r['end']['times']) for r in rows)
    lines.append(f"- {label}版啟動 {values[0]:.1f} ms，首次還原 {values[1]:.1f} ms，循環還原 {times:.1f} ms。")
lines += ['', '連續重建後 USS 有起伏，無持續單調上升。短時間測試無法排除長時間洩漏。重新載入 Vite 資源、React 與 Electron Renderer 有成本。前景多數階段無節省，主要效益集中在系統匣。', '', '## LCU 連線對照', '',
    '分開的 Node.js 程序共用同一個本機 HTTPS／WSS 模擬伺服器，三輪。冷啟及建立訂閱後才開始計時，延遲從更換一名隊員到完整名單核對完成，包含新版 40 ms 事件合併，不含畫面繪製。計數不含 WebSocket 心跳與訊框。', '',
    '|情境|方法|HTTPS 次數|CPU ms|單核心 %|偵測次數|延遲中位 ms|P95 ms|',
    '|---|---|---:|---:|---:|---:|---:|---:|']
for stage in ['idle', 'active']:
    for mode in ['poll', 'push']:
        rows = [r for r in lcu if r['stage']==stage and r['mode']==mode]
        assert len(rows)==3 and not any(r['errors'] for r in rows)
        lags = sorted(sum([r.get('lags',[]) for r in rows], []))
        assert not lags or len(lags)==36
        timing = f'{median(lags):.2f}|{lags[-2]:.2f}' if lags else '—|—'
        lines.append('|%s|%s|%d|%.1f|%.3f|%d|%s|' % ('閒置 65 秒' if stage=='idle' else '約 52 秒換人 12 次',mode,median(r['requests'] for r in rows),median(r['cpuMs'] for r in rows),median(100*r['cpuMs']/r['elapsed'] for r in rows),len(lags),timing))
lines += ['', '未開 LoL 時另測三次唯讀程序檢查。Windows PowerShell 啟動與 CIM 共 700、625、656 ms，tasklist 為 408、384、370 ms。新版未找到程序時略過 PowerShell，已連線時沿用探測器的連線。未量到真實客戶端登入後的端到端成本。', '',
          '原始紀錄見同目錄 base1～3.json、new1～3.json 與 ../lcu-bench/integrated1～3.json。']
(root/'performance.md').write_text('\n'.join(lines)+'\n',encoding='utf-8')
