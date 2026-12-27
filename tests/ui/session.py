"""Runs the app in an invisible GNOME session and drives it with real input.

Nothing here touches the user's desktop, settings or files: the session has its
own D-Bus, its own virtual screen and its own home folders.
"""
import json, os, shutil, subprocess, sys, tempfile, time
import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
WIDTH, HEIGHT = map(int, os.environ.get("UI_SIZE", "1200x800").split("x"))
KEYS = {"Return": 0xFF0D, "Tab": 0xFF09, "Escape": 0xFF1B, "BackSpace": 0xFF08, "Delete": 0xFFFF, "Insert": 0xFF63,
        "Left": 0xFF51, "Up": 0xFF52, "Right": 0xFF53, "Down": 0xFF54, "Page_Up": 0xFF55,
        "Page_Down": 0xFF56, "End": 0xFF57, "Home": 0xFF50, "Shift": 0xFFE1, "Control": 0xFFE3,
        "Alt": 0xFFE9, **{f"F{i}": 0xFFBD + i for i in range(1, 13)}}
# Limits are for a computer that is busy with other work, too. They cost no
# time when all is well: a test goes on as soon as it sees what it waits for.
PATIENCE = 3
# For programs that must end by themselves, in seconds.
ENDS_WITHIN = 30
# For a whole scenario, in seconds.
SCENARIO_LIMIT = 300

BUTTONS = {"left": 0x110, "right": 0x111, "middle": 0x112}


def pause(seconds):
    """Gives the app time to react where nothing can be waited for: half as
    much again as `seconds`, and up to three times as much on a busy computer."""
    try:
        # Percent of the last 10 seconds in which programs waited for a processor.
        waiting = float(open("/proc/pressure/cpu").read().split("avg10=")[1].split()[0])
    except (OSError, IndexError, ValueError):
        waiting = 100 * max(0, os.getloadavg()[0] / os.cpu_count() - 0.5)
    time.sleep(seconds * (1.5 + min(waiting / 25, 1.5)))


def isolated(script):
    """Restarts `script` inside a private D-Bus session with private folders."""
    if os.environ.get("EDITOR_UI_TEST"):
        return
    home = tempfile.mkdtemp(prefix="editor-ui-")
    run = os.path.join(home, "run")
    os.mkdir(run, 0o700)
    env = {k: v for k, v in os.environ.items()
           if k in ("PATH", "LANG", "GSK_RENDERER") or k.startswith("UI_")}
    env.update(EDITOR_UI_TEST=home, HOME=home, XDG_RUNTIME_DIR=run, GSETTINGS_BACKEND="memory",
               XDG_CONFIG_HOME=home + "/config", XDG_DATA_HOME=home + "/data",
               GDK_DEBUG="no-portals", XDG_CACHE_HOME=home + "/cache", XDG_CURRENT_DESKTOP="GNOME", NO_AT_BRIDGE="0")
    try:
        # Services started by the session inherit our output, so everything
        # goes to files; `script` prints its results to the file named here.
        env["UI_RESULT"] = home + "/result"
        with open(home + "/services.log", "w") as noise:
            r = subprocess.run(["timeout", "-k", "5", str(SCENARIO_LIMIT), "dbus-run-session", "--",
                                sys.executable, script, *sys.argv[1:]],
                               env=env, stdin=subprocess.DEVNULL, stdout=noise, stderr=noise)
        text = lambda name: open(home + name, errors="replace").read() if os.path.exists(home + name) else ""
        print(text("/result"), end="")
        if r.returncode and "FAILED" not in text("/result"):
            print("FAILED", *sys.argv[1:], "exit code", r.returncode)
            for name in ("/services.log", "/shell.log"):
                print(name, *text(name).splitlines()[-25:], sep="\n  ")
    finally:
        end_processes(home)
        # The document portal and gvfs may have mounted their folders here.
        for name in ("doc", "gvfs"):
            subprocess.run(["fusermount3", "-uz", os.path.join(run, name)], stderr=subprocess.DEVNULL)
        shutil.rmtree(home, ignore_errors=True)
    sys.exit(r.returncode)


def end_processes(home):
    """Ends what this session started, and nothing else: only its processes
    carry the name of its unique folder in their environment."""
    mark = f"EDITOR_UI_TEST={home}".encode()
    for pid in filter(str.isdigit, os.listdir("/proc")):
        try:
            if mark in open(f"/proc/{pid}/environ", "rb").read().split(b"\0"):
                os.kill(int(pid), 9)
        except OSError:
            pass


# Tooltips and menus have actors as well, but are no windows of their own.
WINDOWS = ("global.get_window_actors().map(a => a.meta_window)"
           ".filter(w => [0, 3, 4].includes(w.window_type))")


