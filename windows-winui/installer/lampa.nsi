; Установщик Lampa на WinUI 3 (NSIS 3, Unicode). Собирает build-installer.ps1:
;   makensis /DVERSION=X.Y.Z /DSOURCE_DIR=<папка dotnet publish> /DOUTFILE=<setup.exe> lampa.nsi
;
; Ставится для текущего пользователя в %LOCALAPPDATA%\Programs\LampaDesktop без прав
; администратора. Ключи те же, что у установщика Tauri (его обновление запускает этот файл
; с «/P /UPDATE /R /ARGS ...»):
;   /P       показать только ход установки, без вопросов
;   /S       без окон (встроенный ключ NSIS)
;   /UPDATE  обновление: ярлыки не добавлять, после установки запустить Lampa
;   /R       запустить Lampa после установки с /P или /S
;
; Прежняя версия на Tauri (1.0.x) удаляется её же удалением, NSIS или MSI. Её папка
; %LOCALAPPDATA%\Lampa бывает общей с другой программой с тем же именем (Update.exe,
; app-1.6.1), поэтому целиком она не удаляется никогда.
; Настройки, история и профиль WebView2 (com.lampa.desktop в %APPDATA% и %LOCALAPPDATA%)
; не удаляются ни установкой, ни удалением.

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!ifndef VERSION
  !error "VERSION is required (X.Y.Z)"
!endif
!ifndef SOURCE_DIR
  !error "SOURCE_DIR is required (dotnet publish output)"
!endif
!ifndef OUTFILE
  !error "OUTFILE is required"
!endif
; Ключ удаления и папка. Тесты подставляют свои значения и не трогают настоящую Lampa.
!ifndef PRODUCT_KEY
  !define PRODUCT_KEY "LampaDesktop"
  !define SHORTCUT "Lampa"
  !define OLD_KEY "Lampa"
  ; UpgradeCode пакета MSI версии 1.0.x.
  !define OLD_MSI "{9fed130b-07ce-5791-9ddf-aeb1eda5afd0}"
  !define TASKBAR_DIR "$APPDATA\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"
!else
  !define SHORTCUT "${PRODUCT_KEY}"
  !define OLD_KEY "${PRODUCT_KEY}Old"
  !define TASKBAR_DIR "$TEMP\lampa-installer-test\taskbar"
!endif

!define PRODUCT_NAME "Lampa"
!define PUBLISHER "lampa"
!define MAIN_EXE "lampa-winui.exe"
!define TORR_EXE "TorrServer.exe"
; Программа прежней версии на Tauri.
!define OLD_EXE "lampa.exe"
!define UNINSTROOT "Software\Microsoft\Windows\CurrentVersion\Uninstall"
!define UNINSTKEY "${UNINSTROOT}\${PRODUCT_KEY}"
!define OLD_UNINSTKEY "${UNINSTROOT}\${OLD_KEY}"
; Здесь установщик Tauri запоминает папку (Software\<издатель>\<программа>).
!define OLD_MANUKEY "Software\${PUBLISHER}"
!define OLD_MANUPRODUCTKEY "${OLD_MANUKEY}\${OLD_KEY}"
!define ICON "${__FILEDIR__}\..\..\assets\icons\icon.ico"

Name "${PRODUCT_NAME}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\${PRODUCT_KEY}"
BrandingText " "
ShowInstDetails nevershow
ShowUninstDetails nevershow

VIProductVersion "${VERSION}.0"
VIFileVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${PRODUCT_NAME}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "Установщик ${PRODUCT_NAME}"
VIAddVersionKey "CompanyName" "${PUBLISHER}"
VIAddVersionKey "LegalCopyright" "${PUBLISHER}"

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "${__FILEDIR__}\shortcuts.nsh"
!include "${__FILEDIR__}\webview2.nsh"

Var PassiveMode
Var UpdateMode
; Найдена прежняя установка (этой версии или Tauri).
Var HadInstall

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!define MUI_FINISHPAGE_RUN "$INSTDIR\${MAIN_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Запустить ${PRODUCT_NAME}"
!insertmacro MUI_PAGE_FINISH

!define MUI_PAGE_CUSTOMFUNCTION_PRE un.SkipIfPassive
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "Russian"

