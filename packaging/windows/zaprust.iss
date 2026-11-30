; ZapRust Windows installer (Inno Setup 6).
;
; Per-user install, no administrator rights needed. The
; AppId is fixed, so installing again over an existing copy
; updates it in place, and installing the same version again
; replaces the program files, which acts as a repair.
; Silent installs work with /VERYSILENT.
;
; Build: stage zaprust.exe and zaprust.ico next to this
; script, then run: ISCC.exe zaprust.iss

#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif

[Setup]
AppId={{0689C373-B1A1-437B-8337-8E1CA884AFF2}
AppName=ZapRust
AppVersion={#AppVersion}
AppVerName=ZapRust {#AppVersion}
AppPublisher=fanyzp
AppPublisherURL=https://github.com/fanyzp/zaprust
AppSupportURL=https://github.com/fanyzp/zaprust/issues
AppUpdatesURL=https://github.com/fanyzp/zaprust/releases
DefaultDirName={localappdata}\Programs\ZapRust
DefaultGroupName=ZapRust
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputBaseFilename=ZapRust-Setup
SetupIconFile=zaprust.ico
UninstallDisplayName=ZapRust
UninstallDisplayIcon={app}\zaprust.exe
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
Source: "zaprust.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "zaprust.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\ZapRust"; Filename: "{app}\zaprust.exe"; IconFilename: "{app}\zaprust.ico"
Name: "{userdesktop}\ZapRust"; Filename: "{app}\zaprust.exe"; IconFilename: "{app}\zaprust.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\zaprust.exe"; Description: "Launch ZapRust"; Flags: nowait postinstall skipifsilent
