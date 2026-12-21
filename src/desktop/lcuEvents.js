import WebSocket from 'ws';

const paths = ['/lol-lobby/v2/lobby', '/lol-gameflow/v1/gameflow-phase', '/lol-summoner/v1/current-summoner'];
const topics = new Map(paths.map(path => ['OnJsonApiEvent' + path.replaceAll('/', '_'), path]));

// Treat events as invalidations only. Never accept a socket event as an identity or a write authorization.
export function watchClient(wake, Socket = WebSocket, now = Date.now) {
  let socket, client, heartbeat, ready = false, retry = 0, failures = 0;
  function stop() {
    clearInterval(heartbeat);
    const old = socket;
    socket = client = undefined;
    ready = false;
    old?.terminate();
  }
  function update(connection) {
    if (socket && connection === client) return;
    stop();
    if (!connection || now() < retry) return;
    client = connection;
    const ws = socket = new Socket('wss://127.0.0.1:' + client.port + '/', {
      auth: 'riot:' + client.password, rejectUnauthorized: false, handshakeTimeout: 4000,
      maxPayload: 1048576, perMessageDeflate: false
    });
    let alive = true;
    function lost() {
      if (ws !== socket) return;
      retry = now() + Math.min(30000, 2000 * 2 ** Math.min(4, failures++));
      stop();
      wake();
    }
    ws.on('error', lost);
    ws.on('close', lost);
    ws.on('pong', () => { alive = true; });
    ws.on('open', () => {
      if (ws !== socket) return;
      for (const topic of topics.keys()) ws.send(JSON.stringify([5, topic]));
      ready = true;
      heartbeat = setInterval(() => {
        if (!alive) return lost();
        alive = false;
        ws.ping();
      }, 15000);
      wake();
    });
    ws.on('message', data => {
      if (ws !== socket) return;
      try {
        const [kind, topic, event] = JSON.parse(data.toString());
        if (kind === 4) return lost();
        if (kind === 8 && topics.has(topic) && topics.get(topic) === event?.uri) {
          failures = 0;
          wake(event.uri);
        }
      } catch { lost(); }
    });
  }
  return { update, ready: () => ready, reset() { stop(); retry = failures = 0; } };
}
