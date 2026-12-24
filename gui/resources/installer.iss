#if VER != EncodeVer(6,7,4)
  #error Mirrorage Setup requires Inno Setup 6.7.4.
#endif
#ifndef InstallerVersion
  #error Supply /DInstallerVersion.
#endif
#ifndef MsiFile
  #error Supply /DMsiFile.
#endif
#ifndef MsiProductCode
  #error Supply /DMsiProductCode.
#endif
#ifndef SetupLicense
  #error Supply /DSetupLicense.
#endif

[Setup]
AppId=Mirrorage Setup
AppName=Mirrorage
AppVersion={#InstallerVersion}
AppPublisher=Mirrorage
DefaultDirName={code:DefaultInstallDirectory}
UsePreviousAppDir=no
Uninstallable=no
CreateUninstallRegKey=no
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
DisableWelcomePage=no
DisableDirPage=no
DisableProgramGroupPage=yes
DisableFinishedPage=no
CloseApplications=no
RestartApplications=no
AppendDefaultDirName=no
ShowLanguageDialog=yes
LanguageDetectionMethod=uilanguage
UsePreviousLanguage=no
WizardStyle=modern dynamic windows11
SetupIconFile=app.ico
WizardSmallImageFile=installer-icon.png
WizardImageFile=installer-icon.png
WizardKeepAspectRatio=yes
LicenseFile={#SetupLicense}
SetupLogging=no
OutputBaseFilename=MirrorageSetup

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "zh"; MessagesFile: "installer-zh-CN.isl"

[CustomMessages]
en.InstallTitle=Installing Mirrorage
zh.InstallTitle=正在安装 Mirrorage
en.InstallWait=Please wait while Windows Installer finishes.
zh.InstallWait=请等待 Windows Installer 完成安装。
en.InstallFailed=Windows Installer returned error %1.%nLog: %2
zh.InstallFailed=Windows Installer 返回错误 %1。%n日志：%2
en.InstallStartFailed=Could not start Windows Installer: %1
zh.InstallStartFailed=无法启动 Windows Installer：%1
en.InvalidDirectory=Choose a writable installation folder and do not select the root of a drive.
zh.InvalidDirectory=请选择可写的安装文件夹，不要选择驱动器根目录。
en.RepairDifferentDirectory=This version is already installed. Uninstall it first if you need to move it to a different folder.
zh.RepairDifferentDirectory=此版本已安装。如需移动到其他目录，请先卸载此版本。
en.RestartRequired=Mirrorage was installed. Restart Windows when convenient to complete the installation.
zh.RestartRequired=Mirrorage 已安装。请在方便时重启 Windows 以完成安装。
en.RestartInitiated=Windows Installer reported that a restart was initiated.
zh.RestartInitiated=Windows Installer 报告已发起重启。

[Files]
Source: "{#MsiFile}"; DestName: "MirrorageWin.msi"; Flags: dontcopy noencryption nocompression

[Code]
var
  Progress: TOutputMarqueeProgressWizardPage;
  MsiExitCode: Integer;
  Installing: Boolean;

function MsiQueryProductState(ProductCode: String): Integer;
  external 'MsiQueryProductStateW@{sys}\msi.dll stdcall setuponly delayload';

function ExistingInstallDirectory: String;
begin
  if not RegQueryStringValue(HKCU, 'Software\Mirrorage\Installer', 'InstallFolder', Result) then
    Result := '';
end;

function DefaultInstallDirectory(Param: String): String;
begin
  Result := ExistingInstallDirectory;
  if Result = '' then
    Result := ExpandConstant('{localappdata}\Mirrorage');
end;

procedure BrowseInstallDirectory(Sender: TObject);
var
  Selected: String;
begin
  Selected := WizardForm.DirEdit.Text;
  if not DirExists(Selected) then
    Selected := ExtractFileDir(Selected);
  if BrowseForFolder(SetupMessage(msgBrowseDialogTitle), Selected, True) then
    WizardForm.DirEdit.Text := Selected;
end;

procedure InitializeWizard;
begin
  WizardForm.DirBrowseButton.OnClick := @BrowseInstallDirectory;
  Progress := CreateOutputMarqueeProgressPage(CustomMessage('InstallTitle'), CustomMessage('InstallWait'));
end;

procedure CancelButtonClick(CurPageID: Integer; var Cancel, Confirm: Boolean);
begin
  { Let Windows Installer finish or roll back rather than killing its transaction. }
  if Installing then
    Cancel := False;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Target, Previous, Params, MsiLog, NativeInstaller: String;
begin
  Result := '';
  Target := RemoveBackslashUnlessRoot(WizardDirValue);
  if (Length(Target) <= 3) or (Pos(Chr(34), Target) > 0) then begin
    Result := CustomMessage('InvalidDirectory');
    Exit;
  end;
  Previous := RemoveBackslashUnlessRoot(ExistingInstallDirectory);
  if (MsiQueryProductState('{#MsiProductCode}') = 5) and
     ((Previous = '') or (CompareText(Target, Previous) <> 0)) then begin
    Result := CustomMessage('RepairDifferentDirectory');
    Exit;
  end;

  ExtractTemporaryFile('MirrorageWin.msi');
  { Ordinary successful installs leave no persistent setup diagnostic file.
    Explicit /LOG requests are user-selected and keep their companion MSI log. }
  MsiLog := ExpandConstant('{log}');
  if MsiLog = '' then
    MsiLog := ExpandConstant('{tmp}\MirrorageInstall.log')
  else
    MsiLog := ChangeFileExt(MsiLog, '.msi.log');
  Params := '/i "' + ExpandConstant('{tmp}\MirrorageWin.msi') +
    '" /qn /norestart REBOOT=ReallySuppress /L*v "' + MsiLog + '" INSTALLFOLDER="' + Target + '"';
  { Inno 6.7.4 disables WOW64 redirection for Exec in x64 install mode. }
  NativeInstaller := ExpandConstant('{sys}\msiexec.exe');

  Installing := True;
  if not WizardSilent then begin
    Progress.Show;
    Progress.Animate;
  end;
  try
    if not Exec(NativeInstaller, Params, ExpandConstant('{tmp}'), SW_HIDE, ewWaitUntilTerminated, MsiExitCode) then
      Result := FmtMessage(CustomMessage('InstallStartFailed'), [SysErrorMessage(MsiExitCode)])
    else if (MsiExitCode <> 0) and (MsiExitCode <> 3010) and (MsiExitCode <> 1641) then
      Result := FmtMessage(CustomMessage('InstallFailed'), [IntToStr(MsiExitCode), MsiLog]);
    Log('Windows Installer result: ' + IntToStr(MsiExitCode) + '; log: ' + MsiLog);
  finally
    if not WizardSilent then
      Progress.Hide;
    Installing := False;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and not WizardSilent then begin
    if MsiExitCode = 3010 then
      MsgBox(CustomMessage('RestartRequired'), mbInformation, MB_OK)
    else if MsiExitCode = 1641 then
      MsgBox(CustomMessage('RestartInitiated'), mbInformation, MB_OK);
  end;
end;

function GetCustomSetupExitCode: Integer;
begin
  Result := MsiExitCode;
end;
