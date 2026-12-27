#!/usr/bin/env bash
# Builds and checks the app. This is the only script you need to run.
#
# The first time on a computer, run scripts/setup-dev.sh before this one: it
# installs everything that is needed. The guide is docs/rusted-build-app.md.
#
#   scripts/build_app.sh                 the full build: clean, with all tests
#   scripts/build_app.sh COMMAND [ARGS]  only one thing, see below
#
# Which one do I want?
#   just try the app                     scripts/build_app.sh run
#   the final app, in a few minutes      scripts/build_app.sh quick
#   the final app, fully tested          scripts/build_app.sh
#   the files to publish                 scripts/build_app.sh release
#
# The full build first deletes everything that was built before (target/ and
# dist/). It needs an internet connection and working containers (podman). It
# builds the app, runs every test, and leaves in dist/:
#   <name>                                          the app, for this computer:
#                                                   start it with dist/<name>
#   <name>-<version>-<system>-x86_64.tar.gz         to give to others, one for
#                                                   each system: the app, a
#                                                   script that starts it and
#                                                   checks for missing libraries,
#                                                   README.txt and the licences
#                                                   of the libraries inside
#   <name>-<version>-<system>-x86_64.tar.gz.sha256  its checksum
#   README.txt                                      the same one as in the archives:
#                                                   a copy of docs/rusted-README.txt
# <name> and <version> come from app.properties; the systems are listed under
# SYSTEMS below. If a test fails, there is no dist/, and target/ is kept, so
# that the screenshots of the UI tests can be looked at.
#
# The full build, quick, build, release and debug also save everything they
# print, in a new file for each build: logs/buildLog_<YYYYMMDD>-<HH24MISS>.log
# It begins with the time the build started, and ends with the time it ended and
# how long it took, also if the build failed.
#
# Building the final app
#   full               the same as without a command
#   quick              delete dist/, then make the same files without
#                      running the tests
#   build              like quick, but keep other files in dist/
#   release            the full build, more checks, and the files to publish in
#                      dist/release; uploads nothing. SIGN_KEY=<gpg key id>
#                      also signs the archives
#   clean              delete target/, but keep dist/
#
# Building for development
#   debug              the debug build, which is made faster but runs slower:
#                      target/debug/editor-app
#   run [FILES]        make the debug build, then start it
#
# Testing
#   lint               check formatting and common mistakes
#   test               unit tests
#   test-ui [NAMES]    drive the debug build with keyboard and mouse, in an
#                      invisible session; all scenarios, or only those named
#   test-rename        check that app.properties can rename the app
# These test the files in dist/, so run quick or the full build before:
#   test-release [NAMES]  the same scenarios as test-ui
#   test-clean [NAMES] the same, on a clean Rocky Linux 10 in a container
#   test-distros [SYSTEMS]  install what each system needs in a container and
#                      use the app from its archive there
#   test-launcher      check what the start script in the archive says on
#                      systems that cannot run the app
#
# Measuring
#   measure [FILE]     memory and start time of the app in dist/; FILE is an
#                      optional large file to open as well
#   bench [FILE]       time of each key press and frame, on the largest
#                      screen for each way of drawing; fails above 16 ms
#   speed              speed of the syntax highlighting
#   big-file           write a 1 GB text file to use as FILE: target/big.txt
#
# Other
#   setup              the same as scripts/setup-dev.sh (asks for sudo)
#   setup-check        only report which development packages are missing
#   format             format the source code
#   help               show this text
set -euo pipefail
cd "$(dirname "$0")/.."
# Everything below relies on target/, which the full build deletes.
unset CARGO_TARGET_DIR

# test-rename.sh sets these three to build under another name, elsewhere. The
# finished apps are kept in "$work/apps" until they are packed.
export APP_PROPERTIES="${APP_PROPERTIES:-$PWD/app.properties}"
out="${OUT_DIR:-$PWD/dist}"
work="${WORK_DIR:-$PWD/target}"
# The instructions for the people who download the app.
readme="$PWD/docs/rusted-README.txt"

