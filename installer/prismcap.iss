; Inno Setup script for the Prismcap installer.
; Built by CI: ISCC /DAppVersion=x.y.z installer\prismcap.iss  (expects target\release\prismcap.exe)
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{B3E1A7D4-52C9-4F0E-8A61-7D90C2E4F135}
AppName=Prismcap
AppVersion={#AppVersion}
AppVerName=Prismcap {#AppVersion}
AppPublisher=Prismcap contributors
AppPublisherURL=https://github.com/TheBuildShelf/prismcap
AppSupportURL=https://github.com/TheBuildShelf/prismcap/issues
AppUpdatesURL=https://github.com/TheBuildShelf/prismcap/releases
DefaultDirName={autopf}\Prismcap
DefaultGroupName=Prismcap
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=..\dist
OutputBaseFilename=Prismcap-Setup
SetupIconFile=..\app\icon.ico
UninstallDisplayIcon={app}\prismcap.exe
UninstallDisplayName=Prismcap
LicenseFile=..\LICENSE
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
RestartApplications=no

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
Source: "..\target\release\prismcap.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Prismcap"; Filename: "{app}\prismcap.exe"
Name: "{autodesktop}\Prismcap"; Filename: "{app}\prismcap.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "Prismcap"; ValueType: none; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\prismcap.exe"; Description: "Start Prismcap"; Flags: nowait postinstall skipifsilent
