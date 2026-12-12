// npm run version -- 1.2.3  → версия во всех файлах, где она записана
import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const manifest = /^(version = ")([^"]+)(")/m;
const lock = (name) => new RegExp(`(name = "${name}"\\r?\\nversion = ")([^"]+)(")`);

// Имя записи → файл и выражение: вторая группа — версия.
const PLACES = {
  'package.json': ['package.json', /^(  "version": ")([^"]+)(")/m],
  'package-lock.json': ['package-lock.json', /^(  "version": ")([^"]+)(")/m],
  'package-lock.json (packages)': ['package-lock.json', /("packages": \{\s*"": \{\s*"name": "[^"]+",\s*"version": ")([^"]+)(")/],
  'lampa-core/Cargo.toml': ['lampa-core/Cargo.toml', manifest],
  'lampa-core/Cargo.lock': ['lampa-core/Cargo.lock', lock('lampa-core')],
  'windows-winui/native/Cargo.toml': ['windows-winui/native/Cargo.toml', manifest],
  'windows-winui/native/Cargo.lock': ['windows-winui/native/Cargo.lock', lock('lampa-ffi')],
  'windows-winui/native/Cargo.lock (ядро)': ['windows-winui/native/Cargo.lock', lock('lampa-core')],
  'windows-winui/Lampa.WinUI.csproj': ['windows-winui/Lampa.WinUI.csproj', /(<Version>)([^<]+)(<\/Version>)/],
  'linux-gtk/Cargo.toml': ['linux-gtk/Cargo.toml', manifest],
  'linux-gtk/Cargo.lock': ['linux-gtk/Cargo.lock', lock('lampa-gtk')],
  'linux-gtk/Cargo.lock (ядро)': ['linux-gtk/Cargo.lock', lock('lampa-core')],
  'linux-gtk/arch/PKGBUILD': ['linux-gtk/arch/PKGBUILD', /^(pkgver=)(\S+)()$/m],
};

const url = (file) => new URL(`../${file}`, import.meta.url);

/** Версия в каждом месте. */
export function readVersions() {
  return Object.fromEntries(
    Object.entries(PLACES).map(([name, [file, pattern]]) => {
      const match = pattern.exec(readFileSync(url(file), 'utf8'));
      if (!match) throw new Error(`${name}: версия не найдена`);
      return [name, match[2]];
    }),
  );
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const version = process.argv[2];
  if (!/^\d+\.\d+\.\d+$/.test(version || '')) {
    console.error('Использование: npm run version -- 1.2.3');
    process.exit(1);
  }
  readVersions(); // сначала убеждаемся, что все места на месте
  for (const [file, pattern] of Object.values(PLACES)) {
    const text = readFileSync(url(file), 'utf8');
    writeFileSync(url(file), text.replace(pattern, (_, before, _old, after) => before + version + after));
  }
  console.log(`Версия ${version}. Дальше:
  добавьте раздел «## [${version}]» в CHANGELOG.md
  git add -A
  git commit -m "v${version}"
  git tag v${version}
  git push origin HEAD v${version}`);
}
