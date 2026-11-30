; ZapRust Windows installer (Inno Setup 6).
;
; Per-user install, no administrator rights needed. The
; AppId is fixed, so installing again over an existing copy
; updates it in place, and installing the same version again
; replaces the program files, which acts as a repair.
; Running an older installer over a newer install is
; refused by the downgrade guard in [Code] below.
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

[Code]
// Downgrade guard: with a fixed AppId and ignoreversion on
// the program files, an older installer would silently
// replace a newer installed program with its older one.
// InitializeSetup compares the installed DisplayVersion
// (written by Inno itself from AppVersion) against this
// installer's version and refuses when the installed copy
// is newer. A missing DisplayVersion means there is no
// recorded install to protect, and unparseable components
// read as 0, so the guard never blocks a fresh install.

function ZapVersionComponent(const V: String; Index: Integer): Integer;
var
  S, Part: String;
  Dot, Count: Integer;
begin
  S := V;
  Dot := Pos('-', S);
  if Dot > 0 then
    S := Copy(S, 1, Dot - 1);
  Count := 0;
  while True do
  begin
    Dot := Pos('.', S);
    if Dot > 0 then
    begin
      Part := Copy(S, 1, Dot - 1);
      Delete(S, 1, Dot);
    end
    else
    begin
      Part := S;
      S := '';
    end;
    if Count = Index then
    begin
      Result := StrToIntDef(Part, 0);
      Exit;
    end;
    Count := Count + 1;
    if S = '' then
    begin
      Result := 0;
      Exit;
    end;
  end;
end;

function ZapVersionSuffix(const V: String): String;
var
  I: Integer;
begin
  I := Pos('-', V);
  if I > 0 then
    Result := Copy(V, I + 1, Length(V))
  else
    Result := '';
end;

function ZapCompareVersions(const A, B: String): Integer;
var
  I, CA, CB: Integer;
  SA, SB: String;
begin
  for I := 0 to 2 do
  begin
    CA := ZapVersionComponent(A, I);
    CB := ZapVersionComponent(B, I);
    if CA < CB then
    begin
      Result := -1;
      Exit;
    end;
    if CA > CB then
    begin
      Result := 1;
      Exit;
    end;
  end;
  SA := ZapVersionSuffix(A);
  SB := ZapVersionSuffix(B);
  if (SA = '') and (SB = '') then
    Result := 0
  else if SA = '' then
    Result := 1
  else if SB = '' then
    Result := -1
  else if SA < SB then
    Result := -1
  else if SA > SB then
    Result := 1
  else
    Result := 0;
end;

function InitializeSetup(): Boolean;
var
  Installed: String;
begin
  Result := True;
  if RegQueryStringValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{0689C373-B1A1-437B-8337-8E1CA884AFF2}_is1', 'DisplayVersion', Installed) then
  begin
    if ZapCompareVersions(Installed, '{#AppVersion}') > 0 then
    begin
      MsgBox('ZapRust ' + Installed + ' is already installed, which is newer than this installer (ZapRust {#AppVersion}). Setup will not downgrade ZapRust.', mbError, MB_OK);
      Result := False;
    end;
  end;
end;
