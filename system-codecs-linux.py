import ctypes as c
import os
import sys

pixbuf = c.CDLL("libgdk_pixbuf-2.0.so.0")
glib = c.CDLL("libglib-2.0.so.0")
objects = c.CDLL("libgobject-2.0.so.0")


def api(library, name, result, *arguments):
    function = getattr(library, name)
    function.restype = result
    function.argtypes = arguments
    return function


class Node(c.Structure):
    pass


Node._fields_ = [("data", c.c_void_p), ("next", c.POINTER(Node))]
get_formats = api(pixbuf, "gdk_pixbuf_get_formats", c.POINTER(Node))
name = api(pixbuf, "gdk_pixbuf_format_get_name", c.c_void_p, c.c_void_p)
extensions = api(pixbuf, "gdk_pixbuf_format_get_extensions", c.POINTER(c.c_char_p), c.c_void_p)
writable = api(pixbuf, "gdk_pixbuf_format_is_writable", c.c_int, c.c_void_p)
free = api(glib, "g_free", None, c.c_void_p)
free_list = api(glib, "g_slist_free", None, c.POINTER(Node))
free_strings = api(glib, "g_strfreev", None, c.POINTER(c.c_char_p))

formats = get_formats()
node = formats
rows = []
while node:
    entry = node.contents.data
    format_name = name(entry)
    exts = extensions(entry)
    suffixes = []
    while exts and exts[len(suffixes)]:
        suffixes.append(exts[len(suffixes)].decode())
    rows.append(f"{c.string_at(format_name).decode():16} {','.join(suffixes):28} write={bool(writable(entry))}")
    free(format_name)
    free_strings(exts)
    node = node.contents.next
free_list(formats)
print("\n".join(sorted(rows, key=str.casefold)))

decode = api(pixbuf, "gdk_pixbuf_new_from_file", c.c_void_p, c.c_char_p, c.c_void_p)
width = api(pixbuf, "gdk_pixbuf_get_width", c.c_int, c.c_void_p)
height = api(pixbuf, "gdk_pixbuf_get_height", c.c_int, c.c_void_p)
unref = api(objects, "g_object_unref", None, c.c_void_p)
for path in sys.argv[1:]:
    image = decode(os.fsencode(path), None)
    result = f"{width(image)}x{height(image)}" if image else "FAILED"
    print(f"Decode {os.path.basename(path)}: {result}")
    if image:
        unref(image)
