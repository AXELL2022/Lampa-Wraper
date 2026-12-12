# Lampa Desktop

[Lampa](https://github.com/yumata/lampa-source) как обычная программа для Windows и Linux: со встроенным
TorrServer, внешними плеерами, треем и обновлением из самой программы. Сайт собирается локально и
открывается из самой программы, без внешнего хостинга.

| Система | Окно | Где скачать |
| --- | --- | --- |
| Windows 10/11 x64 | WinUI 3 и WebView2 | `Lampa_<версия>_x64-setup.exe` в [релизах](https://github.com/AXELL2022/Lampa-Wraper/releases/latest) |
| Arch, CachyOS x64 | GTK4 и WebKitGTK 6.0 | `lampa-gtk-<версия>-1-x86_64.pkg.tar.zst` там же, `sudo pacman -U <файл>` |

Версии 1.0.x были на Tauri. Они обновляются до новой сами: установщик удаляет прежнюю программу, а
настройки, история и плагины остаются. Если в Windows нет WebView2, установщик скачивает его с сайта Microsoft.

## Как пользоваться

- **F11**: полноэкранный режим.
- **Трей**: левый клик прячет или показывает окно. В меню «Открыть», «Сворачивать в трей», «Проверить
  обновления» и «Выход». Пока галочка «Сворачивать в трей» включена, крестик прячет окно. В Linux для
  значка нужна поддержка трея (StatusNotifierItem) на рабочем столе; без неё крестик закрывает программу.
- **Обновления**: при запуске программа проверяет последний релиз и спрашивает «Обновить?». Файл
  принимается только с верной подписью. В Linux пакет ставит `pkexec pacman -U`, пароль спрашивает система.

### Внешний плеер

Настройки → Плеер → «Тип плеера» = **Внешний**, в поле «Путь к плееру» укажите программу, например
`C:/Program Files/VideoLAN/VLC/vlc.exe` или `/usr/bin/mpv`. Плеер для торрентов и IPTV выбирается отдельно.

- VLC, MPC-HC / MPC-BE / MPC-QT, KMPlayer: запуск с места, где остановились, и сохранение прогресса
  после закрытия (через их HTTP-интерфейс).
- mpv: то же самое через JSON IPC, включая плейлисты сериалов.
- Любая другая программа: запускается с адресом видео в аргументе.

### Встроенный TorrServer

В программу входит [TorrServer](https://github.com/YouROK/TorrServer) ветки **MatriX**. Он запускается
вместе с Lampa на `127.0.0.1:8090` и закрывается вместе с ней, в том числе при аварийном завершении.

- Если адрес TorrServer в настройках Lampa пуст, подставляется `http://127.0.0.1:8090`. Свой адрес не трогается.
- Точка на значке сервера в шапке: зелёная — работает, синяя — на порту 8090 отвечает уже запущенный
  внешний TorrServer (тогда свой не запускается), жёлтая — запускается, красная — не работает.
  По нажатию: версия, «Открыть веб-интерфейс», «Перезапустить» / «Запустить».
- При первом запуске Windows может спросить разрешение брандмауэра для TorrServer.exe.

### Где лежат данные

| | Windows | Linux |
| --- | --- | --- |
| Настройки окна и трея, база TorrServer | `%APPDATA%\com.lampa.desktop` | `~/.config/com.lampa.desktop` |
| Данные Lampa (настройки, история, плагины) | `%LOCALAPPDATA%\com.lampa.desktop` | `~/.local/share/com.lampa.desktop` |
| Программа | `%LOCALAPPDATA%\Programs\LampaDesktop` | `/usr/bin/lampa-gtk`, `/usr/lib/lampa-gtk` |

Удаление программы данные не трогает.

## Устройство

| Папка | Что там |
| --- | --- |
| `lampa-core/` | Общее ядро на Rust: плееры, TorrServer, настройки, обновления, команды страницы |
| `page/lampa-shell.js` | Скрипт страницы: представляет программу как NW.js, рисует индикатор TorrServer, F11 |
| `windows-winui/` | Окно для Windows (C#), `native/` — ядро как `lampa_ffi.dll`, `installer/` — установщик NSIS |
| `linux-gtk/` | Окно для Linux (Rust), `arch/PKGBUILD` — пакет |
| `scripts/` | Сборка Lampa, загрузка TorrServer, версия и манифест выпуска |

Что нельзя менять, чтобы не потерять данные пользователей:

- Адрес страницы: `http://tauri.localhost` в Windows (остался от Tauri) и `http://127.0.0.1:38090` в Linux.
  К нему привязано хранилище браузера. Если порт 38090 занят, Lampa в Linux скажет об этом и не откроется.
- Папка данных `com.lampa.desktop` и ключ подписи обновлений.

Lampa всегда загружает `plugins/modification.js`, поэтому сборка кладёт туда заглушку. Свой код для этого
хука можно положить в `modification.js` в корне проекта: он попадёт в сборку.

## Сборка

```powershell
npm install
npm run build:lampa     # скачивает TorrServer, клонирует и собирает lampa-source
npm run dev             # запуск в Windows
npm run build:windows   # установщик в windows-winui/installer/out
npm test                # тесты страницы и скриптов
```

Windows: Node.js 22+, Rust (stable), .NET SDK 10 и NSIS 3 для установщика. Свежая Lampa:
`git -C lampa-source pull`, затем `npm run build:lampa`.

Arch или CachyOS (Rust, `gtk4`, `webkitgtk-6.0`, `base-devel`, Node.js):

```bash
node scripts/fetch-torrserver.mjs --target linux && node scripts/build-lampa.mjs
cd linux-gtk/arch && makepkg -fsi
```

Остальные тесты:

```powershell
cargo test --manifest-path lampa-core/Cargo.toml
cargo test --manifest-path windows-winui/native/Cargo.toml
powershell -NoProfile -ExecutionPolicy Bypass -File windows-winui/installer/test-webview2.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File windows-winui/installer/test-installer.ps1
```

Чтобы при разработке не трогать свои данные, задайте `LAMPA_PROFILE_DIR` и `LAMPA_CONFIG_DIR`. В Linux
без установки пакета ещё нужны `LAMPA_WEB_DIR` и `LAMPA_TORRSERVER`.

## Выпуск версии

Приватный ключ подписи: `~/.tauri/lampa-updater.key`, пароль пустой. **Не коммитьте его и не теряйте:** без
него нельзя выпустить обновление, которое примут уже установленные копии. Содержимое файла лежит в секрете
GitHub `TAURI_SIGNING_PRIVATE_KEY`.

```powershell
npm run version -- 1.1.1
# добавьте раздел «## [1.1.1]» в CHANGELOG.md: его покажет окно обновления
git add -A
git commit -m "v1.1.1"
git tag v1.1.1
git push origin HEAD v1.1.1
```

Workflow `.github/workflows/release.yml` на своей машине с Windows и WSL соберёт Lampa, установщик и пакет,
подпишет их, проверит подписи и опубликует релиз с `latest.json`.
