[Setup]
AppId=atheros.multi-launcher
AppName=Multi-Launcher
AppVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\Multi-Launcher
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=Multi-Launcher-Windows-x64-Setup
SetupIconFile=..\assets\Multi-Launcher.ico
UninstallDisplayIcon={app}\multi-launcher.exe
WizardStyle=modern
Compression=lzma2

[Files]
Source: "..\target\release\multi-launcher.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Multi-Launcher"; Filename: "{app}\multi-launcher.exe"
