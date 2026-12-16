!macro NSIS_HOOK_POSTINSTALL
  DetailPrint "Installing Open Sound Booster System Audio Processing Object..."
  nsExec::ExecToLog '"$INSTDIR\osb-apo-setup.exe" install --dll-path "$INSTDIR\osb_win_apo.dll"'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DetailPrint "Restoring original Windows audio endpoints and uninstalling System APO..."
  nsExec::ExecToLog '"$INSTDIR\osb-apo-setup.exe" uninstall'
!macroend
