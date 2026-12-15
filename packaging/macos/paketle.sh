#!/usr/bin/env bash
# Mac: target/release/tirtil dosyasından Tirtil.app ve .dmg üretir.
set -euo pipefail
SURUM="${GITHUB_REF_NAME:-0.2.0}"
SURUM="${SURUM#v}"
APP="paket/Tirtil.app"
rm -rf paket
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/tirtil "$APP/Contents/MacOS/tirtil"
cp ayarlar.ornek.toml "$APP/Contents/Resources/"
sed "s/__SURUM__/$SURUM/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
# Apple geliştirici hesabı olmadan "ad-hoc" imza: Apple Silicon'da çalışması için gerekli.
codesign --force --deep -s - "$APP"
ln -s /Applications paket/Applications
# GitHub'ın Mac makinelerinde hdiutil ara sıra "Resource busy" verir: 3 kez dene.
for deneme in 1 2 3; do
  if hdiutil create -volname "Tirtil" -srcfolder paket -ov -format UDZO "Tirtil-Mac-AppleSilicon.dmg"; then
    exit 0
  fi
  echo "hdiutil başarısız (deneme $deneme), 10 sn sonra tekrar..."
  sleep 10
done
exit 1
