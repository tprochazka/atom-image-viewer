"""Exercise the file chooser, clipboard and playback in a private Wayland session."""

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
from socket import AF_UNIX, socket as unix_socket
import struct
import subprocess
import tempfile
import time

from smoke_linux_package import child_process, eventually, owns_executable, write_fixture


def window_for(node, pid):
    if node.get("pid") == pid and node["type"] in ("con", "floating_con"):
        return node
    for child in node.get("nodes", []) + node.get("floating_nodes", []):
        found = window_for(child, pid)
        if found:
            return found
    return None


def verify(binary, dependencies, scratch):
    # All endpoints are private. Ignore a host display, bus, and GTK profile.
    env = os.environ.copy()
    for name in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DBUS_SESSION_BUS_ADDRESS",
                 "SWAYSOCK", "SESSION_MANAGER", "AT_SPI_BUS_ADDRESS"):
        env.pop(name, None)
    runtime = scratch / "runtime"
    runtime.mkdir(mode=0o700)
    env.update(
        XDG_RUNTIME_DIR=str(runtime),
        XDG_CONFIG_HOME=str(scratch / "config"),
        XDG_DATA_HOME=str(scratch / "data"),
        XDG_CACHE_HOME=str(scratch / "cache"),
        XDG_SESSION_TYPE="wayland",
        XDG_CURRENT_DESKTOP="sway",
        XDG_DESKTOP_PORTAL_DIR=str(dependencies / "usr/share/xdg-desktop-portal/portals"),
        ATOMIMAGEVIEWER_CONFIG_DIR=str(scratch / "viewer"),
        WLR_BACKENDS="headless",
        WLR_RENDERER="pixman",
        WLR_LIBINPUT_NO_DEVICES="1",
        GDK_BACKEND="wayland",
        LIBGL_ALWAYS_SOFTWARE="1",
    )
    if dependencies != Path("/"):
        env["LD_LIBRARY_PATH"] = str(dependencies / "usr/lib/x86_64-linux-gnu")
    portal_config = scratch / "config/xdg-desktop-portal"
    portal_config.mkdir(parents=True)
    (portal_config / "sway-portals.conf").write_text("[preferred]\ndefault=gtk\n", encoding="utf-8")
    sway_config = scratch / "sway.conf"
    sway_config.write_text("xwayland disable\n", encoding="utf-8")
    photos = scratch / "photos"
    photos.mkdir()
    photo = photos / "02-first.png"
    write_fixture(photo, (230, 15, 20))
    selected_photo = photos / "01-chosen.PNG"
    write_fixture(selected_photo, (20, 35, 229))
    profile = scratch / "viewer"
    profile.mkdir()
    (profile / "settings.json").write_text(
        '{"fullscreen": true, "slideshow_seconds": 2}', encoding="utf-8",
    )
    statistics = profile / "view-statistics.json"
    retention_probe = profile / "clipboard-retention.json"
    env["ATOMIMAGEVIEWER_SMITHAY_RETENTION_PROBE"] = str(retention_probe)
    pause_probe = profile / "clipboard-pause"
    pause_probe.mkdir()
    env["ATOMIMAGEVIEWER_SMITHAY_PAUSE_SELECTION"] = str(pause_probe)

    with ExitStack() as processes:
        def start(executable, *args, stdout=None, cwd=scratch):
            log = processes.enter_context((scratch / (Path(executable).name + ".log")).open("wb"))
            process = subprocess.Popen(
                [executable, *args], env=env, stdout=stdout if stdout is not None else log,
                stderr=log, text=stdout == subprocess.PIPE, cwd=cwd,
            )

            def stop():
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(5)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait(5)
                if process.stdout is not None:
                    process.stdout.close()

            processes.callback(stop)
            return process

        def run(*args, check=True):
            return subprocess.run(
                args, env=env, check=check, capture_output=True, text=True, timeout=5,
            )

        def bus_owner(name):
            result = run("gdbus", "call", "--session", "--dest", "org.freedesktop.DBus",
                         "--object-path", "/org/freedesktop/DBus", "--method",
                         "org.freedesktop.DBus.NameHasOwner", name, check=False)
            return result.returncode == 0 and result.stdout.strip() == "(true,)"

        def sway(*args):
            return json.loads(run(dependencies / "usr/bin/swaymsg", *args).stdout)

        def own_window(pid):
            return window_for(sway("-t", "get_tree"), pid)

        bus = start("dbus-daemon", "--session", "--nofork", "--print-address=1", stdout=subprocess.PIPE)
        address = bus.stdout.readline().strip()
        if not address:
            raise RuntimeError("Could not start private session bus")
        env["DBUS_SESSION_BUS_ADDRESS"] = address
        start(dependencies / "usr/bin/sway", "-c", sway_config)
        socket = eventually(
            lambda: next((path for path in runtime.glob("wayland-*") if path.is_socket()), None),
            "Private Wayland socket missing",
        )
        env["WAYLAND_DISPLAY"] = socket.name
        env["SWAYSOCK"] = str(eventually(
            lambda: next((path for path in runtime.glob("sway-ipc.*.sock") if path.is_socket()), None),
            "Private Sway IPC socket missing",
        ))
        wtype = dependencies / "usr/bin/wtype"
        # Headless Sway needs a keyboard before the client binds its Wayland seat.
        start(wtype, "-s", "60000")
        run("gsettings", "set", "org.gtk.Settings.FileChooser", "startup-mode", "cwd")
        gtk = start(dependencies / "usr/libexec/xdg-desktop-portal-gtk", cwd=photos)
        eventually(lambda: bus_owner("org.freedesktop.impl.portal.desktop.gtk"), "GTK backend missing")
        portal = start(dependencies / "usr/libexec/xdg-desktop-portal")
        eventually(lambda: bus_owner("org.freedesktop.portal.Desktop"), "XDG portal missing")
        documents = runtime / "doc"
        def detach_document_portal():
            if documents.is_mount():
                run("fusermount3", "-u", documents, check=False)
        processes.callback(detach_document_portal)
        viewer = start(binary, photo)
        viewer_window = eventually(
            lambda: window if (window := own_window(viewer.pid)) and window["fullscreen_mode"] else None,
            "Native Wayland viewer did not enter fullscreen",
        )
        def views():
            try:
                return json.loads(statistics.read_text(encoding="utf-8"))["total"]
            except FileNotFoundError:
                return 0

        def click(x, y):
            sway("seat", "seat0", "cursor", "set", str(x), str(y))
            sway("seat", "seat0", "cursor", "press", "button1")
            sway("seat", "seat0", "cursor", "release", "button1")

        def open_picker():
            sway(f"[con_id={viewer_window['id']}]", "focus")
            run(wtype, "-M", "ctrl", "o", "-m", "ctrl")
            helper = eventually(lambda: child_process(viewer.pid, binary.name), "Viewer chooser did not start")
            window = eventually(
                lambda: window if (window := own_window(gtk.pid)) and window["visible"] else None,
                "GTK portal chooser was hidden behind the fullscreen viewer",
            )
            if not own_window(viewer.pid)["fullscreen_mode"]:
                raise RuntimeError("Opening the chooser switched the viewer out of fullscreen")
            if child_process(helper, "zenity") is not None:
                raise RuntimeError("The chooser unexpectedly fell back to Zenity")
            # Sway's focus policy can require a click even for a visible dialog.
            rect = window["rect"]
            click(rect["x"] + rect["width"] * 3 // 4, rect["y"] + rect["height"] // 3)
            eventually(lambda: (own_window(gtk.pid) or {}).get("focused"), "Visible portal chooser could not take focus")
            return helper, window["id"]

        eventually(lambda: views() == 1, "First photo was not displayed")
        canceled, cancel_window = open_picker()
        sway(f"[con_id={cancel_window}]", "kill")
        eventually(lambda: not owns_executable(canceled, binary), "Cancel left the helper running")
        if views() != 1:
            raise RuntimeError("Cancel changed the displayed photo")

        accepted, _ = open_picker()
        # GTK in cwd mode selects the first entry, which is the other fixture.
        run(wtype, "-s", "600", "-k", "Return")
        eventually(lambda: not owns_executable(accepted, binary), "Confirm left the helper running")
        eventually(lambda: views() == 2, "Confirmed photo was not displayed")

        sway(f"[con_id={viewer_window['id']}]", "focus")
        # The real view must publish both representations, then allow its
        # text field to paste and replace the image offer with plain text.
        def clipboard_text(mime):
            probe = run("wl-paste", "--no-newline", "--type", mime, check=False)
            return probe.stdout if probe.returncode == 0 else None

        run(wtype, "-M", "ctrl", "c", "-m", "ctrl")
        eventually(
            lambda: (clipboard_text("text/uri-list") or "").splitlines()
            == [selected_photo.as_uri()],
            "The viewer did not publish the exact original path",
        )
        png = subprocess.check_output(["wl-paste", "--type", "image/png"], env=env, timeout=5)
        if png[:8] != b"\x89PNG\r\n\x1a\n" or struct.unpack_from(">II", png, 16) != (640, 480):
            raise RuntimeError("The viewer clipboard did not provide the expected PNG")

        # Exercise ordinary repeated copies with real focus changes between
        # two Wayland windows. The compositor owns selection replacement; the
        # opt-in library probe reports only live source counts and payload sizes.
        sway("workspace", "number", "2")
        focus_probe = start("zenity", "--info", "--text=Clipboard retention focus probe")
        focus_window = eventually(
            lambda: window if (window := own_window(focus_probe.pid)) and window["visible"] else None,
            "The Wayland focus probe window did not appear",
        )

        def retention():
            try:
                return json.loads(retention_probe.read_text(encoding="utf-8"))
            except (FileNotFoundError, json.JSONDecodeError):
                return None

        before_retention = eventually(retention, "The clipboard retention probe did not publish")
        for _ in range(32):
            sway("workspace", "number", "2")
            sway(f"[con_id={focus_window['id']}]", "focus")
            eventually(lambda: (own_window(focus_probe.pid) or {}).get("focused"), "The synthetic Wayland window did not take focus")
            sway("workspace", "number", "1")
            sway(f"[con_id={viewer_window['id']}]", "focus")
            eventually(lambda: (own_window(viewer.pid) or {}).get("focused"), "The viewer did not regain Wayland focus")
            if not (own_window(viewer.pid) or {}).get("fullscreen_mode"):
                raise RuntimeError("The viewer left fullscreen during clipboard focus changes")
            run(wtype, "-M", "ctrl", "c", "-m", "ctrl")
            eventually(
                lambda: (current := retention())
                and current["publications"] > before_retention["publications"],
                "A focused ordinary copy did not publish a Wayland source",
            )
            before_retention = retention()
        eventually(
            lambda: (clipboard_text("text/uri-list") or "").splitlines() == [selected_photo.as_uri()],
            "The final ordinary photo copy never became active",
        )
        time.sleep(0.5)
        final_retention = retention()
        if final_retention["publications"] < 33:
            raise RuntimeError("The clipboard retention probe missed repeated copies")
        print(json.dumps({
            "wayland_clipboard_retention": {
                "focus_changes_and_copies": 32,
                "retained_sources": final_retention["retained_sources"],
                "retained_payload_bytes": final_retention["retained_payload_bytes"],
                "publications": final_retention["publications"],
                "cancellations": final_retention["cancellations"],
                "compositor": "Sway headless",
            }
        }, sort_keys=True))

        # Pause one ordinary photo copy while an independent clipboard client
        # publishes its own regular text selection on the same seat.
        competing_text = "ordinary competing Wayland copy"
        competing_mime = "text/plain;charset=utf-8"
        retention_before_pause = retention()
        (pause_probe / "request").write_text("pause next ordinary viewer copy", encoding="utf-8")
        sway("workspace", "number", "1")
        sway(f"[con_id={viewer_window['id']}]", "focus")
        eventually(lambda: (own_window(viewer.pid) or {}).get("focused"), "The viewer did not take focus for the scheduled copy")
        run(wtype, "-M", "ctrl", "c", "-m", "ctrl")
        eventually(lambda: (pause_probe / "reached").is_file(), "The viewer copy did not reach the scheduled selection pause")
        try:
            sway("workspace", "number", "2")
            sway(f"[con_id={focus_window['id']}]", "focus")
            eventually(lambda: (own_window(focus_probe.pid) or {}).get("focused"), "The competing workspace did not take focus")
            competing_owner = start("wl-copy", "--foreground", "--type", competing_mime, competing_text)
            eventually(
                lambda: clipboard_text(competing_mime) == competing_text,
                "The competing clipboard client did not own the clipboard",
            )
        finally:
            (pause_probe / "resume").write_text("resume", encoding="utf-8")
        eventually(lambda: (pause_probe / "resumed").is_file(), "The viewer selection worker did not resume")
        resume_reached = (pause_probe / "resumed").read_text(encoding="utf-8") == "true"
        eventually(
            lambda: (current := retention())
            and current["publications"] > retention_before_pause["publications"],
            "The resumed viewer selection was not recorded",
        )
        time.sleep(1.0)
        settled_retention = retention()
        active_competing_clipboard = clipboard_text(competing_mime) == competing_text
        sway("workspace", "number", "1")
        sway(f"[con_id={viewer_window['id']}]", "focus")
        run(wtype, "-M", "ctrl", "c", "-m", "ctrl")
        eventually(
            lambda: (current := retention())
            and current["publications"] > settled_retention["publications"],
            "The fresh viewer copy was not recorded after the scheduled selection",
        )
        eventually(lambda: competing_owner.poll() is not None, "The fresh viewer copy did not replace the competing text")
        eventually(
            lambda: (clipboard_text("text/uri-list") or "").splitlines() == [selected_photo.as_uri()],
            "The fresh viewer copy did not publish the photo URI",
        )
        fresh_png = subprocess.check_output(["wl-paste", "--type", "image/png"], env=env, timeout=5)
        if fresh_png[:8] != b"\x89PNG\r\n\x1a\n" or struct.unpack_from(">II", fresh_png, 16) != (640, 480):
            raise RuntimeError("The fresh viewer selection did not restore the expected PNG")
        time.sleep(1.0)
        settled_after_fresh_copy = retention()
        stale_selection_declined = (
            active_competing_clipboard
            and resume_reached
            and settled_after_fresh_copy["retained_sources"] > retention_before_pause["retained_sources"]
        )
        print(json.dumps({
            "wayland_stale_selection_schedule": {
                "delayed_selection_declined": bool(active_competing_clipboard and resume_reached),
                "additional_source_retained": bool(stale_selection_declined),
                "selection_pause_resumed": resume_reached,
                "active_clipboard_remained_competing_text": active_competing_clipboard,
                "retained_sources_before": retention_before_pause["retained_sources"],
                "retained_sources_after_fresh_viewer_copy": settled_after_fresh_copy["retained_sources"],
                "retained_payload_bytes_after_fresh_viewer_copy": settled_after_fresh_copy["retained_payload_bytes"],
                "publications": settled_after_fresh_copy["publications"],
                "cancellations": settled_after_fresh_copy["cancellations"],
                "compositor": "Sway headless",
            }
        }, sort_keys=True))
        if not (active_competing_clipboard and resume_reached):
            raise RuntimeError("The delayed Wayland selection was not declined in the test")
        if settled_after_fresh_copy["retained_sources"] != 1:
            raise RuntimeError("The declined source survived the next accepted photo copy")
        sway(f"[con_id={focus_window['id']}]", "kill")
        eventually(lambda: focus_probe.poll() is not None, "Could not close the focus probe window")

        run(wtype, "-k", "F2")
        text_mime = "text/plain;charset=utf-8"
        draft = "Příliš žluťoučký název"
        owner = start("wl-copy", "--foreground", "--type", text_mime, draft)
        eventually(lambda: clipboard_text(text_mime) == draft, "Could not publish test text")
        run(wtype, "-s", "350", "-M", "ctrl", "a", "v", "-m", "ctrl")
        run(wtype, "-s", "400", "-M", "ctrl", "a", "c", "-m", "ctrl")
        eventually(lambda: owner.poll() is not None, "Copy from the rename input did not replace the selection")
        if clipboard_text(text_mime) != draft or clipboard_text("text/uri-list") is not None:
            raise RuntimeError("The rename input did not round-trip the text")
        run(wtype, "-k", "Escape")
        if not selected_photo.is_file() or views() != 2:
            raise RuntimeError("Canceling the rename changed the source photo")

        # A virtual Wayland keyboard can send distinct Play and Pause keysyms.
        # Play has to advance within the open folder and Pause must stop the timer.
        run(wtype, "-k", "XF86AudioPlay")
        eventually(lambda: views() == 3, "Wayland Media Play did not start playback")
        run(wtype, "-k", "XF86AudioPause")
        run(wtype, "-s", "2600")
        if views() != 3:
            raise RuntimeError("Wayland Media Pause did not stop playback")

        external = scratch / "from another folder"
        external.mkdir()
        dropped = external / "žluťoučká fotka.png"
        write_fixture(dropped, (18, 220, 48))

        # The Sway cursor commands can move and focus windows even when the
        # headless Wayland seat has no pointer. A private WayVNC connection
        # supplies a real virtual pointer to both Wayland clients.
        pointer_path = runtime / "pointer.sock"
        start("wayvnc", "--unix-socket", pointer_path)
        eventually(pointer_path.is_socket, "WayVNC did not create its private socket")
        pointer = processes.enter_context(unix_socket(AF_UNIX))
        pointer.settimeout(4)
        pointer.connect(str(pointer_path))
        stream = processes.enter_context(pointer.makefile("rb"))
        version = stream.read(12)
        if version != b"RFB 003.008\n":
            raise RuntimeError(f"Unexpected WayVNC protocol: {version!r}")
        pointer.sendall(version)
        security_count = int.from_bytes(stream.read(1))
        if 1 not in stream.read(security_count):
            raise RuntimeError("The private WayVNC socket did not offer the expected no-auth mode")
        pointer.sendall(b"\x01")
        if stream.read(4) != bytes(4):
            raise RuntimeError("WayVNC did not accept the private pointer connection")
        pointer.sendall(b"\x01")
        display = stream.read(24)
        stream.read(struct.unpack_from(">I", display, 20)[0])

        def pointer_at(x, y, pressed):
            pointer.sendall(struct.pack(">BBHH", 5, int(pressed), x, y))

        source = start("/usr/bin/python3", Path(__file__).with_name("wayland_drop_source.py"), dropped)
        sway(f"[con_id={viewer_window['id']}]", "fullscreen", "disable")
        drag_window = eventually(
            lambda: window if (window := own_window(source.pid)) and window["visible"] else None,
            "The GTK drag source was not visible",
        )
        origin = drag_window["rect"]
        def tiled_viewer():
            window = own_window(viewer.pid)
            if window and window["visible"] and not window["fullscreen_mode"]:
                box = window["rect"]
                if box["x"] + box["width"] <= origin["x"] or origin["x"] + origin["width"] <= box["x"]:
                    return box
            return None

        destination = eventually(tiled_viewer, "The viewer and drag source did not tile side by side")
        start_x = origin["x"] + origin["width"] // 2
        start_y = origin["y"] + origin["height"] // 2
        end_x = destination["x"] + destination["width"] // 2
        end_y = destination["y"] + destination["height"] // 2
        pointer_at(start_x, start_y, False)
        time.sleep(0.15)
        pointer_at(start_x, start_y, True)
        try:
            time.sleep(0.1)
            start_y += 24
            pointer_at(start_x, start_y, True)
            time.sleep(0.2)
            for step in range(1, 21):
                x = start_x + (end_x - start_x) * step // 20
                y = start_y + (end_y - start_y) * step // 20
                pointer_at(x, y, True)
                time.sleep(0.035)
            time.sleep(0.12)
        finally:
            pointer_at(end_x, end_y, False)
        eventually(lambda: views() == 4, "The viewer did not open the dragged photo")
        sway(f"[con_id={viewer_window['id']}]", "focus")
        run(wtype, "-M", "ctrl", "c", "-m", "ctrl")
        eventually(
            lambda: (clipboard_text("text/uri-list") or "").splitlines() == [dropped.as_uri()],
            "The viewer did not open the exact dragged path",
        )
        if not dropped.is_file():
            raise RuntimeError("Dragging with Copy removed the source")
        sway(f"[con_id={drag_window['id']}]", "kill")
        sway(f"[con_id={viewer_window['id']}]", "fullscreen", "enable")

        helper, _ = open_picker()
        sway(f"[con_id={viewer_window['id']}]", "kill")
        if viewer.wait(10) != 0:
            raise RuntimeError("Viewer did not close normally")
        eventually(lambda: not owns_executable(helper, binary), "Picker helper outlived viewer")
        eventually(lambda: not own_window(gtk.pid), "Wayland portal window outlived viewer")
        if gtk.poll() is not None or portal.poll() is not None:
            raise RuntimeError("Viewer shutdown also stopped the desktop portal")
        print("Wayland file drop, clipboard, Play/Pause and the fullscreen portal chooser passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--dependency-root", type=Path, default=Path("/"))
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="atomviewer-wayland-portal-") as directory:
        scratch = Path(directory)
        try:
            verify(args.binary.resolve(), args.dependency_root.resolve(), scratch)
        except Exception:
            for log in sorted(scratch.glob("*.log")):
                print(log.name, log.read_text(encoding="utf-8", errors="replace"), sep="\n")
            raise


if __name__ == "__main__":
    main()
