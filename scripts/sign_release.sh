#!/bin/sh
# Signs a release APK with DocReader's release key. The key stays on this
# computer (release-key/, never committed, never uploaded), so GitHub builds the
# APK unsigned and it is signed here.
#
#   1. Push a version tag (git tag v1.0.1 && git push origin v1.0.1). GitHub
#      Actions builds "docreader-release-unsigned-apk".
#   2. Download and unzip that artifact.
#   3. scripts/sign_release.sh <app-universal-release-unsigned.apk>
#
# Writes dist/DocReader-<version>.apk and its SHA-256, after checking the app id,
# the version and that the APK is not debuggable. Every release must be signed
# with this same key: Android installs an update only over an app signed with
# the key it was first installed with.
set -eu

apk=${1:?usage: scripts/sign_release.sh <unsigned release APK>}
root=$(cd "$(dirname "$0")/.." && pwd)
key="$root/release-key/docreader-release.jks"
pass="$root/release-key/password.txt"
# Fingerprint of the release key's certificate, to catch signing with any other key.
want_cert=638a8fd3752aed1d0c97f39908bd6b3c954a67b5b801e97c46f0d8a85825fa44

sdk=${ANDROID_HOME:-$HOME/Library/Android/sdk}
bt=""
for d in "$sdk"/build-tools/*; do
  case "$d" in *rc*) ;; *) bt=$d ;; esac # the newest stable build tools
done
[ -n "$bt" ] && [ -x "$bt/apksigner" ] || { echo "No Android build tools found in $sdk"; exit 1; }
[ -f "$key" ] && [ -f "$pass" ] || { echo "The release key is missing: $key"; exit 1; }

badging=$("$bt/aapt2" dump badging "$apk")
echo "$badging" | head -n 1
echo "$badging" | grep -q "^package: name='com.syauqi.docreader'" || { echo "Wrong app id"; exit 1; }
if echo "$badging" | grep -q "application-debuggable"; then echo "This is a debug APK, not a release one"; exit 1; fi
version=$(echo "$badging" | sed -n "s/.*versionName='\([^']*\)'.*/\1/p" | head -n 1)
[ -n "$version" ] || { echo "No version in the APK"; exit 1; }

mkdir -p "$root/dist"
out="$root/dist/DocReader-$version.apk"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Align for 16 KB memory pages (newer phones) before signing; signing must come last.
"$bt/zipalign" -f -P 16 4 "$apk" "$work/aligned.apk"
"$bt/apksigner" sign --ks "$key" --ks-key-alias docreader --ks-pass "file:$pass" \
  --out "$out" "$work/aligned.apk"
rm -f "$out.idsig"

"$bt/zipalign" -c -P 16 4 "$out" >/dev/null || { echo "The signed APK is not aligned"; exit 1; }
certs=$("$bt/apksigner" verify --verbose --print-certs "$out")
echo "$certs" | grep -E "^Verified using|^Signer #1 certificate (DN|SHA-256)"
cert=$(echo "$certs" | sed -n 's/^Signer #1 certificate SHA-256 digest: //p')
[ "$cert" = "$want_cert" ] || { echo "Signed with an unexpected key: $cert"; exit 1; }

(cd "$root/dist" && shasum -a 256 "DocReader-$version.apk" > "DocReader-$version.apk.sha256")
echo "Signed: $out"
cat "$out.sha256"
