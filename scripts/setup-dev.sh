#!/usr/bin/env bash
# Prepares a computer with Rocky Linux 10 for developing this app: run it once
# after getting the source code. It is safe to run again at any time.
#
#   scripts/setup-dev.sh           install what is missing, then check everything
#   scripts/setup-dev.sh --check   change nothing, only report what is missing
#   scripts/setup-dev.sh --help    show this text
#
# Run it as your normal user, not with sudo: it asks for your password when it
# installs packages. It needs an internet connection and takes about 5 to 10
# minutes the first time. It does three things:
#   1. turns on the CRB package repository of Rocky Linux and installs PACKAGES
#   2. builds CARGO_TOOLS and puts them in ~/.cargo/bin
#   3. checks the version of Rust, and that containers work
#
# The full guide for developers is docs/rusted-development.md.
set -euo pipefail

# This is the only place development packages are listed: add new ones here
# first, then run the script. Rust libraries are not listed; cargo downloads
# them during the first build (see Cargo.lock).
PACKAGES=(
    # To build the app
    git                 # version control
    gcc                 # linker for Rust, and C compiler for native parts
    rust                # Rust compiler
    cargo               # Rust build tool and library downloader
    rustfmt             # Rust code formatter
    clippy              # Rust code checker
    gtk4-devel          # headers for GTK 4, the GUI toolkit
    libadwaita-devel    # headers for libadwaita, the GNOME look (CRB repository)

    # To pack and sign the app
    python3             # writes the licence list and start script; runs the UI tests
    tar                 # makes the archives
    gzip                # compresses the archives
    gnupg2              # signs a release, only if SIGN_KEY is set

    # To test the app
    acl                 # setfacl, used by the file saving tests
    attr                # setfattr, used by the file saving tests
    gnome-shell         # invisible desktop session for the UI tests
    dbus-daemon         # private message bus for the UI tests
    pipewire            # screenshots in the UI tests
    wireplumber         # screenshots in the UI tests
    python3-gobject-base  # lets the UI tests control the session
    gdk-pixbuf2         # joins screenshots of the UI tests
    redhat-mono-vf-fonts  # the app's default font; UI tests click at places that depend on it
    desktop-file-utils  # checks the menu entry in the UI tests
    file                # compared with Document Properties in the UI tests
    findutils           # find and xargs, used by the test and clean-up scripts
    fuse3               # cleans up after the UI tests
    podman              # containers with clean systems for the release tests

    # To measure the app; not needed to build or test it
    mesa-vulkan-drivers  # drawing by the graphics card, for "build_app.sh bench"
    perf                # CPU profiler
    valgrind            # memory profiler and checker
    sysprof             # system-wide profiler for GTK apps
)

# Tools written in Rust that Rocky does not package. Cargo builds them from
# source and puts them in ~/.cargo/bin, without sudo. Newer versions are fine.
CARGO_TOOLS=(
    cargo-audit@0.23.0  # looks for known security problems in Rust libraries
)

usage() { sed -n '2,/^set /p' "$0" | sed '$d; s/^# \{0,1\}//'; }

check_only=false
case "${1:-}" in
    "") ;;
    --check) check_only=true ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown option: $1" >&2; usage >&2; exit 2 ;;
esac
cd "$(dirname "$0")/.."

# shellcheck source=/dev/null
. /etc/os-release
if [[ "${ID:-}" != rocky || "${VERSION_ID%%.*}" != 10 ]]; then
    cat >&2 <<TEXT
This script supports Rocky Linux 10 only (found: ${PRETTY_NAME:-unknown}).
Releases are always built on Rocky Linux 10, because its libraries are the
oldest of all systems the app supports. Install it on a computer or in a virtual
machine, or see "Other systems" in docs/rusted-development.md.
TEXT
    exit 1
fi

# at_least WANTED FOUND: compares version numbers.
at_least() { [[ "$(printf '%s\n' "$1" "$2" | sort -V | head -n 1)" == "$1" ]]; }

tool_dir="${CARGO_HOME:-$HOME/.cargo}/bin"

