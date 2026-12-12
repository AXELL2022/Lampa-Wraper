# Проверка установщика на отдельном ключе: настоящая Lampa и её данные не затрагиваются.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File windows-winui/installer/test-installer.ps1
#
# Собирает тестовый установщик (-ProductKey LampaInstallerTest) и замену удалению Tauri-версии,
# затем проверяет: обновление поверх Tauri (/P /UPDATE /R /ARGS) в папке с чужими файлами,
# самообновление (/P /UPDATE), чужую программу с прежним именем, удаление и чистую установку.
# Запущенная установщиком Lampa получает временный профиль. Удаление версии MSI здесь не
# проверяется: оно общее для компьютера и требует прав администратора.
param([string]$Makensis = '')
$ErrorActionPreference = 'Stop'
$key = 'LampaInstallerTest'
$oldKey = "$($key)Old"
$work = Join-Path ([IO.Path]::GetTempPath()) 'lampa-installer-test'
New-Item -ItemType Directory -Force $work | Out-Null
# Программу запускает установщик, переменные она наследует от этого процесса.
$data = Join-Path $work 'profile'
$env:LAMPA_PROFILE_DIR = $data
$env:LAMPA_CONFIG_DIR = Join-Path $work 'config'

$buildArgs = @{ OutDir = $work; ProductKey = $key }
if ($Makensis) { $buildArgs.Makensis = $Makensis }
& (Join-Path $PSScriptRoot 'build-installer.ps1') @buildArgs | Out-Host
$setup = Get-ChildItem $work -Filter "$($key)_*_x64-setup.exe" | Sort-Object LastWriteTime | Select-Object -Last 1 -ExpandProperty FullName
if (-not $Makensis) {
    $Makensis = @((Get-Command makensis.exe -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source),
        (Join-Path $env:LOCALAPPDATA 'tauri\NSIS\makensis.exe'),
        (Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe')) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
}

# Stand-in for the Tauri uninstaller: logs its command line, removes its exe and key.
$fakeScript = Join-Path $work 'fake-tauri-uninstall.nsi'
@"
Unicode true
RequestExecutionLevel user
SilentInstall silent
OutFile "fake-uninstall.exe"
Section
  FileOpen `$0 "`$TEMP\lampa-fake-uninstall.log" a
  FileWrite `$0 "`$CMDLINE`$\r`$\n"
  FileClose `$0
  Delete "`$EXEDIR\lampa.exe"
  Delete "`$EXEDIR\TorrServer.exe"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\$oldKey"
SectionEnd
"@ | Set-Content -LiteralPath $fakeScript -Encoding UTF8
Push-Location $work
try { & $Makensis /V1 $fakeScript; if ($LASTEXITCODE) { throw 'fake uninstaller build failed' } } finally { Pop-Location }
$here = $work
$version = ([xml](Get-Content -LiteralPath (Join-Path (Split-Path $PSScriptRoot -Parent) "Lampa.WinUI.csproj") -Raw)).Project.PropertyGroup.Version | Where-Object { $_ } | Select-Object -First 1

$dir = Join-Path $env:LOCALAPPDATA "Programs\$key"
$oldDir = Join-Path $env:LOCALAPPDATA $oldKey
$reg = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$key"
$oldReg = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$oldKey"
$manu = "HKCU:\Software\lampa\$oldKey"
$startMenu = Join-Path ([Environment]::GetFolderPath('Programs')) "$key.lnk"
$desktop = Join-Path ([Environment]::GetFolderPath('Desktop')) "$key.lnk"
$log = Join-Path $env:TEMP 'lampa-fake-uninstall.log'
$shell = New-Object -ComObject WScript.Shell
$failures = 0
function Check([string]$what, [bool]$ok) {
    if ($ok) { "  ok   $what" } else { "  FAIL $what"; $script:failures++ }
}
function Target($lnk) { if (Test-Path $lnk) { $shell.CreateShortcut($lnk).TargetPath } else { '' } }
function Stop-TestApp {
    Get-Process lampa-winui -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir*" } | Stop-Process -Force
}
# Start-Process -Wait would also wait for the Lampa instance the installer starts.
function Run-Setup([string]$arguments) {
    $p = [System.Diagnostics.Process]::Start($setup, $arguments)
    # Окно с вопросом означает ошибку: без предела времени тест ждал бы человека.
    if (-not $p.WaitForExit(180000)) { $p.Kill(); $p.WaitForExit(); return 'timeout' }
    $p.ExitCode
}
function Run-Uninstall {
    $p = [System.Diagnostics.Process]::Start("$dir\uninstall.exe", '/S')
    $p.WaitForExit()
    for ($i = 0; $i -lt 120 -and (Test-Path $dir); $i++) { Start-Sleep -Milliseconds 500 }
}
$taskbar = Join-Path $work 'taskbar'
$foreignExe = Join-Path $work 'foreign.exe'
$desktop2 = Join-Path ([Environment]::GetFolderPath('Desktop')) "$key Desktop.lnk"
$startMenu2 = Join-Path ([Environment]::GetFolderPath('Programs')) "$key Desktop.lnk"
function New-Link([string]$path, [string]$target) { $l = $shell.CreateShortcut($path); $l.TargetPath = $target; $l.Save() }
foreach ($guard in @($dir, $oldDir, $startMenu, $desktop, $startMenu2, $desktop2)) { if (Test-Path $guard) { throw "leftover from an earlier run: $guard" } }
foreach ($guard in @($reg, $oldReg)) { if (Test-Path $guard) { throw "leftover registry key $guard" } }

"== 1. Tauri updater run over a Tauri-style install (/P /UPDATE /R /ARGS)"
New-Item -ItemType Directory -Force "$oldDir\app-1.6.1" | Out-Null
Copy-Item (Join-Path $here 'fake-uninstall.exe') (Join-Path $oldDir 'uninstall.exe')
Set-Content (Join-Path $oldDir 'lampa.exe') 'old tauri binary'
Set-Content (Join-Path $oldDir 'TorrServer.exe') 'old sidecar'
# Файлы другой программы в той же папке
Set-Content (Join-Path $oldDir 'Update.exe') 'foreign'
Set-Content (Join-Path $oldDir 'app-1.6.1\x.txt') 'foreign'
New-Item -Force $oldReg | Out-Null
Set-ItemProperty $oldReg MainBinaryName 'lampa.exe'
Set-ItemProperty $oldReg DisplayName 'Lampa'
Set-ItemProperty $oldReg DisplayVersion '1.0.3'
Set-ItemProperty $oldReg InstallLocation "`"$oldDir`""
Set-ItemProperty $oldReg UninstallString "`"$oldDir\uninstall.exe`""
New-Item -Force $manu | Out-Null
Set-ItemProperty $manu '(default)' $oldDir
$lnk = $shell.CreateShortcut($startMenu); $lnk.TargetPath = "$oldDir\lampa.exe"; $lnk.Save()
Remove-Item $taskbar -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $taskbar | Out-Null
New-Link "$taskbar\Lampa.lnk" "$oldDir\lampa.exe"
New-Link "$taskbar\Other.lnk" "$env:WINDIR\notepad.exe"
Remove-Item $log -ErrorAction SilentlyContinue

$code = Run-Setup '/P /UPDATE /R /ARGS'
Check "pinned taskbar icon follows the new exe ($(Target "$taskbar\Lampa.lnk"))" ((Target "$taskbar\Lampa.lnk") -eq "$dir\lampa-winui.exe")
Check 'other pinned icons untouched' ((Target "$taskbar\Other.lnk") -eq "$env:WINDIR\notepad.exe")
Check "installer exit code 0 ($code)" ($code -eq 0)
$args1 = if (Test-Path $log) { (Get-Content $log) -join ' | ' } else { '' }
Check "old uninstaller ran with /UPDATE /P _?=dir ($args1)" ($args1 -match [regex]::Escape("/UPDATE /P _?=$oldDir"))
Check 'old lampa.exe, TorrServer.exe and uninstall.exe removed' (-not ((Test-Path "$oldDir\lampa.exe") -or (Test-Path "$oldDir\TorrServer.exe") -or (Test-Path "$oldDir\uninstall.exe")))
Check 'foreign files in the old folder kept' ((Test-Path "$oldDir\Update.exe") -and (Test-Path "$oldDir\app-1.6.1\x.txt"))
Check 'old uninstall key removed' (-not (Test-Path $oldReg))
Check 'lampa-winui.exe installed' (Test-Path "$dir\lampa-winui.exe")
Check 'lampa_ffi.dll installed' (Test-Path "$dir\lampa_ffi.dll")
Check 'web and TorrServer installed' ((Test-Path "$dir\web\index.html") -and (Test-Path "$dir\TorrServer.exe"))
Check 'no .pdb shipped' (-not (Get-ChildItem $dir -Filter *.pdb -Recurse))
Check 'own uninstaller written' ((Get-Item "$dir\uninstall.exe").Length -gt 50000)
$props = Get-ItemProperty $reg
Check "installed version $version ($($props.DisplayVersion))" ($props.DisplayVersion -eq $version)
Check 'Tauri install-location key removed' (-not (Test-Path $manu))
Check "start menu shortcut points to the new exe ($(Target $startMenu))" ((Target $startMenu) -eq "$dir\lampa-winui.exe")
Check 'no desktop shortcut added on an update' (-not (Test-Path $desktop))
Start-Sleep 5
$app = Get-Process lampa-winui -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir*" }
Check 'Lampa restarted after the update (/R)' ([bool]$app)
Stop-TestApp
Start-Sleep 1

"== 2. WinUI self-update over the WinUI install (/P /UPDATE, app running)"
$running = [System.Diagnostics.Process]::Start("$dir\lampa-winui.exe")
Start-Sleep 4
Check 'Lampa is running before the self-update' (-not $running.HasExited)
Set-Content "$dir\stale-file.txt" 'from an older version'
Remove-Item $log -ErrorAction SilentlyContinue
# Другая программа с прежним именем и ключом: это не версия на Tauri
New-Item -Force $oldReg | Out-Null
Set-ItemProperty $oldReg DisplayName 'Lampa'
Set-ItemProperty $oldReg UninstallString "`"$oldDir\Update.exe`" --uninstall"
$code = Run-Setup '/P /UPDATE'
# Принудительное завершение даёт код -1. Если окно закрыл человек, код другой и проверка не пройдена.
Check 'the installer itself closed the running Lampa' ($running.HasExited -and $running.ExitCode -eq -1)
Check 'foreign program with the old name left alone' ((Test-Path $oldReg) -and (Test-Path "$oldDir\Update.exe"))
Remove-Item $oldReg
Remove-Item $oldDir -Recurse
Check "installer exit code 0 ($code)" ($code -eq 0)
Check 'Tauri uninstaller not called for a WinUI install' (-not (Test-Path $log))
Check 'stale files of the previous version removed' (-not (Test-Path "$dir\stale-file.txt"))
Check 'lampa-winui.exe present' (Test-Path "$dir\lampa-winui.exe")
Start-Sleep 5
$app = Get-Process lampa-winui -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir*" }
Check 'Lampa restarted after the self-update' ([bool]$app)

"== 3. Silent uninstall, app running"
$running = $app | Select-Object -First 1
if ($running) { $null = $running.Handle }
New-Item -ItemType Directory -Force $env:LAMPA_CONFIG_DIR | Out-Null
Set-Content "$env:LAMPA_CONFIG_DIR\marker.txt" 'settings'
Run-Uninstall
Check 'the uninstaller itself closed the running Lampa' ($running -and $running.HasExited -and $running.ExitCode -eq -1)
Check 'install folder removed' (-not (Test-Path $dir))
Check 'uninstall key removed' (-not (Test-Path $reg))
Check 'start menu shortcut removed' (-not (Test-Path $startMenu))
Check 'user data kept' ((Test-Path "$data\EBWebView") -and (Test-Path "$env:LAMPA_CONFIG_DIR\marker.txt"))

"== 4. Fresh silent install (/S): no relaunch, desktop shortcut on first install"
$code = Run-Setup '/S'
Check "installer exit code 0 ($code)" ($code -eq 0)
Check 'installed' (Test-Path "$dir\lampa-winui.exe")
Check "desktop shortcut created ($(Target $desktop))" ((Target $desktop) -eq "$dir\lampa-winui.exe")
Start-Sleep 3
Check 'not started without /R or /UPDATE' (-not (Get-Process lampa-winui -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir*" }))

"== 5. Program file busy and cannot be closed: nothing is deleted"
$count = @(Get-ChildItem $dir -Recurse -File).Count
$busy = [IO.File]::Open("$dir\lampa-winui.exe", 'Open', 'Read', 'Read')
try { $code = Run-Setup '/S' } finally { $busy.Close() }
Check "installer stopped ($code)" ($code -eq 2)
Check 'installed files intact' (@(Get-ChildItem $dir -Recurse -File).Count -eq $count)

Run-Uninstall
Check 'removed again, desktop shortcut too' (-not (Test-Path $dir) -and -not (Test-Path $desktop) -and -not (Test-Path $reg))

"== 6. Another program already owns the shortcut name"
Set-Content $foreignExe 'foreign'
New-Link $desktop $foreignExe
New-Link $startMenu $foreignExe
$code = Run-Setup '/S'
Check "installer exit code 0 ($code)" ($code -eq 0)
Check 'foreign shortcuts kept' (((Target $desktop) -eq $foreignExe) -and ((Target $startMenu) -eq $foreignExe))
Check 'own shortcuts got another name' (((Target $desktop2) -eq "$dir\lampa-winui.exe") -and ((Target $startMenu2) -eq "$dir\lampa-winui.exe"))
Run-Uninstall
Check 'foreign shortcuts kept after uninstall' (((Target $desktop) -eq $foreignExe) -and ((Target $startMenu) -eq $foreignExe))
Check 'own shortcuts removed' (-not ((Test-Path $desktop2) -or (Test-Path $startMenu2)))
Remove-Item $desktop, $startMenu, $foreignExe, $taskbar -Recurse -ErrorAction SilentlyContinue

Stop-TestApp
Remove-Item $data, $env:LAMPA_CONFIG_DIR -Recurse -Force -ErrorAction SilentlyContinue
"failures: $failures"
if ($failures) { exit 1 }
