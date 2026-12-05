"""GTK source for the native Wayland package smoke test."""

from pathlib import Path
import sys

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, Gtk


def main(path):
    uri = path.resolve().as_uri()
    window = Gtk.Window(title="Photo drop test source")
    source = Gtk.EventBox()
    source.add(Gtk.Label(label="Drag the test photo from this window"))
    source.drag_source_set(
        Gdk.ModifierType.BUTTON1_MASK,
        [Gtk.TargetEntry.new("text/uri-list", 0, 0)],
        Gdk.DragAction.COPY,
    )
    source.connect(
        "drag-data-get",
        lambda _widget, _context, selection, _info, _timestamp: selection.set_uris([uri]),
    )
    window.add(source)
    window.connect("destroy", Gtk.main_quit)
    window.show_all()
    Gtk.main()


if __name__ == "__main__":
    main(Path(sys.argv[1]))
