; Single per-user package. The updater extracts into its own empty directory,
; verifies the payload and replaces the running image with rollback support.
Unicode true
RequestExecutionLevel user
ManifestDPIAware true
AllowSkipFiles off
SetCompressor /SOLID lzma
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "WordFunc.nsh"
!include "x64.nsh"

!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\MineRust"
!define LOCK "Local\MineRust.Launcher.1"
!define MUI_ICON "..\..\apps\launcher\assets\minerust.ico"
!define MUI_UNICON "${MUI_ICON}"
Name "MineRust"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\MineRust"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "MineRust"
VIAddVersionKey "CompanyName" "MineRust"
VIAddVersionKey "FileDescription" "MineRust Launcher Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MineRust"

Var WelcomeTitle
Var WelcomeText
!define MUI_WELCOMEPAGE_TITLE "$WelcomeTitle"
!define MUI_WELCOMEPAGE_TEXT "$WelcomeText"
!insertmacro MUI_PAGE_WELCOME
!define MUI_COMPONENTSPAGE_TEXT_TOP "Выберите, где создать ярлыки MineRust."
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\MineRust.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Запустить MineRust"
!insertmacro MUI_PAGE_FINISH
!define MUI_UNCONFIRMPAGE_TEXT_TOP "Удалить MineRust и его ярлыки? Миры, настройки, файлы игры и данные входа останутся на компьютере."
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"

Var LockHandle

; Keep the launcher and the installer from writing to the installation together.
!macro TakeLock
  System::Call 'kernel32::CreateMutexW(p 0, i 0, w "${LOCK}") p.r0'
  StrCpy $LockHandle $0
  StrCmp $0 0 busy
  retry:
  System::Call 'kernel32::WaitForSingleObject(p r0, i 0) i.r1'
  StrCmp $1 0 locked
  StrCmp $1 128 locked
  busy:
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Закройте MineRust и повторите попытку." /SD IDCANCEL IDRETRY retry
    SetErrorLevel 3
    Quit
  locked:
  ; A sleeping GUI no longer owns the launcher mutex while Java is running.
  System::Call 'kernel32::OpenMutexW(i 0x100000, i 0, w "Local\MineRust.Playing.1") p.r0'
  StrCmp $0 0 available
  System::Call 'kernel32::CloseHandle(p r0)'
  StrCpy $0 $LockHandle
  System::Call 'kernel32::ReleaseMutex(p r0)'
  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Закройте Minecraft и повторите попытку." /SD IDCANCEL IDRETRY retry
  SetErrorLevel 3
  Quit
  available:
!macroend

!macro Unlock
  StrCpy $0 $LockHandle
  System::Call 'kernel32::ReleaseMutex(p r0)'
  System::Call 'kernel32::CloseHandle(p r0)'
!macroend

