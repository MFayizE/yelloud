"""Fails if a shipped binary needs a DLL that a clean Windows installation does not have.

Usage: check_imports.py x64|arm64 FILE...
"""

import re
import struct
import sys

MACHINES = {"x64": 0x8664, "arm64": 0xAA64}
# Installed by the Visual C++ Redistributable or debug tools, not by Windows.
NOT_IN_WINDOWS = re.compile(r"^(vcruntime|msvcp|msvcr|concrt|vcomp|mfc|ucrtbased)", re.I)


def read_pe(path):
    """Returns (machine, names of directly and delay-loaded DLLs)."""
    data = open(path, "rb").read()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[:2] != b"MZ" or data[pe : pe + 4] != b"PE\0\0":
        raise ValueError("not a PE file")
    machine, section_count = struct.unpack_from("<HH", data, pe + 4)
    optional_size = struct.unpack_from("<H", data, pe + 20)[0]
    optional = pe + 24
    if struct.unpack_from("<H", data, optional)[0] != 0x20B:
        raise ValueError("not a 64-bit PE file")
    sections = [
        struct.unpack_from("<IIII", data, optional + optional_size + 40 * i + 8)
        for i in range(section_count)
    ]

    def offset(rva):
        for size, start, raw_size, raw in sections:
            if start <= rva < start + max(size, raw_size):
                return rva - start + raw
        raise ValueError(f"address {rva:#x} is outside every section")

    def names(directory, entry_size, name_at):
        table = struct.unpack_from("<I", data, optional + 112 + 8 * directory)[0]
        if not table:
            return
        at = offset(table)
        while True:
            name = struct.unpack_from("<I", data, at + name_at)[0]
            if not name:
                return
            start = offset(name)
            yield data[start : data.index(b"\0", start)].decode("ascii")
            at += entry_size

    return machine, sorted({*names(1, 20, 12), *names(13, 32, 4)}, key=str.lower)


def main():
    machine, files = MACHINES[sys.argv[1]], sys.argv[2:]
    if not files:
        sys.exit("no files given")
    failed = False
    for path in files:
        actual, imports = read_pe(path)
        missing = [name for name in imports if NOT_IN_WINDOWS.match(name)]
        if actual != machine:
            print(f"FAIL {path}: built for machine {actual:#x}")
        elif missing:
            print(f"FAIL {path}: needs {', '.join(missing)}")
        else:
            print(f"ok   {path}: {', '.join(imports)}")
        failed |= actual != machine or bool(missing)
    sys.exit(failed)


main()