; Ждёт до 20 секунд, пока программа FILE завершится (файл можно открыть на запись), потом
; завершает её. Завершаются только процессы, запущенные из этого файла: у пользователя может
; работать свой TorrServer или другая программа с именем lampa.exe. Если не вышло и это,
; просит закрыть программу, а при отказе останавливает установку, пока ни один файл не удалён.
!macro WaitForExit FILE
  StrCpy $R8 0
  ${DoWhile} ${FileExists} "${FILE}"
    ClearErrors
    FileOpen $R9 "${FILE}" a
    ${IfNot} ${Errors}
      FileClose $R9
      ${Break}
    ${EndIf}
    ${If} $R8 = 40
      ; Нужен 64-битный PowerShell (Sysnative): 32-битный, который достался бы установщику по
      ; имени, не видит пути 64-битных программ. Сам путь идёт через переменную окружения: в
      ; нём могут быть кавычки и пробелы.
      System::Call 'kernel32::SetEnvironmentVariableW(w "LAMPA_SETUP_FILE", w "${FILE}")'
      nsExec::Exec '"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "Get-Process | Where-Object { $$_.Path -eq $$env:LAMPA_SETUP_FILE } | Stop-Process -Force"'
      Pop $R9
    ${ElseIf} $R8 >= 50
      ${If} ${Cmd} 'MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Не удалось закрыть программу:$\r$\n${FILE}$\r$\n$\r$\nЗакройте её и нажмите «Повтор»." /SD IDCANCEL IDCANCEL'
        Abort "Программа не закрыта: ${FILE}"
      ${EndIf}
      StrCpy $R8 38
    ${EndIf}
    Sleep 500
    IntOp $R8 $R8 + 1
  ${Loop}
!macroend

!macro ParseOptions
  StrCpy $PassiveMode 0
  StrCpy $UpdateMode 0
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/P" $R1
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/UPDATE" $R1
  ${IfNot} ${Errors}
    StrCpy $UpdateMode 1
  ${EndIf}
!macroend

; "C:\папка" -> C:\папка
!macro Unquote VAR
  StrCpy $R9 ${VAR} 1
  ${If} $R9 == '"'
    StrCpy ${VAR} ${VAR} "" 1
    StrCpy $R9 ${VAR} 1 -1
    ${If} $R9 == '"'
      StrCpy ${VAR} ${VAR} -1
    ${EndIf}
  ${EndIf}
!macroend

Function .onInit
  !insertmacro ParseOptions
  ${If} $PassiveMode = 1
    SetAutoClose true
  ${EndIf}
FunctionEnd

Function un.onInit
  !insertmacro ParseOptions
FunctionEnd

Function SkipIfPassive
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
FunctionEnd

Function un.SkipIfPassive
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
FunctionEnd

; Удаляет версию на Tauri, поставленную через NSIS, её же удалением в режиме обновления: файлы
; и ключ уходят, данные пользователя и ярлыки остаются (ярлыки ниже получат новую программу).
; Чужую программу с тем же ключом «Lampa» отличает отсутствие MainBinaryName = lampa.exe.
Function RemoveTauriInstall
  ReadRegStr $0 HKCU "${OLD_UNINSTKEY}" "MainBinaryName"
  ${If} $0 != "${OLD_EXE}"
    Return
  ${EndIf}
  ReadRegStr $1 HKCU "${OLD_UNINSTKEY}" "UninstallString"
  ${If} $1 == ""
    Return
  ${EndIf}
  ReadRegStr $2 HKCU "${OLD_UNINSTKEY}" "InstallLocation"
  !insertmacro Unquote $2
  ${If} $2 == ""
    StrCpy $2 $1
    !insertmacro Unquote $2
    ${GetParent} $2 $2
  ${EndIf}
  StrCpy $HadInstall 1
  StrCpy $OldExe "$2\${OLD_EXE}"
  DetailPrint "Удаление прежней версии ${PRODUCT_NAME} ($2)"
  !insertmacro WaitForExit "$2\${OLD_EXE}"
  !insertmacro WaitForExit "$2\${TORR_EXE}"
  ClearErrors
  ExecWait '$1 /UPDATE /P _?=$2' $3
  ${If} ${Errors}
    DetailPrint "Не удалось запустить удаление прежней версии"
  ${EndIf}
  ; С ключом _?= удаление не может стереть само себя. Остальное в папке — не наше.
  Delete "$2\${OLD_EXE}"
  Delete "$2\${TORR_EXE}"
  Delete "$2\uninstall.exe"
  RMDir "$2"
  DeleteRegKey HKCU "${OLD_UNINSTKEY}"
  DeleteRegKey HKCU "${OLD_MANUPRODUCTKEY}"
  DeleteRegKey /ifempty HKCU "${OLD_MANUKEY}"
FunctionEnd

