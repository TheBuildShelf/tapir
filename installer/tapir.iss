; Inno Setup script for the Tapir installer.
; Built by CI: ISCC /DAppVersion=x.y.z installer\tapir.iss  (expects target\release\tapir.exe)
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{B3E1A7D4-52C9-4F0E-8A61-7D90C2E4F135}
AppName=Tapir
AppVersion={#AppVersion}
AppVerName=Tapir {#AppVersion}
AppPublisher=Tapir contributors
AppPublisherURL=https://github.com/TheBuildShelf/tapir
AppSupportURL=https://github.com/TheBuildShelf/tapir/issues
AppUpdatesURL=https://github.com/TheBuildShelf/tapir/releases
DefaultDirName={autopf}\Tapir
DefaultGroupName=Tapir
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=..\dist
OutputBaseFilename=Tapir-Setup
SetupIconFile=..\app\icon.ico
UninstallDisplayIcon={app}\tapir.exe
UninstallDisplayName=Tapir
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
Source: "..\target\release\tapir.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Tapir"; Filename: "{app}\tapir.exe"
Name: "{autodesktop}\Tapir"; Filename: "{app}\tapir.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "Tapir"; ValueType: none; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\tapir.exe"; Description: "Start Tapir"; Flags: nowait postinstall skipifsilent
