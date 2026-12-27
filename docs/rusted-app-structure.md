# Structure of rustED

This guide shows how the source code is organised: the folders, how the parts work
together, and one line about every file.

To set up a computer and change the code, see
[Developing rustED](rusted-development.md).

## Contents

1. [Overview](#1-overview)
2. [How the parts fit together](#2-how-the-parts-fit-together)
3. [Files in the project folder](#3-files-in-the-project-folder)
4. [crates/core: the editing engine](#4-cratescore-the-editing-engine)
5. [crates/syntax: syntax highlighting](#5-cratessyntax-syntax-highlighting)
6. [crates/markup: reading Markdown and HTML](#6-cratesmarkup-reading-markdown-and-html)
7. [crates/app: the user interface](#7-cratesapp-the-user-interface)
8. [crates/riskcheck: early measurements](#8-cratesriskcheck-early-measurements)
9. [scripts: build, test and setup](#9-scripts-build-test-and-setup)
10. [Where do I find …?](#10-where-do-i-find-)

## 1. Overview

The app is written in Rust. Its code is split into five *crates*, as Rust calls its
packages:

```text
rusted/
├── app.properties        name, version and ID of the app
├── Cargo.toml            the five crates and how they are compiled
├── crates/
│   ├── core/             editing engine: text, undo, files, search, compare
│   ├── syntax/           syntax highlighting
│   │   └── languages/    one data file for each language
│   ├── markup/           reads Markdown and HTML for the preview
│   ├── app/              user interface, makes the finished app
│   │   ├── data/         colours and icon
│   │   └── src/view/     parts of the text area
│   └── riskcheck/        early measurements, not part of the app
└── scripts/              build, test, setup and clean-up
```

This guide does not cover the folders for documents, plans, screenshots, UI tests
and build results.

## 2. How the parts fit together

```text
                 ┌──────────────────────────────┐
                 │ app: windows, menus, drawing │   GTK 4 and libadwaita
                 └──────┬─────────┬─────────┬───┘
                        │         │         │
                 ┌──────▼──┐ ┌────▼───┐ ┌───▼────┐
                 │  core   │ │ syntax │ │ markup │   no GTK
                 └─────────┘ └────────┘ └────────┘
```

`app` uses the other three, which know neither GTK nor each other. So they can be
tested quickly and without a desktop.

### The most important types

| Type | File | What it stands for |
|---|---|---|
| `Window` | `app/src/window.rs` | The main window, with all tabs |
| `Tab` | `app/src/tab.rs` | One open file |
| `EditorView` | `app/src/view.rs` | The text area of a tab |
| `Document` | `core/src/document.rs` | The text of a file with its undo history |
| `Text` | `core/src/text.rs` | One unchangeable version of a text |
| `Original` | `core/src/original.rs` | The text as it was when the file was opened |

Each type in this list uses the ones below it.

### What happens when you press a key

1. `view/input.rs` receives the key. Shortcuts instead start a command, which
   `window.rs` carries out.
2. A function in `core/src/ops.rs` changes the `Document`. This makes a new `Text`
   that shares nearly everything with the old one.
3. `view/draw.rs` draws the visible lines again, with colours from
   `view/highlight.rs`.
4. `files.rs` saves the change later, in the background.

### Why large files open quickly

Files up to 64 MB are loaded into memory. Of larger ones, `original.rs` reads only
the blocks that are needed, while the lines are counted in the background. Edits
are kept apart from the original text, so the file never has to be loaded as a
whole.

## 3. Files in the project folder

| File | Description |
|---|---|
| `.gitignore` | Files that git leaves out, such as build results |
| `app.properties` | Name, version, date, author, web address and ID of the app, compiled into it |
| `Cargo.lock` | Exact versions of all Rust libraries; written by cargo, not by hand |
| `Cargo.toml` | Lists the crates and sets how they are compiled and checked |
| `README.md` | Introduction to the project, for users and developers |
| `rustfmt.toml` | How the Rust code is formatted |

## 4. crates/core: the editing engine

Everything the app can do with text and files, without any user interface.

### Setup

| File | Description |
|---|---|
| `crates/core/Cargo.toml` | Name and libraries of this crate |
| `crates/core/src/lib.rs` | Lists the modules of this crate |

### Text and documents

| File | Description |
|---|---|
| `crates/core/src/text.rs` | Holds a text so that edits, undo steps and copies cost almost no memory (a *piece tree*) |
| `crates/core/src/original.rs` | The text as opened: in memory for normal files, read in blocks for large ones |
| `crates/core/src/document.rs` | An open document: its text, undo history and kind of line endings |
| `crates/core/src/selection.rs` | Cursors, selections and column blocks, and how they move when the text changes |

### Editing

| File | Description |
|---|---|
| `crates/core/src/ops.rs` | Moves the cursor and edits: typing, deleting, indenting, commenting, and commands for whole lines |
| `crates/core/src/block.rs` | Column editing: copy, paste, fill and delete a rectangle of text |
| `crates/core/src/search.rs` | Finds and replaces in documents and folders, also with regular expressions |
| `crates/core/src/diff.rs` | Compares two texts line by line, and copies single lines between them |

### Lines on the screen

| File | Description |
|---|---|
| `crates/core/src/cells.rs` | Works out which screen column each character is in, including tabs and wide characters |
| `crates/core/src/wrap.rs` | Splits long lines into rows for word wrap |
| `crates/core/src/hidden.rs` | Names of characters that cannot be seen, such as "no-break space" |

### Files and stored data

| File | Description |
|---|---|
| `crates/core/src/file.rs` | Opens files, and saves them without ever leaving a damaged one behind |
| `crates/core/src/encoding.rs` | Detects text encodings, and converts to and from UTF-8 |
| `crates/core/src/store.rs` | Keeps settings, session, unsaved files, backups and recovery files |
| `crates/core/src/settings.rs` | All settings and limits with their defaults |
| `crates/core/src/stats.rs` | Counts lines, words and characters |

### Commands

| File | Description |
|---|---|
| `crates/core/src/commands.rs` | Lists every command of the app with its ID, title and default shortcuts |

### Tests

| File | Description |
|---|---|
| `crates/core/src/ops_tests.rs` | Tests of cursor movement, editing, column editing and undo |
| `crates/core/src/testing.rs` | Makes repeatable random input for the tests |
| `crates/core/tests/files.rs` | Tests opening, saving, backups and recovery with real files |

Many other files in this crate have small tests of their own at the end.

## 5. crates/syntax: syntax highlighting

Finds out what each part of a line is, such as a comment or a number. It does not
know colours; those are in `crates/app/data/palettes.toml`.

| File | Description |
|---|---|
| `crates/syntax/Cargo.toml` | Name and libraries of this crate |
| `crates/syntax/src/lib.rs` | Lists the styles, such as comment, string and keyword |
| `crates/syntax/src/languages.rs` | The list of languages, and how the language of a file is recognised |
| `crates/syntax/src/grammar.rs` | Reads a language file and prepares its rules |
| `crates/syntax/src/lexer.rs` | Uses the rules to split a line into styled parts |
| `crates/syntax/src/tests.rs` | Tests of all languages, with random input and a speed measurement |

### Language files

| File | Description |
|---|---|
| `crates/syntax/languages/README.md` | Explains how to write a language file |
| `crates/syntax/languages/c.toml` | C |
| `crates/syntax/languages/cpp.toml` | C++, based on C |
| `crates/syntax/languages/css.toml` | CSS, also for SCSS and Less files |
| `crates/syntax/languages/go.toml` | Go |
| `crates/syntax/languages/html.toml` | HTML, based on XML, with CSS and JavaScript inside; also for Vue and Svelte files |
| `crates/syntax/languages/ini.toml` | Settings files such as `.ini`, `.conf` and `.properties`, shown as "Properties" |
| `crates/syntax/languages/java.toml` | Java |
| `crates/syntax/languages/javascript.toml` | JavaScript |
| `crates/syntax/languages/json.toml` | JSON |
| `crates/syntax/languages/markdown.toml` | Markdown |
| `crates/syntax/languages/python.toml` | Python |
| `crates/syntax/languages/rust.toml` | Rust |
| `crates/syntax/languages/shell.toml` | Shell scripts |
| `crates/syntax/languages/sql.toml` | SQL, also for CQL files |
| `crates/syntax/languages/toml.toml` | TOML |
| `crates/syntax/languages/typescript.toml` | TypeScript, based on JavaScript |
| `crates/syntax/languages/xml.toml` | XML and related files such as SVG |
| `crates/syntax/languages/yaml.toml` | YAML |

## 6. crates/markup: reading Markdown and HTML

Turns a file into a simple list of paragraphs, which the app shows as the preview.

| File | Description |
|---|---|
| `crates/markup/Cargo.toml` | Name and libraries of this crate |
| `crates/markup/src/lib.rs` | Describes paragraphs, tables and looks, and turns Markdown into HTML |
| `crates/markup/src/html.rs` | Turns HTML into the list of paragraphs, without scripts, styles and forms |
| `crates/markup/src/tests.rs` | Tests with Markdown, HTML, links and harmful input |

## 7. crates/app: the user interface

Makes the finished app from the three crates above, GTK 4 and libadwaita.

### Setup and data

| File | Description |
|---|---|
| `crates/app/Cargo.toml` | Name and libraries of this crate |
| `crates/app/build.rs` | Checks `app.properties` and compiles its values into the app |
| `crates/app/data/icon.svg` | The icon of the app |
| `crates/app/data/palettes.toml` | Light and dark colours of the text area |

### Start and main window

| File | Description |
|---|---|
| `crates/app/src/main.rs` | Starts the app, makes sure only one copy runs, and shows the About window |
| `crates/app/src/identity.rs` | Name, version and ID from `app.properties`, for the rest of the code |
| `crates/app/src/window.rs` | The main window: tabs, status bar, settings, and carrying out commands |
| `crates/app/src/menu.rs` | Says which command is in which menu |
| `crates/app/src/menu_entry.rs` | Adds the app to the app menu of the desktop, or removes it |

### Open files

| File | Description |
|---|---|
| `crates/app/src/tab.rs` | One open file with its text area and everything known about it |
| `crates/app/src/files.rs` | Opens, saves, auto-saves and restores files in the background, and notices changes by other programs |
| `crates/app/src/language.rs` | Chooses the language of a file, and fills the language menu |
| `crates/app/src/split.rs` | Split view: two or three files side by side |
| `crates/app/src/compare.rs` | Compares the files in split view, and copies lines between them |
| `crates/app/src/preview.rs` | Shows Markdown and HTML files as they are meant to look |

### Text area

| File | Description |
|---|---|
| `crates/app/src/view.rs` | The text area itself: its state, scrolling and connection to the document |
| `crates/app/src/view/input.rs` | Keyboard, mouse, touchpad and input methods |
| `crates/app/src/view/draw.rs` | Draws the visible lines, selections and cursors |
| `crates/app/src/view/highlight.rs` | Finds the styles of the visible lines, also in very large files |
| `crates/app/src/view/diff.rs` | Coloured lines and arrows while comparing files |
| `crates/app/src/palette.rs` | Reads the colours from `palettes.toml` |

### Search and dialogs

| File | Description |
|---|---|
| `crates/app/src/search.rs` | The search bar, the list of results, and replacing |
| `crates/app/src/dialogs.rs` | Preferences, Keyboard Shortcuts, Go to Line and Column Insert |
| `crates/app/src/properties.rs` | The Document Properties window |
| `crates/app/src/popup.rs` | Shows dialogs in windows of their own that can be moved, and asks questions |

### Helpers

| File | Description |
|---|---|
| `crates/app/src/if_room.rs` | Hides a part of the window if there is no room for it |
| `crates/app/src/measure.rs` | Times key presses and drawing for `build_app.sh bench`; never in the finished app |

## 8. crates/riskcheck: early measurements

A small program from the start of the project. It tested whether 1 GB files can be
shown quickly with little memory. It is **not** part of the app, but
`build_app.sh measure` still uses its blank window for comparison.
[risk-check.md](risk-check.md) has the results.

| File | Description |
|---|---|
| `crates/riskcheck/Cargo.toml` | Name and libraries of this crate |
| `crates/riskcheck/src/main.rs` | Starts one of the measurements and prints the results |
| `crates/riskcheck/src/doc.rs` | A read-only document that remembers lines block by block |
| `crates/riskcheck/src/source.rs` | Reads a large file in blocks with limited memory |
| `crates/riskcheck/src/view.rs` | A bare text area that draws only what is visible |

## 9. scripts: build, test and setup

Only the first three are meant to be started by hand. `build_app.sh` calls the
others.

| File | Description |
|---|---|
| `scripts/setup-dev.sh` | Installs everything a developer needs ([guide](rusted-development.md)) |
| `scripts/build_app.sh` | Builds, tests and packs the app ([guide](rusted-build-app.md)) |
| `scripts/cleanup_unwanted.sh` | Deletes what builds and tests leave behind ([guide](rusted-cleanup.md)) |
| `scripts/launcher.sh` | Start script in every archive: checks the system, then starts the app |
| `scripts/licenses.py` | Writes the licences of all libraries inside the app into one text |
| `scripts/test-clean.sh` | Runs the UI tests on a clean Rocky Linux 10 in a container |
| `scripts/test-distros.sh` | Tries each archive on the system it is made for, in containers |
| `scripts/test-launcher.sh` | Checks what the start script says on systems that cannot run the app |
| `scripts/test-rename.sh` | Checks that the app can be given another name, and that invalid values stop the build |

## 10. Where do I find …?

| I want to change | Look in |
|---|---|
| A shortcut or the title of a command | `crates/core/src/commands.rs` |
| What a command does | `crates/app/src/window.rs`, then the file it calls |
| The menus | `crates/app/src/menu.rs` |
| A default setting or limit | `crates/core/src/settings.rs` |
| The Preferences window | `crates/app/src/dialogs.rs` |
| Colours of the text | `crates/app/data/palettes.toml` |
| Highlighting of a language | `crates/syntax/languages/` |
| How files are saved | `crates/core/src/file.rs` for writing, `crates/app/src/files.rs` for when |
| How text is drawn | `crates/app/src/view/draw.rs` |
| Name, version or author | `app.properties` |
| Which systems get an archive | `SYSTEMS` in `scripts/build_app.sh` |
