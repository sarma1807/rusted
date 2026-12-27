# Plan: ship one native app for several Linux distributions

For an agent that gets an existing, compiled desktop app which so far was built
for one distribution. It is written for any language and toolkit; replace the
names in `<angle brackets>`.

## Goal

- One portable archive per system: `<app>-<version>-<system>-<arch>.tar.gz`,
  each with a `.sha256` file. Users download, unpack and run it.
- Every archive has the same layout: a start script, the app, `README.txt` and
  `THIRD-PARTY-LICENSES.txt`.
- If something is missing on the user's computer, the app says what it is and
  which command installs it.
- Without a graphical desktop, it prints one plain message on the console.
- One command builds, tests and packs everything.

**Not included:** rpm, deb, Flatpak, AppImage, other processor types, macOS and
Windows. Add them only if the owner asks.

## Rules

- Change the app's own code as little as possible; most work is in scripts.
- Do not commit, push, upload or publish unless the owner asks.
- Build into a scratch folder while testing. Do not replace the owner's finished
  files, and look at anything you did not create before deleting it.
- "Tested" means that the packed archive ran on that system. Report anything
  weaker, such as "it only starts", as exactly that.

## Ask the owner first

Suggest an answer to each, so that they can simply agree:

1. Which systems and oldest versions? Suggest those that need no code changes.
2. Which archive format? Suggest `tar.gz` with SHA-256 checksums.
3. Which name and version do users see? Changing them late means a new build.
4. Should the archives be signed, and with which key?

## Phase 1: find out what the app needs

- [ ] List the libraries it links to: `ldd <app>` or `readelf -d <app>`.
- [ ] Find the newest C library version it asks for:
      `objdump -T <app> | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1`
- [ ] Note the oldest toolkit version that the code needs, such as GTK or Qt.
- [ ] List what it loads only while running: icons, image loaders, fonts,
      plugins, helper programs. `ldd` does not show these.
- [ ] Compare all of this with the versions in each candidate system. Look them
      up in the package lists; do not rely on memory.
- [ ] Write a table: system, C library, toolkit, works or not, and why.

**Done when** the owner has agreed to the list of systems.

## Phase 2: decide where to build

- [ ] Build on the supported system with the **oldest** libraries. Programs built
      against an old C library run on newer ones, but not the other way round.
- [ ] Use as few different builds as possible. Several archives can contain the
      same executable; one per processor level is usually enough.
- [ ] Choose the processor level on purpose. For x86-64 the plain level runs
      everywhere; `x86-64-v3` is faster but fails on older computers.
- [ ] Give every kind of build its own output folder.
- [ ] Remove the builder's home folder and other paths from the executable.

**Done when** each executable prints its name and version with `--version`.

## Phase 3: start script with checks

When a shared library is missing, the system refuses to start the app before any
of its own code runs. The checks can therefore not be inside the app. Ship two
files: `<app>`, a small POSIX `sh` script, and `<app>.bin`, the real app.

Check in this order, and stop at the first problem:

1. No desktop (`DISPLAY` and `WAYLAND_DISPLAY` are both empty): one plain line.
2. `<app>.bin` is missing: tell the user to keep both files together.
3. Wrong processor type, or processor features that this build needs.
4. Libraries: run `<app>.bin --version`, which loads all of them. If it fails, use
   `ldd` to tell "not installed" from "installed, but too old".
5. All fine: `exec` the app, so that the script does not stay in memory.

A minimal version to start from:

```sh
#!/bin/sh
title="<App Name>"
here=$(dirname "$(readlink -f "$0")")
app="$here/$(basename "$(readlink -f "$0")").bin"

fail() { printf '%s\n' "$*" >&2; exit 1; }

if [ "${1:-}" != --version ] && [ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
    fail "$title needs a graphical desktop, and there is none here."
fi
[ -x "$app" ] || fail "$app is missing. Keep both files in the same folder."

if ! "$app" --version >/dev/null 2>&1; then
    ID="" ID_LIKE=""
    [ ! -r /etc/os-release ] || . /etc/os-release
    case " $ID $ID_LIKE " in
        *suse*) install="sudo zypper install <packages>" ;;
        *" debian "* | *" ubuntu "*) install="sudo apt install <packages>" ;;
        *" fedora "* | *" rhel "*) install="sudo dnf install <packages>" ;;
        *" arch "*) install="sudo pacman -Syu --needed <packages>" ;;
        *) install="" ;;
    esac
    missing=$(LC_ALL=C ldd "$app" 2>&1 | grep 'not found')
    [ -n "$missing" ] || fail "$title cannot start. Run this to see why: $app"
    case "$missing" in
        *"version "*) fail "This system is too old for $title:
$missing" ;;
    esac
    fail "$title needs libraries that are not installed:
$missing
${install:+To install them, run:
    $install}"
fi
exec "$app" "$@"
```

