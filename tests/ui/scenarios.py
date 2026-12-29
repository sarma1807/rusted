"""Drives the real app with keyboard and mouse. Run with tests/ui/run.sh."""
import json
import os, subprocess, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import session

APP = os.environ.get("UI_APP") or os.path.join(session.ROOT, "target/debug/editor-app")
SHOTS = os.path.join(session.ROOT, "target", "shots")


class Test(session.Session):
    def __init__(self):
        super().__init__()
        ids = [l.split("=", 1)[1].strip() for l in open(session.ROOT + "/app.properties")
               if l.startswith("APP_ID=")]
        self.data = f"{self.home}/data/{ids[0]}"
        self.config = f"{self.home}/config/{ids[0]}"
        self.files = self.home + "/files"
        os.makedirs(self.files)
        os.makedirs(SHOTS, exist_ok=True)
        self.settings("")

    def start(self, *args):
        self.launch(APP, *args)

    def file(self, name, content):
        path = f"{self.files}/{name}"
        with open(path, "wb") as f:
            f.write(content if isinstance(content, bytes) else content.encode())
        return path

    def settings(self, text):
        """Without the About window at the start, unless `text` asks for it."""
        if "about_at_start" not in text:
            text = "about_at_start = false\n" + text
        os.makedirs(self.config, exist_ok=True)
        with open(self.config + "/settings.toml", "w") as f:
            f.write("format_version = 1\n" + text)

    def expect(self, path, content, seconds=6):
        want = content if isinstance(content, bytes) else content.encode()
        def same():
            return os.path.exists(path) and open(path, "rb").read() == want
        try:
            self.wait(same, seconds)
        except AssertionError:
            have = open(path, "rb").read()[:300] if os.path.exists(path) else "no file"
            raise AssertionError(f"{path}: expected {want[:300]!r}, found {have!r}")

    def title(self, name):
        self.wait(lambda: any(t.endswith(" - " + name) for t in self.windows()), 8,
                  f"title {name!r} not found in {self.windows()}")

    def memory(self):
        """MB that the app itself has written. Library files are left out: they
        count as private to the app as soon as no other program uses them, so
        the number would jump whenever a test next to this one ends."""
        session.pause(1)
        lines = open(f"/proc/{self.app.pid}/smaps_rollup").read().splitlines()
        return sum(int(l.split()[1]) for l in lines if l.startswith("Private_Dirty:")) / 1024

    def shot(self, name):
        self.screenshot(f"{SHOTS}/{name}.png")

    def quit(self):
        self.key("Control+q")
        self.app.wait(session.ENDS_WITHIN)
        assert self.app.returncode == 0, self.app.returncode


def typing(t):
    t.start()
    t.title("new 1")
    t.type("Hello\nworld")
    new = t.data + "/unsaved/new 1"
    t.expect(new, "Hello\nworld")
    # The app notes the save just after the file appears. That starts a new
    # undo step, which must not fall into the middle of the next words.
    session.pause(0.5)
    # A column of two lines: type, delete, undo.
    t.key("Control+Home")
    t.key("Alt+Shift+Down")
    t.type("> ")
    t.shot("column-typing")
    t.key("Control+Shift+s")  # leaves the document alone if cancelled
    session.pause(1)
    t.shot("save-as")
    t.key("Escape")
    session.pause(0.3)
    t.key("BackSpace")
    t.key("Escape")
    t.key("Control+End")
    t.type("!")
    t.settle(new, ">Hello\n>world!")
    for _ in range(3):
        t.key("Control+z")
    t.settle(new, "Hello\nworld")
    # Copy a block and paste it as a block.
    t.key("Control+Home")
    for k in ("Right", "Right", "Down"):
        t.key("Alt+Shift+" + k)
    t.key("Control+c")
    t.key("Control+End")
    t.key("Control+v")
    t.settle(new, "Hello\nworldHe\n     wo")


def settle(self, path, content):
    """Saves everything, then compares."""
    self.key("Control+Alt+s")
    self.expect(path, content)


Test.settle = settle


def mouse(t):
    t.settings('font = "Monospace 11"\n')  # the places below depend on it
    t.start(t.file("m.txt", "alpha beta\ngamma delta\nepsilon\n"))
    t.title("m.txt")
    p = t.files + "/m.txt"
    # Row 1 is just below the header and the tab bar.
    x, y, row, col = 44, 129, 20, 8.8
    t.click(x + 7 * col, y, times=2)  # beta
    t.type("B")
    t.settle(p, "alpha B\ngamma delta\nepsilon\n")
    t.drag(x, y + row, x + 6 * col, y + row)
    t.type("G")
    t.settle(p, "alpha B\nGdelta\nepsilon\n")
    t.hold("Alt", True)
    t.drag(x + 1 * col, y, x + 3 * col, y + 2 * row)
    t.hold("Alt", False)
    t.shot("block")
    t.type("|")
    t.settle(p, "a|ha B\nG|lta\ne|ilon\n")
    t.click(x, y)
    t.hold("Control", True)
    t.click(x, y + row)
    t.hold("Control", False)
    t.type("#")
    t.settle(p, "#a|ha B\n#G|lta\ne|ilon\n")
    t.click(x + 2 * col, y + 2 * row, times=3)
    t.key("Delete")
    t.settle(p, "#a|ha B\n#G|lta\n")
    # A copied column stays one while other text is selected with the mouse,
    # which only changes what the middle button inserts.
    t.key("Control+Home")
    for k in ("Right", "Down"):
        t.key("Alt+Shift+" + k)
    t.key("Control+c")
    t.drag(x + 4 * col, y, x + 5 * col, y)  # "a"
    t.key("Control+v")
    t.settle(p, "#a|h# B\n#G|l#ta\n")
    t.click(300, 300, name="right")
    session.pause(0.4)
    t.shot("context-menu")
    t.key("Escape")


def saving(t):
    t.settings('autosave_interval_secs = 5\nautosave_on_focus_loss = false\n'
               'autosave_exclude = ["*.conf"]\n')
    a, conf = t.file("a.txt", "one\r\ntwo\r\n"), t.file("b.conf", "x=1\n")
    t.start(a, conf)
    t.title("b.conf")
    t.type("#")
    t.key("Control+Page_Up")
    t.title("a.txt")
    t.key("Control+End")
    t.type("three\n")
    t.expect(a, "one\r\ntwo\r\nthree\r\n", 9)  # saved by the timer
    backups = [f for f in os.listdir(t.data + "/backups") if f.endswith("-a.txt")]
    assert len(backups) == 1, backups
    t.expect(t.data + "/backups/" + backups[0], "one\r\ntwo\r\n")
    t.expect(conf, "x=1\n")  # excluded: only a recovery file
    t.wait(lambda: os.listdir(t.data + "/recovery"), 8, "no recovery file")
    # Changed by another program while unmodified: reloaded.
    open(a, "w").write("from outside\n")
    session.pause(1.2)
    t.key("Control+End")
    t.type("mine")
    t.expect(a, "from outside\nmine", 9)
    # Changed while modified: never overwritten.
    t.type("!")
    open(a, "w").write("conflict\n")
    session.pause(1.2)
    t.shot("conflict")
    session.pause(5.5)
    t.expect(a, "conflict\n")
    t.key("Control+s")
    session.pause(0.7)
    t.shot("conflict-dialog")
    t.key("Escape")
    # A crash now must not lose either change.
    t.app.kill()
    t.app.wait()
    t.start()
    t.title("a.txt")
    t.shot("after-crash")
    t.key("Control+s")
    session.pause(0.7)
    for _ in range(3):
        t.key("Tab")
    t.key("Return")
    session.pause(0.5)
    t.key("Escape")
    t.key("Control+Page_Down")
    t.title("b.conf")
    t.key("Control+s")
    t.expect(conf, "#x=1\n")
    t.quit()


def session_restore(t):
    p = t.file("doc.txt", "line\n" * 500)
    t.start(p)
    t.title("doc.txt")
    t.key("Control+n")
    t.title("new 1")
    t.type("draft")
    t.quit()
    t.expect(t.data + "/unsaved/new 1", "draft", 1)
    t.start()
    t.title("new 1")
    t.type("ed")
    # Starting the app again reuses the window.
    other = t.file("other.txt", "other")
    subprocess.run([APP, other], timeout=session.ENDS_WITHIN)
    t.title("other.txt")
    assert len(t.windows()) == 1
    t.key("Control+w")
    t.key("Control+w")
    session.pause(0.6)
    t.shot("close-dialog")
    t.key("Escape")
    session.pause(0.3)
    t.app.terminate()  # like logging out
    t.app.wait(session.ENDS_WITHIN)
    t.expect(t.data + "/unsaved/new 1", "drafted", 1)
    t.start()
    t.title("new 1")
    t.key("Control+w")
    session.pause(0.6)
    t.key("Tab")
    t.key("Return")
    t.title("doc.txt")
    assert not os.path.exists(t.data + "/unsaved/new 1")
    t.quit()


