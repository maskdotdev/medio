#!/usr/bin/env bash
# Builds Medio.app, signs it and installs it to ~/Applications.
#
# macOS grants "System Audio Recording" to an app bundle, not to a bare binary, so real
# capture needs this bundle. It signs with your first "Apple Development" identity when there
# is one: a stable identity keeps the permission across rebuilds. An ad-hoc signature changes
# with every build, so macOS asks again after each one.
#
# Usage: scripts/bundle.sh [--debug] [--no-install]
#   MEDIO_SIGN_IDENTITY=<sha1 or name>  sign with that identity ("-" for ad-hoc)
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
BUNDLE_ID=com.medio.app
profile=release
install=1
for arg in "$@"; do
  case "$arg" in
    --debug) profile=debug ;;
    --no-install) install=0 ;;
    -h|--help) sed -n '2,12p' "$0"; exit 0 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

cd "$ROOT"
if [[ $profile == release ]]; then cargo build --release -p medio; else cargo build -p medio; fi

version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)
build=$(git rev-list --count HEAD 2>/dev/null || date +%Y%m%d%H%M)

APP="$ROOT/target/$profile/Medio.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "target/$profile/medio" "$APP/Contents/MacOS/Medio"
cp assets/Medio.icns "$APP/Contents/Resources/Medio.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>Medio</string>
  <key>CFBundleExecutable</key><string>Medio</string>
  <key>CFBundleIconFile</key><string>Medio</string>
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>Medio</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$build</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <key>LSMinimumSystemVersion</key><string>14.4</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>NSAudioCaptureUsageDescription</key>
  <string>Medio records the sound your Mac plays, from every app or only the ones you pick.</string>
  <key>NSMicrophoneUsageDescription</key>
  <string>Medio records your microphone when you choose it as the source, only while the timer runs.</string>
</dict>
</plist>
PLIST
plutil -lint "$APP/Contents/Info.plist" >/dev/null

identity=${MEDIO_SIGN_IDENTITY:-$(security find-identity -v -p codesigning 2>/dev/null | awk '/"Apple Development:/ { print $2; exit }')}
if [[ -z $identity || $identity == - ]]; then
  identity=-
  echo "note: signing ad-hoc; macOS will ask for audio permission again after each rebuild" >&2
fi
codesign --force --sign "$identity" --timestamp=none --identifier "$BUNDLE_ID" "$APP"
codesign --verify --strict "$APP"

if [[ $install == 0 ]]; then
  echo "$APP"
  exit 0
fi

DEST="$HOME/Applications/Medio.app"
if pgrep -xq Medio; then
  echo "Medio is running; quit it and run this again to install." >&2
  echo "Built: $APP" >&2
  exit 1
fi
if [[ -e $DEST ]]; then
  existing=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$DEST/Contents/Info.plist" 2>/dev/null || true)
  if [[ $existing != "$BUNDLE_ID" ]]; then
    echo "$DEST exists and isn't Medio ($existing); leaving it alone." >&2
    exit 1
  fi
  rm -rf "$DEST"
fi
mkdir -p "$HOME/Applications"
ditto "$APP" "$DEST"
echo "$DEST"
