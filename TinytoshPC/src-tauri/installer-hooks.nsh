; Extra steps for the Windows installer

!macro NSIS_HOOK_POSTINSTALL
  ; A copy that was unzipped somewhere else may be registered to start with Windows: start this one instead
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "TinytoshPC"
  StrCmp $0 "" +2
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "TinytoshPC" '"$INSTDIR\${MAINBINARYNAME}.exe" --minimized'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Nothing is left to start with Windows
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "TinytoshPC"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "TinytoshPC"
!macroend