# Fills missing and missing_tools.
look() {
    local p t found
    missing=() missing_tools=()
    for p in "${PACKAGES[@]}"; do
        rpm -q "$p" >/dev/null 2>&1 || missing+=("$p")
    done
    for t in "${CARGO_TOOLS[@]}"; do
        found="$("$tool_dir/${t%@*}" --version 2>/dev/null | awk '{ print $NF }')" || found=""
        [[ -n "$found" ]] && at_least "${t#*@}" "$found" || missing_tools+=("$t")
    done
}

# Fails if Rust is too old for Cargo.toml.
check_rust() {
    local wanted found
    wanted="$(sed -n 's/^rust-version = "\(.*\)"/\1/p' Cargo.toml)"
    found="$(rustc --version 2>/dev/null | awk '{ print $2 }')" || found=""
    if [[ -z "$found" ]] || ! at_least "$wanted" "$found"; then
        cat >&2 <<TEXT

PROBLEM: this app needs Rust $wanted or later, but found: ${found:-none} ($(command -v rustc || echo "no rustc")).
  If that is in /usr/bin, run:   sudo dnf upgrade rust cargo rustfmt clippy
  If it is in ~/.cargo/bin, run: rustup update
TEXT
        return 1
    fi
    echo "Rust $found is recent enough (needed: $wanted)."
}

# Only a warning, since everything but the container tests works without.
check_containers() {
    if podman unshare true >/dev/null 2>&1; then
        echo "Containers work for this user."
        return
    fi
    cat >&2 <<TEXT

WARNING: podman cannot start containers for the user $(id -un). You can build, run
and test the app, but these commands will fail: scripts/build_app.sh without a
command, and its commands release, test-clean, test-distros and test-launcher.
See "Containers do not work" in docs/rusted-development.md.
TEXT
}

look
if $check_only; then
    if ((${#missing[@]} + ${#missing_tools[@]})); then
        echo "Missing: ${missing[*]} ${missing_tools[*]}"
        echo "To install it, run: scripts/setup-dev.sh"
        exit 1
    fi
    echo "All development packages are installed."
    check_rust
    check_containers
    exit 0
fi

if ((EUID == 0)); then
    echo "Note: running as root. The tools go to $tool_dir, which" >&2
    echo "other users cannot use. Normally, run this as your own user, without sudo." >&2
fi

if ((${#missing[@]})); then
    sudo=()
    if ((EUID != 0)); then
        command -v sudo >/dev/null || { echo "Please install sudo first." >&2; exit 1; }
        sudo=(sudo)
        echo "sudo may ask for your password, to install packages."
    fi
    echo "Installing: ${missing[*]}"
    # config-manager comes from dnf-plugins-core; CRB holds libadwaita-devel.
    rpm -q dnf-plugins-core >/dev/null 2>&1 || "${sudo[@]}" dnf install -y dnf-plugins-core
    "${sudo[@]}" dnf config-manager --set-enabled crb
    "${sudo[@]}" dnf install -y "${missing[@]}"
fi

for t in ${missing_tools[@]+"${missing_tools[@]}"}; do
    echo "Building $t, which takes a few minutes."
    # The PATH only prevents cargo's advice to change it: our scripts do not
    # need that.
    PATH="$PATH:$tool_dir" cargo install --locked "$t"
done

look
if ((${#missing[@]} + ${#missing_tools[@]})); then
    echo "Still missing: ${missing[*]} ${missing_tools[*]}" >&2
    exit 1
fi

echo
echo "Installed versions:"
rpm -q --qf '  %{NAME} %{VERSION}-%{RELEASE}\n' "${PACKAGES[@]}"
for t in "${CARGO_TOOLS[@]}"; do
    echo "  ${t%@*} $("$tool_dir/${t%@*}" --version | awk '{ print $NF }')"
done
echo
check_rust
check_containers
cat <<'TEXT'

Your computer is ready. Next:
  scripts/build_app.sh run     build the app and start it
  scripts/build_app.sh test    run the unit tests
  scripts/build_app.sh help    show all commands
The guide for developers is docs/rusted-development.md.
TEXT
