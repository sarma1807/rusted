#!/usr/bin/env bash
# Uses the app from the archive of each system on that system: in a container
# with only the packages that the start script says to install. The app opens a
# file, types into it and saves it, on an invisible X screen.
#   scripts/test-distros.sh FOLDER [SYSTEMS]
# FOLDER has the archives; SYSTEMS are names such as fedora, without them all.
# Pictures of the app, also of failures, are left in target/shots-distros/.
set -euo pipefail
folder="$(realpath "$1")"
shift
cd "$(dirname "$0")/.."
name="$(sed -n 's/^[[:space:]]*APP_COMPILE_NAME[[:space:]]*=[[:space:]]*//p' app.properties | sed 's/[[:space:]]*$//')"
shots="$PWD/target/shots-distros"
mkdir -p "$shots"

# What the test itself needs is installed first, the libraries of the app last.
# prepare SYSTEM: sets the image, its tools and the command for the libraries.
prepare() {
    case "$1" in
    rocky10)
        # Has no xdotool; test-clean.sh runs all UI tests there instead.
        base=quay.io/rockylinux/rockylinux:10
        tools="true"
        install="dnf install gtk4 libadwaita"
        yes="dnf install -y gtk4 libadwaita"
        ;;
    fedora)
        base=registry.fedoraproject.org/fedora:43
        tools="dnf install -y xorg-x11-server-Xvfb xdotool ImageMagick"
        install="dnf install gtk4 libadwaita"
        yes="dnf install -y gtk4 libadwaita"
        ;;
    debian13 | ubuntu26.04)
        base="docker.io/library/${1%%[0-9]*}:${1#"${1%%[0-9]*}"}"
        tools="apt-get update && apt-get install -y xvfb xdotool imagemagick"
        install="apt install libgtk-4-1 libadwaita-1-0"
        yes="apt-get install -y libgtk-4-1 libadwaita-1-0"
        ;;
    opensuse16)
        base=registry.opensuse.org/opensuse/leap:16.0
        # The container has no fonts, which every desktop has.
        tools="zypper --non-interactive install xorg-x11-server-Xvfb xdotool ImageMagick dejavu-fonts"
        install="zypper install libgtk-4-1 libadwaita-1-0 gdk-pixbuf-loader-rsvg"
        yes="zypper --non-interactive install libgtk-4-1 libadwaita-1-0 gdk-pixbuf-loader-rsvg"
        ;;
    arch)
        base=docker.io/library/archlinux:latest
        tools="pacman -Syu --noconfirm --needed xorg-server-xvfb xdotool imagemagick"
        install="pacman -Syu --needed gtk4 libadwaita"
        yes="pacman -Syu --noconfirm --needed gtk4 libadwaita"
        ;;
    *) echo "unknown system: $1" >&2; return 1 ;;
    esac
}

try() {
    local system="$1" base tools install yes image said
    prepare "$system"
    image="localhost/editor-distro-$system"
    # Not local, since the trap runs after the function.
    tmp="$(mktemp -d)"
    trap 'rm -rf "$tmp"' EXIT
    tar -xzf "$folder/$name"-*-"$system"-x86_64.tar.gz -C "$tmp"

    # On the bare system, the start script must name the packages used below.
    said="$(podman run --rm --network none --security-opt label=disable --env DISPLAY=:0 \
        --volume "$tmp:/app:ro" "$base" "/app/$name" 2>&1)" && return 1
    if [[ "$said" != *"sudo $install"* ]]; then
        echo "The start script does not say: sudo $install"
        echo "$said"
        return 1
    fi
    printf 'FROM %s\nENV DEBIAN_FRONTEND=noninteractive\nRUN %s\nRUN %s\n' \
        "$base" "$tools" "$yes" > "$tmp/Containerfile"
    podman build --quiet --tag "$image" - < "$tmp/Containerfile" > "$tmp/log" 2>&1 ||
        { tail -n 20 "$tmp/log"; return 1; }
    podman run --rm --network none --security-opt label=disable --shm-size 512m \
        --env NAME="$name" --env SYSTEM="$system" --env LANG=C.UTF-8 \
        --volume "$PWD/app.properties:/app.properties:ro" \
        --volume "$tmp:/app:ro" --volume "$shots:/shots" "$image" bash -c '
        set -eu
        version="$("/app/$NAME" --version)"
        echo "$version"
        command -v Xvfb >/dev/null || exit 0

        # within SECONDS COMMAND: repeats it until it succeeds. Ends early if
        # the app does. The limits are long, since the first start reads all
        # libraries from the disk, which other programs may be using as well.
        app=""
        within() {
            local end=$((SECONDS + $1))
            shift
            until "$@"; do
                [ -z "$app" ] || kill -0 "$app" 2>/dev/null || return 1
                [ "$SECONDS" -lt "$end" ] || return 1
                sleep 0.1
            done
        }
        fail() {
            local code=0
            echo "$1"
            if [ -n "$app" ] && ! kill -0 "$app" 2>/dev/null; then
                wait "$app" || code=$?
                echo "the app has ended with exit code $code"
            fi
            import -window root "/shots/$SYSTEM.png" || true
            [ ! -f /root/log ] || cat /root/log
            exit 1
        }
        screen() { xdotool getmouselocation >/dev/null 2>&1; }
        opened() {
            window="$(xdotool search --onlyvisible --name "a.txt" 2>/dev/null | head -n 1)"
            [ -n "$window" ]
        }
        saved() { [ "$(cat /root/a.txt)" = "typed from the test" ]; }
        hidden_shown() { grep -q "show_hidden = true" /root/.config/*/settings.toml; }

        export HOME=/root DISPLAY=:7 XDG_RUNTIME_DIR=/run/x
        mkdir -p -m 700 "$XDG_RUNTIME_DIR"
        Xvfb :7 -screen 0 1000x700x24 >/dev/null 2>&1 &
        within 60 screen || { echo "the invisible screen did not start"; exit 1; }
        echo "from the test" > /root/a.txt
        id=$(sed -n "s/^APP_ID=//p" /app.properties)
        mkdir -p "/root/.config/$id"
        printf "format_version = 1\nabout_at_start = false\n" > "/root/.config/$id/settings.toml"
        start=$(date +%s%3N)
        "/app/$NAME" /root/a.txt > /root/log 2>&1 &
        app=$!
        within 120 opened || fail "no window"
        took=$(($(date +%s%3N) - start))
        sleep 1
        xdotool windowfocus "$window"
        sleep 0.5
        xdotool type "typed "
        # F6 as a key code: some versions press Alt as well for its name.
        xdotool key 72 ctrl+s
        within 30 saved || fail "the file has: $(cat /root/a.txt)"
        within 30 hidden_shown || fail "F6 did nothing"
        import -window root "/shots/$SYSTEM.png" || true
        if grep -iE "panicked|critical" /root/log; then exit 1; fi
        echo "$version, window after $((took / 1000)).$((took % 1000 / 100)) s"'
}

if (($# == 0)); then
    set -- rocky10 fedora debian13 ubuntu26.04 opensuse16 arch
fi
declare -A running
logs="$(mktemp -d)"
trap 'rm -rf "$logs"' EXIT
for system in "$@"; do
    (set -e; try "$system") > "$logs/$system" 2>&1 &
    running[$system]=$!
done
failed=0
for system in "$@"; do
    if wait "${running[$system]}"; then
        echo "ok $system: $(tail -n 1 "$logs/$system")"
    else
        failed=1
        echo "FAILED $system"
        sed 's/^/  /' "$logs/$system"
    fi
done
exit "$failed"
