import { extractFile, listPackage } from '@electron/asar';
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import { DesktopDataStore } from '../src/desktop/dataStore.js';

const pkg = JSON.parse(readFileSync('package.json'));
const preview = process.argv.includes('--preview');
const configured = process.argv.includes('--configured');
assert.ok(!(preview && configured));
const root = preview ? 'release/v2/preview' : path.join('release', pkg.version + (configured ? '-configured' : ''));
const unpacked = path.join(root, 'win-unpacked');
const archive = path.join(unpacked, 'resources/app.asar');
const manifest = JSON.parse(extractFile(archive, 'package.json'));
assert.equal(manifest.name, preview ? 'lol-draw-v2-preview' : pkg.name);
if (preview) assert.equal(manifest.productName, 'LOL-Draw-v2-Preview');
assert.equal(manifest.version, pkg.version);
assert.equal(manifest.main, pkg.main);
const serviceFile = path.join(unpacked, 'resources/room-service.json');
assert.equal(existsSync(serviceFile), configured);
if (configured) {
  const expected = JSON.parse(readFileSync(path.join(root, 'room-service.json')));
  assert.match(expected.url, /^wss:\/\/[a-z0-9.-]+\/rooms$/i);
  assert.deepEqual(JSON.parse(readFileSync(serviceFile)), { url: expected.url });
}
for (const file of ['LICENSE', 'THIRD_PARTY_NOTICES.md']) {
  const source = configured && file === 'THIRD_PARTY_NOTICES.md' ? path.join(root, file) : file;
  assert.deepEqual(readFileSync(path.join(unpacked, file)), readFileSync(source));
}
const files = listPackage(archive).map(name => name.slice(1));
assert.ok(files.includes(path.normalize('node_modules/ws/LICENSE')));
assert.ok(!files.some(name => /(?:^|[\\/])(?:\.git|\.env|release|prototypes|room-trust\.bin)(?:$|[\\/])/.test(name)));
for (const dir of ['src/desktop', 'src/domain', 'dist']) {
  for (const entry of readdirSync(dir, { recursive: true, withFileTypes: true })) {
    if (!entry.isFile()) continue;
    const file = path.join(entry.parentPath, entry.name);
    assert.ok(extractFile(archive, file).equals(readFileSync(file)), file);
  }
}
console.log(manifest.productName || pkg.build.productName, manifest.version, 'ASAR verified');
const profile = process.argv.slice(2).find(arg => !arg.startsWith('--'));
if (profile) {
  assert.equal(path.dirname(path.resolve(profile)), path.resolve('release/v2'));
  assert.match(path.basename(profile), /^package-check-[a-zA-Z0-9_-]+$/);
  const store = new DesktopDataStore({ directory: path.join(profile, 'data'), encryption: { isEncryptionAvailable: () => false } });
  await store.initialize({});
  await store.savePreferences({ closeAction: 'quit' });
}
