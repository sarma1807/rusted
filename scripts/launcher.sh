#!/bin/sh
# Starts @DISPLAY_NAME@, after checking that this computer can run it. If GTK
# or another library is missing, the app itself could not even say so.
# scripts/build_app.sh puts this into the archive under the name of the app,
# next to the app itself, <name>.bin. Plain sh, for use on any distribution.

title="@DISPLAY_NAME@"
self=$(readlink -f -- "$0") || self=$0
app=$self.bin

# Tells the user, also when there is no terminal to read.
stop() {
    printf '%s cannot start.\n\n%s\n' "$title" "$1" >&2
    if [ ! -t 2 ]; then
        text="$title cannot start.

$1"
        if command -v zenity >/dev/null 2>&1; then
            zenity --error --no-markup --title="$title" --text="$text"
        elif command -v kdialog >/dev/null 2>&1; then
            kdialog --title "$title" --error "$text"
        elif command -v notify-send >/dev/null 2>&1; then
            notify-send --urgency=critical "$title cannot start" "$1"
        elif command -v xmessage >/dev/null 2>&1; then
            xmessage "$text"
        fi >/dev/null 2>&1
    fi
    exit 1
}

supported="It needs a Linux distribution from about 2025 or later, such as
Rocky Linux, AlmaLinux or RHEL 10, Fedora 41, Debian 13, Ubuntu 26.04,
openSUSE Leap 16 or Arch Linux, or a newer version of these."

# older A B: version A is lower than B. Compares MAJOR.MINOR.
older() {
    major=${1%%.*} minor=0
    case $1 in *.*) minor=${1#*.} minor=${minor%%.*} ;; esac
    case $major$minor in '' | *[!0-9]*) return 1 ;; esac
    [ "$major" -lt "${2%%.*}" ] ||
        { [ "$major" -eq "${2%%.*}" ] && [ "$minor" -lt "${2#*.}" ]; }
}

# Reads the distribution in a shell of its own, since the file sets variables.
release() { (. /etc/os-release 2>/dev/null; eval "printf %s \"\${$1:-}\""); }

# Explains why the app did not run. $1 is what the system said.
explain() {
    id=$(release ID) version=$(release VERSION_ID)
    system=$(release PRETTY_NAME)
    : "${system:=this system}"

    install='' oldest=''
    for family in $id $(release ID_LIKE); do
        case $family in
        fedora | rhel | centos) install="sudo dnf install gtk4 libadwaita" ;;
        debian | ubuntu) install="sudo apt install libgtk-4-1 libadwaita-1-0" ;;
        opensuse* | suse | sles) install="sudo zypper install libgtk-4-1 libadwaita-1-0 gdk-pixbuf-loader-rsvg" ;;
        arch) install="sudo pacman -Syu --needed gtk4 libadwaita" ;;
        *) continue ;;
        esac
        break
    done
    # The first versions with GTK 4.16 and libadwaita 1.6.
    case $id in
    rhel | centos | rocky | almalinux | ol) oldest=10.0 ;;
    fedora) oldest=41.0 ;;
    debian) oldest=13.0 ;;
    ubuntu | pop) oldest=24.10 ;;
    linuxmint) oldest=23.0 ;;
    opensuse-leap) oldest=16.0 ;;
    esac

    if [ -n "$oldest" ] && [ -n "$version" ] && older "$version" "$oldest"; then
        stop "$system is too old: its GTK and libadwaita libraries lack
functions that the app uses, and installing packages does not change that.
$supported"
    fi
    missing=$(printf '%s\n' "$1" | sed -n 's/^[[:space:]]*\([^ ]*\) => not found.*/  \1/p' | sort -u)
    if [ -n "$missing" ]; then
        if [ -n "$install" ]; then
            how="To install what it needs, run this in a terminal:
  $install"
        else
            how="Install GTK 4.16 or later and libadwaita 1.6 or later with the package
manager of your distribution."
        fi
        stop "These libraries are missing on $system:
$missing

$how
Then start the app again."
    fi
    case $1 in
    *GLIBC_* | *"undefined symbol"*)
        stop "The libraries of $system are too old. The app needs GTK 4.16,
libadwaita 1.6 and glibc 2.39, or later. Installing all updates may help.
$supported"
        ;;
    esac
    stop "The system reported:
$1

$supported"
}

# First, since a server without a desktop needs no libraries either.
if [ "${1:-}" != --version ] && [ -z "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ] &&
    [ ! -S "${XDG_RUNTIME_DIR:-/nonexistent}/wayland-0" ]; then
    echo "$title needs a graphical desktop, and there is none here." >&2
    exit 1
fi

[ -f "$app" ] ||
    stop "The file $app is missing. Keep all files of the archive in one folder."

machine=$(uname -m)
[ "$machine" = x86_64 ] ||
    stop "It is made for 64-bit Intel and AMD processors (x86_64), but this computer
has another kind ($machine)."

# Features the processor must have. Empty if any 64-bit one will do.
needed="@CPU_FLAGS@"
while [ -n "$needed" ] && read -r key _ flags; do
    [ "$key" = flags ] || continue
    for flag in $needed; do
        case " $flags " in
        *" $flag "*) ;;
        *) stop "The processor of this computer is too old for this file: it lacks \"$flag\".
Download the file for another distribution, such as Fedora: it also runs here
and on older processors. In a virtual machine, choosing \"host\" as the
processor type may help, too." ;;
        esac
    done
    break
done </proc/cpuinfo

# Loads all libraries and ends at once.
if ! said=$("$app" --version 2>&1); then
    [ -x "$app" ] || stop "The file $app may not be run. To allow it:
  chmod +x \"$app\""
    list=$(ldd -r "$app" 2>&1) || list="$list
$said"
    explain "$list
$said"
fi

exec "$app" "$@"
