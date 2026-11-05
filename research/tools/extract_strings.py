"""Extract printable ASCII and UTF-16LE strings from binary files.

Usage:
    python extract_strings.py FILE [--min 4] [--utf16] [--json OUT]

This is a research helper, not part of the driver.
"""
from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ASCII_RE = re.compile(rb"[\x20-\x7e]{4,}")
UTF16_RE = re.compile(rb"(?:[\x20-\x7e]\x00){4,}")


def ascii_strings(data: bytes, minimum: int) -> list[str]:
    return [
        match.group().decode("ascii", "replace")
        for match in ASCII_RE.finditer(data)
        if len(match.group()) >= minimum
    ]


def utf16_strings(data: bytes, minimum: int) -> list[str]:
    return [
        match.group().decode("utf-16le", "replace")
        for match in UTF16_RE.finditer(data)
        if len(match.group()) >= minimum * 2
    ]


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("file", type=Path)
    parser.add_argument("--min", type=int, default=4)
    parser.add_argument("--utf16", action="store_true")
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()

    data = args.file.read_bytes()
    strings = ascii_strings(data, args.min)
    if args.utf16:
        strings += utf16_strings(data, args.min)

    if args.json:
        args.json.write_text(json.dumps(strings, indent=2, ensure_ascii=False), encoding="utf-8")
        print(f"{len(strings)} strings -> {args.json}")
    else:
        for value in strings:
            print(value)
    return 0


if __name__ == "__main__":
    sys.exit(main())
