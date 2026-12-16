[Setup]
AppId={{972C0B0B-943B-4A4E-BBA6-11B2E543A267}
AppName=VGN Tools
AppVersion={#AppVersion}
AppVerName=VGN Tools {#AppVersion}
AppPublisher=VGN Tools
VersionInfoVersion={#AppVersion}
VersionInfoDescription=VGN Tools Setup
DefaultDirName={localappdata}\Programs\VGN Tools
DefaultGroupName=VGN Tools
PrivilegesRequired=lowest
SetupArchitecture=x64
MinVersion=10.0
SetupIconFile=..\..\assets\vgn.ico
UninstallDisplayIcon={app}\vgn-tools.exe
WizardSmallImageFile=..\..\assets\vgn.png
WizardStyle=modern dark hidebevels
WizardSizePercent=100,100
DisableStartupPrompt=yes
LanguageDetectionMethod=uilanguage
ShowLanguageDialog=no
UsePreviousLanguage=no
DisableWelcomePage=yes
DisableDirPage=no
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableFinishedPage=yes
AllowNoIcons=no
CloseApplications=no
RestartApplications=no
Compression=lzma2
SolidCompression=yes
OutputBaseFilename=vgn-tools-{#AppVersion}-windows-x86_64-setup

[Languages]
Name: english; MessagesFile: "compiler:Default.isl"
Name: russian; MessagesFile: "compiler:Languages\Russian.isl"

[Messages]
english.WizardSelectDir=Install VGN Tools
english.SelectDirDesc=Version {#AppVersion} · For the current user
english.SelectDirBrowseLabel=Installation folder
russian.WizardSelectDir=Установка VGN Tools
russian.SelectDirDesc=Версия {#AppVersion} · Для текущего пользователя
russian.SelectDirBrowseLabel=Папка установки

[CustomMessages]
english.DesktopShortcut=Create a desktop shortcut
english.StartWithWindows=Start in the notification area when you sign in to Windows
english.RemoveApp=Uninstall VGN Tools
english.OtaInvalidTarget=The update folder does not match the registered VGN Tools installation, or the application files are missing.
english.OtaMissingPid=No process ID was provided for the running VGN Tools instance.
english.OtaCannotWait=The installer could not wait for VGN Tools to close. Close the application and try the update again.
russian.DesktopShortcut=Создать ярлык на рабочем столе
russian.StartWithWindows=Запускать в области уведомлений при входе в Windows
russian.RemoveApp=Удалить VGN Tools
russian.OtaInvalidTarget=Папка обновления не совпадает с зарегистрированной установкой VGN Tools или в ней нет файлов приложения.
russian.OtaMissingPid=Не указан идентификатор процесса VGN Tools для ожидания.
russian.OtaCannotWait=Не удалось дождаться завершения VGN Tools. Закройте приложение и повторите обновление.

[Files]
Source: "..\..\assets\wordmark.png"; Flags: dontcopy
Source: "{#AppBinary}"; DestDir: "{app}"; DestName: "vgn-tools.exe"; Flags: ignoreversion
Source: "vgn-tools.install"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\VGN Tools"; Filename: "{app}\vgn-tools.exe"; WorkingDir: "{app}"
Name: "{group}\{cm:RemoveApp}"; Filename: "{uninstallexe}"
Name: "{userdesktop}\VGN Tools"; Filename: "{app}\vgn-tools.exe"; WorkingDir: "{app}"; Check: AddDesktopShortcut
Name: "{userstartup}\VGN Tools"; Filename: "{app}\vgn-tools.exe"; WorkingDir: "{app}"; Parameters: "--tray"; Check: AddStartupShortcut

[InstallDelete]
Type: files; Name: "{userdesktop}\VGN Tools.lnk"; Check: RemoveDesktopShortcut
Type: files; Name: "{userstartup}\VGN Tools.lnk"; Check: RemoveStartupShortcut

[Run]
Filename: "{app}\vgn-tools.exe"; WorkingDir: "{app}"; Flags: nowait; Check: LaunchApp

[Code]
const
  SynchronizeAccess = $00100000;
  ErrorInvalidParameter = 87;
  WaitObject0 = 0;
  WaitTimeoutMs = 60000;

var
  Ota: Boolean;
  HadDesktopShortcut, HadStartupShortcut: Boolean;
  DesktopShortcut, StartupShortcut: TNewCheckBox;

function OpenProcess(Access: Cardinal; Inherit: BOOL; ProcessId: Cardinal): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Process: THandle; Milliseconds: Cardinal): Cardinal;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): BOOL;
  external 'CloseHandle@kernel32.dll stdcall';

function LaunchApp: Boolean;
begin
  Result := (not WizardSilent or Ota) and (ExpandConstant('{param:NOLAUNCH|0}') <> '1');
end;

function AddDesktopShortcut: Boolean;
begin
  Result := not Ota and DesktopShortcut.Checked;
end;

function AddStartupShortcut: Boolean;
begin
  Result := not Ota and StartupShortcut.Checked;
end;

function RemoveDesktopShortcut: Boolean;
begin
  Result := not Ota and HadDesktopShortcut and not DesktopShortcut.Checked;
end;

function RemoveStartupShortcut: Boolean;
begin
  Result := not Ota and HadStartupShortcut and not StartupShortcut.Checked;
end;

function NewOption(const MessageName: String; Top: Integer; Checked: Boolean): TNewCheckBox;
begin
  Result := TNewCheckBox.Create(WizardForm);
  Result.Parent := WizardForm.SelectDirPage;
  Result.Caption := CustomMessage(MessageName);
  Result.Checked := Checked;
  Result.SetBounds(0, Top, WizardForm.SelectDirPage.ClientWidth, ScaleY(20));
  Result.Anchors := [akLeft, akTop, akRight];
end;

procedure InitializeWizard;
var
  Wordmark: TBitmapImage;
  Top: Integer;
begin
  Ota := ExpandConstant('{param:OTA|0}') = '1';
  HadDesktopShortcut := GetPreviousData('DesktopShortcut', '0') = '1';
  HadStartupShortcut := GetPreviousData('StartupShortcut', '0') = '1';

  WizardForm.SelectDirBitmapImage.Hide;
  WizardForm.SelectDirLabel.Hide;
  WizardForm.SelectDirBrowseLabel.Top := ScaleY(51);
  Top := WizardForm.SelectDirBrowseLabel.Top + WizardForm.SelectDirBrowseLabel.Height + ScaleY(6);
  WizardForm.DirEdit.Top := Top;
  WizardForm.DirBrowseButton.Top := Top - ScaleY(1);
  Top := Top + WizardForm.DirEdit.Height + ScaleY(16);
  DesktopShortcut := NewOption('DesktopShortcut', Top, HadDesktopShortcut);
  StartupShortcut := NewOption('StartWithWindows', Top + ScaleY(27), HadStartupShortcut);

  if not WizardSilent then begin
    ExtractTemporaryFile('wordmark.png');
    Wordmark := TBitmapImage.Create(WizardForm);
    Wordmark.Parent := WizardForm.SelectDirPage;
    Wordmark.SetBounds(0, ScaleY(2), ScaleX(104), ScaleX(104) * 40 div 130);
    Wordmark.PngImage.LoadFromFile(ExpandConstant('{tmp}\wordmark.png'));
    Wordmark.Stretch := True;
  end;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpSelectDir then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
end;

procedure RegisterPreviousData(PreviousDataKey: Integer);
begin
  SetPreviousData(PreviousDataKey, 'DesktopShortcut', IntToStr(Ord(DesktopShortcut.Checked)));
  SetPreviousData(PreviousDataKey, 'StartupShortcut', IntToStr(Ord(StartupShortcut.Checked)));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Destination: String;
  Marker: AnsiString;
  Pid: Int64;
  Process: THandle;
begin
  Result := '';
  if not Ota then
    Exit;

  Destination := AddBackslash(WizardDirValue);
  if (WizardForm.PrevAppDir = '') or
     (CompareText(Destination, AddBackslash(WizardForm.PrevAppDir)) <> 0) or
     not FileExists(Destination + 'vgn-tools.exe') or
     not LoadStringFromFile(Destination + 'vgn-tools.install', Marker) or
     (Trim(Marker) <> 'setup') then begin
    Result := CustomMessage('OtaInvalidTarget');
    Exit;
  end;

  Pid := StrToInt64Def(ExpandConstant('{param:WAITPID|0}'), 0);
  if (Pid <= 0) or (Pid > 4294967295) then begin
    Result := CustomMessage('OtaMissingPid');
    Exit;
  end;

  Process := OpenProcess(SynchronizeAccess, False, Cardinal(Pid));
  if Process = 0 then begin
    if DLLGetLastError <> ErrorInvalidParameter then
      Result := CustomMessage('OtaCannotWait');
    Exit;
  end;

  try
    if WaitForSingleObject(Process, WaitTimeoutMs) <> WaitObject0 then
      Result := CustomMessage('OtaCannotWait');
  finally
    CloseHandle(Process);
  end;
end;