usage() { sed -n '2,/^set /p' "$0" | sed '$d; s/^# \{0,1\}//'; }

value() {
    sed -n "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*//p" "$APP_PROPERTIES" |
        sed 's/[[:space:]]*$//'
}

current=""
step() {
    current="$*"
    echo
    echo "== $current"
}

# Stops with advice if this computer cannot build the app.
ready() {
    local tool missing=()
    for tool in cargo cc pkg-config python3; do
        command -v "$tool" >/dev/null || missing+=("$tool")
    done
    if ((${#missing[@]} == 0)); then
        pkg-config --exists 'gtk4 >= 4.16' || missing+=("GTK 4.16 headers")
        pkg-config --exists 'libadwaita-1 >= 1.6' || missing+=("libadwaita 1.6 headers")
    fi
    ((${#missing[@]})) || return 0
    echo "This computer cannot build the app yet. Missing:" >&2
    printf '  %s\n' "${missing[@]}" >&2
    echo "To install everything, run: scripts/setup-dev.sh" >&2
    return 1
}

# Stops before the full build deletes anything if it could not finish.
can_finish() {
    if [[ ! -f "$readme" ]]; then
        echo "$readme is missing. Every archive contains it as README.txt." >&2
        return 1
    fi
    if ! podman unshare true >/dev/null 2>&1; then
        echo "The full build tests the app in containers, but podman cannot start any" >&2
        echo "for the user $(id -un). See \"Containers do not work\" in" >&2
        echo "docs/rusted-development.md. To build without tests, run:" >&2
        echo "  scripts/build_app.sh quick" >&2
        return 1
    fi
    if [[ "$1" == release && -n "${SIGN_KEY:-}" ]] &&
        ! gpg --list-secret-keys "$SIGN_KEY" >/dev/null 2>&1; then
        echo "SIGN_KEY=$SIGN_KEY is not one of your gpg keys. To list them, run:" >&2
        echo "  gpg --list-secret-keys --keyid-format long" >&2
        return 1
    fi
}

# Says what the files in the folder $1 are for.
describe() {
    local name
    name="$(value APP_COMPILE_NAME)"
    printf '  %s\n' "$1"/*
    echo
    [[ ! -x "$1/$name" ]] || echo "Start the app on this computer:  $1/$name"
    echo "Give to others:  the .tar.gz named after their system, with its .sha256"
}

# The time $1, in seconds since 1970: Sunday, 27 December 2026, 14:30:05 CET
readable() { LC_ALL=C date -d "@$1" '+%A, %-d %B %Y, %H:%M:%S %Z'; }

# A number of seconds in words: 1 h 4 min 9 s
duration() {
    local text="$(($1 % 60)) s"
    (($1 < 60)) || text="$(($1 / 60 % 60)) min $text"
    (($1 < 3600)) || text="$(($1 / 3600)) h $text"
    echo "$text"
}

# Runs this script again with the same arguments, and saves all it prints in a
# new file in logs/, with the start and end time. Returns the result of the build.
logged() {
    local result=0 start end outcome
    mkdir -p logs
    BUILD_LOG="$PWD/logs/buildLog_$(date +%Y%m%d-%H%M%S).log"
    # Never overwrite the log of a build that started in the same second.
    while [[ -e "$BUILD_LOG" ]]; do
        sleep 1
        BUILD_LOG="$PWD/logs/buildLog_$(date +%Y%m%d-%H%M%S).log"
    done
    export BUILD_LOG
    # cargo leaves out the colours when its output does not go to a terminal.
    if [[ -t 1 && -z "${NO_COLOR:-}" ]]; then
        export CARGO_TERM_COLOR="${CARGO_TERM_COLOR:-always}"
    fi
    # After Ctrl+C, only the build stops: this script still writes the end time,
    # and tee -i the last messages.
    trap : INT
    start="$(date +%s)"
    {
        echo "Build started:  $(readable "$start")"
        bash scripts/build_app.sh "$@"
    } 2>&1 | tee -i "$BUILD_LOG" || result=$?
    end="$(date +%s)"
    # No colours or links of the terminal in the file.
    sed -i 's/\x1b\[[0-9;]*[A-Za-z]//g; s/\x1b\][^\x1b\x07]*\(\x1b\\\|\x07\)//g' "$BUILD_LOG"
    case "$result" in
    0) outcome="succeeded" ;;
    130) outcome="stopped with Ctrl+C" ;;
    *) outcome="FAILED" ;;
    esac
    {
        echo
        echo "Build started:  $(readable "$start")"
        echo "Build ended:    $(readable "$end")"
        echo "Time taken:     $(duration $((end - start)))"
        echo "Result:         $outcome"
    } | tee -a "$BUILD_LOG"
    echo
    echo "Full log: $BUILD_LOG"
    return "$result"
}

lint() {
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
}

# The systems that get an archive of their own, with the kind of build each
# contains. test-distros.sh tests every one of them.
SYSTEMS=(
    rocky10:v3
    fedora:any
    debian13:any
    ubuntu26.04:any
    opensuse16:any
    arch:any
)

# Release build of the kind $1, written to the file $2. app.properties is
# validated by crates/app/build.rs, which stops the build if a value is invalid.
#
# Both kinds are made here: Rocky Linux 10 has the oldest libraries of all the
# systems above, so what is built on it runs on the others.
#   v3   for x86-64-v3 processors, which is the minimum of Rocky Linux 10
#   any  for all 64-bit Intel and AMD processors
compile() {
    local cpu=x86-64
    [[ "$1" != v3 ]] || cpu=x86-64-v3
    # The path remapping keeps the builder's home folder out of the released
    # file. A folder for each kind, so that neither has to be built again.
    RUSTFLAGS="-C target-cpu=$cpu --remap-path-prefix=$PWD=/src --remap-path-prefix=$HOME=/home" \
        cargo build --release --locked --package editor-app --target-dir "target/$1"
    mkdir -p "$(dirname "$2")"
    install -m 755 "target/$1/release/editor-app" "$2"
}

# Makes the archives of all systems in the folder $1, each with a checksum:
#   <name>-<version>-<system>-x86_64.tar.gz
#   <name>-<version>-<system>-x86_64.tar.gz.sha256
# The files are at the top level of an archive, not in a folder: the start
# script, the app itself, README.txt and THIRD-PARTY-LICENSES.txt. It does not
# record who built it. README.txt is a copy of $readme, and is also put beside
# them.
archives() {
    local name system kind full files="$work/archive" want got
    name="$(value APP_COMPILE_NAME)"
    # Never pack an app that was built with other properties.
    want="$(value APP_DISPLAY_NAME) ($name) $(value APP_VERSION) $(value APP_VERSION_DATE)"
    for kind in any v3; do
        got="$("$work/apps/$kind" --version)"
        if [[ "$got" != "$want" ]]; then
            echo "$work/apps/$kind is \"$got\", not \"$want\"." >&2
            return 1
        fi
    done
    rm -rf "$files"
    mkdir -p "$files" "$1"
    python3 scripts/licenses.py > "$files/THIRD-PARTY-LICENSES.txt"
    install -m 644 "$readme" "$files/README.txt"
    install -m 644 "$readme" "$1/README.txt"
    for system in "${SYSTEMS[@]}"; do
        kind="${system#*:}"
        full="$name-$(value APP_VERSION)-${system%:*}-x86_64"
        install -m 755 "$work/apps/$kind" "$files/$name.bin"
        start_script "$kind" > "$files/$name"
        chmod 755 "$files/$name"
        tar --create --gzip --file "$1/$full.tar.gz" --owner=0 --group=0 --numeric-owner \
            --directory "$files" "$name" "$name.bin" README.txt THIRD-PARTY-LICENSES.txt
        # Relative names, so that the check works in any folder.
        (cd "$1" && sha256sum "$full.tar.gz" > "$full.tar.gz.sha256" &&
            sha256sum --quiet --check "$full.tar.gz.sha256")
    done
}

# Prints the start script for a build of the kind $1.
start_script() {
    local flags=""
    [[ "$1" != v3 ]] || flags="avx avx2 bmi1 bmi2 f16c fma abm movbe"
    DISPLAY_NAME="$(value APP_DISPLAY_NAME)" CPU_FLAGS="$flags" python3 - <<'PY'
import os, re, sys
name = os.environ["DISPLAY_NAME"]
text = open("scripts/launcher.sh", encoding="utf-8").read()
# In the quoted string with escapes, in the comment as it is.
quoted = re.sub(r'([\\"$`])', r'\\\1', name)
text = text.replace('title="@DISPLAY_NAME@"', f'title="{quoted}"')
text = text.replace("@DISPLAY_NAME@", name).replace("@CPU_FLAGS@", os.environ["CPU_FLAGS"])
sys.stdout.reconfigure(encoding="utf-8")
sys.stdout.write(text)
PY
}

# Builds both kinds for archives().
compile_all() {
    local other
    compile any "$work/apps/any" &
    other=$!
    compile v3 "$work/apps/v3"
    wait "$other"
}

# Builds the app and its archives into the folder $1, without tests.
untested() {
    compile_all
    archives "$1"
    install -m 755 "$work/apps/v3" "$1/$(value APP_COMPILE_NAME)"
    echo
    echo "Built without running the tests. The files are:"
    describe "$1"
}

# The app that was built before, for the commands that need one.
released() {
    local app
    app="$PWD/dist/$(value APP_COMPILE_NAME)"
    if [[ ! -x "$app" ]]; then
        echo "$app does not exist yet. Run: scripts/build_app.sh quick" >&2
        return 1
    fi
    echo "$app"
}

# measure APP [FILE]
measure() {
    local big=""
    (($# < 2)) || big="$(realpath "$2")"
    # The blank window that the app is compared with.
    cargo build --quiet --release --package riskcheck
    UI_BIG="$big" UI_APP="$1" tests/ui/run.sh measure
}

bench() {
    local big="" failed=0
    (($# == 0)) || big="$(realpath "$1")"
    # In its own folder, so that the released app is never built this way.
    CARGO_TARGET_DIR=target/measure RUSTFLAGS="-C target-cpu=x86-64-v3" \
        cargo build --quiet --release --package editor-app --features measure
    export UI_BIG="$big" UI_APP="$PWD/target/measure/release/editor-app"
    # Not at the same time, which would falsify the numbers.
    echo "== processor, 2560x1600"
    UI_SIZE=2560x1600 GSK_RENDERER=cairo tests/ui/run.sh bench || failed=1
    echo "== graphics card, 3840x2160"
    UI_SIZE=3840x2160 GSK_RENDERER=vulkan tests/ui/run.sh bench || failed=1
    return "$failed"
}

big_file() {
    local line='2026-12-23 10:15:42 INFO  server[1234]: request "/items/42" took 17 ms, é 漢字'
    mkdir -p target
    (yes "$line" || true) | head -c 1000000000 > target/big.txt
    echo "target/big.txt"
}

# Signs the archives in the folder $1, if SIGN_KEY is set.
sign() {
    local file
    if [[ -z "${SIGN_KEY:-}" ]]; then
        echo "Not signed: set SIGN_KEY to a gpg key to sign."
        return
    fi
    for file in "$1"/*.tar.gz; do
        gpg --armor --detach-sign --local-user "$SIGN_KEY" --output "$file.asc" "$file"
        gpg --verify "$file.asc" "$file"
    done
}

finished() {
    local result=$?
    ((result == 0)) && return
    echo >&2
    echo "FAILED: $current" >&2
    if $deleted; then
        echo "No app was written to dist/. Screenshots of UI tests, if any: $PWD/target/shots*" >&2
    else
        echo "Nothing was deleted or built." >&2
    fi
}

# The full build. $1 is "app", or "release" for the files to publish.
full() {
    local app
    deleted=false
    trap finished EXIT

    # Before deleting anything.
    step "Development packages"
    scripts/setup-dev.sh --check
    can_finish "$1"

    step "Clean"
    deleted=true
    rm -rf target dist
    mkdir target

    if [[ "$1" == release ]]; then
        step "Known security problems in the libraries"
        "${CARGO_HOME:-$HOME/.cargo}/bin/cargo-audit" audit --deny warnings
    fi

    step "Formatting and common mistakes"
    lint
    step "Unit tests"
    cargo test --workspace

    # Kept out of dist/ until every test has passed.
    step "Release build"
    compile_all
    app="$work/apps/v3"

    step "UI tests"
    UI_APP="$app" tests/ui/run.sh
    step "UI tests on a clean Rocky Linux 10"
    scripts/test-clean.sh "$app"
    step "Renaming the app"
    scripts/test-rename.sh
    step "Archives"
    archives "$PWD/target/untested"
    step "Start script"
    scripts/test-launcher.sh "$PWD"/target/untested/*-rocky10-*.tar.gz
    step "Archives on their systems"
    scripts/test-distros.sh "$PWD/target/untested"

    if [[ "$1" == release ]]; then
        step "Memory and start time"
        measure "$app"
        step "No private paths inside"
        if grep -qaF -e "$HOME" -e "$PWD" "$work"/apps/*; then
            echo "The executable contains a path of this computer." >&2
            exit 1
        fi
        step "Signatures"
        sign target/untested
        mkdir dist
        mv target/untested dist/release
    else
        install -m 755 "$app" "target/untested/$(value APP_COMPILE_NAME)"
        mv target/untested dist
    fi

    step "Remove the test builds"
    rm -rf target

    echo
    echo "Everything passed. The files are:"
    if [[ "$1" == release ]]; then
        describe "$PWD/dist/release"
    else
        describe "$PWD/dist"
    fi
}

command="${1:-full}"

# OUT_DIR is only set by test-rename.sh, whose build is part of a test.
case "$command" in
full | quick | build | release | debug)
    if [[ -z "${BUILD_LOG:-}" && -z "${OUT_DIR:-}" ]]; then
        result=0
        logged "$@" || result=$?
        exit "$result"
    fi
    ;;
esac

(($# == 0)) || shift

case "$command" in
quick | build | debug | run | lint | test | test-ui | test-rename | measure | bench | speed) ready ;;
esac

case "$command" in
full) full app ;;
release) full release ;;
quick)
    # Deleted first, so that no old app is left if the build fails.
    rm -rf dist
    untested "$PWD/dist"
    ;;
build) untested "$out" ;;
debug)
    cargo build --package editor-app
    echo "$PWD/target/debug/editor-app"
    ;;
run) cargo run --package editor-app -- "$@" ;;
clean) rm -rf target ;;
lint) lint ;;
test) cargo test --workspace ;;
test-ui) tests/ui/run.sh "$@" ;;
test-release)
    app="$(released)"
    UI_APP="$app" tests/ui/run.sh "$@"
    ;;
test-clean)
    app="$(released)"
    scripts/test-clean.sh "$app" "$@"
    ;;
test-launcher)
    released >/dev/null
    scripts/test-launcher.sh "$PWD"/dist/*-rocky10-*.tar.gz
    ;;
test-distros)
    released >/dev/null
    scripts/test-distros.sh "$PWD/dist" "$@"
    ;;
test-rename) scripts/test-rename.sh ;;
measure)
    app="$(released)"
    measure "$app" "$@"
    ;;
bench) bench "$@" ;;
speed) cargo test --release --package editor-syntax speed -- --ignored --nocapture ;;
big-file) big_file ;;
setup) scripts/setup-dev.sh ;;
setup-check) scripts/setup-dev.sh --check ;;
format) cargo fmt --all ;;
help | -h | --help) usage ;;
*)
    echo "Unknown command: $command" >&2
    usage >&2
    exit 2
    ;;
esac