def opened_once(t):
    """A file has one tab, whatever it is called and before it exists."""
    p, link, later = t.file("k.txt", "one\n"), t.files + "/link.txt", t.files + "/later.txt"
    os.symlink(p, link)
    t.start(p, link, later, later)
    t.title("later.txt")
    for name in ("k.txt", "later.txt", "k.txt"):
        t.key("Control+Page_Up")
        t.title(name)
    t.quit()


def no_change_is_lost(t):
    """The version on disk is chosen when closing, but cannot be read."""
    t.settings("autosave_on_timer = false\nautosave_on_focus_loss = false\n")
    other, p = t.file("other.txt", ""), t.file("k.txt", "one\n")
    t.start(other, p)
    t.title("k.txt")
    t.type("mine ")
    open(p, "w").write("other\n")
    session.pause(1.2)
    os.chmod(p, 0)
    t.key("Control+w")
    session.pause(0.6)
    t.key("Return")
    session.pause(0.6)
    t.shot("conflict-on-close")
    t.click(600, 428)
    session.pause(1)
    t.shot("reload-failed")
    os.chmod(p, 0o600)
    t.title("k.txt")
    t.key("Control+a")
    t.key("Control+c")
    t.key("Control+Page_Up")
    t.title("other.txt")
    t.key("Control+v")
    t.settle(other, "mine one\n")
    t.expect(p, "other\n")
    # The menu knows about full screen.
    t.key("F11")
    session.pause(1.5)
    t.key("F10")
    for k in ("Down", "Down", "Down", "Return"):
        session.pause(0.3)
        t.key(k)
    session.pause(0.6)
    t.shot("fullscreen-menu")


def undone_changes(t):
    """What was typed and undone does not come back at the next start."""
    t.settings('autosave_interval_secs = 5\nautosave_exclude = ["*.conf"]\n')
    p, recovery = t.file("u.conf", "x\n"), t.data + "/recovery"
    t.start(p)
    t.title("u.conf")
    t.type("typed")
    t.wait(lambda: os.listdir(recovery), 10, "no recovery file")
    session.pause(0.5)
    t.key("Control+z")
    t.quit()
    assert not os.listdir(recovery), os.listdir(recovery)
    t.start()
    t.title("u.conf")
    t.key("Control+End")
    t.type("y")
    t.settle(p, "x\ny")


def quit_protects(t):
    """Nothing typed may be lost, even if nothing can be written."""
    t.settings("autosave_on_timer = false\nautosave_on_focus_loss = false\n")
    p = t.file("q.txt", "old\n")
    t.start(p)
    t.title("q.txt")
    t.type("new ")
    t.quit()  # auto-save is off: kept in a recovery file
    t.expect(p, "old\n")
    t.start()
    t.title("q.txt")
    t.key("Control+s")
    t.expect(p, "new old\n")
    t.type("x")
    os.chmod(t.data + "/recovery", 0o500)
    t.key("Control+q")
    session.pause(1)
    t.shot("quit-anyway")
    assert t.app.poll() is None, "quit although changes were lost"
    t.key("Escape")
    os.chmod(t.data + "/recovery", 0o700)
    session.pause(0.4)
    t.quit()
    t.expect(p, "new old\n")
    t.wait(lambda: os.listdir(t.data + "/recovery"), 2, "no recovery file")


def save_as(t):
    t.start()
    t.title("new 1")
    t.type("keep me")
    t.expect(t.data + "/unsaved/new 1", "keep me")
    t.key("Control+s")
    session.pause(1.2)
    t.key("Control+a")
    t.type(t.files + "/final.md")
    session.pause(0.5)
    t.shot("save-as-path")
    t.key("Return")
    t.title("final.md")
    t.expect(t.files + "/final.md", "keep me")
    assert not os.path.exists(t.data + "/unsaved/new 1")
    t.quit()


def large_file(t):
    line = b"%08d the quick brown fox jumps over the lazy dog, again and again\n"
    data = b"".join(line % i for i in range(1_300_000))
    p = t.file("big.log", data)
    t.start(p)
    t.title("big.log")
    session.pause(1.5)
    t.key("Control+End")
    t.type("the end")
    t.shot("large")
    t.key("Control+s")
    t.expect(p, data + b"the end", 15)
    t.key("Control+Home")
    t.type("start ")
    t.key("Control+s")
    t.expect(p, b"start " + data + b"the end", 15)
    rss = int(next(l for l in open(f"/proc/{t.app.pid}/smaps_rollup") if l.startswith("Pss:")).split()[1])
    print(f"   memory with an {len(data) >> 20} MB file edited and saved: {rss >> 10} MB")
    t.quit()


def dialogs(t):
    t.start(t.file("d.txt", "a\nb\nc\nd\n"))
    t.title("d.txt")
    p = t.files + "/d.txt"
    t.key("Control+g")
    session.pause(0.5)
    t.type("2\n")
    session.pause(0.4)
    t.type("L")
    t.settle(p, "a\nLb\nc\nd\n")
    t.key("Control+Home")
    for k in ("Down", "Down", "Down"):
        t.key("Alt+Shift+" + k)
    t.key("Alt+c")
    session.pause(0.6)
    t.shot("column-insert")
    t.type("8")
    t.key("Return")
    session.pause(0.4)
    t.settle(p, "8a\n9Lb\n10c\n11d\n")
    t.key("Control+,")
    session.pause(0.7)
    t.shot("preferences")
    t.key("Escape")
    session.pause(0.4)
    t.key("Control+?")
    session.pause(0.7)
    t.shot("shortcuts")
    t.key("Escape")
    session.pause(0.4)
    t.key("F10")
    session.pause(0.5)
    t.shot("menu")
    t.key("Up")  # the last entry: About
    t.key("Return")
    session.pause(0.6)
    t.shot("about")
    t.key("Escape")
    session.pause(0.4)
    t.wait(lambda: len(t.windows()) == 1, 5, "About is still open")
    t.key("F1")
    t.wait(lambda: len(t.windows()) == 2, 5, "F1 does not open About")
    session.pause(0.6)
    t.shot("about-f1")
    t.key("Escape")
    t.wait(lambda: len(t.windows()) == 1, 5, "About is still open")
    t.quit()


def themes(t):
    t.settings('theme = "dark"\nword_wrap = true\n')
    t.start(t.file("w.txt", "wrapped text " * 60 + "\nshort\n\ttab é 漢字 😀\n"))
    t.title("w.txt")
    t.key("Down")
    t.key("End")
    t.type("<")
    t.shot("dark")
    t.key("F10")
    session.pause(0.4)
    t.key("Escape")
    t.quit()


def drag_and_drop(t):
    a, b = t.file("one.txt", "first"), t.file("two.txt", "second")
    t.start(t.file("base.txt", "base"))
    t.title("base.txt")
    source = subprocess.Popen([sys.executable, session.ROOT + "/tests/ui/drag_source.py", a, b],
                              stdout=t.log, stderr=t.log)
    try:
        t.wait(lambda: "drag source" in t.windows(), 10, "no drag source")
        session.pause(0.7)
        t.shot("before-drag")
        t.drag(600, 430, 250, 650)  # it opens in the middle
        t.title("two.txt")
        t.wait(lambda: t.windows(), 1)
    finally:
        source.kill()
        source.wait()
    t.shot("dropped")
    t.key("Control+Page_Up")
    t.title("one.txt")


def input_method(t):
    """Text composed by an input method, as for Chinese or Japanese."""
    p = t.file("i.txt", "a\nb\n")
    t.start(p)
    t.title("i.txt")
    t.key("End")
    t.js("Main.inputMethod.set_preedit_text('kanji', 5, 5, 0)")
    session.pause(0.5)
    t.shot("composing")
    t.expect(p, "a\nb\n", 1)
    t.js("Main.inputMethod.set_preedit_text(null, 0, 0, 0); Main.inputMethod.commit('漢字é😀')")
    session.pause(0.4)
    t.type("!")
    t.settle(p, "a漢字é😀!\nb\n")
    for _ in range(3):
        t.key("BackSpace")
    t.settle(p, "a漢字\nb\n")


def letter_case(t):
    p = t.file("case.txt", "heLLO wORLD foo\n")
    t.start(p)
    t.title("case.txt")
    t.key("Control+a")
    # IBus takes this key unless the app detaches from it once Ctrl and Shift
    # are down, so press them one after the other, as fingers do.
    codes = [session.KEYS["Control"], session.KEYS["Shift"], session.keysym("u")]
    for c in codes:
        t.input("NotifyKeyboardKeysym", "(ub)", c, True)
        session.pause(0.03)
    for c in reversed(codes):
        t.input("NotifyKeyboardKeysym", "(ub)", c, False)
    t.settle(p, "Hello World Foo\n")
    t.key("Control+u")
    t.settle(p, "HELLO WORLD FOO\n")
    t.key("Control+l")
    t.settle(p, "hello world foo\n")
    # The input method is back once the keys are up.
    t.key("Control+Home")
    t.js("Main.inputMethod.commit('é')")
    session.pause(0.4)
    t.settle(p, "éhello world foo\n")


