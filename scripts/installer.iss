; Inno Setup 6 script for FerroPDF (Windows x64, per-user, zero admin required)
; Build via: ISCC.exe /DAppVersion=1.3.0 scripts\installer.iss

#ifndef AppVersion
  #define AppVersion "1.3.0"
#endif

#define AppName "FerroPDF"
#define AppPublisher "FerroPDF Open-Source Project"
#define AppURL "https://github.com/ferropdf/ferropdf"
#define AppExeName "ferropdf.exe"
#define StageDir "..\dist\FerroPDF-v" + AppVersion + "-win-x64"

[Setup]
AppId={{8D6B4F7A-9F2E-4A31-9B18-4D9C7E31F2A0}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} v{#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=FerroPDF-v{#AppVersion}-win-x64-Setup
SetupIconFile=..\assets\icons\app.ico
UninstallDisplayIcon={app}\{#AppExeName}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
CloseApplicationsFilter=*.exe
ChangesAssociations=yes
LicenseFile=..\LICENSE-MIT

[Languages]
Name: "italian"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "associatepdf"; Description: "Registra FerroPDF per l'apertura dei file .pdf"; GroupDescription: "Associazioni file:"

[Files]
Source: "{#StageDir}\ferropdf.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\ferropdf-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\pdfium.dll"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#StageDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\SECURITY.md"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Classes\FerroPDF.PDF"; ValueType: string; ValueName: ""; ValueData: "FerroPDF Document"; Flags: uninsdeletekey; Tasks: associatepdf
Root: HKA; Subkey: "Software\Classes\FerroPDF.PDF\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"",0"; Tasks: associatepdf
Root: HKA; Subkey: "Software\Classes\FerroPDF.PDF\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExeName}"" ""%1"""; Tasks: associatepdf
Root: HKA; Subkey: "Software\Classes\.pdf\OpenWithProgids"; ValueType: string; ValueName: "FerroPDF.PDF"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associatepdf
Root: HKA; Subkey: "Software\FerroPDF\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "FerroPDF"; Flags: uninsdeletekey; Tasks: associatepdf
Root: HKA; Subkey: "Software\FerroPDF\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Lettore ed editor PDF nativo offline"; Tasks: associatepdf
Root: HKA; Subkey: "Software\FerroPDF\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pdf"; ValueData: "FerroPDF.PDF"; Tasks: associatepdf
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "FerroPDF"; ValueData: "Software\FerroPDF\Capabilities"; Flags: uninsdeletevalue; Tasks: associatepdf

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
