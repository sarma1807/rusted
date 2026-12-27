#!/usr/bin/env bash
# Frees disk space after a build: deletes what builds and tests leave behind.
# Never deletes the source code, the finished app in dist/, or the settings and
# files of the app's users.
#
#   scripts/cleanup_unwanted.sh --dry-run  only show what would be deleted
#   scripts/cleanup_unwanted.sh            delete it, without asking
#   scripts/cleanup_unwanted.sh --images   also delete the container images made
#                                          for the tests, which take several GB;
#                                          the next full build has to download
#                                          and make them again
#   scripts/cleanup_unwanted.sh --help     show this text
#
# --images and --dry-run can be combined.
#
# What it deletes, all of which is made again when needed:
#   target/            what the compiler made, and pictures of the UI tests; the
#                      next build takes longer without it
#   __pycache__/       what Python keeps to start the UI tests faster
#   /tmp/editor-ui-*, /tmp/editor-search-*, /tmp/menu-entry-* and
#   /dev/shm/editor-core-test-*
#                      folders of tests that were interrupted
#   container images   old versions without a name; with --images, all
#                      localhost/editor-clean-test and localhost/editor-distro-*
#
# It does nothing while there is no finished app in dist/, or while a build or
# test of this folder is running. The guide is docs/rusted-cleanup.md.
set -euo pipefail
cd "$(dirname "$0")/.."

usage() { sed -n '2,/^set /p' "$0" | sed '$d; s/^# \{0,1\}//'; }

dry=false images=false failed=false
for argument in "$@"; do
    case "$argument" in
    --dry-run) dry=true ;;
    --images) images=true ;;
    -h | --help) usage; exit 0 ;;
    *) echo "Unknown option: $argument" >&2; usage >&2; exit 2 ;;
    esac
done

# Only after a final build.
name="$(sed -n 's/^[[:space:]]*APP_COMPILE_NAME[[:space:]]*=[[:space:]]*//p' app.properties |
    sed 's/[[:space:]]*$//')"
apps=()
for f in "dist/$name" dist/release/"$name"-*-x86_64.tar.gz; do
    [[ -f "$f" ]] && apps+=("$PWD/$f")
