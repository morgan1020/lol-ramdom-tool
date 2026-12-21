import React, { useEffect } from 'react';
import { AppShell, useDrawSession } from './App.jsx';
import { CloseWindowDialog } from './components/CloseWindowDialog.jsx';
import { ConfirmDialog } from './components/ModalFrame.jsx';
import { Notice } from './components/Controls.jsx';
import { RoleDraw } from './components/RoleSetup.jsx';
import { RoomEntry } from './components/RoomEntry.jsx';
import { SyncRoomPanel } from './components/SyncRoomPanel.jsx';
import { roomView } from './domain/roomFlow.js';
import { useLobby } from './hooks/useLobby.js';
import { useAutoJoin, useRoomApplication } from './hooks/useRoomEffects.js';
import { useSoloDraw } from './hooks/useSoloDraw.js';
import { useSyncRoom } from './hooks/useSyncRoom.js';

export default function DesktopApp({ initialData }) {
  const session = useDrawSession(initialData);
  const { dialog, setDialog, prefs, close } = session;
  const sync = useSyncRoom();
  const view = roomView(sync);
  const lobby = useLobby(prefs.follow || view.active);
  const application = useRoomApplication(sync, view);
  const bg = application.background;
  const delivery = bg.delivery;
  const roomSession = view.active && delivery && (delivery.round === view.result?.id || delivery.state === 'sending')
    ? { ...session, discord: { ...session.discord, status: delivery, sending: delivery.state === 'sending',
      retry: round => window.lolDesktop.background('discord', round) } }
    : session;
  const board = useSoloDraw({
    ...session, lobby, suspended: view.active || sync.busy || sync.connection === 'connecting'
  });
  useAutoJoin({ sync, prefs, lobby, paused: Boolean(dialog) || board.working || prefs.saving });
  useEffect(() => {
    if (view.active && dialog === 'entry') setDialog(null);
  }, [view.active, dialog, setDialog]);

  const openRoom = () => { sync.clearError(); setDialog('entry'); };
  const closeRoomEntry = () => { sync.clearError(); close(); };
  const shortcuts = view.active
    ? Boolean(view.result && !sync.busy && !application.working)
    : Boolean(board.result && !board.busy);
  return <>
    <AppShell session={roomSession} sync={sync} shortcuts={shortcuts}>
      {prefs.prompt && <ConfirmDialog variant="primary" cancel={prefs.prompt.kind === 'group' ? '暫不啟用' : '取消'} title={prefs.prompt.kind === 'apply' ? '啟用自動套用分路？' : '啟用好友自動同步？'}
        confirm={prefs.prompt.kind === 'apply' ? '確認啟用' : '啟用同步'} onConfirm={() => prefs.answer(true)} onCancel={() => prefs.answer(false)}>
        {prefs.prompt.kind === 'apply' ? '抽籤後將自動修改 LoL 客戶端的分路偏好，包含好友同步的抽籤結果。'
          : '加入 LoL 大廳後，將自動與同大廳使用本工具的玩家同步抽籤結果。首次配對請核對裝置指紋。'}
      </ConfirmDialog>}
      <Notice tone="warning" id="background-warning">{bg.warning || bg.problem}</Notice>
      {view.active
        ? <SyncRoomPanel key={sync.localSession} {...roomSession} {...{ view, sync, lobby, application }} />
        : <>
          {dialog !== 'entry' && <Notice tone="warning" id="sync-ended">{sync.error}</Notice>}
          <RoleDraw desktop {...session} {...{ board, lobby, openRoom }} roomReady={sync.available && !sync.initializing} />
          {dialog === 'entry' && <RoomEntry {...{ sync, lobby, board, prefs }} onClose={closeRoomEntry} />}
        </>}
    </AppShell>
    <CloseWindowDialog prefs={prefs} />
  </>;
}
