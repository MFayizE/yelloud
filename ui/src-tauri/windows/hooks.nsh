!macro NSIS_HOOK_PREINSTALL
  ; audiodg.exe keeps the APO DLL open while audio plays. A DLL in use cannot be overwritten, but it
  ; can be renamed; POSTINSTALL deletes it once the audio service has restarted on the new one.
  Delete "$INSTDIR\osb_win_apo.old.dll"
  Rename "$INSTDIR\osb_win_apo.dll" "$INSTDIR\osb_win_apo.old.dll"
  ClearErrors
!macroend

!macro NSIS_HOOK_POSTINSTALL
  DetailPrint "Installing Open Sound Booster System Audio Processing Object..."
  nsExec::ExecToLog '"$INSTDIR\osb-apo-setup.exe" install --dll-path "$INSTDIR\osb_win_apo.dll"'
  Delete "$INSTDIR\osb_win_apo.old.dll"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DetailPrint "Restoring original Windows audio endpoints and uninstalling System APO..."
  nsExec::ExecToLog '"$INSTDIR\osb-apo-setup.exe" uninstall'
!macroend