done
if ((${#apps[@]} == 0)); then
    cat >&2 <<TEXT
Nothing deleted: there is no finished app in dist/ yet.
  To build it first:                run scripts/build_app.sh
  To delete only target/ anyway:    run scripts/build_app.sh clean
TEXT
    exit 1
fi

# Not during a build or test of this folder.
for p in /proc/[0-9]*; do
    [[ "$(readlink "$p/cwd" 2>/dev/null)" == "$PWD" ]] || continue
    # Only the program and its first argument, which is the script it runs.
    started=()
    mapfile -t -n 2 -d '' started 2>/dev/null < "$p/cmdline" || continue
    program="${started[0]:-}" script="${started[1]:-}"
    case "${program##*/}:${script##*/}" in
    cargo:* | rustc:* | bash:build_app.sh | bash:test-clean.sh | bash:test-rename.sh | \
        bash:test-distros.sh | bash:test-launcher.sh | bash:run.sh | \
        python3:scenarios.py) busy=true ;;
    *) busy=false ;;
    esac
    if $busy; then
        echo "Nothing deleted: a build or test is still running (process ${p#/proc/}:" >&2
        echo "${program##*/} ${script##*/}). Wait until it ends, then try again." >&2
        exit 1
    fi
done

count=0 total=0  # in KB, without container images

# heading TEXT: shown only if something of this kind is found.
heading=""
heading() { heading="$1"; }
show() {
    if [[ -n "$heading" ]]; then
        echo
        echo "$heading"
        heading=""
    fi
    echo "  $1"
    count=$((count + 1))
}

human() { numfmt --to=iec --from-unit=1024 "$1"; }

remove() {
    local size
    # Parts that cannot be read are not counted.
    size="$(du -sk "$1" 2>/dev/null | cut -f1)" || true
    size="${size:-0}"
    show "$(printf '%6s  %s' "$(human "$size")" "$1")"
    # Never into something that is still mounted there. One folder that cannot
    # be deleted does not stop the rest.
    if ! $dry && ! rm -rf --one-file-system -- "$1"; then
        failed=true
        return
    fi
    total=$((total + size))
}

# remove_image ID NAME SIZE
remove_image() {
    show "$(printf '%6s  %s' "$3" "$2")"
    if ! $dry && ! podman rmi "$1" >/dev/null; then
        echo "          kept: a container still uses it, see: podman ps --all"
    fi
}

if $dry; then
    echo "Dry run: this would be deleted. Nothing is changed."
else
    echo "Deleting what builds and tests left behind."
fi

heading "Build files (the next build makes them again)"
[[ ! -e target ]] || remove "$PWD/target"

heading "Python's temporary files"
while IFS= read -r -d '' d; do
    remove "$d"
done < <(find "$PWD" \( -name .git -o -path "$PWD/target" -o -path "$PWD/dist" \) -prune \
    -o -type d -name __pycache__ -prune -print0)

# Tests delete these themselves unless they are interrupted. Those of another
# test that is still running are left alone.
heading "Folders of interrupted tests"
while IFS= read -r -d '' d; do
    case "${d##*/}" in
    editor-ui-*)
        if grep -qszxF "EDITOR_UI_TEST=$d" /proc/[0-9]*/environ 2>/dev/null; then continue; fi
        # Services of the killed session may have left folders mounted here,
        # which cannot be deleted before they are unmounted.
        if ! $dry; then
            while read -r mounted; do
                fusermount3 -uz "$mounted" || true
            done < <(awk -v d="$d/" 'index($5, d) == 1 { print $5 }' /proc/self/mountinfo)
        fi
        ;;
    *)
        # The number in the name is the process that made it.
        pid="${d##*/}"
        pid="${pid#editor-core-test-}" pid="${pid#editor-search-}" pid="${pid#menu-entry-}"
        pid="${pid%%-*}"
        [[ "$pid" =~ ^[0-9]+$ && ! -e "/proc/$pid" ]] || continue
        # Some tests take away the right to change a folder.
        $dry || chmod -R u+rwX -- "$d" || true
        ;;
    esac
    remove "$d"
done < <(find "${TMPDIR:-/tmp}" /dev/shm -maxdepth 1 -type d -user "$(id -un)" \
    \( -name 'editor-ui-*' -o -name 'editor-search-*' -o -name 'menu-entry-*' \
    -o -name 'editor-core-test-*' \) -print0)

# Rebuilding the test image leaves the old one behind without a name. Images
# of other projects are recognised by their contents and left alone.
kept_images=0
if command -v podman >/dev/null; then
    heading "Old container images of the tests"
    while IFS=$'\t' read -r id size; do
        [[ -n "$id" ]] || continue
        history="$(podman history --no-trunc --format '{{.CreatedBy}}' "$id" 2>/dev/null)" || continue
        [[ "$history" == *"dnf install -y gnome-shell dbus-daemon pipewire"* ||
            "$history" == *xdotool* ]] || continue
        remove_image "$id" "$id" "$size"
    done < <(podman images --filter dangling=true --format '{{.ID}}\t{{.Size}}' | sort -u)

    heading "Container images of the tests (the next full build makes them again)"
    while IFS=$'\t' read -r image size; do
        [[ "$image" == localhost/editor-clean-test:* ||
            "$image" == localhost/editor-distro-*:* ]] || continue
        if $images; then
            remove_image "$image" "$image" "$size"
        else
            kept_images=$((kept_images + 1))
        fi
    done < <(podman images --format '{{.Repository}}:{{.Tag}}\t{{.Size}}')
fi

echo
if ((count == 0)); then
    echo "There is nothing to delete."
elif $dry; then
    echo "This would free $(human "$total"), not counting container images."
    again="scripts/cleanup_unwanted.sh"
    ! $images || again+=" --images"
    echo "To delete it, run: $again"
else
    echo "Freed $(human "$total"), not counting container images."
fi

echo
echo "Kept, the finished app:"
printf '  %s\n' "${apps[@]}"
if ((kept_images)); then
    echo "Also kept: $kept_images container images of the tests. To delete them, add --images."
fi
if $failed; then
    echo "Not everything could be deleted, see the messages above." >&2
    exit 1
fi
