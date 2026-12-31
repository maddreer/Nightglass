; Nightglass's setup: for this user only, so it needs no administrator.
;   makensis -DAPP=<folder with nightglass.exe and WebView2Loader.dll> -DVER=<version> -DOUT=<setup.exe> setup.nsi
Unicode true
!ifdef X64
  Target amd64-unicode
!endif
SetCompressor /SOLID lzma
!include MUI2.nsh
!include LogicLib.nsh
!include WinVer.nsh
!include x64.nsh
!include FileFunc.nsh

!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Nightglass"
Name "Nightglass"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Nightglass"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
RequestExecutionLevel user
ManifestSupportedOS all
ManifestDPIAware true
BrandingText "Nightglass ${VER}"
VIProductVersion "${VER}.0"
VIAddVersionKey "ProductName" "Nightglass"
VIAddVersionKey "FileDescription" "Nightglass Setup"
VIAddVersionKey "FileVersion" "${VER}"
VIAddVersionKey "ProductVersion" "${VER}"
VIAddVersionKey "LegalCopyright" "MIT licence, based on Riptide by pherber3"

!define MUI_ICON "..\..\assets\nightglass.ico"
!define MUI_UNICON "..\..\assets\nightglass.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "side.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "side.bmp"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "head.bmp"
!define MUI_HEADERIMAGE_UNBITMAP "head.bmp"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "This installs Nightglass ${VER}, a TIDAL player with 3D music visualizers.$\r$\n$\r$\nIf you already have it, this updates it and keeps your sign-in and settings.$\r$\n$\r$\nNightglass is unofficial and not affiliated with TIDAL. It needs a paid TIDAL subscription."
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\nightglass.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Start Nightglass"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Var Updating
; Nightglass was closed rather than asked to update: it stays closed.
Var Later
; A program that is running can't be replaced or removed.
!macro WAIT_CLOSED
  StrCpy $1 0
  ${Do}
    ${IfNot} ${FileExists} "$INSTDIR\nightglass.exe"
      ${Break}
    ${EndIf}
    ClearErrors
    FileOpen $0 "$INSTDIR\nightglass.exe" a
    ${IfNot} ${Errors}
      FileClose $0
      ${Break}
    ${EndIf}
    ; Started by Nightglass itself, which is about to quit: up to half a minute.
    ${If} $Updating == 1
    ${AndIf} $1 < 60
      IntOp $1 $1 + 1
      Sleep 500
      ${Continue}
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Nightglass is running. Quit it first, also from the icon by the clock, then choose Retry." /SD IDCANCEL IDRETRY +2
    Abort "Nightglass is still running."
  ${Loop}
!macroend

Function .onInit
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/UPDATE" $1
  ${IfNot} ${Errors}
    StrCpy $Updating 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $0 "/LATER" $1
  ${IfNot} ${Errors}
    StrCpy $Later 1
  ${EndIf}
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "Nightglass needs 64-bit Windows 10 or 11." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Section "Nightglass" Main
  SectionIn RO
  !insertmacro WAIT_CLOSED
  SetOutPath "$INSTDIR"
  File "${APP}\nightglass.exe"
  File "${APP}\WebView2Loader.dll"
  File "..\..\LICENSE"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Nightglass.lnk" "$INSTDIR\nightglass.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Nightglass"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VER}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\nightglass.exe"
  WriteRegStr HKCU "${KEY}" "Publisher" "maddreer"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  SectionGetSize ${Main} $0
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" $0
SectionEnd

Section "Desktop shortcut" Desktop
  ; An update doesn't bring back a shortcut that was deleted.
  ${If} $Updating != 1
    CreateShortcut "$DESKTOP\Nightglass.lnk" "$INSTDIR\nightglass.exe"
  ${EndIf}
SectionEnd

Section "-Start again"
  ${If} $Updating == 1
  ${AndIf} $Later != 1
    SetOutPath "$INSTDIR"
    Exec '"$INSTDIR\nightglass.exe"'
  ${EndIf}
SectionEnd

; Only what Nightglass put there goes, never the whole folder: it could be one the user chose.
Section "Uninstall"
  !insertmacro WAIT_CLOSED
  Delete "$INSTDIR\nightglass.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\uninstall.exe"
  Delete "$SMPROGRAMS\Nightglass.lnk"
  Delete "$DESKTOP\Nightglass.lnk"
  RMDir /r "$INSTDIR\cache"
  ${If} ${FileExists} "$INSTDIR\data\*.*"
    MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Remove your sign-in and settings too? Choose No to keep them for next time." /SD IDNO IDNO keep
    RMDir /r "$INSTDIR\data"
    keep:
  ${EndIf}
  SetOutPath "$TEMP"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
