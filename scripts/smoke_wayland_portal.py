"""Exercise a real XDG file chooser in a private Wayland compositor and bus."""

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import subprocess
import tempfile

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
        XDG_CURRENT_DESKTOP="GNOME",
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
    (portal_config / "portals.conf").write_text("[preferred]\ndefault=gtk\n", encoding="utf-8")
    sway_config = scratch / "sway.conf"
    sway_config.write_text("xwayland disable\n", encoding="utf-8")
    photo = scratch / "first.png"
    write_fixture(photo, (230, 15, 20))
    profile = scratch / "viewer"
    profile.mkdir()
    (profile / "settings.json").write_text('{"fullscreen": false}', encoding="utf-8")
    statistics = profile / "view-statistics.json"

    with ExitStack() as processes:
        def start(executable, *args, stdout=None):
            log = processes.enter_context((scratch / (Path(executable).name + ".log")).open("wb"))
            process = subprocess.Popen(
                [executable, *args], env=env, stdout=stdout if stdout is not None else log,
                stderr=log, text=stdout == subprocess.PIPE,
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
        gtk = start(dependencies / "usr/libexec/xdg-desktop-portal-gtk")
        eventually(lambda: bus_owner("org.freedesktop.impl.portal.desktop.gtk"), "GTK backend missing")
        portal = start(dependencies / "usr/libexec/xdg-desktop-portal")
        eventually(lambda: bus_owner("org.freedesktop.portal.Desktop"), "XDG portal missing")
        viewer = start(binary, photo)
        viewer_window = eventually(lambda: own_window(viewer.pid), "Native Wayland viewer missing")
        def views():
            try:
                return json.loads(statistics.read_text(encoding="utf-8"))["total"]
            except FileNotFoundError:
                return 0

        def open_picker():
            sway(f"[con_id={viewer_window['id']}]", "focus")
            run(wtype, "-M", "ctrl", "o", "-m", "ctrl")
            helper = eventually(lambda: child_process(viewer.pid, binary.name), "Viewer chooser did not start")
            window = eventually(lambda: own_window(gtk.pid), "GTK portal did not show a chooser on Wayland")
            if child_process(helper, "zenity") is not None:
                raise RuntimeError("The chooser unexpectedly fell back to Zenity")
            return helper, window["id"]

        eventually(lambda: views() == 1, "First photo was not displayed")
        canceled, cancel_window = open_picker()
        sway(f"[con_id={cancel_window}]", "kill")
        eventually(lambda: not owns_executable(canceled, binary), "Cancel left the helper running")
        if views() != 1:
            raise RuntimeError("Cancel changed the displayed photo")

        helper, _ = open_picker()
        sway(f"[con_id={viewer_window['id']}]", "kill")
        if viewer.wait(10) != 0:
            raise RuntimeError("Viewer did not close normally")
        eventually(lambda: not owns_executable(helper, binary), "Picker helper outlived viewer")
        eventually(lambda: not own_window(gtk.pid), "Wayland portal window outlived viewer")
        if gtk.poll() is not None or portal.poll() is not None:
            raise RuntimeError("Viewer shutdown also stopped the desktop portal")
        print("Wayland GTK portal chooser canceled and closed with the viewer")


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
