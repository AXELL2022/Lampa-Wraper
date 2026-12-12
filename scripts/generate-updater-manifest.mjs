// Готовит файлы выпуска (.github/workflows/release.yml):
//   node scripts/generate-updater-manifest.mjs --extract-notes   CHANGELOG.md → release-notes.md
//   node scripts/generate-updater-manifest.mjs                   release-artifacts → dist-release с latest.json
// Тег и репозиторий приходят в RELEASE_TAG и REPO_NAME.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

/** Текст раздела `## [X.Y.Z]` из CHANGELOG без заголовка: его показывает окно обновления. */
export function extractReleaseNotes(changelog, tag) {
  const version = tag.replace(/^v/, '');
  const lines = changelog.replace(/\r\n?/g, '\n').split('\n');
  const start = lines.findIndex((line) => line.startsWith(`## [${version}]`));
  if (start < 0) throw new Error(`В CHANGELOG.md нет раздела [${version}]`);
  const rest = lines.slice(start + 1);
  const end = rest.findIndex((line) => line.startsWith('## '));
  const notes = (end < 0 ? rest : rest.slice(0, end)).join('\n').trim();
  if (!notes) throw new Error(`Раздел [${version}] в CHANGELOG.md пуст`);
  return notes;
}

/** Собирает latest.json. Выпуск без любого из файлов или подписей — ошибка. */
export function generateManifest({ inputDir, outputDir, tag, repo, notes }) {
  const version = tag.replace(/^v/, '');
  const found = fs.existsSync(inputDir)
    ? fs.readdirSync(inputDir, { recursive: true }).map((file) => path.join(inputDir, file))
    : [];
  const names = {
    'windows-x86_64': `Lampa_${version}_x64-setup.exe`,
    'linux-x86_64': `lampa-gtk-${version}-1-x86_64.pkg.tar.zst`,
  };
  const files = Object.values(names).flatMap((name) => [name, `${name}.sig`]).map((name) => {
    const file = found.find((candidate) => path.basename(candidate) === name);
    if (!file) throw new Error(`Нет файла ${name} в ${inputDir}`);
    return file;
  });

  fs.mkdirSync(outputDir, { recursive: true });
  for (const file of files) fs.copyFileSync(file, path.join(outputDir, path.basename(file)));
  const platforms = Object.fromEntries(
    Object.entries(names).map(([platform, name]) => [
      platform,
      {
        signature: fs.readFileSync(path.join(outputDir, `${name}.sig`), 'utf8').trim(),
        url: `https://github.com/${repo}/releases/download/${tag}/${name}`,
      },
    ]),
  );
  const manifest = { version, notes, pub_date: new Date().toISOString(), platforms };
  fs.writeFileSync(path.join(outputDir, 'latest.json'), JSON.stringify(manifest, null, 2) + '\n');
  return manifest;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const tag = process.env.RELEASE_TAG;
  if (!tag) throw new Error('Не задан RELEASE_TAG');
  if (process.argv.includes('--extract-notes')) {
    fs.writeFileSync('release-notes.md', extractReleaseNotes(fs.readFileSync('CHANGELOG.md', 'utf8'), tag) + '\n');
  } else {
    if (!process.env.REPO_NAME) throw new Error('Не задан REPO_NAME');
    const manifest = generateManifest({
      inputDir: 'release-artifacts',
      outputDir: 'dist-release',
      tag,
      repo: process.env.REPO_NAME,
      notes: fs.readFileSync('release-notes.md', 'utf8').trim(),
    });
    console.log(JSON.stringify(manifest, null, 2));
  }
}
