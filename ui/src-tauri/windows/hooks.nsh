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
    MessageBox MB_OK|MB_ICONEXCLAMATION "Open Sound Booster is installed, but none of your playback devices could be set up. Click $\"Show details$\" in the installer to see why." /SD IDOK
  ${EndIf}
  Delete "$INSTDIR\osb_win_apo.old.dll"
  Delete "$INSTDIR\osb-helper.old.exe"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DetailPrint "Putting your playback devices back the way they were. Sound stops for a few seconds..."
  nsExec::ExecToLog '"$INSTDIR\osb-helper.exe" uninstall'
  Pop $0
!macroend
