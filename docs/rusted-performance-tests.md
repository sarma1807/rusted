# Test and performance results of rustED

What was tested in version 1.0.0, how it went, and how fast and small the app is.
All numbers were measured on **26 December 2026**.

## Summary

**All tests passed, and every speed and memory target was met.**

| | Result |
|---|---|
| Unit tests | 94 of 94 passed |
| Tests with keyboard and mouse | 40 of 40 passed |
| The same on a clean Rocky Linux 10 | 40 of 40 passed |
| Checks of the start script | 18 of 18 passed |
| Linux distributions | 6 of 6 passed |
| Known security problems in the libraries | none |

| The app in numbers | |
|---|---|
| Time until the window appears | about **0.09 seconds** |
| Memory of the empty app | **18 MB** |
| Memory with a 1 GB file open | **20 MB** |
| Reaction to a key press | about **0.5 milliseconds** |
| Size of the download | **2 MB** |

## Contents

1. [How it was measured](#1-how-it-was-measured)
2. [Start time and memory](#2-start-time-and-memory)
3. [Speed while typing and scrolling](#3-speed-while-typing-and-scrolling)
4. [Large files](#4-large-files)
5. [Does memory grow over time?](#5-does-memory-grow-over-time)
6. [Unit tests](#6-unit-tests)
7. [Tests with keyboard and mouse](#7-tests-with-keyboard-and-mouse)
8. [Tests on other systems](#8-tests-on-other-systems)
9. [Other checks](#9-other-checks)
10. [What the results do not show](#10-what-the-results-do-not-show)
11. [Repeat the tests](#11-repeat-the-tests)

## 1. How it was measured

| | |
|---|---|
| App | Rust Editor 1.0.0, the finished app as it is released |
| Processor | Intel Core i5-11500 |
| Memory | 62 GB |
| Graphics card | NVIDIA GeForce RTX 3060 |
| System | Rocky Linux 10.3 with GTK 4.16.7 and libadwaita 1.6.10 |

A program used the app on an invisible desktop, with real key presses and mouse
movements. The speed of typing and scrolling was measured with a special build that
has a stopwatch inside but is otherwise the same.

**Words used below**

- **Millisecond (ms):** a thousandth of a second.
- **Frame:** one redraw of the window. For smooth movement, a screen with 60 pictures
  a second needs each one within 16 ms.
- **95 % below:** 95 of 100 times were at or below this value. This shows how the app
  usually feels, without rare exceptions.
- **Private memory:** what the app needs for itself, without libraries it may share
  with other programs.

## 2. Start time and memory

| Situation | Window appears after | Private memory |
|---|---|---|
| Empty app, first start | 87 ms | 18.3 MB |
| Empty app, second start | 92 ms | 18.3 MB |
| 10 small files | 87 ms | 22.9 MB |
| One 1 GB file | 87 ms | 19.9 MB |
| *For comparison: an empty window without any features* | *69 ms* | *9.2 MB* |

| Target | Limit | Measured | |
|---|---|---|---|
| Window appears | 300 ms | at most 160 ms | met |
| 10 small files, more than the empty window | 25 MB | 13.7 MB | met |
| 1 GB file, more than the empty window | 100 MB | 10.8 MB | met |

The times come from two measurements on the same day. In one of them, the very first
start took 160 ms. All other starts were between 87 and 93 ms.

## 3. Speed while typing and scrolling

**Target: 95 % of all key presses and frames within 16 ms.** It was met everywhere.

### Key presses

Time from a key press until the text has changed, not including the redraw:

| | Usual (median) | 95 % below | Slowest |
|---|---|---|---|
| Source code | 0.40 ms | 0.50 ms | 0.72 ms |
| Three files side by side | 0.39 ms | 0.51 ms | 0.60 ms |
| Comparing three files | 0.42 ms | 0.53 ms | 0.61 ms |
| One line of 1 MB | 0.44 ms | 0.48 ms | 0.51 ms |
| A 1 GB file | 0.45 ms | 0.60 ms | 0.64 ms |

The size of the file makes hardly any difference.

### Redrawing the window

The app draws with the processor on screens up to 2560×1600, which starts faster and
needs less memory. On larger ones, it leaves the choice to GTK, which normally uses
the graphics card. Both were measured at a large size. The values are the times that
95 % of the frames stayed below, with the slowest one in brackets:

| | Processor, 2560×1600 | Graphics card, 3840×2160 |
|---|---|---|
| Source code, typing | 3.4 ms (7.1) | 2.1 ms (12.8) |
| Source code, scrolling | 8.5 ms (12.0) | 2.4 ms (3.4) |
| Three files side by side, typing | 3.6 ms (7.3) | 2.1 ms (3.3) |
| Three files side by side, scrolling | 4.6 ms (5.3) | 2.2 ms (2.3) |
| Comparing three files, typing | 3.0 ms (9.4) | 2.1 ms (8.8) |
| Comparing three files, scrolling | 8.0 ms (8.6) | 6.6 ms (9.5) |
| One line of 1 MB, typing | 0.8 ms (2.7) | 0.7 ms (9.8) |
| One line of 1 MB, scrolling | 2.8 ms (2.9) | 1.9 ms (2.0) |
| A 1 GB file, typing | 3.4 ms (5.4) | 3.6 ms (4.7) |
| A 1 GB file, scrolling | 3.8 ms (4.0) | 3.6 ms (4.9) |

Even the slowest single frame, 12.8 ms, was within the target.

### Syntax highlighting

Colouring Rust source code runs at **66 MB per second**. Only what is needed for the
visible lines is coloured, so this is far more than normal work asks for.

## 4. Large files

| Test | Result |
|---|---|
| Open a 1 GB text file | Window after 87 ms |
| Read it to the end and scroll in it | 20.0 MB of private memory |
| Open an 86 MB file, change its start and end, and save it twice | Correct to the last byte, 53 MB of memory (shared libraries counted in part) |

The first lines of a large file show at once, while the app counts the lines in the
background. It can be edited as soon as that is done.

## 5. Does memory grow over time?

A program with a memory leak needs more and more the longer it runs. None was found:

| Repeated many times | Before or first | Afterwards |
|---|---|---|
| Opening and closing 80 tabs | 16.7 MB | 16.8 MB |
| Turning split view on and off, five measurements | 17.3 MB | 17.5 MB, the same in the last three |
| Opening and closing the preview 100 times | 125.3 MB | 125.3 MB |

These numbers only count memory that the app itself has written, so they are a little
lower than in the other tables. The preview starts at a higher value because several
documents, one of them large, are open as previews at the same time.

**The slowest thing found:** the preview of a very large Markdown file. One of 0.7 MB
took about 3 seconds of processor time. Files over 2 MB are only shown as text.

## 6. Unit tests

They test the parts of the app without its window. All 94 passed, in about
10 seconds.

| Part | Passed | Examples of what is tested |
|---|---|---|
| Editing engine | 51 | Typing, undo, column editing, search and replace, comparing, text encodings |
| Real files | 16 | Saving through links, full disk, crash while saving, changes by other programs, recovery |
| Syntax highlighting | 12 | All 18 languages, random input |
| User interface | 8 | Every command is in the menu, entry in the app menu |
| Markdown and HTML | 4 | Links, tables, harmful input |
| Early measuring program | 3 | Reading large files in blocks |

Three more tests are skipped on purpose: two are helpers that other tests start, and
one is the speed measurement above.

## 7. Tests with keyboard and mouse

Each test starts the app and uses it like a person would, then checks the saved files
or the window. All 40 passed, both on the development computer and on a clean Rocky
Linux 10 that has none of the development tools.

### Your text is safe

| Test | What it checks |
|---|---|
| `saving` | Changes by other programs are noticed and never overwritten; nothing is lost in a crash |
| `no_change_is_lost` | Changes survive if the version on disk is chosen but cannot be read |
| `quit_protects` | Nothing typed is lost on quitting, even if nothing can be written |
| `undone_changes` | Text that was typed and undone does not come back |
| `session_restore` | Files and unsaved documents come back at the next start |
| `opened_once` | A file never opens in two tabs, whatever name it is opened by |
| `save_as` | Saving under a new name |
| `large_file` | Changing and saving an 86 MB file |

### Editing

| Test | What it checks |
|---|---|
| `typing` | Typing, undo and column editing with the keyboard |
| `mouse` | Selecting, column selection and several cursors with the mouse |
| `next_occurrence` | Selecting the next same word, and more cursors |
| `letter_case` | Upper, lower and proper case |
| `overwrite_mode` | Replacing text while typing |
| `line_cleanup` | Removing spaces at line ends and duplicate lines |
| `fill_lines` | Filling lines with Column Insert |
| `input_method` | Writing Chinese or Japanese with an input method |
| `drag_and_drop` | Dropping files on the window |

### Search

| Test | What it checks |
|---|---|
| `finding` | Find and replace, also with regular expressions |
| `folder_search` | Finding and replacing in a whole folder, with backups |

### Display

| Test | What it checks |
|---|---|
| `themes` | Dark theme and word wrap |
| `high_contrast` | High contrast colours |
| `colours` | Syntax highlighting |
| `big_code` | Jumping to the end of a large source file and typing there |
| `hidden_characters` | Showing characters that are normally invisible |
| `preview` | Markdown preview |
| `preview_html` | HTML preview, with broken and very large files as well |
| `preview_links` | Links to web pages, files and places in the document |

### Several files

| Test | What it checks |
|---|---|
| `split_view` | Two and three files side by side |
| `split_wide` | Wide content does not make the window wider |
| `split_memory` | Split view does not keep memory |
| `compare_files` | Comparing two files and copying lines |
| `compare_three` | Comparing three files and scrolling them together |

### Windows, menus and settings

| Test | What it checks |
|---|---|
| `dialogs` | Preferences, column insert and other dialogs |
| `moving_dialogs` | Dialogs can be moved, and block the text behind them |
| `menus` | The menus |
| `shortcuts` | Changing keyboard shortcuts |
| `menu_entry` | Adding the app to the desktop's app menu and removing it |
| `about_at_start` | The About window at the start, and switching it off |
| `properties` | Document Properties agree with the system's own commands |
| `leaks` | Memory does not grow with many tabs |

### Two tests that can fail on a busy computer

In an earlier run on the same day, `split_view` and `moving_dialogs` failed once. The
computer was much slower then: the UI tests took twice as long as usual.

- **`split_view`:** the test read the title of the window too early and expected a
  letter in the wrong file. A picture shows that the app had put it into the file on
  the screen. No text was lost.
- **`moving_dialogs`:** a dialog did not follow the mouse, most likely because the test
  moved it before it was ready.

Each then passed 11 times in a row, and again in the complete run described here. So
if one of them fails, close other programs and run it again:

```bash
scripts/build_app.sh test-ui split_view moving_dialogs
```

If it keeps failing on a quiet computer, look for a real fault.

## 8. Tests on other systems

Each system got its own archive and only the packages that the start script tells
users to install. The test opened a file, typed into it, used a shortcut and saved it.

| System | Result | Window appears after |
|---|---|---|
| Rocky Linux 10 | passed, with all 40 tests of section 7 | see section 2 |
| Fedora 43 | passed | 0.2 s |
| Debian 13 | passed | 1.3 s |
| Ubuntu 26.04 | passed | 0.4 s |
| openSUSE Leap 16 | passed | 0.2 s |
| Arch Linux | passed | 0.2 s |

Do not compare these times with each other: all systems were tested at the same time
on one computer.

### Advice of the start script

On a system that cannot run the app, the start script should explain why. All 18
checks passed:

| Situation | What it does |
|---|---|
| Rocky Linux 10, Fedora 43, Debian 13, Ubuntu 26.04, openSUSE Leap 16 and Tumbleweed, Arch Linux, without the libraries | Shows the right command to install them |
| Fedora 40, Debian 12, Ubuntu 24.04, Linux Mint 22.1 | Says that the system is too old |
| An unknown distribution | Says which libraries are needed |
| ARM processor, or one that is too old | Says so |
| A file of the archive is missing | Says that all files must stay together |
| No graphical desktop, two checks | Says that one is needed |
| All is well, also through a link | Starts the app |

## 9. Other checks

| Check | Result |
|---|---|
| Known security problems, in 113 entries of `Cargo.lock` against 1,691 reports | none found |
| Formatting and common mistakes in the source code | no warnings |
| Building the app under another name | passed, no old name left inside |
| Invalid values in `app.properties` | all 7 were refused |
| Folder names of the builder's computer inside the app | none |
| Checksums of all archives | correct |

## 10. What the results do not show

- **One computer.** Slower ones will have higher times. Only this one was measured.
- **One day.** Times vary a little from run to run.
- **Only the app's own work per frame.** What the graphics card and the screen need
  afterwards is not included.
- **Not whether it looks good.** Many tests take pictures, but no program judges them.
  `high_contrast`, for example, only shows that the app starts without errors in these
  colours. A person has to look at the pictures in `target/shots/`.
- **No full desktops of other distributions.** Except on Rocky Linux, the app ran in
  containers on a simple invisible screen, not on GNOME or KDE.
- **No other processors.** All tests ran on one Intel processor.

[tuning.md](tuning.md) has older measurements, and why the app draws the way it does.

## 11. Repeat the tests

```bash
scripts/build_app.sh release                   # everything in sections 2 and 5 to 9
```

It took 11 minutes on this computer. For the speed measurements and the 1 GB file:

```bash
scripts/build_app.sh quick                     # build the app first
scripts/build_app.sh big-file                  # make a 1 GB file
scripts/build_app.sh measure target/big.txt    # start time and memory
scripts/build_app.sh bench target/big.txt      # typing and scrolling
scripts/build_app.sh speed                     # syntax highlighting
```

Close other programs before measuring. `measure` and `bench` stop with an error if a
target is missed.

[Building rustED](rusted-build-app.md) explains the build.
