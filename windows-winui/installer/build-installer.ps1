# Собирает установщик Lampa: dotnet publish (win-x64, со всеми библиотеками) и NSIS.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File windows-winui/installer/build-installer.ps1
#
# Результат: windows-winui/installer/out/Lampa_<версия>_x64-setup.exe. Перед сборкой нужны
# lampa-source/build/web и binaries/TorrServer-windows-amd64.exe (npm run build:lampa).
# Подпись для обновлений ставится отдельно, при выпуске. -ProductKey собирает тестовый
# установщик со своими ключом, папкой и ярлыком: настоящая Lampa не затрагивается.
param(
    [string]$OutDir = (Join-Path $PSScriptRoot 'out'),
    [string]$Makensis = '',
    [string]$ProductKey = ''
)
$ErrorActionPreference = 'Stop'

$winui = Split-Path $PSScriptRoot -Parent
$project = Join-Path $winui 'Lampa.WinUI.csproj'
$version = ([xml](Get-Content -LiteralPath $project -Raw)).Project.PropertyGroup.Version | Where-Object { $_ } | Select-Object -First 1
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "Unexpected version in Lampa.WinUI.csproj: '$version'" }

if (-not $Makensis) {
    $candidates = @(
        (Get-Command makensis.exe -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source),
        (Join-Path $env:LOCALAPPDATA 'tauri\NSIS\makensis.exe'),
        (Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'),
        (Join-Path $env:ProgramFiles 'NSIS\makensis.exe')
    ) | Where-Object { $_ -and (Test-Path -LiteralPath $_) }
    $Makensis = $candidates | Select-Object -First 1
}
if (-not $Makensis) { throw 'makensis.exe not found: install NSIS 3 or pass -Makensis' }

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$publish = Join-Path $OutDir 'publish'
if (Test-Path -LiteralPath $publish) { Remove-Item -LiteralPath $publish -Recurse -Force }

Write-Output "Publishing Lampa $version (win-x64)"
dotnet publish $project -c Release -r win-x64 -o $publish -nologo -v quiet
if ($LASTEXITCODE) { throw "dotnet publish failed ($LASTEXITCODE)" }
if (-not (Test-Path -LiteralPath (Join-Path $publish 'lampa-winui.exe'))) { throw 'lampa-winui.exe is missing in the publish output' }
if (-not (Test-Path -LiteralPath (Join-Path $publish 'lampa_ffi.dll'))) { throw 'lampa_ffi.dll is missing in the publish output' }
# Без resources.pri (EnableMsixTooling в csproj) программа падает при запуске.
if (-not (Test-Path -LiteralPath (Join-Path $publish 'lampa-winui.pri'))) { throw 'lampa-winui.pri is missing in the publish output' }
foreach ($file in 'web\index.html', 'TorrServer.exe') {
    if (-not (Test-Path -LiteralPath (Join-Path $publish $file))) { throw "$file is missing in the publish output" }
}

$name = if ($ProductKey) { "$ProductKey`_$version`_x64-setup.exe" } else { "Lampa_$version`_x64-setup.exe" }
$setup = Join-Path $OutDir $name
$defines = @("/DVERSION=$version", "/DSOURCE_DIR=$publish", "/DOUTFILE=$setup")
if ($ProductKey) { $defines += "/DPRODUCT_KEY=$ProductKey" }

Write-Output "Building $name with $Makensis"
& $Makensis /V2 /INPUTCHARSET UTF8 @defines (Join-Path $PSScriptRoot 'lampa.nsi')
if ($LASTEXITCODE) { throw "makensis failed ($LASTEXITCODE)" }
$size = [math]::Round((Get-Item -LiteralPath $setup).Length / 1MB, 1)
Write-Output "Installer: $setup ($size MB)"