Then add:

- [ ] A pop-up (`zenity`, `kdialog`, `notify-send` or `xmessage`, whichever exists)
      for people who start the app from a menu and see no console.
- [ ] The processor checks of step 3. `/proc/cpuinfo` lists the features.
- [ ] The no-desktop message inside the app too, for those who start `.bin`.
- [ ] If the app creates its own menu entry, point it at the script, not `.bin`.
- [ ] Measure the start time before and after, and tell the owner the cost.

**Done when** each failure was provoked on purpose and its message is correct.

## Phase 4: packing

- [ ] Keep one list of systems in the build script, with the build each one uses.
- [ ] Generate `README.txt` from the app's name and version. It covers the
      supported systems, how to start, the main keys, where settings are stored
      and how to remove the app.
- [ ] Generate the licence file from the libraries that are really built in.
- [ ] Pack with neutral owners: `tar --owner=0 --group=0 --numeric-owner`.
- [ ] Write checksums with relative names, so that
      `sha256sum -c <file>.sha256` works in any folder.
- [ ] Put a copy of `README.txt` beside the archives as well.
- [ ] **Before packing, compare `--version` of every executable with the expected
      name and version, and stop if they differ.**

**Done when** an unpacked archive starts and all checksums match.

## Phase 5: test on the real systems

Use a container (Podman or Docker) for each system, all at the same time:

- [ ] On the bare image, run the start script. It must suggest exactly the
      install command that the test uses next.
- [ ] Install only those packages, in addition to the test tools.
- [ ] Start the app on an invisible screen (`Xvfb`), open a file, type, save, and
      compare the saved file. Try a shortcut and check its effect.
- [ ] Take a picture of every system **and look at it**. Missing icons and fonts
      do not cause an error.
- [ ] Search the app's log for crashes and critical messages.
- [ ] Imitate what is hard to install: no desktop, an old C library, an older
      processor, an unknown distribution, a missing `.bin`.

A container on an X screen is not that system's full desktop. Say so in the
report, and suggest a short manual try on a real desktop for important systems.

**Done when** every system passes from its own archive.

## Phase 6: one build command

Order: check the tools, delete old output, lint, unit tests, build, UI tests,
pack, test the start script, test on all systems, publish into `dist/`.

- [ ] Keep the results out of `dist/` until every test has passed.
- [ ] Name the failed step at the end, and keep the files needed to look into it.
- [ ] Offer single steps too, such as `build`, `test-launcher`, `test-distros`.
- [ ] Offer a clean-up command that also removes the container images it built.
- [ ] **Run the complete command from start to finish, in a copy of the project.**
      Steps that pass one by one can still break each other.

**Done when** the complete command passes, and the final archives have been
unpacked and checked once more.

## Mistakes that really happened

- **The wrong app was packed.** A test built the app under another name into the
  same folder, just before packing. Give such tests their own folder, and check
  the name before packing.
- **Every step passed alone, but the full build failed.** It had never been run in
  its real order.
- **An icon was missing on one system only.** The toolkit's packages did not
  bring in the SVG image loader; it had to be added to the install command.
- **A shortcut seemed broken on two systems.** The test tool also pressed Alt.
  Sending the key by its code worked. Suspect the test tool before the app.
- **A pop-up at the start swallowed the first typed key.** Switch such windows off
  in tests, except in the test of the window itself.
- **A test failed because a container had no fonts.** Bare images lack things that
  every desktop has. Install them as test tools, not as needs of the app.
- **A test clicked at a fixed position** and broke when a row was added above it.

## Report to the owner

- The files, where they are, and which one is for which system.
- A list of systems with what was tested on each, and what was not.
- What users must install, and what they see if they have not.
- Open decisions: name, version, signing. Nothing is published without a yes.
