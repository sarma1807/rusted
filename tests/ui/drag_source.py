"""A window to drag files from: drag_source.py FILE..."""
import sys, gi
gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
from gi.repository import Gdk, Gio, GObject, Gtk


def activate(app):
    window = Gtk.ApplicationWindow(application=app, title="drag source")
    source = Gtk.DragSource(actions=Gdk.DragAction.COPY)
    files = Gdk.FileList.new_from_list([Gio.File.new_for_path(p) for p in sys.argv[1:]])
    value = GObject.Value(Gdk.FileList, files)
    source.connect("prepare", lambda *_: Gdk.ContentProvider.new_for_value(value))
    window.add_controller(source)
    window.present()


app = Gtk.Application(application_id="org.example.DragSource")
app.connect("activate", activate)
app.run([])
