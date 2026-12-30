; O instalador da Quilha para Windows, feito pelo Inno Setup:
;   iscc /DVersion=0.1.0 /DFiles=..\out\quilha instalador\quilha.iss
; `Files` é a pasta que `quilha installable` monta. Instala só para o usuário,
; sem pedir a senha de administrador.

#ifndef Version
  #error Falta /DVersion=1.2.3
#endif
#ifndef Files
  #define Files "..\out\quilha"
#endif

[Setup]
; Nunca muda: é por ele que uma versão nova encontra a anterior.
AppId={{6C1E4F0B-6E0B-4C0D-9C1B-5B0E7A9D2F41}
AppName=Quilha
AppVersion={#Version}
AppVerName=Quilha {#Version}
AppPublisher=JandreiSS
AppPublisherURL=https://github.com/JandreiSS/quilha
AppSupportURL=https://github.com/JandreiSS/quilha/issues
VersionInfoVersion={#Version}
DefaultDirName={localappdata}\Programs\Quilha
; Uma pasta escolhida poderia ter arquivos da pessoa, que a limpeza abaixo apagaria.
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
LicenseFile={#Files}\LICENSE-MIT
SetupIconFile=quilha.ico
UninstallDisplayIcon={app}\quilha.ico
OutputDir=..\out\instaladores
OutputBaseFilename=Quilha-Setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; Nada é fechado: outra janela do editor pode ter trabalho não salvo. Os programas
; em uso são renomeados (ver [Code]) e continuam abertos na versão antiga.
CloseApplications=no

[Languages]
Name: "pt"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"

[InstallDelete]
; O que uma versão antiga trazia e a nova não traz.
Type: filesandordirs; Name: "{app}\demos"
Type: filesandordirs; Name: "{app}\licencas"
Type: filesandordirs; Name: "{app}\player"

[Files]
Source: "{#Files}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "quilha.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Quilha"; Filename: "{app}\quilha-editor.exe"; Parameters: "--home ""{userdocs}\Quilha"""; IconFilename: "{app}\quilha.ico"
Name: "{autodesktop}\Quilha"; Filename: "{app}\quilha-editor.exe"; Parameters: "--home ""{userdocs}\Quilha"""; IconFilename: "{app}\quilha.ico"; Tasks: desktopicon

[UninstallDelete]
Type: files; Name: "{app}\*.old"

[Run]
Filename: "{app}\quilha-editor.exe"; Parameters: "--home ""{userdocs}\Quilha"""; Description: "{cm:LaunchProgram,Quilha}"; Flags: nowait postinstall skipifsilent
; Quando é o próprio editor que se atualiza.
Filename: "{app}\quilha-editor.exe"; Parameters: "--home ""{userdocs}\Quilha"""; Flags: nowait; Check: Updating

[Code]
function Updating: Boolean;
begin
  Result := ExpandConstant('{param:update|0}') = '1';
end;

{ O Windows não deixa trocar um programa aberto, mas deixa renomear. }
procedure SetAside(Name: String);
var
  Place: String;
begin
  Place := ExpandConstant('{app}\') + Name;
  if FileExists(Place) then
    RenameFile(Place, Place + '.' + GetDateTimeString('yyyymmddhhnnss', #0, #0) + '.old');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
  begin
    SetAside('quilha-editor.exe');
    SetAside('quilha.exe');
    SetAside('quilha-mcp.exe');
  end;
  { Os que ainda estão abertos ficam para a próxima vez. }
  if CurStep = ssPostInstall then
    DelTree(ExpandConstant('{app}\*.old'), False, True, False);
end;
