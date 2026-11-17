import struct
import sys
import unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from verify_static_crt import validate


def fixture(dll=b'kernel32.dll', delay=False):
    data = bytearray(0x600)
    data[:2] = b'MZ'
    struct.pack_into('<I', data, 0x3c, 0x80)
    data[0x80:0x84] = b'PE\0\0'
    struct.pack_into('<HHIIIHH', data, 0x84, 0x8664, 1, 0, 0, 0, 240, 0)
    opt = 0x98
    struct.pack_into('<H', data, opt, 0x20b)
    struct.pack_into('<I', data, opt + 60, 0x200)
    struct.pack_into('<I', data, opt + 108, 16)
    idx, stride = (13, 32) if delay else (1, 20)
    struct.pack_into('<II', data, opt + 112 + idx * 8, 0x1000, stride * 2)
    section = opt + 240
    struct.pack_into('<IIII', data, section + 8, 0x400, 0x1000, 0x400, 0x200)
    if delay:
        struct.pack_into('<II', data, 0x200, 1, 0x1100)
    else:
        struct.pack_into('<I', data, 0x20c, 0x1100)
    data[0x300:0x300 + len(dll) + 1] = dll + b'\0'
    return bytes(data)


class StaticCrtTest(unittest.TestCase):
    def test_normal_and_delayed_imports(self):
        for delay in (False, True):
            validate(fixture(delay=delay))
            for name in (b'VCRUNTIME140.dll', b'api-ms-win-crt-runtime-l1-1-0.dll', b'ucrtbase.dll'):
                with self.assertRaisesRegex(ValueError, 'dynamic CRT'):
                    validate(fixture(name, delay))

    def test_invalid_executable_fails_closed(self):
        for data in (b'', fixture()[:300], fixture().replace(b'kernel32.dll\0', b'kernel32.dllX')):
            with self.assertRaises(ValueError):
                validate(data)


if __name__ == '__main__':
    unittest.main()
