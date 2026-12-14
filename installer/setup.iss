#define AppName "Open Chat Studio"
#define AppVersion "0.4.2"
[Setup]
AppId={{8E346EAF-DA19-4F29-982D-4D7771C8C811}
AppName={#AppName}
AppVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\Open Chat Studio
DefaultGroupName={#AppName}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\dist
OutputBaseFilename=OpenChatStudio-Setup-x64
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
WizardStyle=modern
UninstallDisplayIcon={app}\open-chat-studio.exe
[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"
[Tasks]
Name: "desktopicon"; Description: "Créer un raccourci sur le bureau"; Flags: unchecked
[Files]
Source: "..\target\release\open-chat-studio.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\vendor\opencode.exe"; DestDir: "{app}"; Flags: ignoreversion
[Icons]
Name: "{autoprograms}\Open Chat Studio"; Filename: "{app}\open-chat-studio.exe"
Name: "{autodesktop}\Open Chat Studio"; Filename: "{app}\open-chat-studio.exe"; Tasks: desktopicon
[Run]
Filename: "{app}\open-chat-studio.exe"; Description: "Lancer Open Chat Studio"; Flags: nowait postinstall skipifsilent
