"""Filter a string-dump JSON file with regular expressions.

Usage:
    python find_strings.py DUMP.json PATTERN [PATTERN ...]
"""
from __future__ import annotations

import json
import re
import sys
from pathlib import Path


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__)
        return 2

    dump = Path(sys.argv[1])
    patterns = [re.compile(p, re.IGNORECASE) for p in sys.argv[2:]]
    strings = json.loads(dump.read_text(encoding="utf-8"))

    seen = set()
    for value in strings:
        if value in seen:
            continue
        if any(pattern.search(value) for pattern in patterns):
            seen.add(value)
            print(value)
    return 0


if __name__ == "__main__":
    sys.exit(main())