!ifdef OLD_MSI
; Удаляет версию на Tauri, поставленную через MSI. Она общая для всех пользователей, поэтому
; Windows спросит разрешение. Отказ не мешает поставить новую версию.
Function RemoveTauriMsi
  StrCpy $0 0
  ${Do}
    System::Call 'msi::MsiEnumRelatedProductsW(w "${OLD_MSI}", i 0, i r0, w .r1) i .r2'
    ${If} $2 <> 0
      ${Break}
    ${EndIf}
    DetailPrint "Удаление прежней версии ${PRODUCT_NAME} (MSI $1)"
    StrCpy $3 1
    ClearErrors
    ExecWait '"$SYSDIR\msiexec.exe" /x $1 /passive /norestart' $3
    ${If} $3 <> 0
    ${AndIf} $3 <> 3010
      DetailPrint "Прежняя версия не удалена (код $3)"
      IntOp $0 $0 + 1
    ${EndIf}
  ${LoopUntil} $0 > 8
FunctionEnd
!endif

Section "Install"
  StrCpy $HadInstall 0
  ; Обычное место версии Tauri: ярлык мог остаться, даже если самой программы уже нет.
  StrCpy $OldExe "$LOCALAPPDATA\${OLD_KEY}\${OLD_EXE}"
  ${If} ${FileExists} "$INSTDIR\${MAIN_EXE}"
    StrCpy $HadInstall 1
  ${EndIf}

  !insertmacro WaitForExit "$INSTDIR\${MAIN_EXE}"
  !insertmacro WaitForExit "$INSTDIR\${TORR_EXE}"
  Call RemoveTauriInstall
!ifdef OLD_MSI
  Call RemoveTauriMsi
!endif

  ; Папка прошлой версии заменяется целиком, чтобы не копились лишние файлы, но только если
  ; в ней действительно наша программа.
  ${If} ${FileExists} "$INSTDIR\${MAIN_EXE}"
  ${AndIf} ${FileExists} "$INSTDIR\uninstall.exe"
    RMDir /r "$INSTDIR"
  ${EndIf}

  SetOutPath "$INSTDIR"
  File /r /x "*.pdb" "${SOURCE_DIR}\*.*"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${PRODUCT_NAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$\"$INSTDIR\${MAIN_EXE}$\""
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" "$\"$INSTDIR$\""
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegStr HKCU "${UNINSTKEY}" "QuietUninstallString" "$\"$INSTDIR\uninstall.exe$\" /S"
  WriteRegStr HKCU "${UNINSTKEY}" "URLInfoAbout" "https://github.com/AXELL2022/Lampa-Wraper"
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" "$0"
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1

  ; В меню «Пуск» ярлык нужен всегда, на рабочем столе — при первой установке или если он был.
  !insertmacro FindLinkPlace "$SMPROGRAMS"
  CreateShortcut "$LinkPath" "$INSTDIR\${MAIN_EXE}"
  !insertmacro FindLinkPlace "$DESKTOP"
  ${If} $HadInstall = 0
  ${OrIf} $LinkOurs = 1
    CreateShortcut "$LinkPath" "$INSTDIR\${MAIN_EXE}"
  ${EndIf}
  !insertmacro RetargetPinned "${TASKBAR_DIR}"

  Call EnsureWebView2
  Pop $0
SectionEnd

Function .onInstSuccess
  ; В обычной установке запустить Lampa предлагает последняя страница.
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    ${GetParameters} $R0
    ClearErrors
    ${GetOptions} $R0 "/R" $R1
    ${If} $UpdateMode = 1
    ${OrIfNot} ${Errors}
      Exec '"$INSTDIR\${MAIN_EXE}"'
    ${EndIf}
  ${EndIf}
FunctionEnd

Section "Uninstall"
  !insertmacro WaitForExit "$INSTDIR\${MAIN_EXE}"
  !insertmacro WaitForExit "$INSTDIR\${TORR_EXE}"
  ; Удаляется только папка, в которой действительно стоит программа.
  ${If} ${FileExists} "$INSTDIR\${MAIN_EXE}"
    RMDir /r /REBOOTOK "$INSTDIR"
  ${Else}
    Delete "$INSTDIR\uninstall.exe"
    RMDir "$INSTDIR"
  ${EndIf}
  ${If} $UpdateMode <> 1
    !insertmacro RemoveLinks "$SMPROGRAMS"
    !insertmacro RemoveLinks "$DESKTOP"
  ${EndIf}
  DeleteRegKey HKCU "${UNINSTKEY}"
  ${If} $PassiveMode = 1
    SetAutoClose true
  ${EndIf}
SectionEnd
