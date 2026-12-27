RUST EDITOR (rustED)
====================

A fast text editor for Linux. It starts in about 0.1 seconds, opens a 1 GB file
with about 20 MB of memory, and takes care not to lose your text.

This is the short version. The complete guide, rusted-app-details.md, explains
everything, with pictures.


START
-----

You need a 64-bit Intel or AMD computer with Rocky Linux 10, Fedora 41,
Debian 13, Ubuntu 26.04, openSUSE Leap 16, Arch Linux, or a newer version of
these.

  1. Download the archive for your system and unpack it.
  2. Keep "rusted" and "rusted.bin" in the same folder.
  3. Open a terminal there and run:

         ./rusted

     or, to open a file:

         ./rusted notes.txt

If something is missing, it tells you what to install. To add the app to your
app menu, choose Menu > Preferences > Desktop.


WHAT IT CAN DO
--------------

  * Save by itself: every 60 seconds and when you switch to another program.
    Your tabs and new documents come back at the next start, even after a crash.
  * Search and replace: in one file, all open tabs or a whole folder, also with
    regular expressions.
  * Edit in many places at once: with several cursors, or by selecting a column.
  * Number lines: Column Insert fills a column with numbers, a text or a list.
  * Split view: two or three files side by side.
  * Compare: see the differences between two or three files and copy lines
    across.
  * Preview: read Markdown and HTML files formatted. Nothing is loaded from the
    internet.
  * Colours: for 18 languages, in a light and a dark theme.
  * Hidden characters: show tabs, line ends and invisible special characters.
  * Encodings and line endings: 19 encodings, and Linux or Windows line endings.


THE MOST USEFUL KEYS
--------------------

  F10                      Main menu with all commands
  Ctrl+?                   See and change all shortcuts
  Ctrl+O / Ctrl+S          Open / save
  Ctrl+W / Ctrl+Shift+T    Close a tab / bring it back
  Ctrl+Z / Ctrl+Y          Undo / redo
  Ctrl+F / Ctrl+H          Find / replace
  Ctrl+Shift+F             Find in a folder
  Ctrl+G                   Go to a line
  Ctrl+D / Ctrl+Shift+K    Duplicate / delete lines
  Ctrl+/                   Comment on or off
  Ctrl+Shift+D             Select the next same word as well
  Alt+Shift+arrow keys     Select a column
  Alt+C                    Column Insert
  Ctrl+\                   Split view
  F7                       Compare files
  F5                       Preview
  F6                       Hidden characters
  Alt+Z                    Word wrap
  Ctrl+,                   Preferences


GOOD TO KNOW
------------

  * Auto-save writes to your real files. A backup from before the first
    auto-save is kept for 7 days. To save only by hand, turn auto-save off in
    Preferences > Saving.
  * Files over 100 MB are not auto-saved. Press Ctrl+S for them.
  * If another program changes a file you are editing, nothing is overwritten.
    The app asks which version to keep.
  * Limits: 10 MB for each file to compare, 2 MB for the preview.


YOUR DATA
---------

  Settings:
      ~/.config/com.oramad.rustED

  Unsaved documents and backups:
      ~/.local/share/com.oramad.rustED

To remove the app, turn off its app menu entry if you added one, then delete its
files. Delete these two folders only if you no longer need your unsaved
documents and backups.
