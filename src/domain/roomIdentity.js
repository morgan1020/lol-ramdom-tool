// Device keys are scoped to a service and local account by the desktop app.
// The server checks a fresh signature on each socket (including resume). It
// never accepts a claimed fingerprint from a join or a roster update.
export const isDeviceId = value => typeof value === 'string' && /^[a-f0-9]{64}$/.test(value);

export function deviceMessage(challenge, request) {
  return new TextEncoder().encode(JSON.stringify([
    'lol-draw/device-v2', challenge, request.type, request.roomId, request.name,
    request.teamKey, request.expectedHost, request.handshakeToken ?? request.token, ...(request.group ? [request.group] : [])
  ]));
}

export function deviceProof(challenge, request) {
  if (request.device === undefined) return null;
  const { key, signature } = request.device ?? {};
  if (!isDeviceId(challenge) || !isDeviceId(key) || typeof signature !== 'string' || !/^[a-f0-9]{128}$/.test(signature)) {
    throw new Error('裝置驗證資料不完整');
  }
  const bytes = hex => Uint8Array.from(hex.match(/../g), part => parseInt(part, 16));
  return { deviceId: key, key: bytes(key), signature: bytes(signature), message: deviceMessage(challenge, request) };
}

// Discovery returns a room-specific digest, not a cross-room device identifier.
export function hostTag(roomId, deviceId, digest) {
  return deviceId ? digest(JSON.stringify(['lol-draw/host-v2', roomId, deviceId])) : undefined;
}

export function verifyExpectedHost(request, deviceId, tag) {
  if (request.expectedHost !== undefined &&
    (!deviceId || !request.teamKey || !isDeviceId(tag) || request.expectedHost !== tag)) {
    throw new Error('主持人裝置已變更，請重新確認房間');
  }
}
