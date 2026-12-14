; Tırtıl — Windows kurulum betiği (Inno Setup 6)
; Yönetici izni istemez: kullanıcının kendi klasörüne kurar.

#define Surum GetEnv("TIRTIL_SURUM")
#if Surum == ""
  #define Surum "0.1.0"
#endif

[Setup]
AppId={{6E3C2A1B-7D4F-4B8E-9A21-5F0C7D3E8B14}
AppName=Tırtıl
AppVersion={#Surum}
AppPublisher=saintlydarkk
AppPublisherURL=https://github.com/saintlydarkk/Tirtil
DefaultDirName={localappdata}\Programs\Tirtil
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\..
OutputBaseFilename=Tirtil-Windows-x64-Kurulum
Compression=lzma2
SolidCompression=yes
WizardStyle=classic
UninstallDisplayIcon={app}\tirtil.exe

[Languages]
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "masaustu"; Description: "Masaüstüne kısayol oluştur"; Flags: unchecked

[Files]
Source: "..\..\target\release\tirtil.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\ayarlar.ornek.toml"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\temalar\*"; DestDir: "{app}\temalar"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Tırtıl"; Filename: "{app}\tirtil.exe"
Name: "{autodesktop}\Tırtıl"; Filename: "{app}\tirtil.exe"; Tasks: masaustu

[Run]
Filename: "{app}\tirtil.exe"; Description: "Tırtıl'ı şimdi başlat"; Flags: nowait postinstall skipifsilent
