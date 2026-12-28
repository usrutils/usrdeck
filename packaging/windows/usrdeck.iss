; SPDX-FileCopyrightText: 2026 Arne K.
; SPDX-License-Identifier: EUPL-1.2
;
; The installer for Windows, made with Inno Setup 6.7 or newer. packaging/archive.sh calls it:
;   ISCC /DVersion=13.1-rwx /DNumber=13.1.0.0 /DSource=FOLDER /DOut=FOLDER usrdeck.iss
; FOLDER of the source has the programs and the licenses.
;
; It installs for the current user, without administrator rights, to the same place as install.ps1.
; An update ends the window and usrdeckd first, copies the profiles and settings, and starts
; usrdeckd again.

[Setup]
; Never change this, Windows finds the older version with it. The code below has it too.
AppId={{38032B90-B9C3-409B-B434-DE0B2D4EE456}
AppName=usrdeck
AppVersion={#Version}
AppVerName=usrdeck {#Version}
AppPublisher=Arne K.
AppPublisherURL=https://deck.usrutils.org
AppSupportURL=https://github.com/usrutils/usrdeck/issues
AppUpdatesURL=https://github.com/usrutils/usrdeck/releases
AppCopyright=Copyright © 2026 Arne K.
VersionInfoVersion={#Number}
VersionInfoProductTextVersion={#Version}

ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
PrivilegesRequired=lowest
DefaultDirName={autopf}\usrdeck
DisableDirPage=auto
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableWelcomePage=no
UninstallDisplayIcon={app}\usrdeck.exe
UninstallDisplayName=usrdeck
ChangesEnvironment=yes
; The code below closes them, in the right order.
CloseApplications=no

OutputDir={#Out}
OutputBaseFilename=usrdeck-{#Version}-windows-x86_64-setup
Compression=lzma2/ultra64
SolidCompression=yes

; Black and green like the logo.
SetupIconFile=..\..\assets\windows\usrdeck.ico
WizardStyle=modern dark hidebevels includetitlebar
WizardBackColor=#0C0C0C
WizardImageFile=side.png
WizardImageBackColor=#0C0C0C
WizardSmallImageFile=corner.png

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[Messages]
en.WelcomeLabel1=Welcome to usrdeck
en.WelcomeLabel2=An editor and daemon for stream controllers.%n%nThis installs version {#Version} for you. It needs no administrator rights.%n%nIf usrdeck is running, it is closed for the update. Your profiles and settings are copied first.
en.FinishedHeadingLabel=usrdeck is ready
en.FinishedLabel=You find it in the start menu.%n%nOnly one program can use a deck at a time. Quit other deck software first.
en.ClickFinish=
de.WelcomeLabel1=Willkommen bei usrdeck
de.WelcomeLabel2=Ein Editor und Hintergrunddienst für Stream-Controller.%n%nVersion {#Version} wird nur für dich installiert. Administratorrechte sind nicht nötig.%n%nFalls usrdeck läuft, wird es für das Update beendet. Deine Profile und Einstellungen werden vorher kopiert.
de.FinishedHeadingLabel=usrdeck ist bereit
de.FinishedLabel=Du findest es im Startmenü.%n%nNur ein Programm kann ein Deck gleichzeitig benutzen. Beende andere Deck-Software zuerst.
de.ClickFinish=

[CustomMessages]
en.Desktop=Put an icon on the desktop
en.Login=Start usrdeck when you log in, so that the deck is ready
en.Path=Make the command "usrdeckctl" work in a terminal
en.Open=Open usrdeck
en.StillRuns=usrdeck is still running, so nothing was installed. Close its window, quit it with its icon next to the clock, and try again.
en.NoCopy=Your profiles and settings cannot be copied to %1, so nothing was installed.
en.RemoveAll=Do you also want to delete your profiles, settings, plugins and pictures? This cannot be undone.%n%nChoose No to keep them for later.
de.Desktop=Symbol auf den Desktop legen
de.Login=usrdeck beim Anmelden starten, damit das Deck bereit ist
de.Path=Den Befehl "usrdeckctl" im Terminal verfügbar machen
de.Open=usrdeck öffnen
de.StillRuns=usrdeck läuft noch, deshalb wurde nichts installiert. Schließe das Fenster, beende usrdeck über das Symbol neben der Uhr und versuche es noch einmal.
de.NoCopy=Deine Profile und Einstellungen lassen sich nicht nach %1 kopieren, deshalb wurde nichts installiert.
de.RemoveAll=Sollen auch deine Profile, Einstellungen, Plugins und Bilder gelöscht werden? Das lässt sich nicht rückgängig machen.%n%nMit Nein bleiben sie für später da.

[Tasks]
Name: "desktop"; Description: "{cm:Desktop}"; Flags: unchecked
; Not in an update: then the switch in the settings of usrdeck counts.
Name: "login"; Description: "{cm:Login}"; Flags: unchecked; Check: IsNew
Name: "path"; Description: "{cm:Path}"

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\usrdeck"; Filename: "{app}\usrdeck.exe"
Name: "{autodesktop}\usrdeck"; Filename: "{app}\usrdeck.exe"; Tasks: desktop

[Registry]
; The same value that "Start with Windows" in the settings writes, see crates/editor/src/autostart.rs.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "usrdeckd"; ValueData: """{app}\usrdeckd.exe"""; Tasks: login

[Run]
Filename: "{app}\usrdeckd.exe"; Flags: nowait; Check: DaemonWasRunning
Filename: "{app}\usrdeck.exe"; Description: "{cm:Open}"; Flags: nowait postinstall skipifsilent

[Code]
const
  Environment = 'Environment';
  Autostart = 'Software\Microsoft\Windows\CurrentVersion\Run';
  Installed = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{38032B90-B9C3-409B-B434-DE0B2D4EE456}_is1';
  { The copies of the settings that stay. }
  Copies = 10;

var
  DaemonRan: Boolean;

function IsNew: Boolean;
begin
  Result := not RegKeyExists(HKCU, Installed);
end;

function DaemonWasRunning: Boolean;
begin
  Result := DaemonRan;
end;

{ Runs taskkill with these options for the programs with this name in our folder, and counts them.
  Without options it only counts. Programs with the same name in other folders are not ours. }
function EachProcess(Name, Options: String): Integer;
var
  Locator, Service, Found, Item: Variant;
  Path: String;
  Index, Id, Code: Integer;
begin
  Result := 0;
  Path := ExpandConstant('{app}\') + Name;
  StringChangeEx(Path, '\', '\\', True);
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\CIMV2');
    Found := Service.ExecQuery('SELECT ProcessId FROM Win32_Process WHERE ExecutablePath = "' + Path + '"');
    Result := Found.Count;
    if Options <> '' then
      for Index := 0 to Result - 1 do begin
        Item := Found.ItemIndex(Index);
        Id := Item.ProcessId;
        Exec(ExpandConstant('{sys}\taskkill.exe'), Options + ' ' + IntToStr(Id), '', SW_HIDE,
          ewWaitUntilTerminated, Code);
      end;
  except
    Log('Cannot look for ' + Name + ': ' + GetExceptionMessage);
  end;
end;

{ Waits up to 15 seconds for the programs to end. }
function HasEnded(Name: String): Boolean;
var
  Tries: Integer;
begin
  for Tries := 1 to 60 do begin
    Result := EachProcess(Name, '') = 0;
    if Result then
      Exit;
    Sleep(250);
  end;
end;

{ The window first, because it starts usrdeckd again. taskkill without /F closes it like its X. }
function StopAll: Boolean;
var
  Code: Integer;
begin
  Result := True;
  if EachProcess('usrdeck.exe', '/PID') > 0 then
    Result := HasEnded('usrdeck.exe');
  if Result and (EachProcess('usrdeckd.exe', '') > 0) then begin
    DaemonRan := True;
    Exec(ExpandConstant('{app}\usrdeckctl.exe'), 'quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
    Result := HasEnded('usrdeckd.exe');
  end;
  { It ends with usrdeckd, a moment later, and has nothing to save. }
  if Result and not HasEnded('usrdeck-web.exe') then begin
    EachProcess('usrdeck-web.exe', '/F /PID');
    Result := HasEnded('usrdeck-web.exe');
  end;
end;

{ Only the newest copies stay. Their names sort by date. }
procedure RemoveOldCopies(Folder: String);
var
  Names: TStringList;
  Found: TFindRec;
begin
  Names := TStringList.Create;
  try
    if FindFirst(Folder + '\settings-*', Found) then
      try
        repeat
          if Found.Attributes and FILE_ATTRIBUTE_DIRECTORY <> 0 then
            Names.Add(Found.Name);
        until not FindNext(Found);
      finally
        FindClose(Found);
      end;
    Names.Sort;
    while Names.Count > Copies do begin
      DelTree(Folder + '\' + Names[0], True, True, True);
      Names.Delete(0);
    end;
  finally
    Names.Free;
  end;
end;

{ A newer version may write files that this one cannot read, so keep them as they are now. }
function CopySettings(Folder: String): Boolean;
var
  Settings, Target: String;
  Code: Integer;
begin
  Result := True;
  Settings := ExpandConstant('{userappdata}\usrutils\usrdeck');
  if not DirExists(Settings) then
    Exit;
  Target := Folder + '\settings-' + GetDateTimeString('yyyy-mm-dd-hhnnss', '-', '-');
  { robocopy says 8 or more if something is missing. }
  Result := Exec(ExpandConstant('{sys}\robocopy.exe'), '"' + Settings + '" "' + Target + '" /E /R:2 /W:1',
    '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code < 8);
  if Result then
    RemoveOldCopies(Folder);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Folder: String;
begin
  Result := '';
  Folder := ExpandConstant('{localappdata}\usrutils\usrdeck\data\backups');
  if not StopAll then
    Result := CustomMessage('StillRuns')
  else if not CopySettings(Folder) then
    Result := FmtMessage(CustomMessage('NoCopy'), [Folder]);
end;

{ PATH of the user without our folder. }
function PathWithout(Folder: String): String;
var
  Old, Part: String;
  Position: Integer;
begin
  Result := '';
  if not RegQueryStringValue(HKCU, Environment, 'Path', Old) then
    Exit;
  while Old <> '' do begin
    Position := Pos(';', Old);
    if Position = 0 then
      Position := Length(Old) + 1;
    Part := Copy(Old, 1, Position - 1);
    Delete(Old, 1, Position);
    if (Part <> '') and (CompareText(RemoveBackslash(Part), Folder) <> 0) then begin
      if Result <> '' then
        Result := Result + ';';
      Result := Result + Part;
    end;
  end;
end;

procedure SetPath(Add: Boolean);
var
  Old, New: String;
begin
  if not RegQueryStringValue(HKCU, Environment, 'Path', Old) then
    Old := '';
  New := PathWithout(ExpandConstant('{app}'));
  if Add then begin
    if New <> '' then
      New := New + ';';
    New := New + ExpandConstant('{app}');
  end;
  if New <> Old then
    RegWriteExpandStringValue(HKCU, Environment, 'Path', New);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    SetPath(WizardIsTaskSelected('path'));
end;

{ The entry can also come from the switch in the settings. }
procedure RemoveAutostart;
var
  Command: String;
begin
  if RegQueryStringValue(HKCU, Autostart, 'usrdeckd', Command)
    and (Pos(Lowercase(ExpandConstant('{app}\')), Lowercase(Command)) > 0) then
    RegDeleteValue(HKCU, Autostart, 'usrdeckd');
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then begin
    if not StopAll then begin
      EachProcess('usrdeck.exe', '/F /PID');
      EachProcess('usrdeckd.exe', '/F /PID');
      EachProcess('usrdeck-web.exe', '/F /PID');
    end;
    RemoveAutostart;
  end;
  if CurUninstallStep = usPostUninstall then begin
    SetPath(False);
    { Without somebody to ask, they stay. }
    if not UninstallSilent
      and (MsgBox(CustomMessage('RemoveAll'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES) then begin
      DelTree(ExpandConstant('{userappdata}\usrutils\usrdeck'), True, True, True);
      DelTree(ExpandConstant('{localappdata}\usrutils\usrdeck'), True, True, True);
      { Only if no other program of usrutils has files there. }
      RemoveDir(ExpandConstant('{userappdata}\usrutils'));
      RemoveDir(ExpandConstant('{localappdata}\usrutils'));
    end;
  end;
end;
