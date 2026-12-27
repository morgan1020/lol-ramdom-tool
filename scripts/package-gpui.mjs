// Local Windows portable bundle. No installer, network upload or app launch.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  copyFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync,
  rmdirSync, writeFileSync
} from 'node:fs';
import { dirname, join, resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
const manifest = join(root, 'src-gpui/Cargo.toml');
const version = readFileSync(manifest, 'utf8').match(/^version = "([0-9a-z.-]+)"$/m)[1];
const variants = ['versioned', 'mutual', 'unified', 'cards', 'pair', 'auto', 'icon', 'quick', 'motion', 'ui'];
const selected = variants.find(name => process.argv.includes('--' + name + '-preview'));
const variant = selected === 'versioned' ? 'gpui-' + version : selected ? 'gpui-' + selected + '-preview' : 'gpui-preview';
const output = join(root, 'release', variant);
const name = selected === 'versioned' ? 'LOL-Random-Tool-' + version + '-Windows-x64' : 'LOL-Random-Tool';
const exe = name + '.exe';
const zip = name + '.zip';
const files = [exe, 'LICENSE', 'THIRD_PARTY_NOTICES.md', 'RUST_NOTICES.txt'];
const options = { cwd: root, windowsHide: true, maxBuffer: 128 * 1024 * 1024 };
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');

function notices(packages) {
  const lines = [
    '英雄聯盟抽籤工具 Windows x64 相依套件（含建置工具）',
    '以下列出 Cargo 套件版本、來源、授權及隨附的聲明。同一份授權文字以編號共用。'
  ];
  const texts = new Map();
  const gpui = packages.find(pkg => pkg.name === 'gpui');
  const apache = join(dirname(gpui.manifest_path), 'LICENSE-APACHE');
  for (const pkg of packages.filter(pkg => pkg.source)) {
    const directory = dirname(pkg.manifest_path);
    const entries = readdirSync(directory, { withFileTypes: true })
      .filter(item => item.isFile() && /^(copying|licen[cs]e|notice|copyright)/i.test(item.name))
      .map(item => item.name).sort();
    if (pkg.license_file && !entries.includes(pkg.license_file)) entries.push(pkg.license_file);
    lines.push('', pkg.name + ' ' + pkg.version + ' — ' + (pkg.license || '見授權檔'),
      'https://crates.io/crates/' + pkg.name + '/' + pkg.version);
    if (pkg.license === 'Apache-2.0' && !entries.some(entry => /^(license|license-apache)$/i.test(entry))) {
      entries.push('Apache-2.0');
    }
    if (!entries.length) lines.push('套件根目錄未附授權檔，公開散布前需另核對。');
    for (const entry of entries) {
      const path = entry === 'Apache-2.0' ? apache : resolve(directory, entry);
      const text = readFileSync(path, 'utf8').trim();
      if (!texts.has(text)) texts.set(text, texts.size + 1);
      lines.push(entry + ' [' + texts.get(text) + ']');
    }
  }
  for (const [text, index] of texts) lines.push('', '[' + index + ']', text);
  return lines.join('\n') + '\n';
}

function verifyExecutable(path) {
  const bytes = readFileSync(path);
  assert.ok(!bytes.includes('GPUI_SMOKE_BENCH'), '拒絕封裝 GPUI 自動化測試版');
  for (const encoding of ['utf8', 'utf16le']) {
    assert.ok(!bytes.includes(Buffer.from('預覽版', encoding)), '執行檔仍含舊版標示');
  }
  assert.equal(bytes.toString('ascii', 0, 2), 'MZ', '無效的 Windows 執行檔');
  const offset = bytes.readUInt32LE(0x3c);
  assert.equal(bytes.readUInt32LE(offset), 0x4550, '無效的 PE 標頭');
  assert.equal(bytes.readUInt16LE(offset + 4), 0x8664, '須使用 Windows x64 版本');
  assert.equal(bytes.readUInt16LE(offset + 24 + 68), 2, '拒絕封裝 smoke 或主控台版本');
  return sha256(bytes);
}

assert.equal(process.platform, 'win32', '須在 Windows 建置');
const args = process.argv.slice(2).filter(arg => !variants.some(name => arg === '--' + name + '-preview'));
assert.ok(!args.length || (args[0] === '--skip-build' && args.length <= 2),
  '用法 node scripts/package-gpui.mjs [--skip-build [執行檔路徑]]');
const skip = args[0] === '--skip-build';
if (!skip) {
  if (process.env.LOL_ROOM_SERVICE_URL) {
    const url = new URL(process.env.LOL_ROOM_SERVICE_URL);
    assert.ok(url.protocol === 'wss:' && url.hostname && !url.username && !url.password && !/[?#]/.test(url.href),
      '內建同步服務需使用不含帳密、查詢或片段的 wss 網址。');
  }
  execFileSync('cargo', ['build', '--release', '--locked', '--manifest-path', manifest],
    { ...options, stdio: 'inherit' });
}
const metadata = JSON.parse(execFileSync('cargo', ['metadata', '--format-version', '1',
  '--locked', '--offline', '--filter-platform', 'x86_64-pc-windows-msvc', '--manifest-path', manifest], options));
const project = metadata.packages.find(pkg => pkg.id === metadata.resolve.root);
assert.equal(project.name, 'lol-draw-gpui-preview');
const target = skip ? join(root, 'release/gpui-lab/target') : metadata.target_directory;
const binary = args[1] ? resolve(args[1]) : join(target, 'release', project.name + '.exe');
const expected = verifyExecutable(binary);
mkdirSync(output, { recursive: true });
const stage = mkdtempSync(join(output, '.staging-'));
copyFileSync(binary, join(stage, exe));
assert.equal(verifyExecutable(join(stage, exe)), expected, '複製期間執行檔已變更');
for (const file of ['LICENSE', 'THIRD_PARTY_NOTICES.md']) copyFileSync(join(root, file), join(stage, file));
writeFileSync(join(stage, 'RUST_NOTICES.txt'), notices(metadata.packages));

// Explicit allow-list, even if the release directory contains older artifacts.
const tar = (...params) => execFileSync(join(process.env.SystemRoot, 'System32/tar.exe'),
  params, { ...options, cwd: stage });
tar('-a', '-cf', zip, ...files);
const members = tar('-tf', zip).toString().trim().split(/\r?\n/);
assert.deepEqual(members.sort(), [...files].sort(), '壓縮檔內容清單不符');
const sums = [];
for (const file of [...files, zip]) {
  const digest = sha256(readFileSync(join(stage, file)));
  if (file !== zip) assert.equal(sha256(tar('-xOf', zip, file)), digest, '壓縮檔內容不符 ' + file);
  sums.push(digest + '  ' + file);
}
writeFileSync(join(stage, 'SHA256SUMS.txt'), sums.join('\n') + '\n');
for (const file of [...files, zip, 'SHA256SUMS.txt']) renameSync(join(stage, file), join(output, file));
rmdirSync(stage);
console.log('已核對英雄聯盟抽籤工具 Windows 版', project.version, output, sums.at(-1));
