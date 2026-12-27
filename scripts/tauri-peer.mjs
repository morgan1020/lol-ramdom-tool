// Delegate all native operations to the existing Electron sandbox fixture.
// Keep the test invisible, including the second window created on restore.
import { app } from 'electron';

app.on('browser-window-created', (_, win) => { win.show = () => {}; });
await import('./sync-room-ui-app.js');
