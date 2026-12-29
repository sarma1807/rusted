# Building rustED

This guide shows how to turn the source code into the finished app, where the
files end up, and what each of them is.

To *change* the app rather than only build it, read
[Developing rustED](rusted-development.md) as well.

**In a hurry?** On Rocky Linux 10:

```bash
git clone https://github.com/Sarma1807/rusted.git
cd rusted
scripts/setup-dev.sh          # once: installs everything you need
scripts/build_app.sh quick    # builds the final app, without the tests
dist/rusted                   # starts it
```

## Contents

1. [Before the first build](#1-before-the-first-build)
2. [Choose a build](#2-choose-a-build)
3. [The full build](#3-the-full-build)
4. [Where the finished app is](#4-where-the-finished-app-is)
5. [What is in an archive](#5-what-is-in-an-archive)
6. [Check, start and share the app](#6-check-start-and-share-the-app)
7. [Change the name or version](#7-change-the-name-or-version)
8. [Make a release](#8-make-a-release)
9. [Clean up](#9-clean-up)
10. [If something goes wrong](#10-if-something-goes-wrong)

## 1. Before the first build

You need **Rocky Linux 10** on a 64-bit Intel or AMD computer or virtual machine.
What is built there also runs on the other supported systems.

Install the tools once, as your normal user and without `sudo`:

```bash
scripts/setup-dev.sh
```

To check them later without changing anything:

```bash
scripts/setup-dev.sh --check
```

[Developing rustED](rusted-development.md#2-set-up-your-computer) explains this step
in detail.

Run all commands in this guide from the project folder, the one that contains
`app.properties`.

## 2. Choose a build

One script does everything: `scripts/build_app.sh`.

| I want | Command | Tests | Result |
|---|---|---|---|
| to try the app | `scripts/build_app.sh run` | none | starts a debug build |
| the final app, soon | `scripts/build_app.sh quick` | none | `dist/` |
| the final app, fully tested | `scripts/build_app.sh` | all | `dist/` |
| the files to publish | `scripts/build_app.sh release` | all, and more checks | `dist/release/` |

How long it takes, and how large `target/` gets meanwhile, measured on a computer
with an Intel Core i5-11500 and 62 GB of memory:

| Build | Time | `target/` |
|---|---|---|
| `quick`, with nothing compiled before | 2 minutes | 1 GB |
| full build | 11 minutes | 3 GB |
| `release` | 12 minutes | 3.5 GB |

The very first full build takes longer, since it also downloads the system images.

`scripts/build_app.sh help` lists all commands, also those for single tests.

> **Note:** `quick`, the full build and `release` delete the old `dist/` folder
> first. Copy anything you want to keep to another place.

The full build, `quick`, `build`, `release` and `debug` save everything they print
in a new file in `logs/`, for example `logs/buildLog_20261227-143005.log` for a build
started on 27 December 2026 at 14:30:05. The last line on the screen names the file.
Old logs are never deleted; delete those you no longer need.

Each log begins with the time the build started, and ends with a summary, which is also
shown on the screen. It is there for failed builds and after Ctrl+C too:

```text
Build started:  Sunday, 27 December 2026, 14:30:05 CET
Build ended:    Sunday, 27 December 2026, 14:41:17 CET
Time taken:     11 min 12 s
Result:         succeeded
```

## 3. The full build

```bash
scripts/build_app.sh
```

It needs an internet connection and working containers (podman), since it tries the
app on every supported system. The first time, it downloads several GB of system
images.

These steps run one after the other:

| Step | What happens |
|---|---|
| Development packages | Checks the tools and containers. If something is missing, it stops here and deletes nothing |
| Clean | Deletes `target/` and `dist/` |
| Formatting and common mistakes | Checks the source code |
| Unit tests | Tests the parts of the app one by one |
| Release build | Compiles the app twice, see [below](#two-kinds-of-executable) |
| UI tests | Uses the app with keyboard and mouse on an invisible desktop |
| UI tests on a clean Rocky Linux 10 | The same in a container without development packages |
| Renaming the app | Checks that `app.properties` can change the name |
| Archives | Packs the app for each system |
| Start script | Checks the advice it gives on systems that cannot run the app |
| Archives on their systems | Unpacks and uses the app on each system |
| Remove the test builds | Deletes `target/` |

You can go on using your computer meanwhile. The tests use a desktop, settings and
files of their own.

At the end you see `Everything passed` and the list of files. If a step fails, you
see `FAILED:` with its name, and there is no `dist/` folder: an app that failed a
test is never left there.

## 4. Where the finished app is

Everything is in the folder `dist/` inside the project:

```text
dist/
├── rusted                                            the app, for this computer
├── README.txt                                        short instructions for users
├── rusted-<version>-rocky10-x86_64.tar.gz            Rocky Linux, AlmaLinux and RHEL 10
├── rusted-<version>-rocky10-x86_64.tar.gz.sha256
├── rusted-<version>-fedora-x86_64.tar.gz             Fedora 41 or later
├── rusted-<version>-fedora-x86_64.tar.gz.sha256
├── rusted-<version>-debian13-x86_64.tar.gz           Debian 13 or later
├── rusted-<version>-debian13-x86_64.tar.gz.sha256
├── rusted-<version>-ubuntu26.04-x86_64.tar.gz        Ubuntu 26.04 or later
├── rusted-<version>-ubuntu26.04-x86_64.tar.gz.sha256
├── rusted-<version>-opensuse16-x86_64.tar.gz         openSUSE Leap 16 or later
├── rusted-<version>-opensuse16-x86_64.tar.gz.sha256
├── rusted-<version>-arch-x86_64.tar.gz               Arch Linux
└── rusted-<version>-arch-x86_64.tar.gz.sha256
```

`rusted` is `APP_COMPILE_NAME` and `<version>` is `APP_VERSION` in `app.properties`.

| File | What it is | Size |
|---|---|---|
| `rusted` | The app itself, one executable file. Only for this computer or others with Rocky Linux 10 | about 5 MB |
| `….tar.gz` | The app packed for other people, one archive for each system | about 2 MB |
| `….tar.gz.sha256` | The checksum of the archive beside it, to notice damaged downloads | 1 line |
| `README.txt` | Instructions for users, copied from `docs/rusted-README.txt`. Every archive contains it, too | 3 kB |

Where the other builds put the app:

| Command | Executable |
|---|---|
| `scripts/build_app.sh` or `quick` | `dist/rusted` |
| `scripts/build_app.sh release` | only in the archives in `dist/release/` |
| `scripts/build_app.sh debug` or `run` | `target/debug/editor-app`: slower, for development only; do not share it |

## 5. What is in an archive

All archives contain the same four files, without a folder around them:

```text
rusted                     the start script: this is what users run
rusted.bin                 the app itself
README.txt                 instructions for users
THIRD-PARTY-LICENSES.txt   licences of the libraries inside the app
```

`README.txt` is a copy of `docs/rusted-README.txt`. To change what users read, edit that
file and build again. It is copied as it is, so if you change the name or `APP_ID` in
`app.properties`, change them there as well.

> **Two files have the name `rusted`.** In `dist/`, it is the app itself. In an
> archive, it is a small script, and the app is `rusted.bin`.

The start script checks that the computer can run the app and then starts
`rusted.bin`. If something is missing, it says what to install. Without it, users
would only see an error message of the system. Both files must stay in the same
folder.

You can see the difference with `file`:

```console
$ file dist/rusted
dist/rusted: ELF 64-bit LSB pie executable, x86-64, … dynamically linked, … stripped

$ mkdir /tmp/try && tar -xzf dist/rusted-*-rocky10-x86_64.tar.gz -C /tmp/try
$ file /tmp/try/rusted /tmp/try/rusted.bin
/tmp/try/rusted:     POSIX shell script, ASCII text executable
/tmp/try/rusted.bin: ELF 64-bit LSB pie executable, x86-64, … dynamically linked, … stripped
```

### Two kinds of executable

| Archive | Built for |
|---|---|
| `rocky10` | Processors with x86-64-v3 (about 2013 or later), which Rocky Linux 10 needs anyway. `dist/rusted` is this one |
| all others | Every 64-bit Intel and AMD processor |

The app uses GTK 4 and libadwaita from the system, which is why it is so small. The
Rust libraries, the icon and the colours are inside the executable. It needs no
installation and no `app.properties`.

## 6. Check, start and share the app

### Check it

```console
$ dist/rusted --version
Rust Editor (rusted) <version> <version date>
```

This shows the name, version and date from `app.properties`. The date is not the
day of the build.

To check all archives against their checksums:

```bash
(cd dist && sha256sum --check *.sha256)
```

### Start it

```bash
dist/rusted                 # start the app
dist/rusted notes.txt       # start it and open a file
```

If the app is already running, this only brings up its window. After a new build,
quit the old one with `Ctrl+Q` first.

### Add it to the app menu

`dist/` is deleted by the next build, so first unpack the app to a place where it
can stay:

```bash
mkdir -p ~/apps/rusted
tar -xzf dist/rusted-*-rocky10-x86_64.tar.gz -C ~/apps/rusted
~/apps/rusted/rusted
```

Then turn on *main menu > Preferences > Desktop > Show in the App Menu*.

### Share it

Give people the `.tar.gz` that is named after their system, and the `.sha256` with
the same name. Do not share `dist/rusted` alone: it lacks the start script and the
licences of the libraries.

## 7. Change the name or version

Edit `app.properties` and build again:

| Key | Example | Used for |
|---|---|---|
| `APP_COMPILE_NAME` | `rusted` | Names of the executable and archives |
| `APP_DISPLAY_NAME` | `Rust Editor` | Window title, About window and app menu |
| `APP_VERSION` | `MAJOR.MINOR.PATCH` | Version, also in the names of the archives |
| `APP_VERSION_DATE` | `DD-MON-YYYY` | Date in the About window |
| `APP_AUTHOR` | `oramad` | Author in the About window |
| `APP_URL` | `https://github.com/Sarma1807/rusted` | Web address in the About window |
| `APP_ID` | `com.oramad.rustED` | Folders with the user's settings and unsaved files |

An invalid value stops the build with a message that says what is expected.

**Do not change `APP_ID` after the first release.** Users would lose sight of their
settings and unsaved files, which stay in the folders with the old ID.

## 8. Make a release

1. Set `APP_VERSION` and `APP_VERSION_DATE` in `app.properties`.
2. Run the release build:

   ```bash
   scripts/build_app.sh release
   ```

3. Take the files from `dist/release/`. **Nothing is uploaded**; publishing them is
   up to you.

Compared with the full build, it also looks for known security problems in the
libraries, measures memory and start time, and makes sure that the executables
contain no folder names of your computer. `dist/release/` has the archives, their
checksums and `README.txt`, but no single `rusted` file.

To sign the archives, name your GPG key. Each archive then also gets a signature,
a file that ends in `.asc`:

```bash
gpg --list-secret-keys --keyid-format long       # shows your keys
SIGN_KEY=<key id> scripts/build_app.sh release
```

Stay at the computer near the end, since GPG may ask for the password of the key.

## 9. Clean up

`target/` holds what the compiler produces and can grow to several GB. The full
build and the release delete it at the end; the other commands keep it, which
makes the next build faster.

| Command | Deletes |
|---|---|
| `scripts/build_app.sh clean` | `target/` |
| `scripts/cleanup_unwanted.sh --dry-run` | nothing, only shows what the next one would delete |
| `scripts/cleanup_unwanted.sh` | `target/` and what interrupted tests left behind |
| `scripts/cleanup_unwanted.sh --images` | also the container images made for the tests; the next full build makes them again |

All of them keep `dist/`. [Cleaning up after a build](rusted-cleanup.md) has the details.

## 10. If something goes wrong

The full output of each build, also of a failed one, is in the newest file in `logs/`.

| Message | What to do |
|---|---|
| `This computer cannot build the app yet` or `Missing: …` | Run `scripts/setup-dev.sh` |
| `podman cannot start any` | Use `quick`, or see [Containers do not work](rusted-development.md#containers-do-not-work) |
| `SIGN_KEY=… is not one of your gpg keys` | Use an ID that `gpg --list-secret-keys --keyid-format long` shows |
| `app.properties error: …` | Correct the value that the message names |
| `… does not exist yet. Run: scripts/build_app.sh quick` | The command tests or measures the app in `dist/`, so build it first. After a release it is not there either |
| `FAILED: Formatting and common mistakes` | If it is the formatting, run `scripts/build_app.sh format`; correct everything else by hand |
| `FAILED: UI tests` | Look at the pictures `failed-<name>.png` in `target/shots/`. More help is in [Developing rustED](rusted-development.md#ui-tests-fail-in-a-virtual-machine-or-container) |
| `FAILED: UI tests on a clean Rocky Linux 10` | The same, in `target/shots-clean/` |
| `FAILED: Archives on their systems` | The lines above it show which system failed. Its picture is in `target/shots-distros/`. A failed download is a common reason: try again |

After solving a problem, you need not repeat the whole build to see if it helped.
Run the failed part alone, for example:

```bash
scripts/build_app.sh test-ui typing       # one UI scenario
scripts/build_app.sh quick                # needed once for the next one
scripts/build_app.sh test-distros fedora  # the archive of one system
```

Then run the full build again.
