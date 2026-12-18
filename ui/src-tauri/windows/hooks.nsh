!macro NSIS_HOOK_PREINSTALL
  ; Nobody's Windows is changed without asking. Whoever installs without windows was told by the
  ; page they got it from, and an update changes nothing new.
  ${IfNot} ${Silent}
  ${AndIf} $PassiveMode <> 1
  ${AndIf} $UpdateMode <> 1
  ${AndIfNot} ${FileExists} "$INSTDIR\yelloud-helper.exe"
    MessageBox MB_OKCANCEL|MB_ICONINFORMATION "Yelloud adds an audio effect to your playback devices.$\n$\nFor that, it turns off the Windows rule that effects must be certified by Microsoft. This can keep some copy-protected content from playing.$\n$\nUninstalling puts everything back the way it was." IDOK yelloud_agreed
    Quit
    yelloud_agreed:
  ${EndIf}

  ; audiodg.exe keeps the APO DLL open while audio plays, and the helper service runs all the time.
  ; Files in use cannot be overwritten, but they can be renamed. POSTINSTALL deletes them once the
  ; new ones have taken over.
  Delete "$INSTDIR\yelloud_apo.old.dll"
  Rename "$INSTDIR\yelloud_apo.dll" "$INSTDIR\yelloud_apo.old.dll"
  Delete "$INSTDIR\yelloud-helper.old.exe"
  Rename "$INSTDIR\yelloud-helper.exe" "$INSTDIR\yelloud-helper.old.exe"
  ClearErrors
!macroend

!macro NSIS_HOOK_POSTINSTALL
  DetailPrint "Setting up and testing your playback devices. Sound stops for a few seconds..."
  nsExec::ExecToLog '"$INSTDIR\yelloud-helper.exe" install --dll-path "$INSTDIR\yelloud_apo.dll"'
  Pop $0
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONEXCLAMATION "Yelloud is installed, but none of your playback devices could be set up. Click $\"Show details$\" in the installer to see why." /SD IDOK
  ${EndIf}
  Delete "$INSTDIR\yelloud_apo.old.dll"
  Delete "$INSTDIR\yelloud-helper.old.exe"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DetailPrint "Putting your playback devices back the way they were. Sound stops for a few seconds..."
  nsExec::ExecToLog '"$INSTDIR\yelloud-helper.exe" uninstall'
  Pop $0
  ${If} $0 != 0
    DetailPrint "Warning: yelloud-helper uninstall returned exit code $0."
    MessageBox MB_OK|MB_ICONEXCLAMATION "Yelloud could not restore every playback device automatically (exit code $0). Click $\"Show details$\" to see why." /SD IDOK
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    ; Shared state under C:\ProgramData\Yelloud is cleaned up safely by `yelloud-helper.exe uninstall`
    ; using handle-based reparse checks rather than elevated NSIS Delete.
    ${If} $DeleteAppDataCheckboxState = 1
      SetShellVarContext current
      RMDir /r "$APPDATA\Yelloud"
    ${EndIf}
  ${EndIf}
!macroend
