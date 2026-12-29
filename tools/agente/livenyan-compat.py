#!/usr/bin/env python3
"""Filas de COMPATIBILITY.md, sin abrir el archivo entero."""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

HIT_CAP = 24
LINE_CAP = 200


def repo_root() -> Path:
    return Path(__file__).resolve().parents[2]


def compat_path(root: Path) -> Path:
    return root / "COMPATIBILITY.md"


def cmd_find(root: Path, term: str) -> int:
    path = compat_path(root)
    if not path.is_file():
        print("no está COMPATIBILITY.md", file=sys.stderr)
        return 1
    folded = term.casefold()
    hits = []
    hidden = 0
    heading = ""
    for number, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if raw.startswith("#"):
            heading = raw.lstrip("#").strip()
        if folded not in raw.casefold():
            continue
        if len(hits) >= HIT_CAP:
            hidden += 1
            continue
        text = raw.strip()
        if len(text) > LINE_CAP:
            text = text[: LINE_CAP - 3] + "..."
        prefix = f"{heading} | " if heading else ""
        hits.append(f"{number}  {prefix}{text}")
    if not hits:
        print(f"nada para «{term}»", file=sys.stderr)
        return 1
    print("\n".join(hits))
    if hidden:
        print(f"… y {hidden} más")
    return 0


def cmd_headings(root: Path) -> int:
    path = compat_path(root)
    if not path.is_file():
        print("no está COMPATIBILITY.md", file=sys.stderr)
        return 1
    for number, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if raw.startswith("#"):
            print(f"{number}  {raw}")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="livenyan-compat.py",
        description="Busca una fila o un H*/I* en COMPATIBILITY.md.",
    )
    parser.add_argument("--root", type=Path, default=None)
    sub = parser.add_subparsers(dest="cmd", required=True)
    sub.add_parser("headings", help="índice de secciones")
    find = sub.add_parser("find", help="líneas que nombran el término")
    find.add_argument("term")
    args = parser.parse_args(argv)
    root = (args.root or repo_root()).resolve()
    if args.cmd == "headings":
        return cmd_headings(root)
    return cmd_find(root, args.term)


if __name__ == "__main__":
    sys.exit(main())
