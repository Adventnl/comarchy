#!/bin/bash
set -euo pipefail

cd "$(dirname "$0")/.."
if [[ "$(uname -s)-$(uname -m)" != Darwin-arm64 ]]; then
  echo "Build the Apple Silicon installer on an Apple Silicon Mac." >&2
  exit 1
fi

version=$(node -p 'require("./src-tauri/tauri.conf.json").version')
cache="$PWD/src-tauri/target/release-inputs"
out="$PWD/src-tauri/target/installers"
mkdir -p "$cache" "$out"
work=$(mktemp -d "$out/.stage.XXXXXXXX")
trap 'rm -rf "$work"' EXIT

identity=${COMARCHY_APP_SIGN_IDENTITY:--}
runtime_key=$( { cat scripts/build-macos-runtime.sh; printf '%s\n' "$identity"; } | /usr/bin/shasum -a 256)
cached_runtime="$cache/runtime-${runtime_key%% *}"
if [[ ! -d "$cached_runtime" ]]; then
  bash scripts/build-macos-runtime.sh "$cache" "$work" "$work/runtime" "$identity"
  node --input-type=module - "$work/runtime" "$cached_runtime" <<'JS'
import { renameSync } from 'node:fs';
try {
  renameSync(process.argv[2], process.argv[3]);
} catch (error) {
  if (error.code !== 'ENOTEMPTY' && error.code !== 'EEXIST') throw error;
}
JS
fi

npm run tauri build -- --ci
root="$work/root"
app="$root/Applications/Comarchy.app"
mkdir -p "$root/Applications" "$root/usr/local/bin"
/usr/bin/ditto src-tauri/target/release/bundle/macos/Comarchy.app "$app"
runtime="$app/Contents/Resources/comarchy-runtime"
/usr/bin/ditto "$cached_runtime" "$runtime"
ln -s /Applications/Comarchy.app/Contents/MacOS/comarchy "$root/usr/local/bin/comarchy"

app_sign=(--force --sign "$identity")
if [[ "$identity" != - ]]; then
  app_sign+=(--timestamp --options runtime)
fi
node scripts/runtime-fingerprint.mjs "$runtime" > "$runtime.id"
/usr/bin/codesign "${app_sign[@]}" --entitlements src-tauri/Entitlements.plist "$app"
/usr/bin/codesign --verify --deep --strict "$app"
/usr/bin/codesign --verify --strict "$runtime/codex/bin/codex"
if [[ -n "${COMARCHY_NOTARY_PROFILE:-}" ]]; then
  /usr/bin/ditto -c -k --keepParent "$app" "$work/Notarize-Comarchy.zip"
  /usr/bin/xcrun notarytool submit "$work/Notarize-Comarchy.zip" --keychain-profile "$COMARCHY_NOTARY_PROFILE" --wait
  /usr/bin/xcrun stapler staple "$app"
fi
"$app/Contents/MacOS/comarchy" --version
"$runtime/bin/git" --version
"$runtime/bin/gh" --version
"$runtime/bin/codex" --version

components="$work/components.plist"
cat >"$components" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<array>
  <dict>
    <key>RootRelativeBundlePath</key><string>Applications/Comarchy.app</string>
    <key>BundleIsRelocatable</key><false/>
    <key>BundleHasStrictIdentifier</key><true/>
    <key>BundleOverwriteAction</key><string>upgrade</string>
  </dict>
</array>
</plist>
PLIST
mkdir "$work/scripts"
cat > "$work/scripts/postinstall" <<'POSTINSTALL'
#!/bin/bash
set -euo pipefail
app="${3%/}/Applications/Comarchy.app"
# Admins can replace the app in /Applications and remove the old bundle after an update.
find -P "$app" -type d -exec /usr/bin/chgrp admin {} + -exec /bin/chmod g+w {} +
POSTINSTALL
chmod 755 "$work/scripts/postinstall"
/usr/bin/pkgbuild --root "$root" --component-plist "$components" --install-location / \
  --scripts "$work/scripts" \
  --identifier dev.comarchy.workspace.installer --version "$version" "$work/Comarchy.pkg"

