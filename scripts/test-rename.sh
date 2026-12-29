#!/usr/bin/env bash
# Builds with a different identity and checks that no old value remains, then
# checks that invalid properties stop the build.
set -euo pipefail
cd "$(dirname "$0")/.."
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

old_id="$(sed -n 's/^APP_ID=//p' app.properties)"
old_url="$(sed -n 's/^APP_URL=//p' app.properties)"
cat > "$tmp/app.properties" <<'P'
APP_COMPILE_NAME=renamed-app
APP_DISPLAY_NAME=Renamed Test App
APP_VERSION=9.8.7
APP_VERSION_DATE=28-FEB-2030
APP_AUTHOR=Someone Else
APP_URL=www.example.org/renamed
APP_ID=org.example.Renamed
P
APP_PROPERTIES="$tmp/app.properties" OUT_DIR="$tmp/out" WORK_DIR="$tmp/work" \
    scripts/build_app.sh build

got="$("$tmp/out/renamed-app" --version)"
want="Renamed Test App (renamed-app) 9.8.7 28-FEB-2030"
[[ "$got" == "$want" ]] || { echo "FAIL: --version printed: $got" >&2; exit 1; }
# The archives are named after the version, too.
for archive in "$tmp"/out/*.tar.gz; do
    [[ "$(basename "$archive")" == renamed-app-9.8.7-*-x86_64.tar.gz ]] ||
        { echo "FAIL: wrong archive name: $archive" >&2; exit 1; }
done
if grep -qaF "$old_id" "$tmp/out/renamed-app"; then
    echo "FAIL: old APP_ID is still in the executable" >&2; exit 1
fi

if grep -qaF "$old_url" "$tmp/out/renamed-app"; then
    echo "FAIL: old APP_URL is still in the executable" >&2; exit 1
fi

for bad in APP_COMPILE_NAME=Bad/Name APP_VERSION=1.2 APP_VERSION_DATE=30-FEB-2030 \
    APP_VERSION_DATE=2030-02-28 APP_VERSION_DATE=28-Feb-2030 \
    'APP_URL=www.example.org/a b' APP_ID=nodots; do
    sed "s|^${bad%%=*}=.*|$bad|" "$tmp/app.properties" > "$tmp/bad.properties"
    if APP_PROPERTIES="$tmp/bad.properties" cargo check -q -p editor-app 2>"$tmp/err"; then
        echo "FAIL: $bad was accepted" >&2; exit 1
    fi
    grep -q "app.properties error: ${bad%%=*}" "$tmp/err" || { cat "$tmp/err" >&2; exit 1; }
done
echo "PASS: rename and validation"
