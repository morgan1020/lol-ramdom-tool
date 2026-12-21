import { useEffect, useMemo, useRef, useState } from 'react';
import { applyDrawToStats, ensurePlayerStats, groupStatsByPlayerName, sortPlayerNames } from '../domain/stats.js';
import { importStats, parseStatsBackup } from '../domain/statsBackup.js';
import { clearStats, loadStatsState, saveStats } from '../storage/localStats.js';
import { hasDesktopData, importDesktopStats } from '../storage/desktopData.js';

export function useDrawHistory() {
  const [{ stats, warning }, setState] = useState(loadStatsState);
  const current = useRef(stats);
  useEffect(() => window.lolDesktop?.subscribe?.('stats', stats => {
    current.current = stats;
    setState({ stats, warning: '' });
  }), []);
  const queue = useRef(Promise.resolve());
  const [pending, setPending] = useState(0);
  const grouped = useMemo(() => groupStatsByPlayerName(stats), [stats]);
  // Keep the exact history key for future draws even when statistics are
  // grouped by display name. Otherwise a second, untagged record is created.
  const knownNames = useMemo(() => sortPlayerNames(stats), [stats]);
  const statNames = useMemo(() => sortPlayerNames(grouped), [grouped]);

  // Backup imports, incoming room results and manual additions must use the
  // latest committed state. Persistence failures never discard the draw.
  const enqueue = change => {
    setPending(value => value + 1);
    const task = queue.current.then(async () => {
      const next = await change(current.current);
      current.current = next;
      setState({ stats: next, warning: '' });
    });
    queue.current = task.catch(error => {
      setState(previous => ({ ...previous, warning: error.message || '統計未儲存，請檢查儲存空間。' }));
    }).finally(() => setPending(value => value - 1));
    return task;
  };
  return {
    stats, grouped, knownNames, statNames, warning, pending: pending > 0,
    remember: name => enqueue(data => saveStats(ensurePlayerStats(data, name))),
    record: results => enqueue(data => saveStats(applyDrawToStats(data, results))),
    clear: () => enqueue(async () => { await clearStats(); return {}; }),
    importBackup: (text, mode) => enqueue(data => hasDesktopData()
      ? importDesktopStats(text, mode)
      : saveStats(importStats(data, parseStatsBackup(text), mode)))
  };
}
