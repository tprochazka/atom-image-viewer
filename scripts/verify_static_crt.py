"""Fail closed unless an x64 PE has no dynamic MSVC or Universal CRT imports."""
import re
import struct
import sys
from pathlib import Path


def imports(data):
    def unpack(fmt, offset):
        size = struct.calcsize(fmt)
        if offset < 0 or offset + size > len(data):
            raise ValueError('truncated PE')
        return struct.unpack_from(fmt, data, offset)

    if data[:2] != b'MZ':
        raise ValueError('not a PE executable')
    pe, = unpack('<I', 0x3c)
    if data[pe:pe + 4] != b'PE\0\0':
        raise ValueError('invalid PE signature')
    machine, count, _, _, _, optional_size, _ = unpack('<HHIIIHH', pe + 4)
    opt = pe + 24
    if machine != 0x8664 or unpack('<H', opt)[0] != 0x20b or optional_size < 112:
        raise ValueError('expected x64 PE32+')
    sections = opt + optional_size
    unpack(f'<{count * 40}s', sections)
    headers, = unpack('<I', opt + 60)
    directory_count, = unpack('<I', opt + 108)
    if directory_count < 14 or optional_size < 112 + 14 * 8:
        raise ValueError('missing PE data directories')

    def offset(rva, size=1):
        if rva < headers and rva + size <= min(headers, len(data)):
            return rva
        for i in range(count):
            pos = sections + i * 40
            virtual_size, va, raw_size, raw = unpack('<IIII', pos + 8)
            if va <= rva and rva + size <= va + min(raw_size, max(virtual_size, raw_size)):
                result = raw + rva - va
                if result + size <= len(data):
                    return result
        raise ValueError('invalid PE RVA')

    def name(rva):
        pos = offset(rva)
        end = data.find(b'\0', pos, min(len(data), pos + 256))
        if end < 0:
            raise ValueError('unterminated import name')
        value = data[pos:end].decode('ascii').lower()
        if not re.fullmatch(r'[a-z0-9_.-]+\.dll', value):
            raise ValueError('invalid import name')
        return value

    result = []
    for index, stride, name_field in ((1, 20, 3), (13, 32, 1)):
        rva, size = unpack('<II', opt + 112 + index * 8)
        if not rva and not size:
            continue
        if not rva or size < stride:
            raise ValueError('invalid import directory')
        terminated = False
        for i in range(size // stride):
            fields = unpack('<' + 'I' * (stride // 4), offset(rva + i * stride, stride))
            if not any(fields):
                terminated = True
                break
            if index == 13 and fields[0] != 1:
                raise ValueError('unsupported delay import addressing')
            result.append(name(fields[name_field]))
        if not terminated:
            raise ValueError('unterminated import directory')
    return result


def validate(data):
    forbidden = [n for n in imports(data) if re.match(r'^(?:vcruntime|msvcp|msvcr|concrt|ucrtbase|api-ms-win-crt-)', n)]
    if forbidden:
        raise ValueError('dynamic CRT imports: ' + ', '.join(forbidden))


if __name__ == '__main__':
    try:
        validate(Path(sys.argv[-1]).read_bytes())
    except (OSError, ValueError, UnicodeDecodeError, IndexError, struct.error) as error:
        if '--quiet' not in sys.argv:
            print(f'Static CRT verification failed: {error}', file=sys.stderr)
        sys.exit(1)
    if '--quiet' not in sys.argv:
        print('Static CRT import verification passed.')
