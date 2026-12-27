#!/usr/bin/env bash
# Checks what the start script in the archive says on systems that cannot run
# the app. Uses a bare Rocky Linux 10 container without GTK or network, which
# is made to look like other systems.
#   scripts/test-launcher.sh ARCHIVE
set -euo pipefail
archive="$(realpath "$1")"
cd "$(dirname "$0")/.."
name="$(sed -n 's/^[[:space:]]*APP_COMPILE_NAME[[:space:]]*=[[:space:]]*//p' app.properties | sed 's/[[:space:]]*$//')"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/app dir"
tar -xzf "$archive" -C "$tmp/app dir"

failed=0
# check TITLE WANTED [PODMAN OPTIONS]: the script must fail and say WANTED.
check() {
    local title="$1" want="$2" said code=0
    shift 2
    said="$(podman run --rm --network none --env "DISPLAY=${SCREEN-:0}" --security-opt label=disable \
        --volume "$tmp:/t:ro" "$@" quay.io/rockylinux/rockylinux:10 \
        "/t/app dir/$name" 2>&1)" || code=$?
    if [[ $code == 1 && "$said" == *"$want"* ]]; then
        echo "ok $title"
    else
        failed=1
        printf 'FAILED %s, exit code %s, expected: %s\n%s\n' "$title" "$code" "$want" "$said"
    fi
    [[ -z "${SHOW:-}" ]] || printf '%s\n\n' "$said"
}

# system ID VERSION [ID_LIKE]: prints the option that imitates a distribution.
system() {
    printf 'ID="%s"\nVERSION_ID="%s"\nID_LIKE="%s"\nPRETTY_NAME="%s %s"\n' \
        "$1" "$2" "${3:-}" "$1" "$2" > "$tmp/os-$1-$2"
    echo "--volume=$tmp/os-$1-$2:/etc/os-release:ro"
}

check "Rocky 10" "sudo dnf install gtk4 libadwaita"
check "Fedora 43" "sudo dnf install" "$(system fedora 43)"
check "Fedora 40" "too old" "$(system fedora 40)"
check "Debian 13" "sudo apt install libgtk-4-1 libadwaita-1-0" "$(system debian 13)"
check "Debian 12" "too old" "$(system debian 12)"
check "Ubuntu 26.04" "sudo apt install" "$(system ubuntu 26.04 debian)"
check "Ubuntu 24.04" "too old" "$(system ubuntu 24.04 debian)"
check "Mint 22.1" "too old" "$(system linuxmint 22.1 "ubuntu debian")"
check "Leap 16.0" "sudo zypper install" "$(system opensuse-leap 16.0 "suse opensuse")"
check "Tumbleweed" "sudo zypper install" "$(system opensuse-tumbleweed 20261220 "opensuse suse")"
check "Arch" "sudo pacman" "$(system arch "")"
check "unknown system" "with the package" "$(system other 1)"

mkdir "$tmp/arm"
printf '#!/bin/sh\necho aarch64\n' > "$tmp/arm/uname"
chmod +x "$tmp/arm/uname"
check "ARM" "another kind (aarch64)" --env PATH=/t/arm:/usr/bin

sed 's/ avx2 / /' /proc/cpuinfo > "$tmp/cpuinfo"
check "old processor" 'lacks "avx2"' --volume "$tmp/cpuinfo:/proc/cpuinfo:ro"

mv "$tmp/app dir/$name.bin" "$tmp/away"
check "incomplete archive" "Keep all files"
mv "$tmp/away" "$tmp/app dir/$name.bin"

# Here the app can run: arguments and links must work.
if [[ "$("$tmp/app dir/$name" --version)" == "$("$tmp/app dir/$name.bin" --version)" ]] &&
    ln -s "$tmp/app dir/$name" "$tmp/link" && "$tmp/link" --version >/dev/null; then
    echo "ok starts here, also through a link"
else
    echo "FAILED to start here"
    failed=1
fi
SCREEN="" check "server without a desktop" "needs a graphical desktop"
said="$(env -u DISPLAY -u WAYLAND_DISPLAY XDG_RUNTIME_DIR="$tmp" "$tmp/link" 2>&1)" || true
if [[ "$said" == *"needs a graphical desktop"* ]]; then
    echo "ok no desktop"
else
    echo "FAILED no desktop: $said"
    failed=1
fi
exit "$failed"
