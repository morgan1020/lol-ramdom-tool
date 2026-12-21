// Closing a renderer leaves the room running. Only app shutdown releases it.
export function bindAppShutdown({ app, background, windowTray, lobby, syncRoom, store, timeoutMs = 3000 }) {
  let exiting = false;
  app.on('before-quit', event => {
    event.preventDefault();
    if (exiting) return;
    exiting = true;
    background.stop();
    windowTray.dispose();
    lobby.detach();

    let finished = false;
    function finish() {
      if (finished) return;
      finished = true;
      clearTimeout(timer);
      try { syncRoom.client.disconnect(); }
      finally { app.exit(0); }
    }
    const timer = setTimeout(finish, timeoutMs);
    void Promise.allSettled([Promise.resolve().then(() => syncRoom.depart()), store.queue]).then(finish);
  });
  return { get exiting() { return exiting; } };
}
