# Проверка webview2.nsh без загрузки из сети и без изменений в системе: вместо установщика
# WebView2 подставляются местные файлы.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File windows-winui/installer/test-webview2.ps1
param([string]$Makensis = (Join-Path $env:LOCALAPPDATA 'tauri\NSIS\makensis.exe'))
$ErrorActionPreference = 'Stop'
$work = Join-Path ([IO.Path]::GetTempPath()) 'lampa-webview2-test'
New-Item -ItemType Directory -Force $work | Out-Null
$failures = 0

function Run-Case([string]$what, [string]$client, [string]$source, [string]$expected) {
    $exe = Join-Path $work 'case.exe'
    $script = Join-Path $work 'case.nsi'
    $result = Join-Path $work 'result.txt'
    Remove-Item $exe, $result -ErrorAction SilentlyContinue
    @"
Unicode true
RequestExecutionLevel user
SilentInstall silent
OutFile "$exe"
!include "LogicLib.nsh"
!define WEBVIEW2_CLIENT "$client"
!define WEBVIEW2_URL "$(([Uri]$source).AbsoluteUri)"
!include "$PSScriptRoot\webview2.nsh"
Section
  Call EnsureWebView2
  Pop `$0
  FileOpen `$1 "$result" w
  FileWrite `$1 `$0
  FileClose `$1
SectionEnd
"@ | Set-Content -LiteralPath $script -Encoding UTF8
    & $Makensis /V1 /INPUTCHARSET UTF8 $script
    if ($LASTEXITCODE) { throw 'makensis failed' }
    $p = [System.Diagnostics.Process]::Start($exe)
    if (-not $p.WaitForExit(90000)) { $p.Kill() }
    $got = if (Test-Path $result) { Get-Content $result -Raw } else { 'no result' }
    if ($got -eq $expected) { "  ok   $what ($got)" } else { "  FAIL $what ($got)"; $script:failures++ }
}

$missing = '{00000000-0000-0000-0000-00000000DEAD}'
$unsigned = Join-Path $work 'unsigned.exe'
Set-Content $unsigned 'not a program'
# Подписан Microsoft и ничего не делает с ключами установщика: завершается с ошибкой.
$signed = Join-Path $work 'where.exe'
Copy-Item "$env:WINDIR\System32\where.exe" $signed -Force
Run-Case 'installed WebView2 is found' '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}' $unsigned 'present'
Run-Case 'unsigned file is not started' $missing $unsigned 'refused'
Run-Case 'failed download is reported' $missing (Join-Path $work 'none.exe') 'refused'
Run-Case 'Microsoft file is started' $missing $signed 'failed 2'
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
"failures: $failures"
if ($failures) { exit 1 }
