; ============================================================================
;  Miffy HQ - Windows installer (Inno Setup 6)
;
;  Build from the repository root:
;    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" installer\miffy_hq.iss
;
;  Optional overrides:
;    ISCC.exe /DMyAppVersion=1.2.3 /DMyAppOutputBase=Miffy-HQ-Setup-v1.2.3 ...
;
;  The installer is per-user. It does not need administrator rights and it
;  never packages data\ or config.toml. User data stays in {app}\data.
; ============================================================================

#ifndef MyAppVersion
  #define MyAppVersion "0.1.3"
#endif
#ifndef MyAppOutputBase
  #define MyAppOutputBase "Miffy-HQ-Setup"
#endif

#define MyAppName "Miffy HQ"
#define MyAppPublisher "Miffy HQ Team"
#define MyAppURL "https://github.com/ViruZero/miffy-hq"

[Setup]
; A fixed AppId lets future installers update this install instead of adding
; a second copy in Apps & features.
AppId={{A1C0F5D2-7B64-4C0E-9A4E-5B1E2D3F8A71}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
VersionInfoVersion={#MyAppVersion}
VersionInfoProductName={#MyAppName}
VersionInfoProductVersion={#MyAppVersion}
VersionInfoDescription={#MyAppName} Setup
VersionInfoCompany={#MyAppPublisher}
VersionInfoCopyright=Copyright (C) Miffy HQ Team

; User-level install: %LOCALAPPDATA%\Programs\Miffy HQ.
; No administrator rights are needed to install or update.
DefaultDirName={localappdata}\Programs\Miffy HQ
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
DisableDirPage=no
DisableReadyPage=no
UsePreviousAppDir=yes
PrivilegesRequired=lowest
AllowNoIcons=no

; SourceDir=.. makes every path below relative to the repository root,
; so the requested asset paths read exactly as assets\... and installer\...
SourceDir=..
OutputDir=dist
OutputBaseFilename={#MyAppOutputBase}
Compression=lzma2/normal
SolidCompression=yes
SetupIconFile=assets\app_icon.ico
UninstallDisplayName={#MyAppName}
UninstallDisplayIcon={app}\miffy-hq.exe
WizardStyle=modern
WizardImageFile=installer\wizard_welcome.bmp
WizardSmallImageFile=installer\wizard_small.bmp
WizardImageStretch=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
CloseApplications=yes
CloseApplicationsFilter=miffy-hq.exe
; Must match the named mutex in src/main.rs. Setup and uninstall wait until
; Miffy HQ closes instead of leaving locked files behind.
AppMutex=MiffyHQ_Running_Mutex
RestartApplications=no
SetupLogging=yes
ChangesAssociations=no
ChangesEnvironment=no
DisableWelcomePage=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Messages]
WelcomeLabel1=Welcome to the Miffy HQ Setup Wizard
WelcomeLabel2=Install Miffy's cozy desktop workspace on your computer.%n%nMiffy HQ installs for your Windows account only, so no administrator rights are needed.
SelectDirDesc=Choose where Miffy's cozy workspace will live.
SelectDirLabel3=Setup will install Miffy HQ into the following folder. To install in a different folder, click Browse and select another folder.
InstallingLabel=Installing files and configuring workspace...
FinishedHeadingLabel=The storybook is open
FinishedLabel=Miffy HQ is installed. Your desktop workspace is ready.

[Files]
; The compiled application.
Source: "target\release\miffy-hq.exe"; DestDir: "{app}"; Flags: ignoreversion

; Storybook art used by the 30 FPS splash and the app shell.
Source: "assets\app_icon.ico"; DestDir: "{app}\assets"; Flags: ignoreversion
Source: "assets\app_icon.png"; DestDir: "{app}\assets"; Flags: ignoreversion
Source: "assets\splash_bg.png"; DestDir: "{app}\assets"; Flags: ignoreversion
Source: "assets\splash_tree.png"; DestDir: "{app}\assets"; Flags: ignoreversion
Source: "assets\splash_intro.mp4"; DestDir: "{app}\assets"; Flags: ignoreversion
Source: "assets\splash_frames\*.png"; DestDir: "{app}\assets\splash_frames"; Flags: ignoreversion

; Pre-launch updater illustration and crayon. They are also linked into the
; exe at compile time; the copies here keep the asset folder complete.
Source: "assets\updater_miffy.png"; DestDir: "{app}\assets"; Flags: ignoreversion
Source: "assets\updater_crayon.png"; DestDir: "{app}\assets"; Flags: ignoreversion
; The asset bundle version keeps fresh installs in sync on first launch.
Source: "assets\.asset_version"; DestDir: "{app}\assets"; Flags: ignoreversion

; Character packs, user avatars and study scenes. These are non-secret images.
Source: "assets\packs\*"; DestDir: "{app}\assets\packs"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "assets\avatars\*"; DestDir: "{app}\assets\avatars"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "assets\study\*.png"; DestDir: "{app}\assets\study"; Flags: ignoreversion

; Crisp study loop extracted from study_miffy.mp4 at 12 FPS.
Source: "assets\study_frames\*.jpg"; DestDir: "{app}\assets\study_frames"; Flags: ignoreversion
; User-droppable local music.
Source: "assets\music\*"; DestDir: "{app}\assets\music"; Flags: ignoreversion recursesubdirs createallsubdirs

; Notebook diagram helper and the short asset note.
Source: "scripts\render_problem_diagram.py"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "assets\README.txt"; DestDir: "{app}\assets"; Flags: ignoreversion

[InstallDelete]
; Upgrades from older releases: remove the retired 11 MB GIF and any stale
; frame set before the new loop is copied.
Type: files; Name: "{app}\assets\study_miffy.gif"
Type: filesandordirs; Name: "{app}\assets\study_frames"

[Icons]
; Start Menu shortcut. A top-level .lnk named "Miffy HQ" makes Windows Search
; return the app immediately after setup.
Name: "{autoprograms}\Miffy HQ"; Filename: "{app}\miffy-hq.exe"; WorkingDir: "{app}"; IconFilename: "{app}\assets\app_icon.ico"; Comment: "Miffy HQ - cozy AI desktop workspace"
Name: "{autodesktop}\Miffy HQ"; Filename: "{app}\miffy-hq.exe"; WorkingDir: "{app}"; IconFilename: "{app}\assets\app_icon.ico"; Comment: "Miffy HQ - cozy AI desktop workspace"

[Registry]
; Windows "App Paths" entry: typing "miffy-hq" or "Miffy HQ" in Windows Search
; or Run opens the app from any folder.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\miffy-hq.exe"; ValueType: string; ValueData: "{app}\miffy-hq.exe"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\miffy-hq.exe"; ValueType: string; ValueName: "Path"; ValueData: "{app}"

[UninstallDelete]
; The pre-launch updater replaces the whole asset bundle and leaves staging
; and backup folders next to it. Inno only removes files that it installed,
; so remove the asset folders explicitly here.
Type: filesandordirs; Name: "{app}\assets"
Type: filesandordirs; Name: "{app}\assets_staging"
Type: filesandordirs; Name: "{app}\assets_old"

; Updater downloads and temporary files. They normally live in the Windows
; temp folder and are removed after a successful run; these entries catch
; leftovers in {app} after a crash.
Type: files; Name: "{app}\miffy-hq-assets*.zip"
Type: files; Name: "{app}\miffy-hq-update-*.exe"
Type: files; Name: "{app}\*.tmp"
; Installer stamp written by [Code]. It is not user data.
Type: files; Name: "{app}\.installer_version"

; self-replace 1.5.x renames the running executable to a hidden random name
; such as ".miffy-hq.<random>.__relocated__.exe" next to the app. Remove any
; such backup or helper files. The same files in the Windows temp folder are
; removed by DeleteUpdaterTempFiles in [Code].
Type: files; Name: "{app}\.miffy-hq.*.__relocated__.exe"
Type: files; Name: "{app}\.miffy-hq.*.__temp__.exe"
Type: files; Name: "{app}\.miffy-hq.*.__selfdelete__.exe"

; data\ and data\config.toml are on purpose not listed above. They hold the
; user's saved data and are only removed after the prompt in [Code].

[Run]
Filename: "{app}\miffy-hq.exe"; Description: "Launch Miffy HQ"; StatusMsg: "Opening Miffy HQ..."; WorkingDir: "{app}"; Flags: nowait postinstall skipifsilent
; The app starts a silent upgrade of this setup. Open the new app when Setup
; finishes, and skip the release check so it cannot start another setup.
Filename: "{app}\miffy-hq.exe"; Parameters: "--skip-update-check"; WorkingDir: "{app}"; Flags: nowait runasoriginaluser; Check: WizardSilent

[Code]
// Inno fills DiskSpaceLabel with the exact size of the packaged payload.
// Make it stand out on the Select Destination page. Silent updates keep
// every wizard page hidden, so do not touch the wizard UI in that mode.
procedure InitializeWizard;
begin
  if not WizardSilent then
    WizardForm.DiskSpaceLabel.Font.Style := [fsBold];
end;

// Show the exact installed size in the Ready to Install summary. The Space
// parameter is indentation, not a size. Reuse the label that Inno fills from
// the [Files] payload on the Select Destination page; it also shows how much
// space is free in the chosen folder.
function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo,
  MemoComponentsInfo, MemoGroupInfo, MemoTasksInfo: String): String;
begin
  Result := '';
  if MemoUserInfoInfo <> '' then
    Result := Result + MemoUserInfoInfo + NewLine + NewLine;
  if MemoDirInfo <> '' then
    Result := Result + MemoDirInfo + NewLine + NewLine;
  if MemoTypeInfo <> '' then
    Result := Result + MemoTypeInfo + NewLine + NewLine;
  if MemoComponentsInfo <> '' then
    Result := Result + MemoComponentsInfo + NewLine + NewLine;
  if MemoGroupInfo <> '' then
    Result := Result + MemoGroupInfo + NewLine + NewLine;
  if MemoTasksInfo <> '' then
    Result := Result + MemoTasksInfo + NewLine + NewLine;

  Result := Result + 'Storage' + NewLine;
  Result := Result + WizardForm.DiskSpaceLabel.Caption;
end;

// Delete files that match a mask in one folder. Restart the search after
// every delete so a shrinking listing cannot skip an entry. Stop on a locked
// file or a matching folder to avoid an endless loop.
procedure DeleteMatchingFiles(const Dir, Mask: String);
var
  FindRec: TFindRec;
  FilePath: String;
begin
  while FindFirst(AddBackslash(Dir) + Mask, FindRec) do
  begin
    try
      if (FindRec.Attributes and FILE_ATTRIBUTE_DIRECTORY) <> 0 then
        Exit;
      FilePath := AddBackslash(Dir) + FindRec.Name;
      if not DeleteFile(FilePath) then
        Exit;
    finally
      FindClose(FindRec);
    end;
  end;
end;

// The updater downloads into GetTempDir (usually %LOCALAPPDATA%\Temp) and
// self-replace leaves hidden helpers there. {tmp} is Inno's own private
// folder, so clean the real Windows temp folder from code.
procedure DeleteUpdaterTempFiles;
var
  TempDir: String;
begin
  TempDir := GetTempDir;
  DeleteMatchingFiles(TempDir, 'miffy-hq-update-*.exe');
  DeleteMatchingFiles(TempDir, 'miffy-hq-setup-*.exe');
  DeleteMatchingFiles(TempDir, 'miffy-hq-assets-*.zip');
  DeleteMatchingFiles(TempDir, 'miffy-hq-silent-setup.attempt');
  DeleteMatchingFiles(TempDir, '.miffy-hq.*.__relocated__.exe');
  DeleteMatchingFiles(TempDir, '.miffy-hq.*.__temp__.exe');
  DeleteMatchingFiles(TempDir, '.miffy-hq.*.__selfdelete__.exe');
end;

// Stamp the installed release. The app compares this file with its own
// version before it starts another setup, so a finished upgrade cannot loop.
procedure CurStepChanged(CurStep: TSetupStep);
var
  AppDir: String;
  VersionText: String;
begin
  if CurStep <> ssPostInstall then
    Exit;

  AppDir := ExpandConstant('{app}');
  VersionText := '{#MyAppVersion}';

  if not SaveStringToFile(AppDir + '\.installer_version', VersionText, False) then
    RaiseException('Setup could not write the installer version file.');

  ForceDirectories(AppDir + '\assets');
  if not SaveStringToFile(AppDir + '\assets\.asset_version', VersionText, False) then
    RaiseException('Setup could not write the asset version file.');
end;

// Runs after the uninstaller has removed the app files. The updater asset
// folders are already gone at this point. Ask before touching saved data.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  AppDir: String;
  DataDir: String;
  ConfigFile: String;
  Prompt: String;
begin
  if CurUninstallStep <> usPostUninstall then
    Exit;

  DeleteUpdaterTempFiles;

  // Automated silent uninstalls never prompt or wait: keep all user data.
  if UninstallSilent() then
    Exit;

  AppDir := ExpandConstant('{app}');
  DataDir := AppDir + '\data';
  ConfigFile := DataDir + '\config.toml';

  if not (DirExists(DataDir) or FileExists(ConfigFile)) then
  begin
    RemoveDir(AppDir);
    Exit;
  end;

  Prompt := 'Do you also want to delete your saved Miffy HQ data (chat history, calendar events, timer logs, and settings)?' + #13#10 + #13#10 + 'Choose No to keep your data if you plan to reinstall later.';

  if MsgBox(Prompt, mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
  begin
    DelTree(DataDir, True, True, True);
    DeleteFile(ConfigFile);
    RemoveDir(AppDir);
  end;
end;
