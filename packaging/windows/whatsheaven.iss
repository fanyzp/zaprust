; WhatsHeaven Windows installer (Inno Setup 6).
;
; Per-user install, no administrator rights needed. The
; AppId is fixed, so installing again over an existing copy
; updates it in place, and installing the same version again
; replaces the program files, which acts as a repair.
; Silent installs work with /VERYSILENT.
;
; Build: stage whatsheaven.exe and whatsheaven.ico next to this
; script, then run: ISCC.exe whatsheaven.iss

#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif

[Setup]
AppId={{9A5D0F57-CF2C-4DBD-9864-CF350C36DE05}
AppName=WhatsHeaven
AppVersion={#AppVersion}
AppVerName=WhatsHeaven {#AppVersion}
AppPublisher=t3z4
AppPublisherURL=https://github.com/t3z4/whatsheaven
AppSupportURL=https://github.com/t3z4/whatsheaven/issues
AppUpdatesURL=https://github.com/t3z4/whatsheaven/releases
DefaultDirName={localappdata}\Programs\WhatsHeaven
DefaultGroupName=WhatsHeaven
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputBaseFilename=WhatsHeaven-Setup
SetupIconFile=whatsheaven.ico
UninstallDisplayName=WhatsHeaven
UninstallDisplayIcon={app}\whatsheaven.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"; Flags: unchecked

[Files]
Source: "whatsheaven.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "whatsheaven.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\WhatsHeaven"; Filename: "{app}\whatsheaven.exe"; IconFilename: "{app}\whatsheaven.ico"
Name: "{userdesktop}\WhatsHeaven"; Filename: "{app}\whatsheaven.exe"; IconFilename: "{app}\whatsheaven.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\whatsheaven.exe"; Description: "Launch WhatsHeaven"; Flags: nowait postinstall skipifsilent
