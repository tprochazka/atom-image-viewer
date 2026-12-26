"""Verify the installed Linux viewer through its desktop file on a private Xvfb display."""

import argparse
import ctypes as c
import json
import os
from pathlib import Path
import signal
import struct
import subprocess
import time
import zlib


PROJECT = Path(__file__).resolve().parents[1]
APP = json.loads((PROJECT / "app-identity.json").read_text(encoding="utf-8"))
COLORS = ((242, 25, 30), (23, 45, 237))


def write_fixture(path, color):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    width, height = 640, 480
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    rows = (b"\x00" + bytes(color) * width) * height
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")
    )


def eventually(check, reason, seconds=15):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        result = check()
        if result:
            return result
        time.sleep(0.1)
    raise RuntimeError(reason)


def horizontal_rgb(window, fractions):
    capture = subprocess.run(
        ["xwd", "-silent", "-id", window],
        capture_output=True, check=True, timeout=5,
    ).stdout
    header = struct.unpack_from(">25I", capture)
    header_size, width, height = header[0], header[4], header[5]
    pixel_bytes, stride, colormap_size = header[11] // 8, header[12], header[19]
    row = header_size + colormap_size * 12 + height // 2 * stride
    byte_order = "little" if header[7] == 0 else "big"
    masks = [(mask, (mask & -mask).bit_length() - 1) for mask in header[14:17]]
    for fraction in fractions:
        offset = row + int(width * fraction) * pixel_bytes
        pixel = int.from_bytes(capture[offset:offset + pixel_bytes], byte_order)
        yield tuple(round(((pixel & mask) >> shift) * 255 / (mask >> shift)) for mask, shift in masks)


def center_rgb(window):
    return next(horizontal_rgb(window, (0.5,)))


def own_window(executable):
    windows = subprocess.run(
        ["xdotool", "search", "--onlyvisible", "--name", APP["display_name"]],
        capture_output=True, text=True, timeout=5,
    )
    for window in windows.stdout.splitlines():
        result = subprocess.run(
            ["xdotool", "getwindowpid", window], capture_output=True, text=True, timeout=5
        )
        if result.returncode == 0 and result.stdout.strip().isdigit():
            pid = int(result.stdout.strip())
            if owns_executable(pid, executable):
                return window, pid
    return None


def owns_executable(pid, executable):
    try:
        return (Path("/proc") / str(pid) / "exe").samefile(executable)
    except FileNotFoundError:
        return False


def close_window(window):
    """Send the same X11 close request as a window manager, without taking focus."""
    class ClientMessage(c.Structure):
        _fields_ = [
            ("type", c.c_int), ("serial", c.c_ulong), ("send_event", c.c_int),
            ("display", c.c_void_p), ("window", c.c_ulong), ("message_type", c.c_ulong),
            ("format", c.c_int), ("data", c.c_long * 5),
        ]

    class Event(c.Union):
        _fields_ = [("message", ClientMessage), ("padding", c.c_long * 24)]

    x11 = c.CDLL("libX11.so.6")
    x11.XOpenDisplay.argtypes = [c.c_char_p]
    x11.XOpenDisplay.restype = c.c_void_p
    x11.XInternAtom.argtypes = [c.c_void_p, c.c_char_p, c.c_int]
    x11.XInternAtom.restype = c.c_ulong
    x11.XSendEvent.argtypes = [c.c_void_p, c.c_ulong, c.c_int, c.c_long, c.POINTER(Event)]
    x11.XCloseDisplay.argtypes = [c.c_void_p]
    display = x11.XOpenDisplay(None)
    if not display:
        raise RuntimeError("Cannot open private X11 display")
    try:
        event = Event()
        event.message = ClientMessage(
            33, 0, 0, display, int(window), x11.XInternAtom(display, b"WM_PROTOCOLS", 0), 32,
            (c.c_long * 5)(x11.XInternAtom(display, b"WM_DELETE_WINDOW", 0)),
        )
        if x11.XSendEvent(display, int(window), 0, 0, c.byref(event)) == 0:
            raise RuntimeError("Could not request the viewer window to close")
    finally:
        x11.XCloseDisplay(display)


def child_process(parent, name):
    """Find a specific child in this test's private process tree."""
    for children in Path(f"/proc/{parent}/task").glob("*/children"):
        try:
            pids = children.read_text().split()
        except FileNotFoundError:
            continue
        for pid in pids:
            try:
                if (Path("/proc") / pid / "comm").read_text().strip() == name:
                    return int(pid)
            except FileNotFoundError:
                continue
    return None


