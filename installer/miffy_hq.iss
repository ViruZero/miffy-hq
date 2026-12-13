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
  #define MyAppVersion "0.1.2"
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
; The asset bundle version keeps fresh installs in sync on first launch.
Source: "assets\.asset_version"; DestDir: "{app}\assets"; Flags: ignoreversion

; Character packs, user avatars and study scenes. These are non-secret images.
Source: "assets\packs\*"; DestDir: "{app}\assets\packs"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "assets\avatars\*"; DestDir: "{app}\assets\avatars"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "assets\study\*.png"; DestDir: "{app}\assets\study"; Flags: ignoreversion

; Animated Miffy study background and user-droppable local music.
Source: "assets\study_miffy.gif"; DestDir: "{app}\assets"; Flags: ignoreversion
Source: "assets\music\*"; DestDir: "{app}\assets\music"; Flags: ignoreversion recursesubdirs createallsubdirs

; Notebook diagram helper and the short asset note.
Source: "scripts\render_problem_diagram.py"; DestDir: "{app}\scripts"; Flags: ignoreversion
Source: "assets\README.txt"; DestDir: "{app}\assets"; Flags: ignoreversion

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

[Run]
Filename: "{app}\miffy-hq.exe"; Description: "Launch Miffy HQ"; StatusMsg: "Opening Miffy HQ..."; Flags: nowait postinstall skipifsilent

; No [InstallDelete] and no [UninstallDelete] here on purpose.
; They would erase user data in {app}\data (config, chats, notebooks) during
; an update or uninstall. Inno only removes files that it installed.
