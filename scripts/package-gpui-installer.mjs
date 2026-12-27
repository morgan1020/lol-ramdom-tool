// Use the existing Windows upgrade identity with a native, allow-listed payload.
import { build, Platform, Arch } from 'electron-builder';
import { createHash } from 'node:crypto';
import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import assert from 'node:assert/strict';

const root = resolve(import.meta.dirname, '..');
const version = readFileSync(join(root, 'src-gpui/Cargo.toml'), 'utf8').match(/^version = "([0-9a-z.-]+)"$/m)[1];
const output = join(root, 'release', 'gpui-' + version);
const binary = 'LOL-Random-Tool-' + version + '-Windows-x64.exe';
const setup = 'LOL-Random-Tool-' + version + '-Windows-Setup.exe';
const digest = file => createHash('sha256').update(readFileSync(join(output, file))).digest('hex');
const sums = readFileSync(join(output, 'SHA256SUMS.txt'), 'utf8').trim().split(/\r?\n/).filter(line => !line.endsWith('  ' + setup));
const files = [binary, 'LICENSE', 'THIRD_PARTY_NOTICES.md', 'RUST_NOTICES.txt'];
for (const file of files) assert.ok(sums.includes(digest(file) + '  ' + file));
const stage = mkdtempSync(join(output, '.native-'));
try {
  for (const file of files) copyFileSync(join(output, file), join(stage, file === binary ? 'LOL Random Tool.exe' : file));
  await build({
    targets: Platform.WINDOWS.createTarget(['nsis'], Arch.x64),
    projectDir: root, prepackaged: stage, publish: 'never',
    config: { directories: { output }, extraMetadata: { version, description: '英雄聯盟抽籤工具' },
      win: { signAndEditExecutable: false }, nsis: { artifactName: setup, packElevateHelper: false } }
  });
  sums.push(digest(setup) + '  ' + setup);
  writeFileSync(join(output, 'SHA256SUMS.txt'), sums.join('\n') + '\n');
} finally {
  rmSync(stage, { recursive: true, force: true });
}
