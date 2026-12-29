#!/usr/bin/env python3
"""Consulta el manual LiveNovel sin volcar el HTML Shift_JIS."""

from __future__ import annotations

import argparse
import html
import re
import sys
from pathlib import Path

PAGE_CAP = 40
FIND_CAP = 20
SLICE_CAP = 80
SNIP_CAP = 160
TAG_RE = re.compile(r"<[^>]+>")
WS_RE = re.compile(r"[ \t]+")


def repo_root() -> Path:
    return Path(__file__).resolve().parents[2]


def manual_dir(root: Path) -> Path:
    return root / "docs" / "livenovel"


def pages(root: Path) -> list[Path]:
    folder = manual_dir(root)
    if not folder.is_dir():
        return []
    return sorted(path for path in folder.iterdir() if path.suffix.lower() == ".html")


def decode(path: Path) -> str:
    data = path.read_bytes()
    for enc in ("cp932", "shift_jis", "utf-8"):
        try:
            return data.decode(enc)
        except UnicodeDecodeError:
            continue
    return data.decode("cp932", errors="replace")


def to_text(raw: str) -> str:
    text = re.sub(r"(?is)<script[^>]*>.*?</script>", " ", raw)
    text = re.sub(r"(?is)<style[^>]*>.*?</style>", " ", text)
    text = re.sub(r"(?i)<br\s*/?>", "\n", text)
    text = re.sub(r"(?i)</p>", "\n", text)
    text = re.sub(r"(?i)</h[1-6]>", "\n", text)
    text = re.sub(r"(?i)</tr>", "\n", text)
    text = re.sub(r"(?i)</div>", "\n", text)
    text = TAG_RE.sub(" ", text)
    text = html.unescape(text)
    lines = []
    for line in text.splitlines():
        clean = WS_RE.sub(" ", line).strip()
        if clean:
            lines.append(clean)
    return "\n".join(lines)


def resolve_page(root: Path, spec: str) -> Path:
    name = spec if spec.endswith(".html") else f"{spec}.html"
    path = manual_dir(root) / Path(name).name
    if path.is_file():
        return path
    hits = [page for page in pages(root) if spec.casefold() in page.name.casefold()]
    if len(hits) == 1:
        return hits[0]
    if not hits:
        raise FileNotFoundError(spec)
    print(f"varias páginas «{spec}»:", file=sys.stderr)
    for page in hits:
        print(f"  {page.name}", file=sys.stderr)
    raise LookupError(spec)


def cmd_pages(root: Path) -> int:
    found = pages(root)
    if not found:
        print("no está docs/livenovel", file=sys.stderr)
        return 1
    for path in found[:PAGE_CAP]:
        print(path.name)
    if len(found) > PAGE_CAP:
        print(f"… y {len(found) - PAGE_CAP} más")
    return 0


def cmd_find(root: Path, term: str) -> int:
    folded = term.casefold()
    hits = []
    hidden = 0
    for path in pages(root):
        text = to_text(decode(path))
        for number, line in enumerate(text.splitlines(), 1):
            if folded not in line.casefold():
                continue
            if len(hits) >= FIND_CAP:
                hidden += 1
                continue
            snip = line if len(line) <= SNIP_CAP else line[: SNIP_CAP - 3] + "..."
            hits.append(f"{path.name}:{number}  {snip}")
    if not hits:
        print(f"nada para «{term}»", file=sys.stderr)
        return 1
    print("\n".join(hits))
    if hidden:
        print(f"… y {hidden} más")
    return 0


def cmd_slice(root: Path, spec: str, term: str | None, full: bool) -> int:
    try:
        path = resolve_page(root, spec)
    except LookupError:
        return 2
    except FileNotFoundError:
        print(f"no está la página {spec}", file=sys.stderr)
        return 1
    lines = to_text(decode(path)).splitlines()
    if term:
        folded = term.casefold()
        indexes = [i for i, line in enumerate(lines) if folded in line.casefold()]
        if not indexes:
            print(f"«{term}» no está en {path.name}", file=sys.stderr)
            return 1
        start = max(0, indexes[0] - 2)
        end = min(len(lines), indexes[0] + 18)
        print(f"{path.name}  «{term}»  {len(indexes)} hits, primero en línea de texto {indexes[0] + 1}")
    else:
        start = 0
        end = len(lines)
        print(f"{path.name}  {len(lines)} líneas de texto")
    shown_end = end
    if not full and shown_end - start > SLICE_CAP:
        shown_end = start + SLICE_CAP
    for i in range(start, shown_end):
        print(f"{i + 1}|{lines[i]}")
    if shown_end < end:
        print(f"… cortado. slice {path.name} --full, o slice {path.name} TERMINO")
    elif term and len(indexes) > 1:
        extra = ", ".join(str(i + 1) for i in indexes[1:6])
        more = "" if len(indexes) <= 6 else f" … {len(indexes) - 6} más"
        print(f"otros hits en líneas {extra}{more}")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="livenyan-manual.py",
        description="Busca en docs/livenovel y devuelve texto, no el HTML.",
    )
    parser.add_argument("--root", type=Path, default=None)
    sub = parser.add_subparsers(dest="cmd", required=True)
    sub.add_parser("pages", help="lista las páginas html")
    find = sub.add_parser("find", help="busca un término, con tope")
    find.add_argument("term")
    sl = sub.add_parser("slice", help="texto de una página, o el entorno de un término")
    sl.add_argument("page")
    sl.add_argument("term", nargs="?")
    sl.add_argument("--full", action="store_true")
    args = parser.parse_args(argv)
    root = (args.root or repo_root()).resolve()
    if args.cmd == "pages":
        return cmd_pages(root)
    if args.cmd == "find":
        return cmd_find(root, args.term)
    return cmd_slice(root, args.page, args.term, args.full)


if __name__ == "__main__":
    sys.exit(main())
