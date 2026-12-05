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
; The bundled spell-check dictionaries carry license terms
; that must ship with the binary: install the notice and both
; license texts under {app}\licenses\dicts.
Source: "dict-licenses\NOTICE.md"; DestDir: "{app}\licenses\dicts"; Flags: ignoreversion
Source: "dict-licenses\README-en_US.txt"; DestDir: "{app}\licenses\dicts"; Flags: ignoreversion
Source: "dict-licenses\LICENSE-id_ID"; DestDir: "{app}\licenses\dicts"; Flags: ignoreversion

; The pre-rename releases installed whatshaven.exe and
; whatshaven.ico in {app} and created WhatsHaven shortcuts.
; They shared this AppId, so an upgrade lands in the same
; install record, but Inno only removes files the current
; script installs: delete the old names explicitly or the
; old shortcut keeps launching the old binary.
[InstallDelete]
Type: files; Name: "{app}\whatshaven.exe"
Type: files; Name: "{app}\whatshaven.ico"
Type: files; Name: "{userprograms}\WhatsHaven.lnk"
Type: files; Name: "{userdesktop}\WhatsHaven.lnk"

[Icons]
Name: "{userprograms}\WhatsHeaven"; Filename: "{app}\whatsheaven.exe"; IconFilename: "{app}\whatsheaven.ico"
Name: "{userdesktop}\WhatsHeaven"; Filename: "{app}\whatsheaven.exe"; IconFilename: "{app}\whatsheaven.ico"; Tasks: desktopicon

[Registry]
; The app writes this Run value itself when the start at login
; setting is on (see autostart.rs; the value name there and here
; are a matched pair, pinned by an app test). The entry here is
; cleanup-only (ValueType: none writes nothing): installation
; must not create or replace the value, because autostart is
; default-off and only the user's own setting turns it on. The
; installer owns the cleanup, so uninstalling removes the
; value even though the running app created it.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "WhatsHeaven"; Flags: uninsdeletevalue

; The link schemes: whatsheaven is primary, whatshaven is the
; pre-rename legacy alias. The portable executable writes the
; identical keys itself at startup (see deep_link.rs); the
; installer owns them here. Uninstall removes a scheme key
; only while it still points at this install (see the [Code]
; section below): the portable copy registers the same keys
; for its own path, and an unconditional uninsdeletekey would
; delete the portable copy's registration along with the
; installed one.
Root: HKCU; Subkey: "Software\Classes\whatsheaven"; ValueType: string; ValueData: "URL:WhatsHeaven Protocol"
Root: HKCU; Subkey: "Software\Classes\whatsheaven"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\whatsheaven\DefaultIcon"; ValueType: string; ValueData: """{app}\whatsheaven.exe,0"""
Root: HKCU; Subkey: "Software\Classes\whatsheaven\shell\open\command"; ValueType: string; ValueData: """{app}\whatsheaven.exe"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\whatshaven"; ValueType: string; ValueData: "URL:WhatsHeaven Protocol"
Root: HKCU; Subkey: "Software\Classes\whatshaven"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\whatshaven\DefaultIcon"; ValueType: string; ValueData: """{app}\whatsheaven.exe,0"""
Root: HKCU; Subkey: "Software\Classes\whatshaven\shell\open\command"; ValueType: string; ValueData: """{app}\whatsheaven.exe"" ""%1"""

[Run]
Filename: "{app}\whatsheaven.exe"; Description: "Launch WhatsHeaven"; Flags: nowait postinstall skipifsilent

[Code]
// Uninstall removes a link-scheme key only while its open
// command still points at this install: the portable
// executable registers the same keys for its own path (see
// deep_link.rs), so deleting the key unconditionally would
// take the portable copy's registration with the installed
// one. A key the portable copy owns is left alone, and the
// portable copy re-registers it on its next startup.
function SchemeCommandPointsAtInstall(const Scheme: String): Boolean;
var
  Command: String;
begin
  Result := RegQueryStringValue(HKCU, 'Software\Classes\' + Scheme + '\shell\open\command', '', Command)
    and (Command = '"' + ExpandConstant('{app}\whatsheaven.exe') + '" "%1"');
end;

procedure DeleteSchemeKeyIfInstalled(const Scheme: String);
begin
  if SchemeCommandPointsAtInstall(Scheme) then
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\' + Scheme);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    DeleteSchemeKeyIfInstalled('whatsheaven');
    DeleteSchemeKeyIfInstalled('whatshaven');
  end;
end;
