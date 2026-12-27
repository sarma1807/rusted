# Developing rustED

This guide takes you from a fresh computer to a running, tested build of the
app, and then shows how to work on it.

**In a hurry?** On Rocky Linux 10:

```bash
git clone https://github.com/Sarma1807/rusted.git
cd rusted
scripts/setup-dev.sh          # once: installs everything you need
scripts/build_app.sh run      # builds the app and starts it
```

## Contents

1. [What you need](#1-what-you-need)
2. [Set up your computer](#2-set-up-your-computer)
3. [Build and start the app](#3-build-and-start-the-app)
4. [Find your way around the code](#4-find-your-way-around-the-code)
5. [Daily work](#5-daily-work)
6. [Test your changes](#6-test-your-changes)
7. [Common tasks](#7-common-tasks)
8. [Build the final app](#8-build-the-final-app)
9. [If something goes wrong](#9-if-something-goes-wrong)
10. [Other systems](#10-other-systems)

## 1. What you need

| | |
|---|---|
| System | Rocky Linux 10, on a computer or in a virtual machine |
| Processor | 64-bit Intel or AMD (x86-64-v3, which Rocky Linux 10 needs anyway) |
| Free disk space | About 5 GB to develop, 15 GB for the full build with all its tests |
| Rights | A normal user who may use `sudo` |
| Internet | For the setup, the first build, and the full build |

**Why Rocky Linux 10?** It has the oldest libraries of all the systems the app
supports. An app built there also runs on the newer ones; the other way round, it
would not.

You need a graphical desktop to use the app, but not to build it or to run the
tests.

## 2. Set up your computer

### Step 1: get the source code

If `git` is not installed yet, run `sudo dnf install git` first.

```bash
git clone https://github.com/Sarma1807/rusted.git
cd rusted
```

Run all commands in this guide from this folder.

### Step 2: run the setup script

```bash
scripts/setup-dev.sh
```

Run it as your normal user, **not** with `sudo`. It asks for your password when it
installs packages. The first time takes about 5 to 10 minutes and downloads about
500 MB.

The script

1. turns on CRB, a package repository of Rocky Linux that is off by default and
   has the libadwaita headers,
2. installs the packages below that are missing,
3. builds `cargo-audit` and puts it in `~/.cargo/bin`,
4. checks that Rust is recent enough and that containers work.

You can run it again at any time. It only installs what is missing.

### Step 3: check the result

```bash
scripts/setup-dev.sh --check
```

This changes nothing. If all is well, it says:

```text
All development packages are installed.
Rust 1.97.1 is recent enough (needed: 1.92).
Containers work for this user.
```

If it shows a problem or a warning, see
[If something goes wrong](#9-if-something-goes-wrong).

### What gets installed

| For | Packages |
|---|---|
| Building | `git`, `gcc`, `rust`, `cargo`, `rustfmt`, `clippy`, `gtk4-devel`, `libadwaita-devel` |
| Packing and signing | `python3`, `tar`, `gzip`, `gnupg2` |
| Testing | `acl`, `attr`, `gnome-shell`, `dbus-daemon`, `pipewire`, `wireplumber`, `python3-gobject-base`, `gdk-pixbuf2`, `redhat-mono-vf-fonts`, `desktop-file-utils`, `file`, `findutils`, `fuse3`, `podman` |
| Measuring | `mesa-vulkan-drivers`, `perf`, `valgrind`, `sysprof` |
| Security check | `cargo-audit`, built by cargo |

`scripts/setup-dev.sh` says what each one is for. It is the only place where
development packages are listed. The Rust libraries are not among them: cargo
downloads them during the first build, in exactly the versions in `Cargo.lock`.

### Optional: your code editor

Any editor will do. For completion and error messages while you type, install the
Rust language server and connect your editor to it:

```bash
sudo dnf install rust-analyzer rust-src
```

## 3. Build and start the app

```bash
scripts/build_app.sh run              # build and start
scripts/build_app.sh run notes.txt    # the same, and open a file
```

The first build also compiles all libraries, so it takes much longer than the
next ones. This is a *debug build*: quick to make, but slower and larger than the
final app.

> **Your own settings:** a debug build uses the same settings and unsaved files as
> an installed copy, in `~/.config/com.oramad.rustED` and
> `~/.local/share/com.oramad.rustED`. Only one copy can run at a time: if the
> installed app is open, `run` only brings up its window. Quit it first.
>
> To keep the two apart, start your build with folders of its own:
>
> ```bash
> scripts/build_app.sh debug
> XDG_CONFIG_HOME=/tmp/rusted-dev/config XDG_DATA_HOME=/tmp/rusted-dev/data \
>     dbus-run-session target/debug/editor-app
> ```

## 4. Find your way around the code

`scripts/build_app.sh` is the one script for all daily work. `scripts/build_app.sh
help` lists its commands.

| Place | What it is |
|---|---|
| `app.properties` | Name, version and ID of the app, compiled in |
| `crates/core` | The editing engine: text, undo, saving, search, compare, settings |
| `crates/syntax` | Syntax highlighting, with one data file per language in `languages/` |
| `crates/markup` | Reads Markdown and HTML for the preview |
| `crates/app` | The user interface, with GTK 4 and libadwaita |
| `crates/riskcheck` | Early measurements; also the blank window that `measure` compares with |
| `tests/ui` | Tests that use the real app with keyboard and mouse |
| `scripts` | Build, test and setup scripts |
| `docs` | This guide, and notes on [speed and memory](tuning.md) |

Good files to start reading:

- `crates/core/src/commands.rs`: every command with its name and shortcut
- `crates/core/src/settings.rs`: every setting and limit with its default
- `crates/app/src/window.rs`: the main window, where commands are carried out

### Rules that keep the code healthy

- **`core`, `syntax` and `markup` never use GTK.** This keeps them quick to test.
- **Defaults and limits belong in `settings.rs`**, not in the code that uses them.
- **Never change the ID of a command**, such as `file.save`. Users' settings files
  contain it.
- **Never write the app's name or ID into the code.** They come from
  `app.properties`.
- **Slow work, such as reading files, runs in the background**, so that typing is
  never held up.
- **Use nothing newer than GTK 4.16 and libadwaita 1.6**, the versions in Rocky
  Linux 10.

## 5. Daily work

1. Change the code.
2. Try it: `scripts/build_app.sh run`
3. Format it: `scripts/build_app.sh format`
4. Check it: `scripts/build_app.sh lint`
5. Test it: `scripts/build_app.sh test`
6. If you changed what the user sees or does: `scripts/build_app.sh test-ui`

`lint` treats every warning as an error, so a change is ready only when it shows
none.

## 6. Test your changes

| Command | What it does | Needs containers |
|---|---|---|
| `scripts/build_app.sh lint` | Checks formatting and common mistakes | no |
| `scripts/build_app.sh test` | Unit tests | no |
| `scripts/build_app.sh test-ui` | Uses the debug build with keyboard and mouse | no |
| `scripts/build_app.sh test-release` | The same with the final app in `dist/` | no |
| `scripts/build_app.sh test-clean` | The same on a clean Rocky Linux 10 | yes |
| `scripts/build_app.sh test-launcher` | Checks the messages of the start script | yes |
| `scripts/build_app.sh test-distros` | Tries the archives on all supported systems | yes |
| `scripts/build_app.sh test-rename` | Checks that the app can be renamed | no |

`test-release`, `test-clean`, `test-launcher` and `test-distros` test the files in
`dist/`. Make them first with `scripts/build_app.sh quick`.

To run only some tests, add their names:

```bash
cargo test -p editor-core search            # unit tests of the engine with "search" in the name
scripts/build_app.sh test-ui typing finding # two UI scenarios
```

### How the UI tests work

They start an invisible GNOME desktop with its own settings and files, so they
never touch yours, and you can go on working. Each scenario is a function in
`tests/ui/scenarios.py`; the list `ALL` at the end of that file has all the names
that run by default. Pictures are left in `target/shots/`. After a failure, look
at `failed-<name>.png` there first.

## 7. Common tasks

### Add a command

1. Add a line with ID, title and shortcut to `crates/core/src/commands.rs`.
2. Put it into a menu in `crates/app/src/menu.rs`. A test fails if you forget.
3. Say what it does in `crates/app/src/window.rs`.

### Add a language for syntax highlighting

1. Create `crates/syntax/languages/<id>.toml`. Its
   [README](../crates/syntax/languages/README.md) explains the format.
2. Add the ID to the list in `crates/syntax/src/languages.rs`.
3. Run `cargo test -p editor-syntax`, which checks all language files.

### Add a system package that developers need

Add it to `PACKAGES` in `scripts/setup-dev.sh`, with a comment that says what it is
for. Then run the script.

### Measure speed and memory

```bash
scripts/build_app.sh quick      # the final app, which "measure" uses
scripts/build_app.sh measure    # memory and start time
scripts/build_app.sh bench      # time of each key press and frame
```

[tuning.md](tuning.md) has earlier results to compare with.

## 8. Build the final app

[Building rustED](rusted-build-app.md) explains this in detail, with the finished files
and where they are. In short:

| Command | Result |
|---|---|
| `scripts/build_app.sh quick` | The app and all archives in `dist/`, **without** tests |
| `scripts/build_app.sh` | The same after a clean build with **all** tests |
| `scripts/build_app.sh release` | More checks, and the files to publish in `dist/release/` |

All three delete the old `dist/` first; the last two also delete `target/`.

The full build and the release need working containers. The first time, they
download several GB of system images. If a step fails, its name is shown at the
end, and `dist/` stays empty.

For a release, first set `APP_VERSION` and `APP_VERSION_DATE` in `app.properties`.
To sign the archives, add your GPG key:

```bash
SIGN_KEY=<key id> scripts/build_app.sh release
```

Nothing is uploaded.

To free disk space afterwards, use `scripts/cleanup_unwanted.sh`. It keeps `dist/`,
and `--dry-run` only shows what it would delete.

## 9. If something goes wrong

### "This script supports Rocky Linux 10 only"

See [Other systems](#10-other-systems).

### "This app needs Rust … or later"

The message shows which `rustc` was found.

- In `/usr/bin`: run `sudo dnf upgrade rust cargo rustfmt clippy`.
- In `~/.cargo/bin`: it comes from rustup, which takes precedence over Rocky's
  Rust. Run `rustup update`.

### Containers do not work

The setup script warns: "podman cannot start containers". You can still build, run
and test the app, but not make the full build. See the reason with:

```bash
podman unshare true
```

Most often, your user has no range of IDs for containers. Check with
`grep "^$USER:" /etc/subuid /etc/subgid`. If a line is missing, choose a range that
no other line in these files uses, for example:

```bash
sudo usermod --add-subuids 200000-265535 --add-subgids 200000-265535 "$USER"
podman system migrate
```

Inside a container, podman usually cannot start more containers. Use a real or
virtual machine for the full build.

### UI tests fail in a virtual machine or container

- **`moving_dialogs` fails with "moved 0, 0":** seen without a graphics card, where
  Vulkan is only imitated by the processor. Draw without it:

  ```bash
  GSK_RENDERER=cairo scripts/build_app.sh test-ui moving_dialogs
  ```

- **"Resource temporarily unavailable":** the limit for processes is too low. Run
  one scenario at a time with `UI_JOBS=1`, or raise the limit. For podman, that is
  the option `--pids-limit=-1`.

### The app does not show my change

An older copy is probably still running, and `run` only brought up its window. Quit
it with `Ctrl+Q`, then try again.

### The build fails with "app.properties error"

A value in `app.properties` is invalid. The message names the line or value and
what is expected.

## 10. Other systems

The setup script and the released app need Rocky Linux 10. The easiest way on any
other system is a virtual machine with Rocky Linux 10.

You can also develop directly on a distribution with **GTK 4.16, libadwaita 1.6
and Rust 1.92**, or later. This is not tested, and you install the packages
yourself: use the list in `scripts/setup-dev.sh` as a guide, since many have other
names elsewhere. If the distribution's Rust is too old, use
[rustup](https://rustup.rs). Then `run`, `lint` and `test` should work as described.

Do not publish an app that was built on another system. It may not start on the
older ones.
