; The Windows installer, which scripts/build-windows.ps1 builds:
;
;     makensis -DVERSION=0.1.120 -DAPP=<paperplane.exe> -DOUT=<installer> installer.nsi
;
; It installs for the current user, so it needs no admin rights. `/S` runs it without a window.
; Running it again replaces the installed version. Mail and settings are in
; %LOCALAPPDATA%\paperplane, which neither the installer nor the uninstaller touches.
Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID lzma

!include LogicLib.nsh
!include MUI2.nsh
!include WinVer.nsh
!include x64.nsh

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Paperplane"

Name "Paperplane"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Paperplane"
BrandingText "Paperplane ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Paperplane"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "Paperplane Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "Paperplane"
VIAddVersionKey "LegalCopyright" ""

!define MUI_ICON "AppIcon.ico"
!define MUI_UNICON "AppIcon.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\Paperplane.exe"
!define MUI_UNCONFIRMPAGE_TEXT_TOP "This removes Paperplane. Your mail and settings stay on this PC."

!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; An antivirus program holds a new file for a moment, so whatever touches one is tried for 5 seconds.
!macro DeleteFile FILE
  ${For} $1 1 20
    Delete "${FILE}"
    ${Unless} ${FileExists} "${FILE}"
      ${Break}
    ${EndUnless}
    Sleep 250
  ${Next}
!macroend

; Windows keeps the file of a running program from being written to or deleted.
!macro WaitUntilClosed
  ${If} ${FileExists} "$INSTDIR\Paperplane.exe"
    retry:
    ${For} $1 1 20
      ClearErrors
      FileOpen $0 "$INSTDIR\Paperplane.exe" a
      ${Unless} ${Errors}
        FileClose $0
        Goto closed
      ${EndUnless}
      Sleep 250
    ${Next}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION \
      "Paperplane is open. Close it, then choose Retry." /SD IDCANCEL IDRETRY retry
    SetErrorLevel 2
    Quit
    closed:
  ${EndIf}
!macroend

Function .onInit
  ${Unless} ${RunningX64}
  ${OrUnless} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "Paperplane needs 64-bit Windows 10 or later." /SD IDOK
    SetErrorLevel 2
    Quit
  ${EndUnless}
  !insertmacro WaitUntilClosed
FunctionEnd

Function un.onInit
  !insertmacro WaitUntilClosed
FunctionEnd

Section
  SetOutPath "$INSTDIR"
  ; Unpacked beside the old version, which stays if this fails.
  ClearErrors
  File "/oname=Paperplane.new" "${APP}"
  ${If} ${Errors}
    Delete "$INSTDIR\Paperplane.new"
    SetErrorLevel 2
    Abort "Paperplane could not be copied."
  ${EndIf}
  !insertmacro DeleteFile "$INSTDIR\Paperplane.exe"
  ${For} $1 1 20
    ClearErrors
    Rename "$INSTDIR\Paperplane.new" "$INSTDIR\Paperplane.exe"
    ${Unless} ${Errors}
      ${Break}
    ${EndUnless}
    Sleep 250
  ${Next}
  ${Unless} ${FileExists} "$INSTDIR\Paperplane.exe"
  ${OrIf} ${FileExists} "$INSTDIR\Paperplane.new"
    SetErrorLevel 2
    Abort "The old version could not be replaced."
  ${EndUnless}

  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Paperplane.lnk" "$INSTDIR\Paperplane.exe"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Paperplane"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\Paperplane.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "Paperplane"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  SectionGetSize 0 $0
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $0
SectionEnd

Section "Uninstall"
  ; A folder cannot be deleted while it is the current one.
  SetOutPath "$TEMP"
  Delete "$SMPROGRAMS\Paperplane.lnk"
  !insertmacro DeleteFile "$INSTDIR\Paperplane.exe"
  ${If} ${FileExists} "$INSTDIR\Paperplane.exe"
    SetErrorLevel 2
    Abort "Paperplane could not be deleted."
  ${EndIf}
  !insertmacro DeleteFile "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
