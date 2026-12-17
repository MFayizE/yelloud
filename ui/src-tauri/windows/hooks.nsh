; Up to version 0.6 the app was called Open Sound Booster. To Windows that is another program, with a
; folder of its own.
!define OLD_NAME "Open Sound Booster"
!define OLD_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${OLD_NAME}"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

; To be used when the new version has taken over the playback devices. Both versions share the helper
; service and the entries in the registry, so the old uninstaller must not clean those up. Without
; its osb-helper.exe it cannot, and only removes its own files and shortcuts.
!macro REMOVE_OLD_VERSION
  ReadRegStr $0 HKLM "${OLD_KEY}" "UninstallString"
  ; It is in quotes.
  StrCpy $0 $0 -1 1
  ${GetParent} $0 $1
  ${If} $0 != ""
  ${AndIf} $1 != ""
  ${AndIf} $1 != $INSTDIR
    DetailPrint "Removing ${OLD_NAME}, the former name of this app..."
    ; Only when both belong to the same user, which is what everyone else has.
    ReadRegStr $2 HKCU "${RUN_KEY}" "${OLD_NAME}"
    ${If} $2 != ""
      WriteRegStr HKCU "${RUN_KEY}" "${PRODUCTNAME}" '"$INSTDIR\${MAINBINARYNAME}.exe" --background'
    ${EndIf}
    Delete "$1\osb-helper.exe"
    ; A program that still runs cannot be deleted, but it can be renamed.
    Rename "$1\osb-helper.exe" "$1\osb-helper.old.exe"
    Delete "$1\osb-helper.old.exe"
    Delete "$1\helper.log"
    ; With _?= it is not copied elsewhere first, so it can be waited for. It cannot delete itself then.
    ExecWait '"$0" /S _?=$1'
    Delete "$0"
    RMDir "$1"
  ${EndIf}
  ClearErrors
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; audiodg.exe keeps the APO DLL open while audio plays, and the helper service runs all the time.
  ; Files in use cannot be overwritten, but they can be renamed. POSTINSTALL deletes them once the
  ; new ones have taken over.
  Delete "$INSTDIR\osb_win_apo.old.dll"
  Rename "$INSTDIR\osb_win_apo.dll" "$INSTDIR\osb_win_apo.old.dll"
  Delete "$INSTDIR\osb-helper.old.exe"
  Rename "$INSTDIR\osb-helper.exe" "$INSTDIR\osb-helper.old.exe"
  ; Its name up to version 0.2.
  Delete "$INSTDIR\osb-apo-setup.exe"
  ClearErrors
!macroend

!macro NSIS_HOOK_POSTINSTALL
  DetailPrint "Setting up and testing your playback devices. Sound stops for a few seconds..."
  nsExec::ExecToLog '"$INSTDIR\osb-helper.exe" install --dll-path "$INSTDIR\osb_win_apo.dll"'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONEXCLAMATION "Yelloud is installed, but none of your playback devices could be set up. Click $\"Show details$\" in the installer to see why." /SD IDOK
  ${EndIf}
  Delete "$INSTDIR\osb_win_apo.old.dll"
  Delete "$INSTDIR\osb-helper.old.exe"
  !insertmacro REMOVE_OLD_VERSION
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DetailPrint "Putting your playback devices back the way they were. Sound stops for a few seconds..."
  nsExec::ExecToLog '"$INSTDIR\osb-helper.exe" uninstall'
  Pop $0
!macroend
