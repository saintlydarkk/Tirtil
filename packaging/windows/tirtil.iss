; Tırtıl — Windows kurulum betiği (Inno Setup 6)
; Yönetici izni istemez: kullanıcının kendi klasörüne kurar.

#define Surum GetEnv("TIRTIL_SURUM")
#if Surum == ""
  #define Surum "0.2.0"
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
Name: "guvenlik"; Description: "Ev ağında cihazların birbirini bulması için Windows güvenlik duvarı izni ekle (yönetici onayı istenir)"

[Files]
Source: "..\..\target\release\tirtil.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\ayarlar.ornek.toml"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\temalar\*"; DestDir: "{app}\temalar"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Tırtıl"; Filename: "{app}\tirtil.exe"
Name: "{autodesktop}\Tırtıl"; Filename: "{app}\tirtil.exe"; Tasks: masaustu

[Run]
; Güvenlik duvarı: yalnızca Özel ve Etki alanı ağlarında, yalnızca tirtil.exe için gelen bağlantı izni.
; Önce eski kural silinir (yeniden kurulumda çift kural olmasın); tek yönetici onayıyla.
Filename: "{cmd}"; Parameters: "/c netsh advfirewall firewall delete rule name=""Tirtil"" & netsh advfirewall firewall add rule name=""Tirtil"" dir=in action=allow program=""{app}\tirtil.exe"" enable=yes profile=private,domain"; Verb: "runas"; Flags: shellexec runhidden waituntilterminated; Tasks: guvenlik; StatusMsg: "Güvenlik duvarı izni ekleniyor..."
Filename: "{app}\tirtil.exe"; Description: "Tırtıl'ı şimdi başlat"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""Tirtil"""; Verb: "runas"; Flags: shellexec runhidden waituntilterminated; RunOnceId: "GuvenlikDuvari"
