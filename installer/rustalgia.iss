#ifndef Version
  #error Passer /DVersion=x.y.z
#endif
[Setup]
AppId={{7C1B6E0A-5E0B-4B5C-9C8E-2F9D7A3B61C4}
AppName=Rustalgia
AppVersion={#Version}
AppPublisher=Rustalgia
AppPublisherURL=https://github.com/mathisadv-cpu/rustalgia
DefaultDirName={autopf}\Rustalgia
DefaultGroupName=Rustalgia
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=..\dist
OutputBaseFilename=rustalgia-{#Version}-setup
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\rustalgia.exe
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
ChangesAssociations=yes
[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"
[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
[Files]
Source: "{#BuildDir}\rustalgia.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\vendor\*.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD-PARTY.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion
[InstallDelete]
Type: filesandordirs; Name: "{localappdata}\Rustalgia\updates"
[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\Rustalgia\thumbs"
Type: filesandordirs; Name: "{localappdata}\Rustalgia\updates"
[Icons]
Name: "{group}\Rustalgia"; Filename: "{app}\rustalgia.exe"; AppUserModelID: "Rustalgia"
Name: "{autodesktop}\Rustalgia"; Filename: "{app}\rustalgia.exe"; Tasks: desktopicon; AppUserModelID: "Rustalgia"
[Registry]
Root: HKA; Subkey: "Software\Classes\Rustalgia.Media"; ValueType: string; ValueData: "Rustalgia"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Rustalgia.Media\DefaultIcon"; ValueType: string; ValueData: "{app}\rustalgia.exe,0"
Root: HKA; Subkey: "Software\Classes\Rustalgia.Media\shell\open\command"; ValueType: string; ValueData: """{app}\rustalgia.exe"" ""%1"""
Root: HKA; Subkey: "Software\Rustalgia"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Rustalgia\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Rustalgia"
Root: HKA; Subkey: "Software\Rustalgia\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Photothèque et lecteur vidéo"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Rustalgia"; ValueData: "Software\Rustalgia\Capabilities"; Flags: uninsdeletevalue
#sub Assoc
  #define E Trim(Copy(Exts, 1, Pos(" ", Exts) - 1))
Root: HKA; Subkey: "Software\Classes\.{#E}\OpenWithProgids"; ValueType: string; ValueName: "Rustalgia.Media"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Rustalgia\Capabilities\FileAssociations"; ValueType: string; ValueName: ".{#E}"; ValueData: "Rustalgia.Media"
  #expr Exts = Copy(Exts, Pos(" ", Exts) + 1)
#endsub
#define Exts "jpg jpeg jpe jfif png gif webp bmp tif tiff ico tga qoi hdr heic heif avif jxl dng cr2 cr3 nef arw orf rw2 raf pef srw mp4 m4v mkv webm mov avi wmv flv f4v mpg mpeg m2v m2ts mts ts vob ogv ogm 3gp 3g2 asf rm rmvb divx mxf dv mpv y4m wtv nut "
#for {0; Len(Exts) > 0; 0} Assoc
[Run]
Filename: "{app}\rustalgia.exe"; Description: "{cm:LaunchProgram,Rustalgia}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\rustalgia.exe"; Flags: nowait; Check: Relaunch
[Code]
function Relaunch: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:RELAUNCH|0}') = '1');
end;
{ Laisse à l'application en cours le temps de se fermer avant de remplacer ses fichiers. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var I: Integer;
begin
  for I := 1 to 40 do begin
    if not CheckForMutexes('RustalgiaRunning') then Exit;
    Sleep(250);
  end;
  Result := 'Rustalgia est encore ouvert. Fermez-le puis relancez l''installation.';
end;
