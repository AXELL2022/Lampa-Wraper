; Ставит Microsoft Edge WebView2 Runtime, если его нет (в Windows 11 и обновлённой Windows 10 он
; есть), как это делал установщик Tauri. Результат EnsureWebView2 в стеке: «present» — уже
; стоял, «installed», «refused» — не скачан или подписан не Microsoft, «failed <код>».
; Установку Lampa неудача не останавливает: программа сама покажет ссылку на загрузку.
!ifndef WEBVIEW2_CLIENT
  !define WEBVIEW2_CLIENT "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
!endif
!ifndef WEBVIEW2_URL
  !define WEBVIEW2_URL "https://go.microsoft.com/fwlink/p/?LinkId=2124703"
!endif

Function EnsureWebView2
  Push $0
  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\${WEBVIEW2_CLIENT}" "pv"
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    ReadRegStr $0 HKCU "SOFTWARE\Microsoft\EdgeUpdate\Clients\${WEBVIEW2_CLIENT}" "pv"
  ${EndIf}
  ${If} $0 != ""
  ${AndIf} $0 != "0.0.0.0"
    StrCpy $0 "present"
  ${Else}
    DetailPrint "Загрузка Microsoft Edge WebView2"
    InitPluginsDir
    System::Call 'kernel32::SetEnvironmentVariableW(w "LAMPA_SETUP_WV2", w "$PLUGINSDIR\WebView2Setup.exe")'
    nsExec::Exec `"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "$$ErrorActionPreference='Stop'; $$ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol='Tls12'; $$f=$$env:LAMPA_SETUP_WV2; Invoke-WebRequest -UseBasicParsing -TimeoutSec 60 '${WEBVIEW2_URL}' -OutFile $$f; $$s=Get-AuthenticodeSignature $$f; if ($$s.Status -ne 'Valid' -or $$s.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation,') { exit 1 }"`
    Pop $0
    ${If} $0 != "0"
      DetailPrint "Не удалось скачать Microsoft Edge WebView2"
      StrCpy $0 "refused"
    ${Else}
      DetailPrint "Установка Microsoft Edge WebView2"
      ClearErrors
      ExecWait '"$PLUGINSDIR\WebView2Setup.exe" /silent /install' $0
      ${If} $0 == "0"
        StrCpy $0 "installed"
      ${Else}
        DetailPrint "Microsoft Edge WebView2 не установлен (код $0)"
        StrCpy $0 "failed $0"
      ${EndIf}
    ${EndIf}
  ${EndIf}
  Exch $0
FunctionEnd