def overwrite_mode(t):
    p = t.file("o.txt", "abcdef\nxy\n")
    t.start(p)
    t.title("o.txt")
    t.shot("mode-insert")
    t.key("Insert")
    session.pause(0.3)
    t.shot("mode-overwrite")
    t.type("123")
    t.settle(p, "123def\nxy\n")
    t.key("Down")  # the end of the short line
    # One letter only: noting the save may end an undo step at any moment.
    t.type("Z")
    t.settle(p, "123def\nxyZ\n")
    t.key("Control+z")
    t.settle(p, "123def\nxy\n")
    # Return and paste insert; a selection is replaced as a whole.
    t.key("Control+Home")
    t.key("Shift+Right")
    t.key("Shift+Right")
    t.key("Control+c")
    t.type("Q")
    t.key("Control+v")
    t.key("Return")
    t.settle(p, "Q12\n3def\nxy\n")
    # New tabs share the mode.
    t.key("Control+n")
    t.title("new 1")
    t.type("abc")
    t.key("Home")
    t.type("X")
    t.settle(t.data + "/unsaved/new 1", "Xbc")
    # In a text field the key belongs to the field.
    t.key("Control+f")
    session.pause(0.4)
    t.key("Insert")
    t.key("Escape")
    session.pause(0.3)
    t.type("Y")
    t.settle(t.data + "/unsaved/new 1", "XYc")
    # The status bar switches back and leaves the focus in the text.
    t.click(session.WIDTH - 30, session.HEIGHT - 23)
    session.pause(0.3)
    t.shot("mode-clicked")
    t.type("Z")
    t.settle(t.data + "/unsaved/new 1", "XYZc")


def line_cleanup(t):
    t.settings("[shortcuts]\n'edit.remove-duplicates' = ['F8']\n'edit.trim' = ['F9']\n")
    text = "pear  \nApple\napple\t\nPEAR\napple\n"
    p = t.file("l.txt", text)
    t.start(p)
    t.title("l.txt")
    t.key("F9")
    trimmed = "pear\nApple\napple\nPEAR\napple\n"
    t.settle(p, trimmed)
    t.key("F8")
    t.settle(p, "Apple\npear\n")
    t.key("Control+z")
    t.settle(p, trimmed)
    t.key("Control+z")
    t.settle(p, text)
    # Only the selected lines.
    t.key("Control+Home")
    t.key("Down")
    for _ in range(4):
        t.key("Shift+Down")
    t.key("F9")
    t.key("Control+Home")
    t.key("Down")
    t.key("Shift+Down")
    t.key("Shift+Down")
    t.key("F8")
    t.settle(p, "pear\nApple\nPEAR\napple\n")


def hidden_characters(t):
    text = ("plain text\there  \n\n"
            "nbsp:\u00a0 zwsp:\u200b zwnj:s\u200cx shy:\u00ad bom:\ufeff wide:\u3000 end\n"
            "rlo:\u202etxt.exe\u202c nel:\u0085 ls:\u2028 nul:\0 esc:\x1b del:\x7f cr:\r end\n"
            "emoji: \U0001f468\u200d\U0001f469 ok\nwindows\r\nlast")
    p = t.file("h.txt", text)
    t.start(p)
    t.title("h.txt")
    session.pause(0.5)
    path = t.config + "/settings.toml"
    config = lambda: open(path).read() if os.path.exists(path) else ""
    t.shot("hidden-off")
    t.key("F6")
    t.wait(lambda: "show_hidden = true" in config())
    for key in ("Down", "Down", "Home") + ("Right",) * 5:
        t.key(key)  # to the no-break space, which the status bar names
    session.pause(0.4)
    t.shot("hidden-on")
    t.key("Alt+z")
    session.pause(0.4)
    t.shot("hidden-wrapped")
    # Marks are only drawn: typing and saving treat the text as before.
    t.key("Delete")
    t.type("_")
    t.settle(p, text.replace("\u00a0", "_"))
    t.key("F6")
    t.wait(lambda: "show_hidden = false" in config())
    session.pause(0.3)
    t.shot("hidden-off-again")


def menus(t):
    p = t.file("m.txt", "b\na\n")
    t.start(p)
    t.title("m.txt")
    for i, name in enumerate(("file", "edit", "search", "view", "compare")):
        t.key("F10")
        session.pause(0.5)
        for _ in range(i):
            t.key("Down")
        t.key("Return")
        session.pause(0.6)
        t.shot("menu-" + name)
        t.key("Escape")
        t.key("Escape")
        session.pause(0.4)
    for i, name in ((0, "zoom"), (1, "tabs")):
        t.key("F10")
        session.pause(0.5)
        t.click(session.WIDTH - 150, 203)  # View
        session.pause(0.6)
        t.click(session.WIDTH - 150, 325 + 32 * i)
        session.pause(0.6)
        t.shot("menu-" + name)
        t.key("Escape")
        t.key("Escape")
        session.pause(0.4)
    t.click(300, 300, name="right")
    session.pause(0.5)
    t.shot("menu-context")
    t.key("Escape")
    session.pause(0.3)
    # Edit > Lines > Sort Lines.
    t.key("F10")
    session.pause(0.5)
    t.key("Down")
    t.key("Return")
    session.pause(0.6)
    t.click(session.WIDTH - 150, 357)
    session.pause(0.6)
    t.shot("menu-lines")
    t.click(session.WIDTH - 150, 325)
    session.pause(0.4)
    t.settle(p, "a\nb\n")


def about_at_start(t):
    t.settings("about_at_start = true\n")
    p = t.file("a.txt", "text\n")
    shown = lambda: any(w.startswith("About ") for w in t.windows())

    def start():
        """Without placing the window, which needs the focus."""
        t.app = subprocess.Popen([APP, p], stdout=open(t.home + "/app.log", "a"), stderr=subprocess.STDOUT)
        t.wait(shown, 5, "no About window at the start")
        return time.time()

    def middle():
        return json.loads(json.loads(t.js(
            "let r = global.get_window_actors().map(a => a.meta_window)"
            ".find(w => (w.title || '').startsWith('About ')).get_frame_rect();"
            "JSON.stringify([r.x + r.width / 2, r.y + r.height / 2])")))

    def click():
        t.click(*middle())

    def centered():
        """In the middle of the screen below the top bar, wherever the main window is."""
        x, y = middle()
        assert abs(x - session.WIDTH / 2) < 3 and abs(y - (session.HEIGHT + 32) / 2) < 3, f"About is at {x}, {y}"

    seen = start()
    session.pause(0.5)
    t.shot("about-at-start")
    centered()
    t.wait(lambda: not shown(), 3, "the About window stays")
    assert 2.5 < time.time() - seen < 4, f"closed after {time.time() - seen:.1f} s"
    session.pause(0.3)
    t.type("A")  # the focus is back in the text
    t.settle(p, "Atext\n")
    # Opened as a command, it stays. The main window is partly off the screen.
    t.js("global.get_window_actors().forEach(a => a.meta_window.move_frame(true, 700, 500))")
    session.pause(0.3)
    t.key("F1")
    t.wait(shown, 5, "no About window from the command")
    session.pause(5)
    centered()
    assert shown(), "the About window from the command closed by itself"
    t.key("Escape")
    t.wait(lambda: not shown(), 5)
    t.quit()
    # A key or a click closes it at once.
    for i, close in enumerate((lambda: t.key("x"), click)):
        seen = start()
        session.pause(0.5)
        close()
        t.wait(lambda: not shown(), 1, "still open after a key or click")
        assert time.time() - seen < 2, "a key or click does not close it"
        session.pause(0.3)
        t.type("B")
        t.settle(p, "A" + "B" * (i + 1) + "text\n")  # where the cursor was
        t.quit()
    # Ctrl+Q quits while it is open.
    start()
    session.pause(0.5)
    t.quit()
    # Another file for the running app does not show it again.
    start()
    t.wait(lambda: not shown(), 3)
    subprocess.run([APP, t.file("b.txt", "other\n")], check=True, timeout=20)
    t.title("b.txt")
    for _ in range(20):
        assert not shown(), "the About window is back for another file"
        session.pause(0.1)
    # Switched off in the preferences, it is gone from the next start on.
    t.place()
    t.key("Control+,")
    t.wait(lambda: len(t.windows()) == 2, 5, "no preferences")
    session.pause(1)
    t.move(600, 500)
    t.scroll(20)
    session.pause(1)
    t.click(830, 629)
    t.wait(lambda: "about_at_start = false" in open(t.config + "/settings.toml").read(), 3, "not switched off")
    t.key("Escape")
    session.pause(0.3)
    t.quit()
    t.app = subprocess.Popen([APP, p], stdout=open(t.home + "/app.log", "a"), stderr=subprocess.STDOUT)
    t.title("a.txt")
    for _ in range(20):
        assert not shown(), "the About window is shown although it is switched off"
        session.pause(0.1)