class Session:
    def __init__(self):
        self.home = os.environ["EDITOR_UI_TEST"]
        self.log = open(self.home + "/shell.log", "w")
        self.shell = subprocess.Popen(
            ["gnome-shell", "--headless", "--unsafe-mode", "--wayland-display=ui-test",
             f"--virtual-monitor={WIDTH}x{HEIGHT}"], stdout=self.log, stderr=self.log)
        os.environ["WAYLAND_DISPLAY"] = "ui-test"
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.wait(lambda: self.js("true") == "true", 30, "GNOME Shell did not start")
        # Skip the welcome dialog and the overview shown at first login.
        self.js("global.settings.set_string('welcome-dialog-last-shown-version', '999')")
        self.wait(lambda: self.js("Main.layoutManager._startingUp") == "false", 20)
        self.js("Main.welcomeDialog?.close(); Main.overview.hide()")
        self.wait(lambda: self.js("Main.overview.visible") == "false", 10)
        path = self.call("org.gnome.Mutter.RemoteDesktop", "/org/gnome/Mutter/RemoteDesktop",
                         "org.gnome.Mutter.RemoteDesktop", "CreateSession")[0]
        self.input = lambda m, sig, *a: self.call(
            "org.gnome.Mutter.RemoteDesktop", path, "org.gnome.Mutter.RemoteDesktop.Session", m,
            GLib.Variant(sig, a) if sig else None)
        self.input("Start", None)
        # The first events only create the virtual keyboard and mouse.
        self.key("Shift")
        self.move(WIDTH // 2, HEIGHT // 2)
        time.sleep(0.3)
        self.app = None

    def call(self, name, path, iface, method, args=None):
        return self.bus.call_sync(name, path, iface, method, args, None, 0, 10000, None).unpack()

    def js(self, code):
        try:
            ok, out = self.call("org.gnome.Shell", "/org/gnome/Shell", "org.gnome.Shell", "Eval",
                                GLib.Variant("(s)", (code,)))
            return out if ok else None
        except GLib.Error:
            return None

    def wait(self, check, seconds=10, message="timed out"):
        end = time.time() + seconds * PATIENCE
        while time.time() < end:
            value = check()
            if value:
                return value
            time.sleep(0.05)
        self.screenshot(os.path.join(ROOT, "target", "ui-failure.png"))
        raise AssertionError(message)

    def launch(self, exe, *args, env=None):
        self.app = subprocess.Popen([exe, *args], env={**os.environ, **(env or {})},
                                    stdout=open(self.home + "/app.log", "a"),
                                    stderr=subprocess.STDOUT)
        self.wait(self.windows, 15, "no window appeared")
        self.place()

    def place(self):
        """Puts the window at a known place, below the top bar."""
        def placed():
            self.js("global.get_window_actors().forEach(a => { let w = a.meta_window;"
                    " if (a.mapped) { w.move_resize_frame(true, 0, 32, %d, %d); w.activate(0); }})" % (WIDTH, HEIGHT - 32))
            time.sleep(0.15)
            return self.js("global.get_window_actors().some(a => a.mapped && a.meta_window.has_focus()"
                           " && a.meta_window.get_frame_rect().width == %d" % WIDTH +
                           " && a.meta_window.get_frame_rect().y == 32)") == "true"
        self.wait(placed, 10, "the window could not be placed")
        time.sleep(0.3)

    def windows(self):
        """Titles of the normal windows and dialogs."""
        out = self.js(f"JSON.stringify({WINDOWS}.map(w => w.title))")
        return json.loads(json.loads(out)) if out else []

    def key(self, combo):
        """For example 'Control+Shift+s' or 'Down'."""
        *mods, last = combo.split("+") if combo != "+" else ["+"]
        codes = [KEYS[m] for m in mods] + [KEYS.get(last) or keysym(last)]
        for c in codes:
            self.input("NotifyKeyboardKeysym", "(ub)", c, True)
        for c in reversed(codes):
            self.input("NotifyKeyboardKeysym", "(ub)", c, False)
        time.sleep(0.03)

    def type(self, text):
        for ch in text:
            self.key({"\n": "Return", "\t": "Tab"}.get(ch, ch))

    def move(self, x, y):
        # Go through the bottom left; the top left opens the overview.
        self.input("NotifyPointerMotionRelative", "(dd)", 0.0, 9999.0)
        self.input("NotifyPointerMotionRelative", "(dd)", -9999.0, 0.0)
        self.input("NotifyPointerMotionRelative", "(dd)", float(x), float(y - HEIGHT + 1))
        time.sleep(0.05)

    def button(self, down, name="left"):
        self.input("NotifyPointerButton", "(ib)", BUTTONS[name], down)
        time.sleep(0.03)

    def hold(self, mod, down):
        self.input("NotifyKeyboardKeysym", "(ub)", KEYS[mod], down)
        time.sleep(0.03)

    def click(self, x, y, times=1, name="left"):
        self.move(x, y)
        for _ in range(times):
            self.button(True, name)
            self.button(False, name)

    def activate(self, x, y, title):
        """Clicks until the file `title` is the one in use. A click is lost
        while the window is still arranging its columns."""
        for _ in range(5):
            self.click(x, y)
            end = time.time() + 2
            while time.time() < end:
                if any(w.endswith(" - " + title) for w in self.windows()):
                    return pause(0.1)
                time.sleep(0.05)
        raise AssertionError(f"a click at {x}, {y} does not activate {title}: {self.windows()}")

    def drag(self, x0, y0, x1, y1):
        self.move(x0, y0)
        self.button(True)
        for i in range(1, 9):
            self.input("NotifyPointerMotionRelative", "(dd)", (x1 - x0) / 8, (y1 - y0) / 8)
            time.sleep(0.02)
        self.button(False)

    def scroll(self, steps):
        self.input("NotifyPointerAxisDiscrete", "(ui)", 0, steps)
        time.sleep(0.05)

    def screenshot(self, path):
        time.sleep(0.3)
        try:
            self.call("org.gnome.Shell.Screenshot", "/org/gnome/Shell/Screenshot",
                      "org.gnome.Shell.Screenshot", "Screenshot",
                      GLib.Variant("(bbs)", (False, False, path)))
        except GLib.Error as e:
            print("screenshot failed:", e.message)

    def app_log(self):
        return open(self.home + "/app.log").read()

    def close(self):
        for p in (self.app, self.shell):
            if p and p.poll() is None:
                p.terminate()
                try:
                    p.wait(5)
                except subprocess.TimeoutExpired:
                    p.kill()


def keysym(ch):
    code = ord(ch)
    return code if code < 0x100 else 0x01000000 | code
