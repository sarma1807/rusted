#!/usr/bin/env bash
# Runs the release executable on a clean Rocky Linux 10, in a container that is
# deleted afterwards. Only GTK, libadwaita and the test tools are installed
# there, none of the development packages.
#   scripts/test-clean.sh EXECUTABLE [SCENARIOS]
set -euo pipefail
app="$(realpath "$1")"
shift
cd "$(dirname "$0")/.."

base=quay.io/rockylinux/rockylinux:10
image=localhost/editor-clean-test
podman build --quiet --tag "$image" - >/dev/null <<E2
FROM $base
RUN dnf install -y --setopt=install_weak_deps=False gtk4 libadwaita && dnf clean all
RUN dnf install -y gnome-shell dbus-daemon pipewire wireplumber python3-gobject-base \\
    gdk-pixbuf2 desktop-file-utils google-noto-sans-mono-vf-fonts procps-ng systemd gvfs acl file && dnf clean all
E2

# GNOME Shell expects a login service, so the container starts like a computer.
box="$(podman run --detach --rm --systemd=always --security-opt label=disable --shm-size 1g \
    --volume "$app:/app/editor:ro" --volume "$PWD/tests:/tests:ro" \
    --volume "$PWD/app.properties:/app.properties:ro" "$image" /sbin/init)"
trap 'podman kill "$box" >/dev/null' EXIT
podman exec "$box" bash -c 'systemctl is-system-running --wait >/dev/null
    useradd tester; install -d -o tester /work /work/target /work/target/shots
    cp -r /tests /app.properties /work/'

result=0
podman exec --user tester --env UI_APP=/app/editor --env LANG=C.UTF-8 \
    --env PYTHONDONTWRITEBYTECODE=1 "$box" bash -c '
        . /etc/os-release; echo "$PRETTY_NAME, $(rpm -q gtk4 libadwaita | xargs)"
        /app/editor --version
        if ldd /app/editor | grep "not found"; then exit 1; fi
        exec /work/tests/ui/run.sh "$@"' _ "$@" || result=$?
mkdir -p target/shots-clean
podman cp "$box:/work/target/shots/." target/shots-clean/ >/dev/null
exit "$result"