def about_placement(t):
    """In the middle of the screen, whatever the size and place of the main window."""
    t.settings("about_at_start = true\n")
    p = t.file("a.txt", "text\n")
    os.makedirs(t.data, exist_ok=True)
    find = ("let all = global.get_window_actors().map(a => a.meta_window);"
            "let about = all.find(w => (w.title || '').startsWith('About '));")
    shown = lambda: t.js(find + "!!about && about.get_frame_rect().width > 0") == "true"
    # Not even if the desktop is set to put new windows elsewhere.
    for center, width, height, maximized in ((True, 400, 300, "false"), (False, 400, 300, "false"),
                                             (False, 1000, 700, "true"), (False, 3000, 2000, "false")):
        what = f"window {width}x{height}, maximized {maximized}, centering {center}"
        t.js("new (imports.gi.Gio.Settings)({schema_id: 'org.gnome.mutter'})"
             f".set_boolean('center-new-windows', {str(center).lower()})")
        with open(t.data + "/session.toml", "w") as f:
            f.write(f"format_version = 1\nwidth = {width}\nheight = {height}\nmaximized = {maximized}\n")
        t.app = subprocess.Popen([APP, p], stdout=open(t.home + "/app.log", "a"), stderr=subprocess.STDOUT)
        t.wait(shown, 5, "no About window: " + what)
        session.pause(0.4)
        x, y, w, h, attached = json.loads(json.loads(t.js(
            find + "let r = about.get_frame_rect();"
            "JSON.stringify([r.x, r.y, r.width, r.height, !!about.get_transient_for()])")))
        assert abs(x + w / 2 - session.WIDTH / 2) < 3 and abs(y + h / 2 - (session.HEIGHT + 32) / 2) < 3, \
            f"About is at {x}, {y}, {w}x{h}: {what}"
        assert attached, "About does not belong to the main window: " + what
        t.key("Escape")
        t.wait(lambda: not shown(), 5, "About is still open: " + what)
        session.pause(0.3)
        t.quit()


def shortcuts(t):
    t.settings("[shortcuts]\n'edit.duplicate' = ['F8']\n")
    p = t.file("k.txt", "x\n")
    t.start(p)
    t.title("k.txt")
    t.key("F8")
    t.settle(p, "x\nx\n")
    t.key("Control+?")
    session.pause(0.8)
    t.key("Return")  # the first command: New
    session.pause(0.6)
    t.key("Control+s")  # taken
    session.pause(0.3)
    t.shot("shortcut-taken")
    t.key("F9")
    session.pause(0.6)
    t.shot("shortcut-set")
    t.key("Escape")
    session.pause(0.4)
    t.key("F9")
    t.title("new 1")
    t.key("F10")
    session.pause(0.5)
    t.key("Return")
    session.pause(0.6)
    t.shot("menu-custom")  # New has F9 now
    t.key("Escape")
    t.key("Escape")
    saved = open(t.config + "/settings.toml").read()
    assert "F9" in saved and "F8" in saved, saved


def menu_entry(t):
    entries = os.environ["XDG_DATA_HOME"] + "/applications"
    app_id = os.path.basename(t.config)
    # An entry of an app that has moved is corrected at the next start.
    os.makedirs(entries)
    stale = f"{entries}/{app_id}.desktop"
    open(stale, "w").write("[Desktop Entry]\nTryExec=/gone/app\nExec=/gone/app\n")
    t.start(t.file("m.txt", "x"))
    t.title("m.txt")
    t.wait(lambda: "TryExec=" + os.path.realpath(APP) in open(stale).read(), 5, "not corrected")
    os.remove(stale)
    listed = lambda: [f for f in os.listdir(entries) if f.endswith(".desktop")] if os.path.isdir(entries) else []
    t.key("Control+,")
    t.wait(lambda: len(t.windows()) == 2, 5, "no preferences")
    session.pause(1)
    t.move(600, 500)
    t.scroll(20)
    session.pause(1)
    t.shot("preferences")
    t.click(830, 748)
    t.wait(lambda: listed(), 5, "no menu entry")
    path = entries + "/" + listed()[0]
    subprocess.run(["desktop-file-validate", path], check=True)
    t.shot("menu-entry")
    # Start it the way the desktop does; it must find the running app.
    subprocess.run(["gio", "launch", path, t.file("from menu.txt", "y")], check=True)
    t.key("Escape")
    t.title("from menu.txt")
    t.key("Control+,")
    t.wait(lambda: len(t.windows()) == 2, 5, "no preferences")
    session.pause(1)
    t.move(600, 500)
    t.scroll(20)
    session.pause(1)
    t.click(830, 748)
    t.wait(lambda: not listed(), 5, "the menu entry is still there")


def fill_lines(t):
    """Without a column selection, Column Insert fills to the end of the file."""
    p = t.file("n.txt", "a\nb\nc\nd\n")
    t.start(p)
    t.title("n.txt")
    t.key("Down")
    t.key("Alt+c")
    session.pause(0.8)
    t.shot("fill-to-end")
    t.key("Return")
    t.settle(p, "a\n1b\n2c\n3d\n")
    t.key("Control+z")
    t.settle(p, "a\nb\nc\nd\n")
    t.key("Control+Home")
    t.key("Alt+c")
    session.pause(0.8)
    t.click(692, 624)  # Lines to Fill
    t.key("Control+a")
    t.type("2")
    t.shot("fill-two")
    t.key("Return")
    t.settle(p, "1a\n2b\nc\nd\n")
    t.key("Alt+c")
    session.pause(0.8)
    t.quit()  # also works with an open dialog


def properties(t):
    p = t.file("report 2026.txt", "one two\nthree é漢字\n" * 1500)
    os.chmod(p, 0o640)
    t.start(p)
    t.title("report 2026.txt")
    t.key("Alt+Return")
    t.wait(lambda: len(t.windows()) == 2, 5, "no properties")
    session.pause(1.2)
    t.shot("properties")
    t.move(600, 500)
    t.scroll(50)
    session.pause(1)
    t.shot("properties-end")
    t.move(600, 500)
    t.key("Tab")
    t.key("Escape")
    session.pause(0.4)
    # Copy All, pasted into a new document: compare with the real commands.
    t.key("Alt+Return")
    t.wait(lambda: len(t.windows()) == 2, 5, "no properties")
    session.pause(1.2)
    x, y, w, h = json.loads(json.loads(t.js(
        "JSON.stringify(global.get_window_actors().map(a => a.meta_window)"
        ".filter(w => w.title == 'Document Properties')"
        ".map(w => { let r = w.get_frame_rect(); return [r.x, r.y, r.width, r.height]; })[0])")))
    t.click(x + 50, y + 24)
    session.pause(0.3)
    t.key("Escape")
    session.pause(0.5)
    t.key("Control+n")
    t.title("new 1")
    t.key("Control+v")
    session.pause(0.3)
    t.key("Control+s")
    session.pause(0.3)
    t.key("Escape")
    copied = t.data + "/unsaved/new 1"
    t.wait(lambda: os.path.exists(copied) and "Mount Point" in open(copied).read(), 8, "nothing copied")
    text = open(copied).read()
    run = lambda *a: subprocess.check_output(a, text=True, env={**os.environ, "LC_ALL": "C.UTF-8"}).strip()
    for value in [p, run("file", "-b", p), run("stat", "-c", "%A (%a)", p), run("stat", "-c", "%i", p),
                  *(f"{int(n):,}" for n in run("wc", "-lwm", p).split()[:3])]:
        assert value in text, f"{value!r} is missing"


MARKDOWN = """# Release notes

Some **bold**, *italic*, ~~old~~ and `inline code`, with a [web link](https://example.org/page)
and a [link to a place](#the-end) or to [another file](other.md).

> A quote with a list:
>
> - first
> - second

1. One
2. Two
   - nested with a text that is long enough to be wrapped to the next line, to see that it stays lined up
   - [x] done
   - [ ] open

```rust
fn main() {
    let answer = 42; // a comment
}
```

| Name | Amount | Note |
|:-----|-------:|:----:|
| Apples | 1,200 | **fresh** |
| Pears | 7 | [link](https://example.org) |

![A picture](pic%201.svg)

![Far away](https://example.org/far.png)

---

## Details
""" + "More text to scroll through.\n\n" * 40 + "## The end\n\nLast words.\n"

PICTURE = """<svg xmlns="http://www.w3.org/2000/svg" width="300" height="80">
<rect width="300" height="80" rx="10" fill="#3584e4"/><circle cx="60" cy="40" r="25" fill="#f8e45c"/></svg>"""


