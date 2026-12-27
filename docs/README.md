<p align="center"><img src="images/icon.svg" alt="Rust Editor icon" width="112"></p>

# Rust Editor: the complete guide

**Everything rustED can do, and how to do it.** For version 1.0.0.

Rust Editor is a fast text editor for Linux. It starts in a blink, opens files of
several gigabytes, and takes great care never to lose your text.

![The main window with three open files](images/main-window.png)

> 🚀 **In a hurry?** Start it with `./rusted`, open a file with <kbd>Ctrl</kbd>+<kbd>O</kbd>
> and type. Your changes are saved by themselves. Every command is in the menu
> <kbd>F10</kbd>, and every shortcut in the list <kbd>Ctrl</kbd>+<kbd>?</kbd>.

## What it can do

| | Feature | In short | Try it |
|:-:|---|---|---|
| 🛟 | [Safe saving](#4-saving-and-safety) | Saves by itself, keeps backups, survives a crash | just type |
| 🔎 | [Search and replace](#6-search-and-replace) | In one file, all tabs or a whole folder | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| 🖱️ | [Many cursors](#7-many-cursors) | Type in several places at once | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>D</kbd> |
| 📐 | [Column editing](#8-column-editing) | Select a rectangle, fill it with numbers | <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>↓</kbd> |
| 🪟 | [Split view](#9-split-view) | Two or three files side by side | <kbd>Ctrl</kbd>+<kbd>\\</kbd> |
| ⚖️ | [Compare files](#10-compare-files) | See differences and copy lines across | <kbd>F7</kbd> |
| 📖 | [Preview](#11-preview-markdown-and-html) | Read Markdown and HTML nicely formatted | <kbd>F5</kbd> |
| 🎨 | [Syntax colours](#12-languages-and-colours) | 18 languages, light and dark | automatic |
| 👻 | [Hidden characters](#13-show-what-is-hidden) | Find odd spaces and invisible signs | <kbd>F6</kbd> |
| 🐘 | [Huge files](#15-very-large-files) | A 1 GB file needs about 20 MB of memory | just open it |
| ⌨️ | [Your own shortcuts](#17-change-the-shortcuts) | Change the keys of any command | <kbd>Ctrl</kbd>+<kbd>?</kbd> |

## Contents

**Start:**
[1. Install and start](#1-install-and-start) ·
[2. The window](#2-the-window) ·
[3. Files and tabs](#3-files-and-tabs) ·
[4. Saving and safety](#4-saving-and-safety)

**Work with text:**
[5. Editing](#5-editing) ·
[6. Search and replace](#6-search-and-replace) ·
[7. Many cursors](#7-many-cursors) ·
[8. Column editing](#8-column-editing)

**Work with files:**
[9. Split view](#9-split-view) ·
[10. Compare files](#10-compare-files) ·
[11. Preview Markdown and HTML](#11-preview-markdown-and-html) ·
[12. Languages and colours](#12-languages-and-colours) ·
[13. Show what is hidden](#13-show-what-is-hidden) ·
[14. Encodings, line endings, properties](#14-encodings-line-endings-properties) ·
[15. Very large files](#15-very-large-files)

**Make it yours:**
[16. Preferences](#16-preferences) ·
[17. Change the shortcuts](#17-change-the-shortcuts)

**Look it up:**
[18. All keyboard shortcuts](#18-all-keyboard-shortcuts) ·
[19. All mouse actions](#19-all-mouse-actions) ·
[20. Recipes](#20-recipes) ·
[21. Where your data is](#21-where-your-data-is) ·
[22. Questions and problems](#22-questions-and-problems) ·
[23. Limits](#23-limits)

---

## 1. Install and start

There is nothing to install. You need a 64-bit Intel or AMD computer with one of these
systems, or a newer version of it:

> Rocky Linux 10 (also AlmaLinux and RHEL) · Fedora 41 · Debian 13 · Ubuntu 26.04 ·
> openSUSE Leap 16 · Arch Linux

1. Download the archive that is named after your system.
2. Unpack it. Keep `rusted` and `rusted.bin` together in one folder.
3. Open a terminal in that folder and run:

   ```bash
   ./rusted
   ```

If your system lacks something, the app tells you what to install.

**Put it in the app menu:** choose *Menu > Preferences > Desktop > Show in the App Menu*.
It is then also offered when you open a text file with *Open With*.

### Start it with files

```bash
./rusted notes.txt todo.md     # open these files
./rusted new-file.txt          # a name that does not exist yet: created when saved
./rusted --version             # show the version
```

If the app is already running, the files open as tabs in its window.

At the start, the About window shows for three seconds. Any key or click closes it, and
you can turn it off in the [preferences](#16-preferences).

## 2. The window

| Where | What you find there |
|---|---|
| **Top left** | Buttons to open a file and to add a new tab |
| **Top middle** | Name and folder of the file |
| **Top right** | 👁️ preview (only for Markdown and HTML) and ☰ main menu |
| **Below that** | One tab for each file. A dot `•` means: not saved yet |
| **Bottom left** | Line and column (click to go to a line), what is selected, number of lines |
| **Bottom right** | Language, encoding, line endings and typing mode. Click one to change it |

Everything is in the main menu, <kbd>F10</kbd>, with its shortcut beside it:

![The main menu](images/main-menu.png)

A click with the right mouse button on the text shows the most common commands.

## 3. Files and tabs

| To do this | Press |
|---|---|
| New document | <kbd>Ctrl</kbd>+<kbd>N</kbd> |
| Open one or more files | <kbd>Ctrl</kbd>+<kbd>O</kbd>, or drop them on the window |
| Open one of the last 15 files | *Menu > File > Open Recent* |
| Next or previous tab | <kbd>Ctrl</kbd>+<kbd>Tab</kbd>, <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Close the tab | <kbd>Ctrl</kbd>+<kbd>W</kbd> |
| Bring back a closed tab | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>T</kbd> |
| Quit | <kbd>Ctrl</kbd>+<kbd>Q</kbd> |

- **Drag tabs** to change their order.
- **A file has only one tab.** Opening it again shows the tab it already has.
- **Quitting asks nothing.** At the next start your files come back, with the cursor where
  it was. So do new documents that you never gave a name.
- **Closing a tab does ask** if something in it is not saved.

## 4. Saving and safety

You rarely need to think about saving:

| | When | What happens |
|:-:|---|---|
| ⏱️ | Every 60 seconds | All changed files are saved |
| 👋 | You switch to another program | All changed files are saved |
| 📄 | You type in a new document | It is stored in the app's own folder after a second |
| 🗄️ | Before the first auto-save of a file | A backup of the old version is made |
| 💥 | The app or computer crashes | The text comes back at the next start, except what you typed after the last save |

| To save yourself | Press |
|---|---|
| Save | <kbd>Ctrl</kbd>+<kbd>S</kbd> |
| Save under another name | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd> |
| Save all | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>S</kbd> |
| Drop your changes and read the file again | *Menu > File > Reload from Disk* |

> ⚠️ **Good to know:** auto-save writes to your real files. If you prefer to decide
> yourself, turn it off in *Preferences > Saving*. You can also leave out single folders or
> files there, such as `/etc/, *.conf`. Their changes are then kept in a private recovery
> file until you save.

### Get an old version back

*Preferences > Saving > Show Backups Folder* opens the folder with the backups. They are
kept for 7 days and take up at most 500 MB; you can change both.

### When another program changes your file

If you have not changed the file, the app simply loads the new version and tells you.
If you have, nothing is overwritten. You choose:

![The app asks which version to keep](images/changed-elsewhere.png)

| Choice | Result |
|---|---|
| **Keep Mine** | Your version is saved. The other one goes to the backups folder |
| **Save Mine As…** | Your version gets a new name. Both stay |
| **Use Version on Disk** | The other version is loaded. Your changes are dropped |
| **Decide Later** | Nothing happens yet. Auto-save stays off for this file |

## 5. Editing

### Move and select

| Keys | Moves the cursor |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | By one word |
| <kbd>Home</kbd> | To the first letter of the line; again: to the very start |
| <kbd>End</kbd> | To the end of the line |
| <kbd>Ctrl</kbd>+<kbd>Home</kbd> <kbd>End</kbd> | To the start or end of the document |
| <kbd>Page Up</kbd> <kbd>Page Down</kbd> | By one page |
| <kbd>Ctrl</kbd>+<kbd>↑</kbd> <kbd>↓</kbd> | Not at all: only the view scrolls |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | To a line: `120`, or line and column: `120:15` |
| <kbd>Ctrl</kbd>+<kbd>B</kbd> | To the matching bracket |

Hold <kbd>Shift</kbd> with the arrow, <kbd>Home</kbd>, <kbd>End</kbd> or page keys to
select. <kbd>Ctrl</kbd>+<kbd>A</kbd> selects everything.

### Type and delete

| Keys | What happens |
|---|---|
| <kbd>Enter</kbd> | New line with the same indentation, and one step more after an open bracket |
| <kbd>Tab</kbd> | Inserts a tab or spaces. With several lines selected: indents them |
| <kbd>Shift</kbd>+<kbd>Tab</kbd> | Removes one step of indentation |
| <kbd>Ctrl</kbd>+<kbd>Backspace</kbd> / <kbd>Delete</kbd> | Deletes a word to the left / right |
| <kbd>Insert</kbd> | Switches between inserting (`INS`) and overwriting (`OVR`) |
| <kbd>Ctrl</kbd>+<kbd>Z</kbd> / <kbd>Ctrl</kbd>+<kbd>Y</kbd> | Undo / redo, thousands of steps |

> 💡 **Tip:** <kbd>Ctrl</kbd>+<kbd>C</kbd> and <kbd>Ctrl</kbd>+<kbd>X</kbd> without a
> selection copy or cut the whole line.

### Work with whole lines

No need to select a line first: these commands act on the line with the cursor, or on all
selected lines.

| Command | Keys | Example |
|---|---|---|
| Duplicate | <kbd>Ctrl</kbd>+<kbd>D</kbd> | |
| Delete | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>K</kbd> | |
| Move up or down | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>↑</kbd> <kbd>↓</kbd> | |
| Join with the next line | <kbd>Ctrl</kbd>+<kbd>J</kbd> | `one` + `two` → `one two` |
| Indent, outdent | <kbd>Ctrl</kbd>+<kbd>]</kbd>, <kbd>Ctrl</kbd>+<kbd>[</kbd> | |
| Comment on or off | <kbd>Ctrl</kbd>+<kbd>/</kbd> | `x = 1` → `# x = 1` in Python |

The next three are in *Menu > Edit > Lines*. They have no shortcut, but you can
[give them one](#17-change-the-shortcuts). **The first two change the whole document if
nothing is selected; the third always does.**

| Command | What it does |
|---|---|
| **Sort Lines** | Sorts by character: capitals come before small letters, and `10` before `9` |
| **Remove Duplicate Lines** | Sorts and keeps one of each. `Apple` and `apple` count as the same |
| **Trim Trailing Spaces and Tabs** | Removes spaces and tabs at the ends of lines |

### Change upper and lower case

| Command | Keys | `hello world` becomes |
|---|---|---|
| Uppercase | <kbd>Ctrl</kbd>+<kbd>U</kbd> | `HELLO WORLD` |
| Lowercase | <kbd>Ctrl</kbd>+<kbd>L</kbd> | `hello world` |
| Proper Case | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>U</kbd> | `Hello World` |

Without a selection, they change the word at the cursor.

## 6. Search and replace

Press <kbd>Ctrl</kbd>+<kbd>F</kbd> to find, or <kbd>Ctrl</kbd>+<kbd>H</kbd> to replace.
Matches light up while you type, and the bar shows which one you are at:

![Find and replace](images/find-replace.png)

| In the search bar | What it does |
|---|---|
| <kbd>Enter</kbd> / <kbd>Shift</kbd>+<kbd>Enter</kbd> | Next / previous match |
| **Aa** | Capital and small letters must match |
| **W** | Whole words only |
| **.\*** | [Regular expression](#regular-expressions) |
| **List All** | Lists all matches; click one to go there |
| **This Document** | Choose where to search: this document, open tabs or a folder |
| **Replace** | Replaces this match and goes to the next |
| **Replace All** | Replaces all. One <kbd>Ctrl</kbd>+<kbd>Z</kbd> in a document takes it back |
| <kbd>Esc</kbd> | Closes the bar |

With the bar closed, <kbd>F3</kbd> and <kbd>Shift</kbd>+<kbd>F3</kbd> still go to the next
and previous match.

> 💡 **Tip:** select a word before you press <kbd>Ctrl</kbd>+<kbd>F</kbd>. It is filled in
> for you.

### Search a whole folder

Press <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F</kbd>, type the text and press
<kbd>Enter</kbd>:

![Search in all TOML files of a folder](images/find-in-files.png)

- The button on the left chooses the **folder**. Subfolders are included.
- The field beside it limits the **files**, for example `*.txt, *.md`.
- Tick **Hidden Files** to include names that start with a dot.
- Binary files and links to other places are skipped.
- Unsaved changes in open tabs are searched, too.

**Replace All** in a folder first lists what it would change, then asks. The old version of
every file goes to the [backups folder](#get-an-old-version-back).

### Regular expressions

Turn on **.\*** to search for patterns instead of fixed text:

| Pattern | Finds |
|---|---|
| `\d+` | A number |
| `^#` | A `#` at the start of a line |
| `;$` | A `;` at the end of a line |
| `colou?r` | `color` and `colour` |
| `cat\|dog` | `cat` or `dog` |
| `"[^"]*"` | Text in quotation marks |

In *Replace with*, `$1` is what the first pair of round brackets found, `\n` is a new line
and `\t` a tab. Write `${1}` if a letter or digit follows, and `$$` for a dollar sign.

| Find | Replace with | Before | After |
|---|---|---|---|
| `(\w+), (\w+)` | `$2 $1` | `Smith, Anna` | `Anna Smith` |

*For experts:* look-around and back-references such as `(?=…)` and `\1` are not supported.

## 7. Many cursors

With several cursors you type, delete and paste in several places at once.

![Four words are selected together](images/many-cursors.png)

| To do this | Press |
|---|---|
| Select the word, then the next same one | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>D</kbd>, again and again |
| Add a cursor anywhere | <kbd>Ctrl</kbd>+click |
| Add a cursor in the line above or below | <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>Page Up</kbd> / <kbd>Page Down</kbd> |
| Back to one cursor | <kbd>Esc</kbd> |

**Example: rename something.** Put the cursor on the word, press
<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>D</kbd> until all are selected, and type the new
name.

> 💡 **Tip:** if you copy as many lines as you have cursors, each cursor gets its own line.

## 8. Column editing

Select a rectangle and edit all its lines together. This is ideal for lists and tables.

| To do this | Press |
|---|---|
| Select a column with the keyboard | <kbd>Alt</kbd>+<kbd>Shift</kbd>+arrow keys |
| Select a column with the mouse | <kbd>Alt</kbd>+drag |
| Fill it with numbers or text | <kbd>Alt</kbd>+<kbd>C</kbd> |
| End the column selection | <kbd>Esc</kbd> |

While a column is selected, you can type, delete, cut, copy and paste as usual. A copied
column is also pasted as a column.

### Fill a column with numbers

| 1. Select the column | 2. Press <kbd>Alt</kbd>+<kbd>C</kbd>, then *Insert* |
|---|---|
| ![A column is selected in front of the names](images/column-selection.png) | ![Every name has a number](images/column-result.png) |

The window *Column Insert* offers more than counting:

![The window Column Insert](images/column-insert.png)

| Fill with | Options | Result, line by line |
|---|---|---|
| **Numbers** | Start 1, Step 1 | `1`, `2`, `3` |
| | Start 10, Step 10 | `10`, `20`, `30` |
| | Minimum Digits 3 | `001`, `002`, `003` |
| | Lines per Number 2 | `1`, `1`, `2`, `2` |
| | Format Hexadecimal, Start 9 | `9`, `a`, `b` |
| **Same Text** | Text `- ` | `- ` in every line |
| **List of Strings** | `red`, `green` | `red`, `green`, `red`, … |

Without a column selection, it starts at the cursor and fills to the end of the file, or as
many lines as you enter.

## 9. Split view

Press <kbd>Ctrl</kbd>+<kbd>\\</kbd> to see two or three open files side by side, and
again to go back.

![A Markdown file and a Python file side by side](images/split-view.png)

- The column **in use** has a bold name and a coloured line. All commands act on it.
- **Click** into a column to use it.
- **More than three files open?** Choose another tab, and it appears in the column in use.
- **Drag** the line between two columns to change their widths.

## 10. Compare files

Open two or three files and press <kbd>F7</kbd>. All columns scroll together.

![Two versions of a settings file are compared](images/compare-two.png)

| Mark | Meaning |
|---|---|
| 🟧 Amber line, `~` | The line is different. The part that differs is brighter |
| 🟩 Green line, `+` | Only this file has the line |
| 🟥 Red line between two lines | The other file has something here that this one lacks |

| To do this | Press | Or click |
|---|---|---|
| Next / previous difference | <kbd>Alt</kbd>+<kbd>↓</kbd> / <kbd>↑</kbd> | |
| Copy the line to the file on the right / left | <kbd>Alt</kbd>+<kbd>→</kbd> / <kbd>←</kbd> | `→` / `←` in the line |
| Delete a line that only this file has | | `×` in the line |
| End comparing | <kbd>F7</kbd> | |

You can keep typing while you compare; the marks follow. The bar at the bottom counts the
differences.

**With three files**, each is compared with the one next to it. So put the file that
matters most in the middle:

![Three versions of a settings file are compared](images/compare-three.png)

Differences in line endings alone are not marked, but the bar at the bottom mentions them.

## 11. Preview Markdown and HTML

Press <kbd>F5</kbd>, or click 👁️ at the top, to read a Markdown or HTML file nicely
formatted. <kbd>F5</kbd> or <kbd>Esc</kbd> takes you back to the text.

![Preview of a Markdown file](images/preview.png)

- It shows headings, lists, check boxes, tables, quotes, links, pictures and coloured code.
- **Links** open only when you click them: web pages in your browser, local files in a tab.
  Point at a link to see where it leads.
- **Your privacy is safe.** Nothing is loaded from the internet, so pictures from the web
  are not shown. Scripts are never run.

This guide is a Markdown file. Open it in Rust Editor and press <kbd>F5</kbd>!

## 12. Languages and colours

The language is found from the file name, or from the first line of a script. To choose
another one, click its name at the bottom.

| Language | Files |
|---|---|
| C | `.c` |
| C++ | `.cpp` `.cc` `.cxx` `.c++` `.h` `.hpp` `.hh` `.hxx` `.ipp` `.inl` `.ino` `.cu` |
| CSS | `.css` `.scss` `.less` |
| Go | `.go` |
| HTML | `.html` `.htm` `.vue` `.svelte` |
| Java | `.java` |
| JavaScript | `.js` `.mjs` `.cjs` `.jsx` |
| JSON | `.json` `.jsonc` `.json5` `.geojson` `.webmanifest` `.ipynb` `.jsonl` `.ndjson` |
| Markdown | `.md` `.markdown` `.mkd` `.mdx` |
| Properties | `.ini` `.conf` `.cfg` `.cnf` `.properties` `.desktop` `.service` `.socket` `.timer` `.mount` `.repo` `.env` |
| Python | `.py` `.pyw` `.pyi` |
| Rust | `.rs` |
| Shell | `.sh` `.bash` `.zsh` `.ksh` `.bats` `.ebuild` |
| SQL | `.sql` `.ddl` `.dml` `.psql` `.pgsql` `.cql` |
| TOML | `.toml` |
| TypeScript | `.ts` `.tsx` `.mts` `.cts` |
| XML | `.xml` `.xsd` `.xsl` `.xslt` `.svg` `.rss` `.atom` `.plist` `.ui` `.glade` `.gresource` `.csproj` `.vcxproj` `.props` `.targets` `.pom` `.kml` `.gpx` `.wsdl` `.xhtml` |
| YAML | `.yaml` `.yml` |

Some common names without an ending are known as well, such as `.bashrc`, `.gitconfig`,
`fstab` and `Cargo.lock`.

**Light or dark?** *Menu > View > Theme* offers both, or follows your desktop. High
contrast is taken over from the desktop, too.

![The light theme](images/light-theme.png)

**Text too small?** <kbd>Ctrl</kbd>+<kbd>+</kbd> and <kbd>Ctrl</kbd>+<kbd>-</kbd>, or
<kbd>Ctrl</kbd> with the mouse wheel, change the size. <kbd>Ctrl</kbd>+<kbd>0</kbd> sets it
back.

**Lines too long?** <kbd>Alt</kbd>+<kbd>Z</kbd> wraps them at the edge of the window. The
file itself does not change.

## 13. Show what is hidden

Copied text often contains characters that you cannot see but that cause trouble. Press
<kbd>F6</kbd>:

![Spaces, tabs, line ends and special characters are marked](images/hidden-characters.png)

| Mark | Meaning |
|---|---|
| `·` | Space |
| `→` | Tab |
| `↵` | End of a line, Linux style |
| `␍↵` | End of a line, Windows style |
| Highlighted code | A special character, such as a no-break space or a zero width space |

Put the cursor in front of a highlighted character, and the bar at the bottom tells you
its name.

## 14. Encodings, line endings, properties

**Encoding.** If letters such as `é` look wrong, the file is stored in another encoding.
Click `UTF-8` at the bottom:

| Choice | Use it when |
|---|---|
| **Reopen with Encoding** | The text looks wrong. The file is read again and not changed |
| **Convert to Encoding** | The text looks right, but should be stored in another way |

There are 19 to choose from: UTF-8 and UTF-16, and common ones for Western, Central
European, Cyrillic, Greek, Turkish, Japanese, Chinese, Korean and Thai text. If an encoding
lacks one of your characters, the app says so instead of saving a wrong one.

**Line endings.** Click `LF` at the bottom to switch between Unix (LF) and Windows (CR LF).
Files keep the kind they have, so nothing changes unless you want it to.

**Properties.** <kbd>Alt</kbd>+<kbd>Enter</kbd> shows all about a file: lines, words and
characters, type, size, dates, permissions and owner. *Copy All* puts it on the clipboard.

## 15. Very large files

Open them like any other file. The first lines show at once, and the bar at the bottom
counts up to 100 % while the rest is read. Then you can edit and search as usual.

| | |
|---|---|
| 1 GB text file: window appears after | about 0.1 seconds |
| Memory it needs | about 20 MB |

- Files over 64 MB stay on the disk and are read in pieces. That is what saves memory.
- Files over 100 MB are not auto-saved, because writing them takes long. Changes are kept
  in a recovery file; press <kbd>Ctrl</kbd>+<kbd>S</kbd> to save them for real.

You can change both sizes in the preferences. For all measurements, see the
[test and performance results](rusted-performance-tests.md).

## 16. Preferences

Press <kbd>Ctrl</kbd>+<kbd>,</kbd>. Changes take effect at once.

![Preferences, page General](images/preferences-general.png)

| General | At first | What it does |
|---|---|---|
| Theme | Dark | Follow System, Light or Dark |
| Font | Red Hat Mono 14 | Choose a fixed-width font, so that columns line up |
| Line Numbers | on | |
| Highlight Current Line | on | |
| Tab Width | 4 | 1 to 16 |
| Insert Spaces Instead of Tabs | on | What the <kbd>Tab</kbd> key inserts |
| Word Wrap | off | The same as <kbd>Alt</kbd>+<kbd>Z</kbd> |
| Reopen Files at Start | on | If off, only unsaved work comes back |
| Show About Window at Start | on | |
| Show in the App Menu | off | Only for your user. Turn it off before you delete the app |

![Preferences, page Saving](images/preferences-saving.png)

| Saving | At first | What it does |
|---|---|---|
| Save at Regular Intervals | on | |
| Interval | 60 seconds | 5 seconds to 1 hour |
| Save When the App Loses Focus | on | Saves when you switch to another program |
| Largest File to Auto-Save | 100 MB | Larger ones use a recovery file |
| Never Auto-Save | empty | Folders or patterns with commas, such as `/etc/, *.conf` |
| Keep For | 7 days | How long backups are kept |
| Total Size | 500 MB | How much space backups may use |
| Load Into Memory Up To | 64 MB | Larger files are read in pieces |

## 17. Change the shortcuts

1. Press <kbd>Ctrl</kbd>+<kbd>?</kbd>. The magnifier at the top searches the list.
2. Click a command.
3. Press the new keys. <kbd>Backspace</kbd> removes the shortcut, and *Use Default* brings
   the original back.

![The list of keyboard shortcuts](images/keyboard-shortcuts.png)

If another command already uses the keys, the app tells you which one.

## 18. All keyboard shortcuts

These are the settings the app comes with. "–" means that a command has no shortcut, but
you can give it one.

### File

| Command | Keys |
|---|---|
| New | <kbd>Ctrl</kbd>+<kbd>N</kbd> |
| Open… | <kbd>Ctrl</kbd>+<kbd>O</kbd> |
| Save | <kbd>Ctrl</kbd>+<kbd>S</kbd> |
| Save As… | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd> |
| Save All | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>S</kbd> |
| Reload from Disk | – |
| Document Properties | <kbd>Alt</kbd>+<kbd>Enter</kbd> |
| Close Tab | <kbd>Ctrl</kbd>+<kbd>W</kbd> |
| Reopen Closed Tab | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>T</kbd> |
| Quit | <kbd>Ctrl</kbd>+<kbd>Q</kbd> |

### Edit

| Command | Keys |
|---|---|
| Undo | <kbd>Ctrl</kbd>+<kbd>Z</kbd> |
| Redo | <kbd>Ctrl</kbd>+<kbd>Y</kbd> or <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Z</kbd> |
| Cut | <kbd>Ctrl</kbd>+<kbd>X</kbd> or <kbd>Shift</kbd>+<kbd>Delete</kbd> |
| Copy | <kbd>Ctrl</kbd>+<kbd>C</kbd> or <kbd>Ctrl</kbd>+<kbd>Insert</kbd> |
| Paste | <kbd>Ctrl</kbd>+<kbd>V</kbd> or <kbd>Shift</kbd>+<kbd>Insert</kbd> |
| Select All | <kbd>Ctrl</kbd>+<kbd>A</kbd> |
| Duplicate Lines | <kbd>Ctrl</kbd>+<kbd>D</kbd> |
| Delete Lines | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>K</kbd> |
| Move Lines Up | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>↑</kbd> |
| Move Lines Down | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>↓</kbd> |
| Join Lines | <kbd>Ctrl</kbd>+<kbd>J</kbd> |
| Sort Lines | – |
| Remove Duplicate Lines | – |
| Indent | <kbd>Ctrl</kbd>+<kbd>]</kbd> |
| Outdent | <kbd>Ctrl</kbd>+<kbd>[</kbd> |
| Toggle Comment | <kbd>Ctrl</kbd>+<kbd>/</kbd> |
| Uppercase | <kbd>Ctrl</kbd>+<kbd>U</kbd> |
| Lowercase | <kbd>Ctrl</kbd>+<kbd>L</kbd> |
| Proper Case | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>U</kbd> |
| Trim Trailing Spaces and Tabs | – |
| Column Insert… | <kbd>Alt</kbd>+<kbd>C</kbd> |
| Add Cursor Above | <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>Page Up</kbd> |
| Add Cursor Below | <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>Page Down</kbd> |
| Select Next Occurrence | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>D</kbd> |
| Copy Line to Left File | <kbd>Alt</kbd>+<kbd>←</kbd> |
| Copy Line to Right File | <kbd>Alt</kbd>+<kbd>→</kbd> |
| Overwrite Mode | <kbd>Insert</kbd> |
| Go to Matching Bracket | <kbd>Ctrl</kbd>+<kbd>B</kbd> |

### Search

| Command | Keys |
|---|---|
| Find… | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Replace… | <kbd>Ctrl</kbd>+<kbd>H</kbd> |
| Find Next | <kbd>F3</kbd> |
| Find Previous | <kbd>Shift</kbd>+<kbd>F3</kbd> |
| Find in Files… | <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F</kbd> |
| Next Difference | <kbd>Alt</kbd>+<kbd>↓</kbd> |
| Previous Difference | <kbd>Alt</kbd>+<kbd>↑</kbd> |
| Go to Line… | <kbd>Ctrl</kbd>+<kbd>G</kbd> |

### View

| Command | Keys |
|---|---|
| Rendered Preview | <kbd>F5</kbd> |
| Split View | <kbd>Ctrl</kbd>+<kbd>\\</kbd> |
| Compare Files | <kbd>F7</kbd> |
| Word Wrap | <kbd>Alt</kbd>+<kbd>Z</kbd> |
| Line Numbers | – |
| Show Non-printable Characters | <kbd>F6</kbd> |
| Zoom In | <kbd>Ctrl</kbd>+<kbd>+</kbd> or <kbd>Ctrl</kbd>+<kbd>=</kbd> |
| Zoom Out | <kbd>Ctrl</kbd>+<kbd>-</kbd> |
| Reset Zoom | <kbd>Ctrl</kbd>+<kbd>0</kbd> |
| Next Tab | <kbd>Ctrl</kbd>+<kbd>Page Down</kbd> or <kbd>Ctrl</kbd>+<kbd>Tab</kbd> |
| Previous Tab | <kbd>Ctrl</kbd>+<kbd>Page Up</kbd> or <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Full Screen | <kbd>F11</kbd> |
| Main Menu | <kbd>F10</kbd> |
| Preferences | <kbd>Ctrl</kbd>+<kbd>,</kbd> |
| Keyboard Shortcuts | <kbd>Ctrl</kbd>+<kbd>?</kbd> |
| About | <kbd>F1</kbd> |

### In the text

| Keys | Action |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> / <kbd>→</kbd> | Word by word |
| <kbd>Home</kbd> / <kbd>End</kbd> | Start / end of the line |
| <kbd>Ctrl</kbd>+<kbd>Home</kbd> / <kbd>End</kbd> | Start / end of the document |
| <kbd>Ctrl</kbd>+<kbd>↑</kbd> / <kbd>↓</kbd> | Scroll without moving the cursor |
| <kbd>Shift</kbd>+any of these except scrolling | Select |
| <kbd>Alt</kbd>+<kbd>Shift</kbd>+arrow keys | Select a column |
| <kbd>Tab</kbd> / <kbd>Shift</kbd>+<kbd>Tab</kbd> | Indent / outdent selected lines |
| <kbd>Ctrl</kbd>+<kbd>Backspace</kbd> / <kbd>Delete</kbd> | Delete a word to the left / right |
| <kbd>Esc</kbd> | Back to one cursor without a selection |

### In the preview

| Keys | Action |
|---|---|
| <kbd>↑</kbd> / <kbd>↓</kbd> | Scroll a little |
| <kbd>Page Up</kbd> / <kbd>Page Down</kbd> or <kbd>Space</kbd> | Scroll a page |
| <kbd>Home</kbd> / <kbd>End</kbd> | Start / end |
| <kbd>Esc</kbd> | Back to the text |

## 19. All mouse actions

| Action | Result |
|---|---|
| Double-click, then drag | Select a word, then word by word |
| Triple-click, or click a line number | Select a line. Drag to select more |
| <kbd>Shift</kbd>+click | Select up to there |
| <kbd>Ctrl</kbd>+click | Add a cursor |
| <kbd>Alt</kbd>+drag | Select a column |
| Middle click | Paste the text that was selected last |
| Right click | Menu with the most common commands |
| Wheel | Scroll |
| <kbd>Shift</kbd>+wheel | Scroll sideways |
| <kbd>Ctrl</kbd>+wheel | Zoom |
| Drop files on the window | Open them |

## 20. Recipes

**Number a list.** Put the cursor at the start of the first line, press
<kbd>Alt</kbd>+<kbd>C</kbd>, choose the start and step, and click *Insert*.

**Turn lines into a bullet list.** Go to the start of the first line, hold
<kbd>Alt</kbd>+<kbd>Shift</kbd> and press <kbd>↓</kbd> to the last line. Type `- `.

**Add a `;` to several lines.** Press
<kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>Page Down</kbd> once for each further line, then
<kbd>End</kbd>, then type `;`.

**Remove empty lines.** <kbd>Ctrl</kbd>+<kbd>H</kbd>, turn on **.\***, find `^\n`, leave
*Replace with* empty and click *Replace All*.

**Clean up a list of addresses.** Choose *Menu > Edit > Lines > Trim Trailing Spaces and
Tabs*, then *Remove Duplicate Lines*.

**Change a word in a whole project.** <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F</kbd>, turn on
**W**, enter both words, limit the files if needed and click *Replace All*. Check the list,
then confirm.

**Take over changes from another version of a file.** Open both, press <kbd>F7</kbd>, then
<kbd>Alt</kbd>+<kbd>↓</kbd> to go to the next difference and
<kbd>Alt</kbd>+<kbd>→</kbd> or <kbd>←</kbd> to copy the line across.

**Find out why two equal-looking words differ.** Press <kbd>F6</kbd> and look for
highlighted characters.

**Turn a Windows file into a Linux file.** Click `CRLF` at the bottom and choose *Unix (LF)*.

## 21. Where your data is

| What | Where |
|---|---|
| Settings | `~/.config/com.oramad.rustED/settings.toml` |
| Documents without a name | `~/.local/share/com.oramad.rustED/unsaved/` |
| Backups | `~/.local/share/com.oramad.rustED/backups/` |
| Recovery files | `~/.local/share/com.oramad.rustED/recovery/` |
| Open tabs and recent files | `~/.local/share/com.oramad.rustED/session.toml` |

**Remove the app:** turn off *Show in the App Menu*, quit, and delete the folder you
unpacked. To remove your settings as well, delete the two `com.oramad.rustED` folders.

> ⚠️ **Before you delete them:** `unsaved` and `recovery` hold text that may exist nowhere
> else.

## 22. Questions and problems

| Question | Answer |
|---|---|
| **The app does not start** | Run `./rusted` in a terminal. It explains what is missing |
| **My file was saved, but I did not want that** | The version from before is in the [backups folder](#get-an-old-version-back). Turn auto-save off in *Preferences > Saving* |
| **Typing replaces the text after the cursor** | Overwrite mode is on. Press <kbd>Insert</kbd> |
| **I cannot change or save a file** | It is still being read (see the bar at the bottom), or a line above the text tells you why: it does not fit its encoding, or you lack the permission |
| **Letters look wrong** | [Reopen with another encoding](#14-encodings-line-endings-properties) |
| **My file has no colours** | Click *Plain Text* at the bottom and choose a language |
| **<kbd>F5</kbd> does nothing useful** | The preview is only for Markdown and HTML, and not while comparing |
| **<kbd>Ctrl</kbd>+<kbd>/</kbd> does not comment** | CSS, HTML, Markdown, XML and plain text have no comments for single lines |
| **<kbd>Alt</kbd>+drag moves the window** | Your desktop uses it. Take <kbd>Alt</kbd>+<kbd>Shift</kbd>+arrow keys instead |
| **Columns do not line up** | Choose a fixed-width font in the preferences |

## 23. Limits

| What | Limit |
|---|---|
| Files side by side | 3 |
| Comparing | 10 MB for each file |
| Preview | 2 MB for each file, 300 rows for each table, 50 MB for each picture |
| List of matches | 5,000 in a document; in a folder 1,000 for each file and 20,000 in total |
| Sorting | 256 MB of text |
| Files over a network | Only if they appear as a folder on your computer |

---

![The About window](images/about.png)

**More to read:**
[test and performance results](rusted-performance-tests.md) ·
[building the app](rusted-build-app.md) ·
[working on the app](rusted-development.md) ·
[how the code is organised](rusted-app-structure.md)
