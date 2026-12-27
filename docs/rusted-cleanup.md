# Cleaning up after a build

Building and testing the app can leave several GB of files behind.
`scripts/cleanup_unwanted.sh` deletes them and keeps your source code and the
finished app.

**In a hurry?** From the project folder:

```bash
scripts/cleanup_unwanted.sh --dry-run   # look first: changes nothing
scripts/cleanup_unwanted.sh             # then delete
```

## Contents

1. [When to use it](#1-when-to-use-it)
2. [How to use it](#2-how-to-use-it)
3. [What it deletes](#3-what-it-deletes)
4. [What it never touches](#4-what-it-never-touches)
5. [What the output means](#5-what-the-output-means)
6. [Safety checks](#6-safety-checks)
7. [Free even more space](#7-free-even-more-space)
8. [If something goes wrong](#8-if-something-goes-wrong)

## 1. When to use it

- After `scripts/build_app.sh quick`, or after building and testing single parts:
  these keep `target/`, which can grow to several GB.
- After a test was interrupted or the computer crashed during one.
- When you stop working on the app for a while.

You do **not** need it between two builds. Without `target/`, the next build takes
longer, since everything has to be compiled again.

After a complete `scripts/build_app.sh` or `scripts/build_app.sh release`, there is
little left to delete: they remove `target/` themselves. Only the container images
remain.

## 2. How to use it

| Command | What it does |
|---|---|
| `scripts/cleanup_unwanted.sh --dry-run` | Shows what would be deleted, and changes nothing |
| `scripts/cleanup_unwanted.sh` | Deletes it |
| `scripts/cleanup_unwanted.sh --images` | Deletes the container images of the tests as well |
| `scripts/cleanup_unwanted.sh --images --dry-run` | Shows what the command above would delete |
| `scripts/cleanup_unwanted.sh --help` | Shows a short description |

> **It does not ask before deleting**, and the files do not go to the trash. Use
> `--dry-run` first if you are not sure.

It needs neither `sudo` nor an internet connection.

## 3. What it deletes

Everything here is made again when it is needed.

| What | Where | Why it is there |
|---|---|---|
| Build files | `target/` in the project | Made by the compiler. Also holds the pictures of the UI tests, and `big.txt` if you made it |
| Python's temporary files | `__pycache__/` in the project | Let the UI tests start faster |
| Folders of interrupted tests | `/tmp/editor-ui-*`, `/tmp/editor-search-*`, `/tmp/menu-entry-*` | Tests delete these themselves, unless they are stopped by force |
| The same, in memory | `/dev/shm/editor-core-test-*` | These take up memory, not disk space |
| Old container images | podman, images without a name | Left behind when a test image is made again |
| **Only with `--images`:** all test images | podman, `localhost/editor-clean-test` and `localhost/editor-distro-*` | Clean systems on which the full build tests the app |

If `TMPDIR` is set, that folder is used instead of `/tmp`.

**Need the pictures of a failed test?** Copy them from `target/shots*` first.

### Should I use `--images`?

There are seven images, listed by podman with about 0.7 to 1.3 GB each. They share
some parts, so deleting them frees less than the sum.

- **Yes**, if you will not run the full build soon and need the space.
- **No**, if you will: it would have to download and make them again, which takes
  time and an internet connection.

## 4. What it never touches

- The source code, and everything else in the project that is not in the table above
- `dist/` with the finished app and archives
- Settings and unsaved files of the app, in `~/.config/com.oramad.rustED` and
  `~/.local/share/com.oramad.rustED`
- Containers, and images of other projects
- Installed packages, and the libraries that cargo has downloaded to `~/.cargo`

## 5. What the output means

A dry run after a quick build looks like this:

```console
$ scripts/cleanup_unwanted.sh --dry-run
Dry run: this would be deleted. Nothing is changed.

Build files (the next build makes them again)
    980M  /home/you/rusted/target

Python's temporary files
     20K  /home/you/rusted/tests/ui/__pycache__

This would free 980M, not counting container images.
To delete it, run: scripts/cleanup_unwanted.sh

Kept, the finished app:
  /home/you/rusted/dist/rusted
Also kept: 7 container images of the tests. To delete them, add --images.
```

- **Each heading** names a kind of leftover. Kinds of which there are none are not
  shown.
- **The size** is in front of each item.
- **The sum** does not include container images, since they share parts.
- **Kept** lists the finished app that is still there.

Without `--dry-run`, the first line is `Deleting what builds and tests left behind.`
and the sum starts with `Freed`. If there is nothing to do, it says
`There is nothing to delete.`

## 6. Safety checks

The script stops and deletes nothing if

- **there is no finished app in `dist/`.** Then you are probably in the middle of
  something and may still need `target/`.
- **a build or test of this project folder is running.**

It also leaves alone the folders of tests that are still running elsewhere, and
folders in `/tmp` whose names only look similar.

| Exit code | Meaning |
|---|---|
| 0 | Done, or nothing to do |
| 1 | Stopped by a safety check, or something could not be deleted |
| 2 | Unknown option |

## 7. Free even more space

The script leaves these alone, because other projects may use them.

**Downloaded base images** of the distributions, such as `debian` and `fedora`:

```bash
podman images               # shows all images
podman rmi <image>          # deletes one
```

**Libraries downloaded by cargo.** The next build downloads them again:

```bash
rm -r ~/.cargo/registry
```

**The finished app.** Copy what you want to keep, then:

```bash
rm -r dist
```

## 8. If something goes wrong

| Message | What to do |
|---|---|
| `Nothing deleted: there is no finished app in dist/ yet` | Build it with `scripts/build_app.sh quick`, or delete only `target/` with `scripts/build_app.sh clean` |
| `Nothing deleted: a build or test is still running` | Wait until it ends. The message shows its process number and name |
| `kept: a container still uses it` | A test was interrupted. Find the container with `podman ps --all`, delete it with `podman rm --force <name>`, and try again |
| `Not everything could be deleted` | The lines above it show which files and why |

A test that is stopped by force (`kill -9`) or by a power cut may also leave a folder
with a name like `/tmp/tmp.AbC123xyz`. Many programs use such names, so the script
does not touch them. They are small, and the system deletes old ones by itself.

---

See also: [Building rustED](rusted-build-app.md) and
[Developing rustED](rusted-development.md).
