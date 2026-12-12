import { createPrivateKey, createPublicKey, generateKeyPairSync, randomUUID, sign } from 'node:crypto';
import { mkdir, readFile, rename, unlink, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { deviceMessage, isDeviceId } from '../domain/roomIdentity.js';
import { validateRoomServiceUrl } from '../domain/roomInvitation.js';
import { validateRiotId } from '../domain/syncRoom.js';

const sameProfile = (profile, identity) => profile.serviceUrl === identity.serviceUrl &&
  profile.localId === identity.localId && profile.localName === identity.localName;

function signingKey(encoded) {
  const key = createPrivateKey({ key: Buffer.from(encoded, 'base64'), format: 'der', type: 'pkcs8' });
  if (key.asymmetricKeyType !== 'ed25519') throw new Error('裝置金鑰無效');
  return key;
}

function validate(data) {
  if (data?.version !== 1 || !Array.isArray(data.profiles)) throw new Error('裝置信任資料格式錯誤');
  const ids = new Set();
  for (const profile of data.profiles) {
    if (validateRoomServiceUrl(profile.serviceUrl) !== profile.serviceUrl || validateRiotId(profile.localName) !== profile.localName ||
      !profile.localId || typeof profile.localId !== 'string' || !Array.isArray(profile.peers) ||
      (profile.skipped !== undefined && (!Array.isArray(profile.skipped) || !profile.skipped.every(isDeviceId)))) throw new Error('本機身分格式錯誤');
    signingKey(profile.key);
    for (const peer of profile.peers) {
      if (!peer.id || typeof peer.id !== 'string' || ids.has(peer.id) || !isDeviceId(peer.deviceId) ||
        !peer.playerId || typeof peer.playerId !== 'string' || validateRiotId(peer.name) !== peer.name ||
        typeof peer.canAutoJoin !== 'boolean' || typeof peer.canApprove !== 'boolean') throw new Error('信任裝置格式錯誤');
      ids.add(peer.id);
    }
  }
  return data;
}

// The entire file is encrypted, including player IDs. It is never included in
// statistics exports. A failure disables trust without touching other App data.
export class RoomTrustStore {
  constructor(directory, encryption) {
    this.file = path.join(directory, 'room-trust.bin');
    this.encryption = encryption;
    this.available = false;
    this.error = '';
    this.ready = this.load();
    this.queue = this.ready;
  }

  async load() {
    try {
      if (!this.encryption?.isEncryptionAvailable() ||
        (process.platform === 'linux' && this.encryption.getSelectedStorageBackend?.() === 'basic_text')) return;
      const bytes = await readFile(this.file).catch(error => {
        if (error.code !== 'ENOENT') throw error;
        return null;
      });
      this.data = bytes ? validate(JSON.parse(await this.encryption.decryptString(bytes))) : { version: 1, profiles: [] };
      this.available = true;
    } catch {
      this.error = '無法讀取受信任裝置，已暫停自動加入並保留原檔。';
    }
  }

  update(change) {
    const task = this.queue.then(async () => {
      if (!this.available) throw new Error('無法使用裝置信任');
      const next = structuredClone(this.data);
      if (!change(next)) return;
      const temp = this.file + '.' + randomUUID() + '.tmp';
      try {
        const bytes = await this.encryption.encryptString(JSON.stringify(validate(next)));
        await mkdir(path.dirname(this.file), { recursive: true });
        await writeFile(temp, bytes, { flag: 'wx', mode: 0o600, flush: true });
        await rename(temp, this.file);
        this.data = next;
      } catch {
        this.available = false;
        this.error = '受信任裝置變更未儲存，已暫停自動加入。請重新開啟後確認。';
        throw new Error(this.error);
      } finally {
        await unlink(temp).catch(() => {});
      }
    });
    this.queue = task.catch(() => {});
    return task;
  }

  async device(identity) {
    await this.update(data => {
      if (data.profiles.some(profile => sameProfile(profile, identity))) return false;
      const { privateKey } = generateKeyPairSync('ed25519');
      const key = privateKey.export({ format: 'der', type: 'pkcs8' }).toString('base64');
      data.profiles.push({ ...identity, key, peers: [] });
      return true;
    });
    const secret = signingKey(this.data.profiles.find(profile => sameProfile(profile, identity)).key);
    const key = Buffer.from(createPublicKey(secret).export({ format: 'jwk' }).x, 'base64url').toString('hex');
    return {
      key,
      sign(challenge, request) {
        return { key, signature: sign(null, deviceMessage(challenge, request), secret).toString('hex') };
      }
    };
  }

  list() {
    return this.available ? this.data.profiles.flatMap(({ serviceUrl, localName, peers }) =>
      peers.map(({ id, name, canAutoJoin, canApprove }) => ({ id, name, localName, serviceUrl, canAutoJoin, canApprove }))) : [];
  }

  peers(identity) {
    if (!this.available || !identity) return [];
    return this.data.profiles.find(profile => sameProfile(profile, identity))?.peers ?? [];
  }

  skipped(identity, digest) {
    return this.available && this.data.profiles.find(profile => sameProfile(profile, identity))?.skipped?.includes(digest);
  }

  skip(identity, digest) {
    return this.update(data => {
      const profile = data.profiles.find(profile => sameProfile(profile, identity));
      if (!profile?.peers.some(peer => peer.canAutoJoin) || profile.skipped?.includes(digest)) return false;
      profile.skipped = [digest, ...(profile.skipped ?? [])].slice(0, 16);
      return true;
    });
  }

  remember(identity, member, playerId, asHost) {
    return this.update(data => {
      const { peers } = data.profiles.find(profile => sameProfile(profile, identity));
      const index = peers.findIndex(peer => peer.playerId === playerId || peer.name === member.name);
      const existing = peers[index];
      // A replacement device never inherits the other direction of trust.
      const same = existing?.deviceId === member.deviceId && existing.name === member.name && existing.playerId === playerId;
      const peer = { id: same ? existing.id : randomUUID(), name: member.name, deviceId: member.deviceId, playerId,
        canAutoJoin: !asHost || (same && existing.canAutoJoin), canApprove: asHost || (same && existing.canApprove) };
      if (index === -1) peers.push(peer);
      else peers[index] = peer;
      return true;
    });
  }

  forget(id) {
    return this.update(data => {
      for (const { peers } of data.profiles) {
        const index = peers.findIndex(peer => peer.id === id);
        if (index !== -1) { peers.splice(index, 1); return true; }
      }
      throw new Error('找不到受信任的裝置');
    });
  }
}
