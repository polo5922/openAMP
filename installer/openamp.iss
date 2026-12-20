; Installeur openAMP (Inno Setup 6). Construit par scripts/package.ps1.
#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef ExePath
  #define ExePath "..\target\dist\release\openamp-app.exe"
#endif

[Setup]
AppId={{7B0F3C52-8E1A-4D6B-9C2E-0A5D4F1E6B73}
AppName=openAMP
AppVersion={#AppVersion}
AppPublisher=openAMP
AppPublisherURL=https://github.com/polo5922/openAMP
DefaultDirName={autopf}\openAMP
DefaultGroupName=openAMP
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
LicenseFile=..\LICENSE
SetupIconFile=..\assets\openamp.ico
UninstallDisplayIcon={app}\openAMP.exe
OutputDir=..\dist
OutputBaseFilename=openAMP-{#AppVersion}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#ExePath}"; DestDir: "{app}"; DestName: "openAMP.exe"; Flags: ignoreversion
Source: "..\assets\openamp.ico"; DestDir: "{app}"; DestName: "openAMP.ico"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\openAMP"; Filename: "{app}\openAMP.exe"
Name: "{autodesktop}\openAMP"; Filename: "{app}\openAMP.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\openAMP.exe"; Description: "{cm:LaunchProgram,openAMP}"; Flags: nowait postinstall skipifsilent
