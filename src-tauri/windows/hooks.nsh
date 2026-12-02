; NSIS installer hooks for POS Studio (Tauri 2: bundle.windows.nsis.installerHooks; M7, V14).
; ASCII only: NSIS reads an included file without a BOM in the ANSI code page.
;
; The installer runs per-machine (admin), so it can add an inbound Windows Firewall rule for the
; application itself: one program rule covers the embedded API server (TCP port of the main
; machine) and mDNS (UDP 5353), on every profile because shop PCs often get the "Public" profile.
; An older rule with the same name is removed first so reinstalls / updates never duplicate it.
; MAINBINARYNAME is defined by the installer.nsi template of the Tauri CLI.
; nsExec pushes its exit code; it is popped into $0, and $0 is restored afterwards.

!macro NSIS_HOOK_POSTINSTALL
  Push $0
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="POS Studio"'
  Pop $0
  nsExec::ExecToLog 'netsh advfirewall firewall add rule name="POS Studio" dir=in action=allow program="$INSTDIR\${MAINBINARYNAME}.exe" enable=yes profile=any'
  Pop $0
  Pop $0
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  Push $0
  nsExec::ExecToLog 'netsh advfirewall firewall delete rule name="POS Studio"'
  Pop $0
  Pop $0
!macroend
