; WhatsHaven Windows installer (Inno Setup 6).
;
; Per-user install, no administrator rights needed. The
; AppId is fixed, so installing again over an existing copy
; updates it in place, and installing the same version again
; replaces the program files, which acts as a repair.
; Silent installs work with /VERYSILENT.
;
; Build: stage whatshaven.exe and whatshaven.ico next to this
; script, then run: ISCC.exe whatshaven.iss

#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif

[Setup]
AppId={{9A5D0F57-CF2C-4DBD-9864-CF350C36DE05}
AppName=WhatsHaven
AppVersion={#AppVersion}
AppVerName=WhatsHaven {#AppVersion}
AppPublisher=t3z4
AppPublisherURL=https://github.com/t3z4/whatshaven
AppSupportURL=https://github.com/t3z4/whatshaven/issues
AppUpdatesURL=https://github.com/t3z4/whatshaven/releases
DefaultDirName={localappdata}\Programs\WhatsHaven
DefaultGroupName=WhatsHaven
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputBaseFilename=WhatsHaven-Setup
SetupIconFile=whatshaven.ico
UninstallDisplayName=WhatsHaven
UninstallDisplayIcon={app}\whatshaven.exe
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
Source: "whatshaven.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "whatshaven.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\WhatsHaven"; Filename: "{app}\whatshaven.exe"; IconFilename: "{app}\whatshaven.ico"
Name: "{userdesktop}\WhatsHaven"; Filename: "{app}\whatshaven.exe"; IconFilename: "{app}\whatshaven.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\whatshaven.exe"; Description: "Launch WhatsHaven"; Flags: nowait postinstall skipifsilent