requirements="$work/requirements.plist"
/usr/bin/plutil -create xml1 "$requirements"
/usr/bin/plutil -insert arch -json '["arm64"]' "$requirements"
/usr/bin/plutil -insert os -json '["26.0"]' "$requirements"
/usr/bin/productbuild --synthesize --product "$requirements" --package "$work/Comarchy.pkg" "$work/Distribution"
mkdir "$work/installer-resources"
/usr/bin/sips -z 72 72 src-tauri/icons/icon.png --out "$work/installer-resources/comarchy.png" >/dev/null
sed -i '' '/<installer-gui-script /a\
    <title>Comarchy</title>\
    <background file="comarchy.png" alignment="bottomleft" scaling="none"/>\
    <background-darkAqua file="comarchy.png" alignment="bottomleft" scaling="none"/>
' "$work/Distribution"
package="Comarchy-$version-macos-arm64.pkg"
if [[ -n "${COMARCHY_PKG_SIGN_IDENTITY:-}" ]]; then
  /usr/bin/productbuild --distribution "$work/Distribution" --package-path "$work" --resources "$work/installer-resources" \
    --sign "$COMARCHY_PKG_SIGN_IDENTITY" "$work/$package"
else
  /usr/bin/productbuild --distribution "$work/Distribution" --package-path "$work" --resources "$work/installer-resources" "$work/$package"
fi
if [[ -n "${COMARCHY_NOTARY_PROFILE:-}" ]]; then
  /usr/bin/xcrun notarytool submit "$work/$package" --keychain-profile "$COMARCHY_NOTARY_PROFILE" --wait
  /usr/bin/xcrun stapler staple "$work/$package"
fi
key_dir="$HOME/Library/Application Support/Comarchy Release"
if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}${TAURI_SIGNING_PRIVATE_KEY_PATH:-}" && -f "$key_dir/updater.key" ]]; then
  export TAURI_SIGNING_PRIVATE_KEY_PATH="$key_dir/updater.key"
  export TAURI_SIGNING_PRIVATE_KEY_PASSWORD="$(cat "$key_dir/password")"
fi
if [[ -n "${TAURI_SIGNING_PRIVATE_KEY:-}${TAURI_SIGNING_PRIVATE_KEY_PATH:-}" ]]; then
  # Keep the original app seal. The updater restores the runtime before verifying it.
  runtime_asset="Comarchy-$version-macos-arm64-runtime.zip"
  app_asset="Comarchy-$version-macos-arm64-app.zip"
  /usr/bin/ditto -c -k --keepParent "$runtime" "$work/$runtime_asset"
  mv "$runtime" "$work/comarchy-runtime"
  /usr/bin/ditto -c -k --keepParent "$app" "$work/$app_asset"
  runtime_hash=$(/usr/bin/shasum -a 256 "$work/$runtime_asset")
  app_hash=$(/usr/bin/shasum -a 256 "$work/$app_asset")
  manifest="$work/comarchy-macos-arm64.json"
  cat > "$manifest" <<JSON
{"version":"$version","runtime_id":"$(cat "$runtime.id")","app_sha256":"${app_hash%% *}","runtime_sha256":"${runtime_hash%% *}"}
JSON
  npm run tauri -- signer sign --app-version "$version" "$manifest"
  node --input-type=module - "$manifest.sig" <<'JS'
import { readFileSync } from 'node:fs';
const decode = (path, line) => Buffer.from(
  Buffer.from(readFileSync(path, 'utf8').trim(), 'base64').toString().split('\n')[line],
  'base64',
);
if (!decode('src-tauri/updater.pub', 1).subarray(2, 10).equals(decode(process.argv[2], 1).subarray(2, 10))) {
  throw new Error('The release signing key does not match src-tauri/updater.pub.');
}
JS
  mv "$work/$runtime_asset" "$work/$app_asset" "$manifest.sig" "$manifest" "$out/"
  printf 'Update assets: %s\n' "$out"
fi
mv "$work/$package" "$out/$package"
printf 'Installer: %s\n' "$out/$package"
