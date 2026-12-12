import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { extractReleaseNotes, generateManifest } from '../scripts/generate-updater-manifest.mjs';

const SETUP = 'Lampa_1.1.0_x64-setup.exe';
const PACKAGE = 'lampa-gtk-1.1.0-1-x86_64.pkg.tar.zst';

function release(t, files) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lampa-manifest-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const inputDir = path.join(dir, 'input');
  for (const [name, text] of Object.entries(files)) {
    const file = path.join(inputDir, name.endsWith('.zst') || name.endsWith('.zst.sig') ? 'linux' : 'windows', name);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, text);
  }
  return { inputDir, outputDir: path.join(dir, 'output'), tag: 'v1.1.0', repo: 'AXELL2022/Lampa-Wraper', notes: '* Новое окно.' };
}
const complete = { [SETUP]: 'exe', [`${SETUP}.sig`]: 'подпись-win\n', [PACKAGE]: 'pkg', [`${PACKAGE}.sig`]: 'подпись-linux\n' };

test('в манифесте ровно два файла: установщик и пакет', (t) => {
  const options = release(t, complete);
  const manifest = generateManifest(options);
  const url = 'https://github.com/AXELL2022/Lampa-Wraper/releases/download/v1.1.0/';
  assert.equal(manifest.version, '1.1.0');
  assert.equal(manifest.notes, '* Новое окно.');
  // Клиенты 1.0.x, и NSIS, и MSI, находят установщик под общим ключом windows-x86_64.
  assert.deepEqual(manifest.platforms, {
    'windows-x86_64': { signature: 'подпись-win', url: url + SETUP },
    'linux-x86_64': { signature: 'подпись-linux', url: url + PACKAGE },
  });
  assert.deepEqual(JSON.parse(fs.readFileSync(path.join(options.outputDir, 'latest.json'), 'utf8')), manifest);
  assert.deepEqual(
    fs.readdirSync(options.outputDir).sort(),
    [...Object.keys(complete), 'latest.json'].sort(),
  );
});

test('неполный выпуск не собирается', (t) => {
  for (const missing of Object.keys(complete)) {
    const { [missing]: _, ...files } = complete;
    const options = release(t, files);
    assert.throws(() => generateManifest(options), /Нет файла/, missing);
    assert.equal(fs.existsSync(options.outputDir), false);
  }
});

test('описание берётся из своего раздела CHANGELOG', () => {
  const changelog = '# История\r\n## [1.1.00] — чужое\r\nНет\r\n## [1.1.0] — 2026-12-12\r\n\r\n* Изменение\r\n\r\n## [1.0.3]\r\nСтарое\r\n';
  assert.equal(extractReleaseNotes(changelog, 'v1.1.0'), '* Изменение');
  assert.throws(() => extractReleaseNotes(changelog, 'v9.0.0'), /нет раздела/i);
  assert.throws(() => extractReleaseNotes('## [1.1.0]\n\n## [1.0.3]\nx', 'v1.1.0'), /пуст/i);
});