def preview(t):
    p = t.file("notes.md", MARKDOWN)
    t.file("pic 1.svg", PICTURE)
    t.file("other.md", "# Other\n")
    t.start(p)
    t.title("notes.md")
    t.key("F5")
    session.pause(1.2)
    t.shot("preview")
    # Typing must not reach the hidden text; copying takes the rendered text.
    t.type("x")
    t.key("Control+d")
    t.key("Control+a")
    t.key("Control+c")
    t.click(600, 600)
    t.key("Page_Down")
    session.pause(0.6)
    t.shot("preview-below")
    t.key("End")
    session.pause(0.6)
    t.shot("preview-end")
    t.key("Home")
    for _ in range(4):
        t.key("Control+=")
    session.pause(0.8)
    t.shot("preview-zoomed")
    t.key("Control+0")
    t.key("F5")
    session.pause(0.5)
    t.type("!")
    t.settle(p, "!" + MARKDOWN)
    t.key("Control+n")
    t.title("new 1")
    t.key("Control+v")
    copied = t.data + "/unsaved/new 1"
    t.wait(lambda: os.path.exists(copied) and "Last words." in open(copied).read(), 8, "nothing copied")
    text = open(copied).read()
    for part in ("Some bold, italic, old and inline code", "let answer = 42;", "1.\tOne"):
        assert part in text, f"{part!r} is missing in {text[:900]!r}"
    # A changed file is shown at once; Escape leaves the preview.
    t.key("Control+Page_Up")
    t.title("notes.md")
    t.key("F5")
    session.pause(0.6)
    t.file("notes.md", "# Changed outside\n\nSee [other](other.md).\n\n"
           "```c\nchar *s = \"a\\ß\";\n```\n")
    session.pause(2.5)
    t.shot("preview-changed")
    t.key("Escape")
    session.pause(0.4)
    t.key("Control+f")
    t.type("Changed")
    session.pause(0.4)
    t.key("Escape")
    t.quit()


def preview_links(t):
    """Links to a web page, a place in the document and a file."""
    # A browser that only writes down what it was asked to open.
    apps = os.environ["XDG_DATA_HOME"] + "/applications"
    os.makedirs(apps, exist_ok=True)
    seen = t.home + "/opened"
    open(t.home + "/browser", "w").write(f'#!/bin/sh\necho "$@" >> {seen}\n')
    os.chmod(t.home + "/browser", 0o755)
    open(apps + "/fake.desktop", "w").write(
        f"[Desktop Entry]\nType=Application\nName=Fake\nExec={t.home}/browser %U\n"
        "MimeType=x-scheme-handler/https;x-scheme-handler/http;\n")
    open(os.environ["XDG_CONFIG_HOME"] + "/mimeapps.list", "w").write(
        "[Default Applications]\nx-scheme-handler/https=fake.desktop\nx-scheme-handler/http=fake.desktop\n")
    opened = lambda what: t.wait(lambda: os.path.exists(seen) and what in open(seen).read(), 6,
                                 what + " was not opened")
    # One link per line, right at the left edge of the text.
    p = t.file("l.md", "[WWWWWW](https://example.org/x)\n\n[WWWWWW](#far)\n\n" + "text\n\n" * 60
               + "## Far\n\n[WWWWWW](sub%20dir/two.html#x)\n")
    os.mkdir(t.files + "/sub dir")
    t.file("sub dir/two.html", "<h1>Two</h1>")
    t.start(p)
    t.title("l.md")
    t.key("F5")
    session.pause(1)
    t.shot("links")
    x, first, gap = 215, 155, 36
    t.click(x, first)
    opened("https://example.org/x")
    t.click(x, first + gap)
    session.pause(0.8)
    t.shot("links-far")
    # The end of the document is at the bottom of the window now.
    t.click(x, 684)
    t.title("two.html")


def steady_growth(sizes):
    """Growth without the largest single step: memory that is set aside once,
    at any moment, is not a leak. A leak makes every step larger."""
    steps = [b - a for a, b in zip(sizes, sizes[1:])]
    return sum(steps) - max(steps)


def preview_html(t):
    page = """<!DOCTYPE html><html><head><title>T</title><style>body{color:red}</style>
<script>document.write("SCRIPT RAN")</script></head><body><h1>A page</h1>
<p>Some <b>bold</b> text &amp; more &mdash; <a href="other.md">a file</a>.
<ul><li>one<li>two</ul><table border=1><tr><th colspan=2>Wide<tr><td>1<td>2</table>
<pre>  kept
    as is</pre><img src="missing.png" alt="gone"><img src="/dev/zero"><p>end</p></body></html>"""
    p = t.file("page.html", page)
    t.file("other.md", "# Other\n")
    t.settings('theme = "light"\n')
    t.start(p)
    t.title("page.html")
    t.key("F5")
    session.pause(1)
    t.shot("preview-html")
    t.key("F5")
    # A language without a preview.
    t.key("Control+n")
    t.title("new 1")
    t.key("F5")
    session.pause(0.4)
    t.type("text")
    t.expect(t.data + "/unsaved/new 1", "text", 8)
    # Broken and very deep input, and a big file.
    t.file("deep.html", "<div><ul><li><blockquote>" * 5000 + "deep")
    big = t.file("big.md", MARKDOWN * 400)
    subprocess.run([APP, t.files + "/deep.html"], timeout=session.ENDS_WITHIN)
    t.title("deep.html")
    t.key("F5")
    session.pause(2)
    subprocess.run([APP, big], timeout=session.ENDS_WITHIN)
    t.title("big.md")
    def used():
        fields = open(f"/proc/{t.app.pid}/stat").read().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) * 1000 // os.sysconf("SC_CLK_TCK")
    session.pause(1)
    before = used()
    # Closed again before it is ready: the text must stay usable.
    t.key("F5")
    t.key("F5")
    session.pause(2)
    t.key("Control+Home")
    t.type("Z")
    t.settle(big, "Z" + MARKDOWN * 400)
    before = used()
    t.key("F5")
    session.pause(4)
    print(f"   {os.path.getsize(big) / 1e6:.1f} MB of Markdown took {used() - before} ms of work")
    t.key("End")
    session.pause(1.5)
    t.shot("preview-big")
    print(f"   memory with all previews open: {t.memory():.0f} MB")
    # Opening and closing it many times must not use more and more.
    t.key("F5")
    subprocess.run([APP, t.files + "/page.html"], timeout=session.ENDS_WITHIN)
    t.title("page.html")

    sizes = []
    for _ in range(5):
        for _ in range(40):
            t.key("F5")
            session.pause(0.05)
        sizes.append(t.memory())
    print("   after 20, 40, 60, 80 and 100 previews: " + ", ".join(f"{s:.1f}" for s in sizes) + " MB")
    assert steady_growth(sizes) < 3, f"memory grows: {sizes}"
    t.quit()