Function .onInit
  SetShellVarContext current
  SetRegView 64
  StrCpy $INSTDIR "$LOCALAPPDATA\Programs\MineRust"
  ${GetParameters} $0
  ; Support the v0.1.0 version probe without running the setup wizard.
  StrCmp $0 "--check-build ${VERSION}" good
  StrCmp $0 "--stage-update ${VERSION}" extract
  StrCpy $1 $0 2
  StrCmp $1 "--" bad
  Goto normal
  extract:
    SetSilent silent
    IfFileExists "$EXEDIR\MineRust.exe" bad
    IfFileExists "$EXEDIR\payload.sha256" bad
    ClearErrors
    SetOutPath "$EXEDIR"
    IfErrors bad
    SetOverwrite off
    File /oname=MineRust.exe "${BINARY}"
    IfErrors bad
    FileOpen $1 "$EXEDIR\payload.sha256" w
    IfErrors bad
    FileWrite $1 "${DIGEST}"
    FileClose $1
    IfErrors bad
  good:
    SetErrorLevel 0
    Quit
  bad:
    SetErrorLevel 2
    Quit
  normal:
    ${IfNot} ${RunningX64}
      MessageBox MB_ICONSTOP "Для MineRust требуется 64-разрядная Windows." /SD IDOK
      SetErrorLevel 2
      Quit
    ${EndIf}
    !insertmacro TakeLock
    ; The original portable 0.1.0 does not own our mutex. Its updater
    ; launches Setup just before closing the original window.
  legacyRetry:
    StrCpy $2 20
  waitLegacy:
    FindWindow $1 "Window Class" "MineRust"
    StrCmp $1 0 detect
    Sleep 100
    IntOp $2 $2 - 1
    IntCmp $2 0 legacyBusy waitLegacy waitLegacy
  legacyBusy:
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Закройте предыдущую версию MineRust и повторите попытку." /SD IDCANCEL IDRETRY legacyRetry
    SetErrorLevel 3
    Quit
  detect:
    ReadRegStr $0 HKCU "${KEY}" "DisplayVersion"
    StrCmp $0 "" fresh
    ReadRegStr $1 HKCU "${KEY}" "InstallLocation"
    StrCmp $1 "$INSTDIR" 0 conflict
    StrCpy $WelcomeTitle "Обновление MineRust"
    StrCpy $WelcomeText "Установлена версия $0. Она будет обновлена до ${VERSION} в той же папке.$\r$\n$\r$\n$INSTDIR$\r$\n$\r$\nИгры, миры, настройки и сохранённый вход останутся на месте."
    ${VersionCompare} "$0" "${VERSION}" $1
    StrCmp $1 1 older
    StrCmp $1 0 0 shortcuts
    StrCpy $WelcomeTitle "Повторная установка"
    StrCpy $WelcomeText "MineRust ${VERSION} уже установлен. Мастер заменит файлы программы в той же папке.$\r$\n$\r$\n$INSTDIR$\r$\n$\r$\nИгры, миры и настройки останутся на месте."
  shortcuts:
    Call RestoreShortcutChoice
    Goto allowed
  fresh:
    StrCpy $WelcomeTitle "Установка MineRust"
    StrCpy $WelcomeText "Лаунчер Minecraft Java Edition для Windows x64$\r$\nВерсия ${VERSION}$\r$\n$\r$\nПрограмма будет установлена для текущего пользователя в папку$\r$\n$INSTDIR$\r$\n$\r$\nМиры, файлы игры и настройки хранятся отдельно. Для установки не требуются права администратора."
    IfFileExists "$INSTDIR\MineRust.exe" conflict
    IfFileExists "$INSTDIR\Uninstall.exe" conflict allowed
  conflict:
    MessageBox MB_ICONSTOP "В папке $INSTDIR уже есть файлы другой установки. Проверьте папку перед установкой." /SD IDOK
    SetErrorLevel 4
    Quit
  older:
    MessageBox MB_ICONINFORMATION "Уже установлена более новая версия MineRust." /SD IDOK
    SetErrorLevel 5
    Quit
  allowed:
FunctionEnd

Section "MineRust и ярлык в меню «Пуск»" Main
  SectionIn RO
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File /oname=MineRust.exe "${BINARY}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\MineRust.lnk" "$INSTDIR\MineRust.exe" "" "$INSTDIR\MineRust.exe" 0
  WriteRegStr HKCU "${KEY}" "DisplayName" "MineRust"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "Publisher" "MineRust"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" '"$INSTDIR\MineRust.exe",0'
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" ${SIZE_KB}
SectionEnd

Section "Создать ярлык на рабочем столе" Desktop
  CreateShortcut "$DESKTOP\MineRust.lnk" "$INSTDIR\MineRust.exe" "" "$INSTDIR\MineRust.exe" 0
  WriteRegDWORD HKCU "${KEY}" "DesktopShortcut" 1
SectionEnd

Function RestoreShortcutChoice
  IfFileExists "$DESKTOP\MineRust.lnk" +2
    SectionSetFlags ${Desktop} 0
FunctionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${Main} "Установить лаунчер и добавить MineRust в меню «Пуск»."
  !insertmacro MUI_DESCRIPTION_TEXT ${Desktop} "Открывать MineRust с рабочего стола."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

; Release before the optional Launch button is evaluated on the finish page.
Section -Finish
  !insertmacro Unlock
SectionEnd

Function un.onInit
  SetShellVarContext current
  SetRegView 64
  ReadRegStr $0 HKCU "${KEY}" "InstallLocation"
  StrCmp $0 "$LOCALAPPDATA\Programs\MineRust" 0 refuse
  StrCmp $INSTDIR $0 0 refuse
  !insertmacro TakeLock
  Return
  refuse:
    SetErrorLevel 4
    Quit
FunctionEnd

Section "Uninstall"
  ReadRegDWORD $0 HKCU "${KEY}" "DesktopShortcut"
  StrCmp $0 1 0 +2
    Delete "$DESKTOP\MineRust.lnk"
  Delete "$SMPROGRAMS\MineRust.lnk"
  Delete "$INSTDIR\MineRust.exe"
  Delete "$INSTDIR\.minerust-rollback\MineRust.exe"
  Delete "$INSTDIR\.minerust-rollback\update.lock"
  RMDir "$INSTDIR\.minerust-rollback"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${KEY}"
  !insertmacro Unlock
SectionEnd
