import React, { useEffect } from 'react';
import { AppShell, useDrawSession } from './App.jsx';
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
  return <AppShell session={session} sync={sync} shortcuts={shortcuts}>
    {view.active
      ? <SyncRoomPanel key={sync.localSession} {...session} {...{ view, sync, lobby, application }} />
      : <>
        {dialog !== 'entry' && <Notice tone="warning" id="sync-ended">{sync.error}</Notice>}
        <RoleDraw desktop {...session} {...{ board, lobby, openRoom }} roomReady={sync.available && !sync.initializing} />
        {dialog === 'entry' && <RoomEntry {...{ sync, lobby, board, prefs }} onClose={closeRoomEntry} />}
      </>}
  </AppShell>;
}
