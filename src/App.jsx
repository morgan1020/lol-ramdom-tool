import React, { lazy, Suspense, useEffect, useState } from 'react';
import { IconButton, Notice } from './components/Controls.jsx';
import { navigateTabs } from './components/ModalFrame.jsx';
import { ProjectLinks } from './components/ProjectLinks.jsx';
import { RoleDraw } from './components/RoleSetup.jsx';
import { SettingsDialog } from './components/SettingsDialog.jsx';
import { StatsModal } from './components/StatsModal.jsx';
import { ToastHost } from './components/ToastHost.jsx';
import { UiIcon } from './components/UiIcon.jsx';
import { useDiscordSync } from './hooks/useDiscordSync.js';
import { useDrawHistory } from './hooks/useDrawHistory.js';
import { useDrawShortcuts } from './hooks/useDrawShortcuts.js';
import { usePreferences } from './hooks/usePreferences.js';
import { useSoloDraw } from './hooks/useSoloDraw.js';
import { dismissNotice, toastStore } from './notifications.js';
import './styles.css';

const ChampionDrawPanel = lazy(() => import('./components/ChampionDrawPanel.jsx').catch(() => ({
  default: () => <Notice tone="error">無法載入英雄池。請確認網路後重新整理，分路抽籤仍可使用。</Notice>
})));

function AppHeader({ tool, changeTool, open, prefs }) {
  return <header className="app-header">
    <div className="brand"><img src="/dice-128.png" alt="" /><span>英雄聯盟抽籤</span></div>
    <nav className="tool-tabs" role="tablist" aria-label="工具模式" onKeyDown={navigateTabs}>
      {[['roles', '抽分路'], ['champions', '抽英雄']].map(([id, label]) =>
        <button key={id} id={'tab-' + id} type="button" role="tab" aria-selected={tool === id}
          aria-controls="workspace" tabIndex={tool === id ? 0 : -1} onClick={() => changeTool(id)}>{label}</button>)}
    </nav>
    <div className="app-tools">
      <button type="button" className="btn btn-quiet" title="歷史統計" aria-label="歷史統計" onClick={() => open('stats')}>
        <UiIcon name="stats" /><span>歷史統計</span>
      </button>
      <IconButton icon={prefs.theme === 'dark' ? 'sun' : 'moon'} label="切換深淺色模式"
        disabled={prefs.saving} onClick={prefs.toggleTheme} />
      <IconButton label="設定" icon="settings" onClick={() => open('data')} />
    </div>
  </header>;
}

export function useDrawSession(initialData) {
  const [tool, setTool] = useState(initialData?.board?.tool ?? 'roles');
  useEffect(() => { if (initialData) window.lolDesktop.saveBoard?.({ tool }); }, [tool, initialData]);
  const [dialog, setDialog] = useState(null);
  const prefs = usePreferences(initialData);
  const history = useDrawHistory();
  const discord = useDiscordSync();
  return {
    tool, setTool, dialog, setDialog, initialData, prefs, history, discord,
    close: () => setDialog(null), manageDiscord: () => setDialog('discord')
  };
}

export function AppShell({ session, sync, children, shortcuts }) {
  const { tool, setTool, dialog, setDialog, prefs, history, discord, close, initialData } = session;
  const [visitedChampions, setVisitedChampions] = useState(tool === 'champions');
  useDrawShortcuts(tool === 'roles' && !dialog && shortcuts);
  function changeTool(next) {
    if (next === 'champions') setVisitedChampions(true);
    setTool(next);
  }
  useEffect(() => {
    for (const item of toastStore.getSnapshot()) {
      if (item.type === 'success' || ['webhook-editor', 'data-action', 'select-error'].includes(item.id)) dismissNotice(item.id);
    }
  }, [tool, dialog]);
  return <div className="app-shell">
    <AppHeader tool={tool} changeTool={changeTool} open={setDialog} prefs={prefs} />
    <main id="workspace" role="tabpanel" aria-labelledby={'tab-' + tool}>
      <div hidden={tool !== 'roles'}>
        <Notice tone="warning" id="history-warning">{history.warning}</Notice>
        {children}
      </div>
      {visitedChampions && <div hidden={tool !== 'champions'}>
        <Suspense fallback={<p role="status">載入英雄池…</p>}><ChampionDrawPanel saved={initialData?.board?.hero} /></Suspense>
      </div>}
    </main>
    <footer className="credits">
      <span>資料來源　<a href="https://developer.riotgames.com/docs/lol#data_dragon" target="_blank" rel="noreferrer">Riot Data Dragon</a>
        <span aria-hidden="true"> · </span><a href="https://www.communitydragon.org/" target="_blank" rel="noreferrer">CommunityDragon</a></span>
      {!initialData && <ProjectLinks />}
    </footer>
    {dialog === 'stats' && <StatsModal history={history} onClose={close} />}
    {['discord', 'data'].includes(dialog) && <SettingsDialog initialTab={dialog} onClose={close}
      {...{ prefs, sync, discord, history, initialData }} />}
    <ToastHost />
  </div>;
}

export default function WebApp() {
  const session = useDrawSession();
  const board = useSoloDraw(session);
  return <AppShell session={session} shortcuts={!board.busy && Boolean(board.result)}>
    <RoleDraw {...session} board={board} />
  </AppShell>;
}
