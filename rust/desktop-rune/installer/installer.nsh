; Installs into Programs\rune\orc-rune. electron-builder's own default, Programs\orc-rune, will not do: before orc's
; installer replaces %LOCALAPPDATA%\Programs\orc, it stops every program whose path starts with that, this one too.
; The installer reads its folder from InstallLocation, so a first install finds one there.
!macro preInit
  !ifndef BUILD_UNINSTALLER
    ReadRegStr $0 HKCU "${INSTALL_REGISTRY_KEY}" InstallLocation
    ${if} $0 == ""
      WriteRegStr HKCU "${INSTALL_REGISTRY_KEY}" InstallLocation "$LOCALAPPDATA\Programs\rune\${APP_FILENAME}"
    ${endif}
  !endif
!macroend