def visible_window(pid):
    result = subprocess.run(
        ["xdotool", "search", "--onlyvisible", "--pid", str(pid)],
        capture_output=True, text=True, timeout=5,
    )
    return next(iter(result.stdout.splitlines()), None)


def picker_for(viewer):
    helper = child_process(viewer, APP["cargo_binary"])
    if helper is not None:
        zenity = child_process(helper, "zenity")
        if zenity is not None:
            window = visible_window(zenity)
            if window:
                return helper, zenity, window
    return None


def smoke(root, run_dir):
    if not os.environ.get("DISPLAY", "").startswith(":") or not os.environ.get("XAUTHORITY"):
        raise RuntimeError("Run this smoke test with xvfb-run on an isolated display")
    if os.environ.get("WAYLAND_DISPLAY") or os.environ.get("WAYLAND_SOCKET"):
        raise RuntimeError("Use an isolated X11 environment without a Wayland connection")
    if os.environ.get("DBUS_SESSION_BUS_ADDRESS"):
        raise RuntimeError("Unset the session bus address to keep the picker off the host desktop")

    executable = root / "usr/bin" / APP["cargo_binary"]
    desktop = root / "usr/share/applications" / (APP["app_id"] + ".desktop")
    photos = run_dir / "photos"
    profile = run_dir / "profile"
    runtime = run_dir / "runtime"
    for folder in (photos, profile, runtime):
        folder.mkdir(mode=0o700)
    fixture = photos / "01-Žlutá fotka.png"
    write_fixture(fixture, COLORS[0])
    write_fixture(photos / "02-druhá fotka.png", COLORS[1])
    trace_file = run_dir / "startup.json"
    app_log = run_dir / "viewer.log"
    # Mesa packages use either the plain or architecture-suffixed manifest.
    lavapipe = next(
        (path for path in sorted(Path("/usr/share/vulkan/icd.d").glob("lvp_icd*.json"))
         if path.is_file()),
        None,
    )
    if lavapipe is None:
        raise RuntimeError("The Mesa Lavapipe Vulkan manifest is not installed")
    environment = os.environ | {
        "ATOMIMAGEVIEWER_CONFIG_DIR": str(profile),
        "ATOMIMAGEVIEWER_STARTUP_TRACE": str(trace_file),
        "PATH": os.pathsep.join((str(executable.parent), os.environ["PATH"])),
        "XDG_SESSION_TYPE": "x11",
        "XDG_RUNTIME_DIR": str(runtime),
        "LIBGL_ALWAYS_SOFTWARE": "1",
        "VK_DRIVER_FILES": str(lavapipe),
        "VK_ICD_FILENAMES": str(lavapipe),
    }
    child = None
    try:
        # GIO invokes the registered Exec entry with a real, Unicode file argument.
        with app_log.open("wb") as stream:
            subprocess.run(
                ["gio", "launch", desktop, fixture],
                env=environment, stdout=stream, stderr=stream, check=True, timeout=10,
            )
        window, child = eventually(lambda: own_window(executable), "desktop launch opened no window")
        subprocess.run(["xdotool", "windowfocus", window], check=True, timeout=5)

        def matches(color):
            measured = center_rgb(window)
            return measured if all(abs(a - b) <= 35 for a, b in zip(measured, color)) else None

        print("Desktop launch photo", eventually(lambda: matches(COLORS[0]), "first photo not rendered"))
        def photo_width():
            return sum(r > 170 for r, _, _ in horizontal_rgb(window, (i / 50 for i in range(1, 50))))

        # A fresh profile pins the controls, which adds the Between Panels scale mode.
        # Hide the controls to verify the two-mode shortcut cycle below.
        subprocess.run(["xdotool", "key", "h"], check=True, timeout=5)
        time.sleep(0.35)
        fit_width = photo_width()
        subprocess.run(["xdotool", "key", "asterisk"], check=True, timeout=5)
        time.sleep(0.35)
        if photo_width() != fit_width:
            raise RuntimeError("The regular asterisk was mistaken for Num *")
        subprocess.run(["xdotool", "key", "KP_Multiply"], check=True, timeout=5)
        eventually(lambda: photo_width() < fit_width, "Num * did not switch to 1:1")
        subprocess.run(["xdotool", "key", "KP_Multiply"], check=True, timeout=5)
        eventually(lambda: photo_width() == fit_width, "Num * did not switch back to fit")
        print("Physical Num * cycled the image size without remapping asterisk")
        subprocess.run(["xdotool", "key", "Right"], check=True, timeout=5)
        print("Next photo", eventually(lambda: matches(COLORS[1]), "next photo not rendered"))
        for key, color in (("XF86AudioPrev", COLORS[0]), ("XF86AudioNext", COLORS[1])):
            subprocess.run(["xdotool", "key", key], check=True, timeout=5)
            eventually(lambda: matches(color), f"{key} did not change photo")
        subprocess.run(["xdotool", "key", "XF86AudioPlay"], check=True, timeout=5)
        eventually(lambda: matches(COLORS[0]), "media play did not advance")
        subprocess.run(["xdotool", "key", "XF86AudioPlay"], check=True, timeout=5)
        # Wait beyond the default slide interval to distinguish pause from a slow load.
        check_until = time.monotonic() + 5
        while time.monotonic() < check_until:
            if matches(COLORS[1]):
                raise RuntimeError("Playback continued after the media toggle")
            time.sleep(0.15)
        eventually(lambda: matches(COLORS[0]), "pause did not preserve the current photo")
        print("X11 media keys changed photos and toggled playback")
        subprocess.run(["xdotool", "key", "ctrl+o"], check=True, timeout=5)
        helper, zenity, _ = eventually(lambda: picker_for(child), "file picker did not become visible")
        close_window(window)
        eventually(lambda: not owns_executable(child, executable), "viewer did not close normally")
        eventually(lambda: not owns_executable(helper, executable), "picker helper outlived viewer")
        eventually(lambda: not visible_window(zenity), "GTK picker outlived viewer")
        print("Closing the viewer also closed its active GTK file picker")
        trace = json.loads(trace_file.read_text(encoding="utf-8"))
        if trace["pid"] != child or not any(
            event["name"] == "first_photo_paint_enqueued" for event in trace["events"]
        ):
            raise RuntimeError("startup trace did not match the launched viewer")
        print("Startup trace and normal shutdown verified")

        for preference, backend, missing_vulkan in (
            ("OpenGL", "Gl", False),
            ("Vulkan", "Vulkan", False),
            ("Vulkan", "Gl", True),
        ):
            case = "Vulkan fallback" if missing_vulkan else preference
            case_profile = run_dir / case
            case_profile.mkdir(mode=0o700)
            (case_profile / "settings.json").write_text(
                json.dumps({"renderer": preference}), encoding="utf-8",
            )
            metrics = case_profile / "adapter.json"
            case_env = environment | {
                "ATOMIMAGEVIEWER_CONFIG_DIR": str(case_profile),
                "LUMENVIEW_ADAPTER_METRICS": str(metrics),
            }
            if missing_vulkan:
                unusable_icd = str(case_profile / "missing-icd.json")
                case_env.update(VK_DRIVER_FILES=unusable_icd, VK_ICD_FILENAMES=unusable_icd)

            with app_log.open("ab") as stream:
                subprocess.run(
                    ["gio", "launch", desktop, fixture],
                    env=case_env, stdout=stream, stderr=stream, check=True, timeout=10,
                )
            window, child = eventually(
                lambda: metrics.is_file() and own_window(executable),
                f"{case} did not initialize a renderer and open a window",
            )
            actual_backend = json.loads(metrics.read_text(encoding="utf-8"))["backend"]
            if actual_backend != backend:
                raise RuntimeError(f"{case} selected {actual_backend}, expected {backend}")
            eventually(lambda: matches(COLORS[0]), f"{case} did not render the first photo")
            close_window(window)
            eventually(lambda: not owns_executable(child, executable), f"{case} did not close normally")
            print(f"{case}: renderer={actual_backend}; output and shutdown verified")
    except Exception:
        if app_log.is_file():
            print(app_log.read_text(encoding="utf-8", errors="replace"))
        raise
    finally:
        if child is not None and owns_executable(child, executable):
            os.kill(child, signal.SIGTERM)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run_directory", type=Path)
    parser.add_argument("--root", type=Path, default=Path("/"))
    args = parser.parse_args()
    smoke(args.root.resolve(), args.run_directory.resolve())


if __name__ == "__main__":
    main()