def moving_dialogs(t):
    def frames():
        """Place of each window, the newest last."""
        out = t.js("JSON.stringify(" + session.WINDOWS +
                   ".sort((a, b) => a.get_stable_sequence() - b.get_stable_sequence())"
                   ".map(w => { let r = w.get_frame_rect(); return [r.x, r.y, r.width, r.height]; }))")
        return json.loads(json.loads(out))

    def move(what, dx, dy, at=30):
        """Drags the newest dialog by its top; nothing else may move."""
        session.pause(0.7)
        *others, (x, y, w, _) = frames()
        assert others, what + " has no window of its own"
        t.drag(x + w // 3, y + at, x + w // 3 + dx, y + at + dy)
        session.pause(0.5)
        *after, (x1, y1, *_) = frames()
        assert after == others, f"{what}: another window moved: {others} {after}"
        assert abs(x1 - x - dx) < 25 and abs(y1 - y - dy) < 25, f"{what} moved {x1 - x}, {y1 - y}"
        t.shot("moved-" + what)

    p = t.file("v.txt", "one\ntwo\n")
    t.start(p)
    t.title("v.txt")
    t.key("Control+,")
    move("preferences", -200, 0)
    # The text behind must not react, neither to the mouse nor to the keyboard.
    t.click(1100, 400)
    session.pause(0.4)
    t.type("x")
    t.key("Control+d")
    t.key("Escape")
    session.pause(0.5)
    t.wait(lambda: len(frames()) == 1, 5, "preferences is still open")
    t.type("A")
    t.settle(p, "Aone\ntwo\n")
    t.key("Control+?")
    move("shortcuts", 150, 0)
    t.key("Tab")
    t.key("Return")
    move("new-shortcut", -150, 60)
    t.key("Escape")
    session.pause(0.4)
    t.key("Escape")
    session.pause(0.4)
    t.key("Control+g")
    move("go-to-line", 200, 100)
    t.type("2\n")
    session.pause(0.5)
    t.type("B")
    t.settle(p, "Aone\nBtwo\n")
    t.key("Alt+c")
    move("column-insert", -150, 0)
    t.key("Escape")
    session.pause(0.4)
    t.key("F10")
    session.pause(0.5)
    t.key("Up")
    t.key("Return")
    move("about", 150, 100)
    t.key("Escape")
    session.pause(0.4)
    t.key("Control+n")
    t.type("draft")
    t.key("Control+w")
    move("save-changes", 100, 100)
    t.key("Escape")
    session.pause(0.4)
    t.type("!")
    t.quit()
    t.expect(t.data + "/unsaved/new 1", "draft!", 1)


def missing_font(t):
    """A font that is not installed must be replaced by a fixed-width one."""
    t.settings('font = "No Such Font 14"\n')
    t.start(t.file("w.txt", "iiiiiiiiii|\nWWWWWWWWWW|\n"))
    t.title("w.txt")
    t.shot("missing-font")


def cql(t):
    """Not a test: a picture of a CQL file."""
    t.start(t.file("schema.cql", """// Orders: don't delete
CREATE KEYSPACE IF NOT EXISTS shop WITH replication = {'class': 'SimpleStrategy', 'replication_factor': 1};

CREATE TABLE shop.orders (
    customer uuid,
    id timeuuid,
    tags set<text>,
    total decimal,
    PRIMARY KEY (customer, id)
) WITH CLUSTERING ORDER BY (id DESC);

-- one day
INSERT INTO shop.orders (customer, id, total) VALUES (uuid(), now(), 12.50) USING TTL 86400;
SELECT * FROM shop.orders WHERE total > 10 ALLOW FILTERING;
"""))
    t.title("schema.cql")
    t.shot("cql")


def high_contrast(t):
    os.environ["ADW_DEBUG_HIGH_CONTRAST"] = "1"
    t.start(t.file("h.rs", RUST))
    t.title("h.rs")
    t.shot("high-contrast")


def compare_files(t):
    """Two files: marks, arrows, keys, undo, and scrolling together."""
    t.settings('font = "Monospace 11"\n')  # the places below depend on it
    a = "one\ntwo\nthree\nonly a\nfour\nfive é漢 a\nsix\n"
    b = "one\ntwo!\nthree\nfour\nfive é漢 b\nonly b\nsix\n"
    pa, pb = t.file("a.txt", a), t.file("b.txt", b)
    t.start(pa)
    t.title("a.txt")
    t.key("F7")  # one file is not enough
    session.pause(0.4)
    subprocess.run([APP, pb], timeout=session.ENDS_WITHIN)
    t.title("b.txt")
    t.key("F7")
    session.pause(0.6)
    t.shot("compare")
    row = lambda n: 155 + 20 * n
    to_right, to_left, delete_b = 571, 643, 619
    # Changed line, by the arrow; only this line changes.
    t.activate(300, row(0), "a.txt")
    t.click(to_right, row(1))
    b = b.replace("two!", "two")
    t.settle(pb, b)
    t.settle(pa, a)
    # A line that b lacks is inserted.
    t.click(to_right, row(3))
    b = b.replace("four", "only a\nfour")
    t.settle(pb, b)
    t.shot("compare-copied")
    # From right to left, and deleting.
    t.click(to_left, row(5))
    a = a.replace("漢 a", "漢 b")
    t.settle(pa, a)
    t.move(delete_b, row(6))
    t.shot("compare-hover")
    t.click(delete_b, row(6))
    b = b.replace("only b\n", "")
    t.settle(pb, b)
    assert a == b
    t.shot("compare-identical")
    # Each was one step, in the file that changed.
    t.key("Control+z")
    t.key("Control+z")
    b = b.replace("six", "only b\nsix").replace("only a\n", "")
    t.settle(pb, b)
    # The same with the keyboard: from b, jump and copy to the left.
    t.key("Control+Home")
    t.key("Alt+Down")
    t.key("Alt+Down")
    t.key("Alt+Left")
    a = a.replace("six", "only b\nsix")
    t.settle(pa, a)
    # And from a to the right, without waiting in between.
    t.activate(300, row(0), "a.txt")
    t.key("Control+Home")
    t.key("Alt+Down")
    t.key("Alt+Right")
    b = a
    t.settle(pb, b)
    t.settle(pa, a)
    # Typing is compared at once; the preview stays away.
    t.key("F5")
    t.key("Control+End")
    t.type("end")
    t.settle(pa, a + "end")
    t.key("Alt+Right")
    t.settle(pb, a + "end")
    t.key("F7")
    session.pause(0.4)
    t.shot("compare-off")
    t.type("!")
    t.settle(pa, a + "end!")
    t.quit()


def compare_three(t):
    """Three files, each compared with the middle one, and scrolling."""
    t.settings('font = "Monospace 11"\n')
    lines = [f"line {i}" for i in range(400)]
    middle = "\n".join(lines) + "\n"
    left = "\n".join(lines[:100] + [f"left {i}" for i in range(30)] + lines[100:]) + "\n"
    right = middle.replace("line 200\n", "LINE 200\n").replace("line 398\n", "")
    paths = [t.file(n, c) for n, c in (("l.txt", left), ("m.txt", middle), ("r.txt", right))]
    t.start(*paths)
    t.title("r.txt")
    t.key("F7")
    session.pause(0.6)
    t.activate(600, 400, "m.txt")
    t.key("Control+Home")
    t.key("Alt+Down")
    t.key("Alt+Down")
    session.pause(0.4)
    t.shot("compare-three")
    # Middle to right: its line 200 only.
    t.key("Alt+Right")
    right = right.replace("LINE", "line")
    t.settle(paths[2], right)
    t.settle(paths[0], left)
    # To the end of all files; the wheel moves the others as well.
    t.key("Control+End")
    session.pause(0.4)
    t.shot("compare-three-end")
    t.key("Alt+Up")
    t.key("Alt+Right")
    right = middle
    t.settle(paths[2], right)
    t.key("Control+Home")
    for _ in range(35):
        t.scroll(1)
    session.pause(0.4)
    t.shot("compare-three-scrolled")
    t.key("Control+w")
    t.title("l.txt")
    session.pause(0.5)
    t.shot("compare-three-closed")
    t.key("Control+w")
    t.title("r.txt")
    t.key("Control+Home")
    t.type("x")
    t.settle(paths[2], "x" + right)
    t.quit()


def split_view(t):
    """Two and three files side by side."""
    names = ["a.txt", "b.md", "c.txt", "d.txt"]
    text = {n: f"{n} first\nsecond\n" for n in names}
    path = {n: t.file(n, text[n]) for n in names}
    # Typed at the very start of a file, wherever its cursor was.
    def types(name, what):
        t.title(name)
        t.key("Control+Home")
        t.type(what)
        text[name] = what + text[name]
        t.settle(path[name], text[name])
    def left_open(place, name):
        t.activate(200 + 400 * place, 500, name)
    t.start(path["a.txt"])
    t.title("a.txt")
    t.key("Control+\\")  # one file is not enough
    session.pause(0.5)
    t.shot("split-one")
    types("a.txt", "0")
    subprocess.run([APP, path["b.md"]], timeout=session.ENDS_WITHIN)
    t.title("b.md")
    t.key("Control+\\")
    session.pause(0.5)
    t.shot("split-two")
    types("b.md", "1")
    t.activate(200, 500, "a.txt")
    types("a.txt", "2")
    t.activate(900, 500, "b.md")
    types("b.md", "3")
    # A third file gets a column of its own.
    subprocess.run([APP, path["c.txt"]], timeout=session.ENDS_WITHIN)
    types("c.txt", "4")
    t.shot("split-three")
    left_open(0, "a.txt")
    types("a.txt", "5")
    left_open(1, "b.md")
    types("b.md", "6")
    left_open(2, "c.txt")
    types("c.txt", "7")
    # The preview and the search belong to the active column.
    left_open(1, "b.md")
    t.title("b.md")
    t.key("F5")
    session.pause(0.8)
    left_open(2, "c.txt")
    types("c.txt", "8")
    t.shot("split-preview")
    left_open(1, "b.md")
    t.title("b.md")
    t.key("Escape")
    session.pause(0.4)
    types("b.md", "9")
    t.key("Control+f")
    t.type("second")
    session.pause(0.5)
    t.shot("split-search")
    t.key("Escape")
    t.type("SECOND")
    text["b.md"] = text["b.md"].replace("second", "SECOND")
    t.settle(path["b.md"], text["b.md"])
    # A fourth file takes the active column, here the middle one.
    subprocess.run([APP, path["d.txt"]], timeout=session.ENDS_WITHIN)
    types("d.txt", "A")
    t.shot("split-four")
    left_open(0, "a.txt")
    types("a.txt", "B")
    left_open(1, "d.txt")
    types("d.txt", "C")
    left_open(2, "c.txt")
    types("c.txt", "D")
    # Ctrl+Tab reaches all four.
    seen = set()
    for _ in names:
        t.key("Control+Tab")
        session.pause(0.3)
        seen.add(next(w for w in t.windows() if " - " in w).split(" - ")[1])
    assert seen == set(names), seen
    # Drag the first divider.
    t.drag(400, 500, 250, 500)
    session.pause(0.3)
    t.shot("split-dragged")
    # The columns come back at the next start.
    t.click(1000, 500)
    session.pause(0.3)
    before = next(w for w in t.windows() if " - " in w).split(" - ")[1]
    t.quit()
    t.start()
    t.title(before)
    session.pause(0.5)
    t.shot("split-restored")
    left_open(2, before)
    types(before, "E")
    # Closing: a hidden file fills the place, then the columns get fewer.
    for left in (3, 2, 1):
        t.key("Control+w")
        session.pause(0.6)
        t.shot(f"split-closed-{left}")
        name = next(w for w in t.windows() if " - " in w).split(" - ")[1]
        types(name, "F")
    # A column that was in use when split view ended can be used again.
    for n in names[1:3]:
        subprocess.run([APP, path[n]], timeout=session.ENDS_WITHIN)
        t.title(n)
    for _ in range(3):
        t.key("Control+\\")
        session.pause(0.4)
        left_open(1, "b.md")
        t.title("b.md")
        t.key("Control+\\")
        t.key("Control+Page_Down")
        t.title("c.txt")
    t.key("Control+w")
    t.title("b.md")
    t.key("Control+w")
    t.title("a.txt")
    # Off and on again; an unsaved file and a blank one.
    t.key("Control+n")
    t.title("new 1")
    t.type("draft")
    for _ in range(6):
        t.key("Control+\\")
        session.pause(0.2)
    t.type("!")
    t.settle(t.data + "/unsaved/new 1", "draft!")
    t.key("Control+\\")
    session.pause(0.3)
    t.shot("split-draft")
    t.type("?")
    t.settle(t.data + "/unsaved/new 1", "draft!?")
    t.quit()


def split_wide(t):
    """Wide pictures, tables and lines must not make the window wider."""
    t.file("p.svg", '<svg xmlns="http://www.w3.org/2000/svg" width="1500" height="300">'
           '<rect width="1500" height="300" fill="#48c"/><circle cx="1450" cy="150" r="40" fill="red"/></svg>')
    text = ("# Wide\n\n![x](p.svg)\n\n|a|b|c|d|\n|-|-|-|-|\n|" + "|".join(["several words that wrap"] * 4)
            + "|\n\n```\n" + "code " * 60 + "\n```\n")
    t.start(*[t.file(n, text) for n in ("a.md", "b.md", "c.md")])
    t.title("c.md")
    def same_width():
        session.pause(1)
        width = t.js("global.get_window_actors().map(a => a.meta_window.get_frame_rect().width).join()")
        assert width == f'"{session.WIDTH}"', f"the window is {width} wide"
    for name in ("a.md", "b.md", "c.md"):
        t.key("Control+Tab")
        t.title(name)
        t.key("F5")
        session.pause(0.7)
    t.key("Control+\\")
    same_width()
    t.shot("split-wide")
    t.key("Control+\\")
    same_width()
    t.shot("split-wide-off")
    # As narrow as the window gets, with the text again.
    t.key("Control+\\")
    t.key("F5")
    t.js("global.get_window_actors().forEach(a => a.meta_window.move_resize_frame(true, 0, 32, 400, 600))")
    session.pause(1)
    width = int(t.js("global.get_window_actors()[0].meta_window.get_frame_rect().width"))
    t.shot("split-narrow")
    assert width == 400, f"the window is {width} wide"


def split_memory(t):
    """Opening, changing and leaving split view must not keep memory."""
    t.start(*[t.file(n, RUST * 300) for n in ("a.rs", "b.rs", "c.rs")])
    t.title("c.rs")
    single = t.memory()
    t.key("Control+\\")
    print(f"   three files, one shown: {single:.1f} MB, all shown: {t.memory():.1f} MB")

    def rounds(n):
        for _ in range(n):
            t.key("Control+w")
            t.wait(lambda: not any(w.endswith(" - c.rs") for w in t.windows()))
            t.key("Control+Shift+t")
            t.title("c.rs")
            t.key("Control+\\")
            t.key("F7")
            t.key("F7")
            t.key("Control+\\")
    sizes = []
    for _ in range(5):
        rounds(15)
        sizes.append(t.memory())
    print("   MB:", *(f"{s:.1f}" for s in sizes))
    assert steady_growth(sizes) < 3, f"memory grows: {sizes}"


def leaks(t):
    """Memory must not grow while tabs are opened and closed."""
    t.start(t.file("l.rs", RUST * 3000))
    t.title("l.rs")

    def rounds(n):
        for _ in range(n):
            t.key("Control+n")
            if not os.environ.get("UI_RUSH"):
                t.title("new 1")
            t.key("Control+w")
            if not os.environ.get("UI_RUSH"):
                t.title("l.rs")
            t.key("Control+w")
            if not os.environ.get("UI_RUSH"):
                t.title("new 1")
            t.key("Control+Shift+t")
            t.title("l.rs")
    rounds(40)  # until GTK has filled its caches
    before = t.memory()
    rounds(40)
    after = t.memory()
    for _ in range(int(os.environ.get("UI_MORE", 0))):
        rounds(40)
        print(f"   {t.memory():.1f} MB")
    print(f"   {before:.1f} MB, after opening and closing 80 tabs {after:.1f} MB")
    assert after - before < 4, "memory grows"


RUST = """//! Sample
use std::io;

/* a comment over
   two lines */
#[derive(Debug)]
struct Point<'a> { name: &'a str, x: f64 }

fn main() -> io::Result<()> {
    let p = Point { name: "tab\\t", x: 1.5e3 };
    println!("{p:?} {}", true);
    Ok(())
}
"""
HTML = """<!DOCTYPE html>
<html lang="en"><head>
<style>
  p.big { color: #336699; margin: 0 1em; }
</style>
<script>
  const re = /ab+c/i;  // comment
  let s = `sum ${1 + 2}`;
</script></head>
<body><p class="big">Text &amp; more</p></body></html>
"""


def colours(t):
    t.start(t.file("sample.rs", RUST), t.file("page.html", HTML))
    t.title("page.html")
    t.shot("colours-html")
    t.key("Control+Page_Up")
    t.title("sample.rs")
    session.pause(0.4)
    t.shot("colours-light")
    # A comment that is opened colours everything below; comment marks fit
    # the language.
    t.key("Control+Home")
    t.key("Control+/")
    t.settle(t.files + "/sample.rs", RUST.replace("//! Sample", "! Sample", 1))
    t.key("Control+/")
    t.settle(t.files + "/sample.rs", RUST.replace("//! Sample", "// ! Sample", 1))
    t.key("Control+Home")
    t.type("/*")
    session.pause(0.3)
    t.shot("colours-comment")
    t.quit()


def big_code(t):
    """Jumping to the end of a large source file and typing there."""
    body = "fn f() { let s = \"x\"; } // note\n" * 1_000_000
    p = t.file("big.rs", "/* open\n" + body)
    t.start(p)
    t.title("big.rs")
    session.pause(1)
    t.key("Control+End")
    session.pause(2.5)
    t.shot("big-code")
    t.type("end")
    t.key("Control+s")
    t.expect(p, "/* open\n" + body + "end", 10)
    t.quit()


def finding(t):
    p = t.file("f.txt", "One two\nthree one\nONE once\nlast\n")
    t.start(p)
    t.title("f.txt")
    t.key("Control+f")
    t.type("one")
    session.pause(0.7)
    t.shot("find")
    t.key("Return")   # second match
    session.pause(0.4)
    t.key("Escape")
    t.type("2")
    t.settle(p, "One two\nthree 2\nONE once\nlast\n")
    t.key("F3")
    session.pause(0.4)
    t.type("3")
    t.settle(p, "One two\nthree 2\n3 once\nlast\n")
    t.key("Shift+F3")
    session.pause(0.4)
    t.key("Control+h")
    session.pause(0.5)
    t.shot("replace")
    t.key("Control+a")
    t.type("[a-z]+(e|o)")
    # Turn on regular expressions with the keyboard.
    for _ in range(3):
        t.key("Tab")
    t.type(" ")
    session.pause(0.4)
    t.shot("regex")
    for _ in range(5):
        t.key("Tab")
    session.pause(0.2)
    t.shot("focus")
    t.type("<$1>")
    t.key("Return")  # replaces the current match only
    session.pause(0.5)
    t.settle(p, "<e> two\nthree 2\n3 once\nlast\n")
    t.key("Tab")
    t.key("Tab")
    t.type(" ")
    session.pause(0.6)
    t.settle(p, "<e> t<o>\nth<e> 2\n3 <e>\nlast\n".replace("t<o>", "<o>").replace("th<e>", "<e>"))
    t.key("Escape")
    t.key("Control+z")
    t.settle(p, "<e> two\nthree 2\n3 once\nlast\n")


def next_occurrence(t):
    p = t.file("n.txt", "cat dog cat\ncat\n")
    t.start(p)
    t.title("n.txt")
    for _ in range(3):
        t.key("Control+Shift+d")
        session.pause(0.3)
    t.shot("add-next")
    t.type("cow")
    t.settle(p, "cow dog cow\ncow\n")
    t.key("Control+z")
    t.settle(p, "cat dog cat\ncat\n")
    # More cursors by keyboard: these keys must not be ones that GNOME takes.
    q = t.file("cursors.txt", "one\ntwo\nthree\nfour\n")
    subprocess.run([APP, q], timeout=session.ENDS_WITHIN)
    t.title("cursors.txt")
    session.pause(0.4)
    t.key("Alt+Shift+Page_Down")
    t.key("Alt+Shift+Page_Down")
    session.pause(0.3)
    t.shot("cursors")
    t.type("-")
    t.settle(q, "-one\n-two\n-three\nfour\n")
    t.key("Escape")
    t.key("Control+End")
    t.key("Alt+Shift+Page_Up")
    t.type("+")
    t.settle(q, "-one\n-two\n-three\n+four\n+")


def folder_search(t):
    a, b = t.file("a.txt", "red green\nred\n"), t.file("b.txt", "a red b\n")
    t.file("c.md", "nothing here\n")
    t.start(a)
    t.title("a.txt")
    t.key("Control+Shift+f")
    session.pause(0.5)
    t.type("red")
    t.key("Return")
    session.pause(1)
    t.shot("folder")
    for _ in range(8):
        t.key("Tab")
    t.type("blue")
    t.key("Tab")
    t.key("Return")
    session.pause(1.2)
    t.shot("replace-folder")
    t.expect(b, "a red b\n", 1)
    t.key("Tab")
    t.key("Return")
    t.expect(b, "a blue b\n")
    t.settle(a, "blue green\nblue\n")  # open: changed in its tab
    backups = os.listdir(t.data + "/backups")
    assert any(f.endswith("-b.txt") for f in backups), backups
    t.shot("replaced")
    t.key("Escape")
    t.key("Control+z")
    t.settle(a, "red green\nred\n")


def measure(t):
    """Memory and start time against the targets. UI_BIG names a large file."""
    os.environ.setdefault("GSK_RENDERER", "cairo")  # the same for the blank window
    limits = []

    def limit(what, value, most):
        if value > most:
            limits.append(f"{what}: {value:.0f}, the limit is {most:.0f}")

    def private():
        time.sleep(1.5)
        lines = open(f"/proc/{t.app.pid}/smaps_rollup").read().splitlines()
        return sum(int(l.split()[1]) for l in lines if l.startswith("Private_")) / 1024

    def start(what, *args, app=APP):
        began = time.time()
        t.app = subprocess.Popen([app, *args], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        while not t.windows():
            time.sleep(0.005)
        shown = (time.time() - began) * 1000
        time.sleep(1)
        memory = private()
        print(f"   {what}: window after {shown:.0f} ms, {memory:.1f} MB private")
        limit(what + ", ms to the window", shown, 300)
        return memory

    t.settings("autosave_on_timer = false\n")
    small = [t.file(f"s{i}.rs", RUST * 20) for i in range(10)]
    blank = os.path.join(session.ROOT, "target/release/riskcheck")
    base = 0
    if os.path.exists(blank):
        base = start("blank window", "blank", app=blank)
        t.app.terminate()
        t.app.wait()
    start("empty")
    t.quit()
    start("empty, second start")
    t.quit()
    limit("10 small files, MB", start("10 small files", *small), base + 25)
    t.quit()
    t.settings("restore_session = false\n")
    if os.environ.get("UI_BIG"):
        start("large file", os.environ["UI_BIG"])
        time.sleep(8)
        t.key("Control+End")
        for _ in range(20):
            t.key("Page_Up")
        memory = private()
        print(f"   after reading all of it and scrolling: {memory:.1f} MB private")
        limit("large file, MB", memory, base + 100)
        t.shot("measure")
        t.quit()
    assert not limits, "too slow or too large: " + "; ".join(limits)


def scale_screen(t, scale):
    name, path = "org.gnome.Mutter.DisplayConfig", "/org/gnome/Mutter/DisplayConfig"
    t.js("new Gio.Settings({schema_id: 'org.gnome.mutter'})"
         ".set_strv('experimental-features', ['scale-monitor-framebuffer'])")
    time.sleep(0.5)
    serial, monitors, _, _ = t.call(name, path, name, "GetCurrentState")
    (connector, *_), modes, _ = monitors[0]
    scale = min(modes[0][5], key=lambda s: abs(s - scale))
    config = session.GLib.Variant("(uua(iiduba(ssa{sv}))a{sv})", (
        serial, 1, [(0, 0, scale, 0, True, [(connector, modes[0][0], {})])], {}))
    t.call(name, path, name, "ApplyMonitorsConfig", config)
    time.sleep(1)
    return scale


def fractional(t):
    """Not a test: a picture at 150 % screen scaling."""
    print("   scale", scale_screen(t, 1.5))
    t.app = subprocess.Popen([APP, t.file("s.rs", RUST)])
    t.wait(t.windows)
    time.sleep(1.5)
    t.shot("fractional-" + os.environ.get("GSK_RENDERER", "default"))
    t.app.kill()


def bench(t):
    """Keys and frames against the 16 ms target, with the measure feature."""
    slow = []

    def report(what):
        time.sleep(0.4)
        seen = t.app_log().count("MEASURED")
        t.app.send_signal(10)
        t.wait(lambda: t.app_log().count("MEASURED") == seen + 2, 5, "not a measuring build")
        for l in t.app_log().splitlines()[-2:]:
            _, name, n, p50, p95, top = l.split()
            print(f"{what:22} {name:7} {n:>5}  {p50:>7} {p95:>7} {top:>7}")
            if int(n) == 0 or float(p95) > 16:
                slow.append(f"{what} {name}")

    t.settings("autosave_on_timer = false\nautosave_on_focus_loss = false\n")
    code = t.file("code.rs", RUST * 2000)
    long = t.file("long.txt", "some words é 漢字 and more; " * 40_000)
    big = os.environ.get("UI_BIG")
    print(f"{'':22} {'ms':7} count   median     95%  slowest")
    three = [t.file(f"column{i}.rs", RUST * 2000) for i in range(3)]
    other = RUST.replace("true", "false").replace("tab", "TAB")
    compared = [t.file(f"compared{i}.rs", text * 2000) for i, text in enumerate((RUST, other, RUST))]
    files = [("source code", code), ("three columns", three), ("comparing", compared), ("1 MB line", long)] if not os.environ.get("UI_ONLY_BIG") else []
    for what, path in files + ([("1 GB file", big)] if big else []):
        t.launch(APP, *(path if isinstance(path, list) else [path]))
        time.sleep(9 if path == big else 1)
        if isinstance(path, list):
            t.key("F7" if path is compared else "Control+\\")
            time.sleep(0.5)
        t.app.send_signal(10)  # leave the start out
        time.sleep(0.3)
        t.key("Control+End")
        t.key("Control+Home")
        for _ in range(5):
            t.key("Down")
        t.type("let value = other(1); // text" * 2)
        report(what + ", typing")
        perf = os.environ.get("UI_PERF") and subprocess.Popen(
            ["perf", "record", "-q", "-F", "2000", "-g", "-o", os.environ["UI_PERF"], "-p", str(t.app.pid)],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(0.5)
        x, y = session.WIDTH // 2, session.HEIGHT // 2
        t.move(x, y)
        for i in range(60):
            t.scroll(3 if i < 40 else -3)
        for _ in range(20):
            t.key("Page_Down")
        report(what + ", scrolling")
        if perf:
            perf.send_signal(2)
            perf.wait()
        for _ in range(60):
            t.key("Control+z")
        t.app.kill()
        t.app.wait()
    assert not slow, "over 16 ms: " + ", ".join(slow)


ALL = [typing, mouse, saving, session_restore, opened_once, no_change_is_lost, undone_changes, quit_protects, save_as, large_file, dialogs, themes, colours, big_code, finding, next_occurrence, folder_search, drag_and_drop, input_method, letter_case, overwrite_mode, line_cleanup, hidden_characters, menus, about_at_start, about_placement, shortcuts, menu_entry, fill_lines, properties, preview, preview_links, preview_html, split_view, split_wide, split_memory, compare_files, compare_three, moving_dialogs, high_contrast, leaks]

if __name__ == "__main__":
    session.isolated(os.path.abspath(__file__))
    name = sys.argv[1]
    sys.stdout = open(os.environ["UI_RESULT"], "w", buffering=1)
    test = Test()
    try:
        globals()[name](test)
        if name in ("measure", "bench", "fractional"):
            sys.exit()
        log = [l for l in test.app_log().splitlines()
               if "a11y" not in l and "Lost connection" not in l
               and "measure available space" not in l and l.strip() and "accessib" not in l.lower()]
        assert not log, "messages from the app:\n" + "\n".join(log[:20])
        print("ok", name)
    except Exception as e:
        test.shot("failed-" + name)
        print("FAILED", name, type(e).__name__, e)
        log = [l for l in test.app_log().splitlines() if "a11y" not in l and l.strip()]
        panics = [i for i, l in enumerate(log) if "panicked at" in l]
        print("\n".join(log[panics[0]:panics[0] + 40] if panics else log[-15:]))
        sys.exit(1)
    finally:
        test.close()
