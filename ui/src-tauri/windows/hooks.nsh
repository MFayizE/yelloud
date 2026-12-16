!macro NSIS_HOOK_PREINSTALL
  ; audiodg.exe keeps the APO DLL open while audio plays. A DLL in use cannot be overwritten, but it
  ; can be renamed; POSTINSTALL deletes it once the audio service has restarted on the new one.
  Delete "$INSTDIR\osb_win_apo.old.dll"
  Rename "$INSTDIR\osb_win_apo.dll" "$INSTDIR\osb_win_apo.old.dll"
  ClearErrors
!macroend

!macro NSIS_HOOK_POSTINSTALL
  DetailPrint "Setting up and testing your playback devices. Sound stops for a few seconds..."
  nsExec::ExecToLog '"$INSTDIR\osb-apo-setup.exe" install --dll-path "$INSTDIR\osb_win_apo.dll"'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONEXCLAMATION "Open Sound Booster is installed, but none of your playback devices could be set up. Click $\"Show details$\" in the installer to see why." /SD IDOK
  ${EndIf}
  Delete "$INSTDIR\osb_win_apo.old.dll"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DetailPrint "Putting your playback devices back the way they were. Sound stops for a few seconds..."
  nsExec::ExecToLog '"$INSTDIR\osb-apo-setup.exe" uninstall'
  Pop $0
!macroend
