; Ярлыки Lampa. Ярлык с тем же именем может принадлежать другой программе «Lampa»: такой не
; перезаписывается и не удаляется, а свой получает имя «<имя> Desktop».
!include "Win\COM.nsh"

; Своим считается ярлык на эту программу или на удалённую версию Tauri ($OldExe).
Var OldExe
Var LinkTarget
Var LinkOurs
Var LinkPath

!macro ReadLink LINK
  StrCpy $LinkTarget ""
  StrCpy $LinkOurs 0
  ${If} ${FileExists} "${LINK}"
    Push $0
    Push $1
    !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
    ${If} $0 P<> 0
      ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}", .r1)'
      ${If} $1 P<> 0
        ${IPersistFile::Load} $1 '("${LINK}", ${STGM_READ})'
        ; 260 — MAX_PATH, 4 — SLGP_RAWPATH.
        ${IShellLink::GetPath} $0 '(.s, 260, 0, 4)'
        Pop $LinkTarget
        ${IUnknown::Release} $1 ""
      ${EndIf}
      ${IUnknown::Release} $0 ""
    ${EndIf}
    Pop $1
    Pop $0
    ${If} $LinkTarget == "$INSTDIR\${MAIN_EXE}"
      StrCpy $LinkOurs 1
    ${ElseIf} $LinkTarget != ""
    ${AndIf} $LinkTarget == $OldExe
    ${AndIfNot} ${FileExists} "$OldExe"
      StrCpy $LinkOurs 1
    ${EndIf}
  ${EndIf}
!macroend

; $LinkPath — где должен лежать свой ярлык в папке DIR, $LinkOurs = 1 — он там уже есть.
!macro FindLinkPlace DIR
  StrCpy $LinkPath "${DIR}\${SHORTCUT}.lnk"
  !insertmacro ReadLink "$LinkPath"
  ${If} $LinkOurs = 0
  ${AndIf} ${FileExists} "$LinkPath"
    StrCpy $LinkPath "${DIR}\${SHORTCUT} Desktop.lnk"
    !insertmacro ReadLink "$LinkPath"
  ${EndIf}
!macroend

!macro RemoveLink LINK
  !insertmacro ReadLink "${LINK}"
  ${If} $LinkOurs = 1
    Delete "${LINK}"
  ${EndIf}
!macroend

!macro RemoveLinks DIR
  !insertmacro RemoveLink "${DIR}\${SHORTCUT}.lnk"
  !insertmacro RemoveLink "${DIR}\${SHORTCUT} Desktop.lnk"
!macroend

; Закреплённый на панели задач значок прежней версии начинает открывать новую.
!macro RetargetPinned DIR
  FindFirst $0 $1 "${DIR}\*.lnk"
  ${DoWhile} $1 != ""
    ; ReadLink меняет $0 и $1, поэтому путь передаётся отдельной переменной.
    StrCpy $LinkPath "${DIR}\$1"
    !insertmacro ReadLink "$LinkPath"
    ${If} $LinkOurs = 1
    ${AndIf} $LinkTarget == $OldExe
      CreateShortcut "$LinkPath" "$INSTDIR\${MAIN_EXE}"
    ${EndIf}
    FindNext $0 $1
  ${Loop}
  FindClose $0
!macroend
