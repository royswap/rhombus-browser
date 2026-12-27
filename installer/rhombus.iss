#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif

[Setup]
AppId={{8E9B3C4A-4B61-4F37-9D2B-7B4D9F8E2A11}
AppName=Rhombus Browser
AppVersion={#MyAppVersion}
AppPublisher=Rhombus Browser
DefaultDirName={localappdata}\Programs\Rhombus Browser
DefaultGroupName=Rhombus Browser
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=output
OutputBaseFilename=Rhombus-Setup-{#MyAppVersion}
SetupIconFile=..\assets\rhombus.ico
UninstallDisplayIcon={app}\rhombus.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
DisableProgramGroupPage=yes

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\target\release\rhombus.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\WebView2Loader.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\rhombus.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Rhombus Browser"; Filename: "{app}\rhombus.exe"; IconFilename: "{app}\rhombus.ico"
Name: "{autodesktop}\Rhombus Browser"; Filename: "{app}\rhombus.exe"; IconFilename: "{app}\rhombus.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\rhombus.exe"; Description: "{cm:LaunchProgram,Rhombus Browser}"; Flags: nowait postinstall skipifsilent
