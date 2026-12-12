// Скачивает TorrServer (github.com/YouROK/TorrServer) в binaries/.
//   node scripts/fetch-torrserver.mjs                  — для текущей системы, если файла ещё нет
//   node scripts/fetch-torrserver.mjs --target linux   — для Linux (windows | linux)
//   node scripts/fetch-torrserver.mjs --force          — перекачать (обновить TorrServer)
// Версия: последний стабильный релиз ветки MatriX (ветка Silo экспериментальная, с другим CLI);
// конкретный тег можно задать в TORRSERVER_VERSION (например MatriX.151).
import { copyFileSync, existsSync, mkdirSync, renameSync, statSync, writeFileSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const dir = join(root, 'binaries');
const TARGETS = {
  windows: { asset: 'TorrServer-windows-amd64.exe', magic: [0x4d, 0x5a] }, // PE
  linux: { asset: 'TorrServer-linux-amd64', magic: [0x7f, 0x45, 0x4c, 0x46] }, // ELF
};
const at = process.argv.indexOf('--target');
const platform = at > 0 ? process.argv[at + 1] : process.platform === 'win32' ? 'windows' : 'linux';
if (!TARGETS[platform]) {
  console.error('Неизвестная система: ' + platform + ' (windows | linux)');
  process.exit(1);
}
const { asset: ASSET, magic } = TARGETS[platform];
const target = join(dir, ASSET);
const force = process.argv.includes('--force');

// Tauri-сборка берёт тот же файл под своим именем
function copyForTauri() {
  if (platform !== 'windows' || !existsSync(join(root, 'src-tauri'))) return;
  const sidecar = join(root, 'src-tauri', 'binaries');
  mkdirSync(sidecar, { recursive: true });
  copyFileSync(target, join(sidecar, 'TorrServer-x86_64-pc-windows-msvc.exe'));
}

if (existsSync(target) && statSync(target).size > 1_000_000 && !force) {
  console.log('TorrServer уже есть:', target);
  copyForTauri();
  process.exit(0);
}

let tag = process.env.TORRSERVER_VERSION;
if (!tag) {
  const headers = { 'User-Agent': 'lampa-wraper-build', Accept: 'application/vnd.github+json' };
  if (process.env.GITHUB_TOKEN) headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;
  const r = await fetch('https://api.github.com/repos/YouROK/TorrServer/releases?per_page=30', { headers });
  if (!r.ok) {
    console.error(`Не удалось получить список релизов TorrServer: HTTP ${r.status}`);
    process.exit(1);
  }
  const rel = (await r.json()).find(
    (x) => /^MatriX\./.test(x.tag_name) && !x.prerelease && !x.draft && x.assets.some((a) => a.name === ASSET)
  );
  if (!rel) {
    console.error('Не найден релиз TorrServer MatriX с ' + ASSET);
    process.exit(1);
  }
  tag = rel.tag_name;
}
const url = `https://github.com/YouROK/TorrServer/releases/download/${tag}/${ASSET}`;

console.log('Скачиваю TorrServer:', url);
const res = await fetch(url, { redirect: 'follow' });
if (!res.ok) {
  console.error(`Не удалось скачать TorrServer: HTTP ${res.status}`);
  process.exit(1);
}
const buf = Buffer.from(await res.arrayBuffer());
// Проверка, что это программа, а не HTML-страница ошибки
if (buf.length < 1_000_000 || magic.some((byte, i) => buf[i] !== byte)) {
  console.error('Скачанный файл не похож на программу TorrServer');
  process.exit(1);
}
mkdirSync(dir, { recursive: true });
writeFileSync(target + '.tmp', buf);
renameSync(target + '.tmp', target);
console.log(`TorrServer сохранён (${(buf.length / 1048576).toFixed(1)} МБ):`, target);
copyForTauri();
