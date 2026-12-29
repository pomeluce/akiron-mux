#ifndef AppVersion
  #define AppVersion "3.0.12"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\dist"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\release-assets"
#endif

[Setup]
AppId={{8E6A4E3B-6D52-4F8C-9C9E-3E9A0E5B4C21}
AppName=AkironMux
AppVersion={#AppVersion}
AppPublisher=AkironMux Contributors
AppPublisherURL=https://github.com/pomeluce/akiron-mux
AppSupportURL=https://github.com/pomeluce/akiron-mux/issues
DefaultDirName={autopf}\AkironMux
DefaultGroupName=AkironMux
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
CloseApplications=force
CloseApplicationsFilter=*.exe
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#if VER >= EncodeVer(6, 7, 0, 0)
RedirectionGuard=no
#endif
LicenseFile=..\..\LICENSE
SetupIconFile=..\..\assets\icons\akiron-mux.ico
UninstallDisplayIcon={app}\akmux.exe
OutputDir={#OutputDir}
OutputBaseFilename=AkironMux-{#AppVersion}-windows-x86_64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\akmux.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\akmuxd.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\akmux-cef-host.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\wsl-bin\*"; DestDir: "{app}\wsl-bin"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist
Source: "{#SourceDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\AkironMux"; Filename: "{app}\akmux.exe"
Name: "{autodesktop}\AkironMux"; Filename: "{app}\akmux.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\akmux.exe"; Description: "{cm:LaunchProgram,AkironMux}"; Flags: nowait postinstall skipifsilent
