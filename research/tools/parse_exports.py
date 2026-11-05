"""Parse a `dumpbin /exports` text dump and list decorated signatures.

Usage:
    python parse_exports.py DUMP.txt [NEEDLE ...]

A line looks like:
    ordinal hint RVA decorated = decorated (public: __cdecl Foo::bar(int))
"""
from __future__ import annotations

import sys
from pathlib import Path


def main() -> int:
    if len(sys.argv) < 2:
        print(__doc__)
        return 2

    raw = Path(sys.argv[1]).read_bytes()
    if raw[:2] in (b"\xff\xfe", b"\xfe\xff"):
        text = raw.decode("utf-16", errors="replace")
    else:
        text = raw.decode("utf-8", errors="replace")

    out_path = None
    if "--out" in sys.argv:
        index = sys.argv.index("--out")
        out_path = Path(sys.argv[index + 1])
        del sys.argv[index : index + 2]
    needles = [value for value in sys.argv[2:] if value != "--out"]

    lines: list[str] = []
    seen: set[str] = set()

    for line in text.splitlines():
        if " = " not in line:
            continue
        decorated = line.split(" = ", 1)[1].strip()
        open_paren = decorated.find("(")
        if open_paren == -1:
            continue
        signature = decorated[open_paren:].strip()
        if signature.endswith(")"):
            signature = signature[:-1]
        if needles and not any(needle in signature for needle in needles):
            continue
        if signature in seen:
            continue
        seen.add(signature)
        lines.append(signature)

    if out_path is not None:
        out_path.write_text("\n".join(lines), encoding="utf-8")
        print(f"{len(lines)} signatures -> {out_path}")
    else:
        for signature in lines:
            print(signature)
    return 0


if __name__ == "__main__":
    sys.exit(main())
