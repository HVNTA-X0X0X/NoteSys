#ifndef AppVersion
  #define AppVersion "0.6.0"
#endif

[Setup]
AppId={{8D4F621B-7E4A-4B2C-9C84-380000000380}
AppName=NoteSys
AppVersion={#AppVersion}
AppPublisher=NoteSys
DefaultDirName={autopf}\NoteSys
UsePreviousAppDir=yes
AllowNoIcons=yes
DefaultGroupName=NoteSys
OutputDir=..\dist
OutputBaseFilename=NoteSys-Setup-v{#AppVersion}-Inno
Compression=lzma2/ultra64
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
SetupIconFile=..\assets\brand\notesys.ico
UninstallDisplayIcon={app}\NoteSys.exe
ChangesAssociations=yes

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"
Name: "associate"; Description: "Register NoteSys notebook file types"

[Files]
Source: "..\dist\NoteSys.exe"; DestDir: "{app}"; Flags: ignoreversion
#ifdef RuntimeDir
Source: "{#RuntimeDir}\onnxruntime.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RuntimeDir}\onnxruntime_providers_shared.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RuntimeDir}\DirectML.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RuntimeDir}\vcruntime140.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RuntimeDir}\vcruntime140_1.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RuntimeDir}\msvcp140.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RuntimeDir}\msvcp140_1.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RuntimeDir}\ONNX-Runtime-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RuntimeDir}\ONNX-Runtime-ThirdPartyNotices.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RuntimeDir}\DirectML-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RuntimeDir}\DirectML-LICENSE-CODE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RuntimeDir}\DirectML-ThirdPartyNotices.txt"; DestDir: "{app}"; Flags: ignoreversion
#endif

[Icons]
Name: "{group}\NoteSys"; Filename: "{app}\NoteSys.exe"
Name: "{autodesktop}\NoteSys"; Filename: "{app}\NoteSys.exe"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Classes\.notes\OpenWithProgids"; ValueType: string; ValueName: "NoteSys.Note"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.notesysnote\OpenWithProgids"; ValueType: string; ValueName: "NoteSys.Note"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate
Root: HKA; Subkey: "Software\Classes\NoteSys.Note"; ValueType: string; ValueData: "NoteSys notebook"; Flags: uninsdeletekey; Tasks: associate
Root: HKA; Subkey: "Software\Classes\NoteSys.Note\DefaultIcon"; ValueType: string; ValueData: "{app}\NoteSys.exe,0"; Tasks: associate
Root: HKA; Subkey: "Software\Classes\NoteSys.Note\shell\open\command"; ValueType: string; ValueData: """{app}\NoteSys.exe"" ""%1"""; Tasks: associate
