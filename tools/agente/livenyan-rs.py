#!/usr/bin/env python3
"""Índice chico de Rust. Devuelve el símbolo, no el archivo."""

from __future__ import annotations

import argparse
import difflib
import os
import re
import sys
from pathlib import Path

SKIP_DIRS = {".git", ".cursor", "target", "docs", "assets", "__pycache__"}
WHERE_CAP = 40
REFS_CAP = 40
SLICE_CAP = 120
DIFF_CAP = 40
OUTLINE_CAP = 48
OUTLINE_IMPL_CAP = 8

ITEM_RE = re.compile(
    r"^(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:async\s+)?(?:unsafe\s+)?"
    r"(?:const\s+)?(?:extern\s+(?:\"[^\"]+\"\s+)?)?"
    r"(fn|struct|enum|trait|union|type|const|static|mod)\s+([A-Za-z_][\w]*)"
)
IMPL_RE = re.compile(r"^(?:unsafe\s+)?impl(?:\s*<[^>]*>)?\s+(.+)$")
MACRO_RE = re.compile(r"^macro_rules!\s+([A-Za-z_][\w]*)")


def repo_root() -> Path:
    return Path(__file__).resolve().parents[2]


def rel_path(root: Path, path: Path) -> str:
    try:
        return path.resolve().relative_to(root.resolve()).as_posix()
    except ValueError:
        return path.as_posix()


def iter_sources(root: Path):
    src = root / "src"
    if not src.is_dir():
        return
    for dirpath, dirnames, filenames in os.walk(src):
        dirnames[:] = [
            name for name in dirnames if name not in SKIP_DIRS and not name.startswith(".")
        ]
        for name in filenames:
            if name.endswith(".rs"):
                yield Path(dirpath) / name


def read_text(path: Path) -> str:
    return path.read_text(encoding="utf-8", errors="replace")


def read_lines(path: Path) -> list[str]:
    return read_text(path).splitlines()


def resolve_file(root: Path, spec: str) -> Path:
    raw = Path(spec)
    candidates = []
    if raw.is_absolute():
        candidates.append(raw)
    else:
        candidates.extend([root / spec, root / "src" / spec, Path.cwd() / spec])
        if not spec.endswith(".rs"):
            candidates.extend([root / f"{spec}.rs", root / "src" / f"{spec}.rs"])
    hits = []
    seen = set()
    for path in candidates:
        try:
            resolved = path.resolve()
        except OSError:
            continue
        if resolved in seen or not resolved.is_file():
            continue
        seen.add(resolved)
        hits.append(resolved)
    if len(hits) == 1:
        return hits[0]
    if not hits:
        name = Path(spec).name
        if not name.endswith(".rs"):
            name += ".rs"
        found = [path for path in iter_sources(root) if path.name == name]
        if len(found) == 1:
            return found[0]
        if len(found) > 1:
            print(f"varios archivos «{spec}»:", file=sys.stderr)
            for path in found:
                print(f"  {rel_path(root, path)}", file=sys.stderr)
            raise LookupError(spec)
        raise FileNotFoundError(spec)
    print(f"varios archivos «{spec}»:", file=sys.stderr)
    for path in hits:
        print(f"  {rel_path(root, path)}", file=sys.stderr)
    raise LookupError(spec)


def skip_raw_string(text: str, i: int) -> int | None:
    if text[i] != "r":
        return None
    j = i + 1
    hashes = 0
    while j < len(text) and text[j] == "#":
        hashes += 1
        j += 1
    if j >= len(text) or text[j] != '"':
        return None
    j += 1
    closer = '"' + ("#" * hashes)
    end = text.find(closer, j)
    return len(text) if end < 0 else end + len(closer)


def scan_code(text: str):
    """Yield (index, char, depth) for code characters, skipping comments and strings."""
    i = 0
    n = len(text)
    depth = 0
    while i < n:
        ch = text[i]
        nxt = text[i + 1] if i + 1 < n else ""
        if ch == "/" and nxt == "/":
            i = text.find("\n", i)
            if i < 0:
                return
            continue
        if ch == "/" and nxt == "*":
            i += 2
            nest = 1
            while i < n and nest:
                if text.startswith("/*", i):
                    nest += 1
                    i += 2
                    continue
                if text.startswith("*/", i):
                    nest -= 1
                    i += 2
                    continue
                i += 1
            continue
        if ch in "br" or (ch == "c" and nxt in "\"r"):
            raw_at = i + 1 if ch in "bc" and nxt == "r" else i
            if text[raw_at] == "r":
                end = skip_raw_string(text, raw_at)
                if end is not None:
                    i = end
                    continue
        if ch == '"' or (ch in "bc" and nxt == '"'):
            i += 1 if ch == '"' else 2
            while i < n:
                if text[i] == "\\":
                    i += 2
                    continue
                if text[i] == '"':
                    i += 1
                    break
                i += 1
            continue
        if ch == "'":
            if i + 1 < n and (text[i + 1].isalpha() or text[i + 1] == "_"):
                j = i + 2
                while j < n and (text[j].isalnum() or text[j] == "_"):
                    j += 1
                if j < n and text[j] == "'":
                    i = j + 1
                    continue
                i += 1
                continue
            i += 1
            if i < n and text[i] == "\\":
                i += 2
            elif i < n:
                i += 1
            if i < n and text[i] == "'":
                i += 1
            continue
        if ch == "{":
            yield i, ch, depth
            depth += 1
            i += 1
            continue
        if ch == "}":
            depth = max(0, depth - 1)
            yield i, ch, depth
            i += 1
            continue
        yield i, ch, depth
        i += 1


def line_starts(text: str) -> list[int]:
    starts = [0]
    for i, ch in enumerate(text):
        if ch == "\n":
            starts.append(i + 1)
    return starts


def index_at(starts: list[int], pos: int) -> int:
    lo, hi = 0, len(starts) - 1
    while lo < hi:
        mid = (lo + hi + 1) // 2
        if starts[mid] <= pos:
            lo = mid
        else:
            hi = mid - 1
    return lo


def strip_attrs(line: str) -> str:
    return line.strip()


def impl_name(rest: str) -> str:
    rest = rest.split("{", 1)[0].strip()
    rest = re.sub(r"\s+", " ", rest)
    if " for " in rest:
        left, right = rest.rsplit(" for ", 1)
        trait = left.split("<", 1)[0].strip()
        ty = right.split("<", 1)[0].strip()
        return f"{trait} for {ty}"
    return rest.split("<", 1)[0].strip() or rest


def index_text(text: str, path: Path) -> list[dict]:
    starts = line_starts(text)
    lines = text.splitlines()
    items: list[dict] = []
    stack: list[dict] = []
    pending: dict | None = None
    i = 0
    n = len(text)
    # Walk line by line, but close braces with a scan of the whole file.
    brace_at: dict[int, int] = {}
    depth_at_line = [0] * (len(lines) + 1)
    depth = 0
    for pos, ch, d in scan_code(text):
        if ch == "{":
            brace_at[pos] = d
            depth = d + 1
        elif ch == "}":
            depth = d
        line = index_at(starts, pos)
        if line < len(depth_at_line):
            depth_at_line[line] = depth
    # Recompute depth at start of each line more carefully.
    depth = 0
    line_depth = [0] * len(lines)
    code_iter = scan_code(text)
    next_code = next(code_iter, None)
    for li, start in enumerate(starts[: len(lines)]):
        end = starts[li + 1] if li + 1 < len(starts) else n
        line_depth[li] = depth
        while next_code and next_code[0] < end:
            pos, ch, d = next_code
            if pos >= start:
                if ch == "{":
                    depth = d + 1
                elif ch == "}":
                    depth = d
            next_code = next(code_iter, None)

    def close_pending(end_line: int) -> None:
        nonlocal pending
        if pending is None:
            return
        pending["end"] = end_line
        items.append(pending)
        pending = None

    li = 0
    while li < len(lines):
        raw = lines[li]
        stripped = raw.strip()
        depth = line_depth[li]
        while stack and depth < stack[-1]["depth"]:
            closed = stack.pop()
            closed["end"] = li
            items.append(closed)
        if pending is not None and stripped and not stripped.startswith("#") and not stripped.startswith("//"):
            # signature continued; keep going until { or ;
            pass
        header = stripped
        if pending is not None:
            header = pending["header"] + " " + stripped
            pending["header"] = header
        is_attr = stripped.startswith("#[") or stripped.startswith("#![")
        is_doc = stripped.startswith("///") or stripped.startswith("//!")
        is_comment = stripped.startswith("//")
        if not stripped or is_attr or is_doc or is_comment:
            li += 1
            continue
        match = ITEM_RE.match(stripped) if pending is None else ITEM_RE.match(header)
        impl = IMPL_RE.match(stripped) if pending is None else IMPL_RE.match(header)
        macro = MACRO_RE.match(stripped) if pending is None else MACRO_RE.match(header)
        started = pending["line"] - 1 if pending is not None else li
        if match or impl or macro:
            if match:
                kind, name = match.group(1), match.group(2)
            elif impl:
                kind, name = "impl", impl_name(impl.group(1) if pending is None else header[header.find("impl") + 4 :])
                if pending is not None:
                    name = impl_name(IMPL_RE.match(header).group(1)) if IMPL_RE.match(header) else name
            else:
                kind, name = "macro", macro.group(1)
            joined = header if pending is not None else stripped
            opens = "{" in joined
            ends = joined.rstrip().endswith(";") or joined.rstrip().endswith("}")
            if opens or (kind in {"fn", "struct", "enum", "trait", "union", "impl", "mod", "macro"} and not ends):
                # find block end from this line
                block_end = li
                saw = False
                d0 = line_depth[li]
                for look in range(li, len(lines)):
                    if "{" in lines[look] or saw:
                        saw = True
                    # use depth: block ends when we return to d0 after seeing {
                    if look > li and line_depth[look] <= d0 and saw:
                        block_end = look - 1
                        break
                    if look == len(lines) - 1:
                        block_end = look
                    if not saw and lines[look].rstrip().endswith(";"):
                        block_end = look
                        break
                else:
                    block_end = len(lines) - 1
                # refine with scan: from start of item, first { then matching }
                item = {
                    "kind": kind,
                    "name": name,
                    "line": started + 1,
                    "end": block_end + 1,
                    "signature": signature_of(lines, started, min(started + 4, len(lines) - 1)),
                    "path": path,
                    "depth": d0 + (1 if kind in {"impl", "mod", "trait"} else 0),
                }
                item["end"] = rust_block_end(text, starts, started) + 1
                if kind in {"impl", "mod", "trait"}:
                    stack.append(item)
                    pending = None
                else:
                    items.append(item)
                    pending = None
                li += 1
                continue
            items.append(
                {
                    "kind": kind,
                    "name": name,
                    "line": started + 1,
                    "end": li + 1,
                    "signature": signature_of(lines, started, li),
                    "path": path,
                    "depth": depth,
                }
            )
            pending = None
            li += 1
            continue
        if pending is None and (
            stripped.startswith("pub")
            or stripped.startswith("async")
            or stripped.startswith("unsafe")
            or stripped.startswith("impl")
            or stripped.startswith("fn ")
            or stripped.startswith("const ")
        ):
            if not stripped.endswith(";") and "{" not in stripped and not stripped.endswith("}"):
                pending = {"line": li + 1, "header": stripped}
                li += 1
                continue
        pending = None
        li += 1
    while stack:
        closed = stack.pop()
        closed["end"] = len(lines)
        items.append(closed)
    items.sort(key=lambda item: (item["line"], item["end"]))
    return items


def signature_of(lines: list[str], start: int, end: int) -> str:
    chunk = []
    for i in range(start, min(end + 1, len(lines))):
        text = lines[i].strip()
        if not text or text.startswith("#") or text.startswith("//"):
            continue
        chunk.append(text)
        if "{" in text or text.endswith(";") or len(chunk) >= 3:
            break
    sig = " ".join(chunk)
    if "{" in sig and not sig.lstrip().startswith(("const ", "pub const ", "static ", "pub static ")):
        sig = sig.split("{", 1)[0].strip()
    if len(sig) > 120:
        sig = sig[:117] + "..."
    return sig


def rust_block_end(text: str, starts: list[int], start_line: int) -> int:
    """0-based last line of the item that begins at start_line."""
    n = len(text)
    begin = starts[start_line]
    depth = 0
    seen = False
    last = start_line
    for pos, ch, d in scan_code(text[begin:]):
        abs_pos = begin + pos
        line = index_at(starts, abs_pos)
        last = line
        if ch == "{":
            seen = True
            depth = d + 1
        elif ch == "}":
            if seen and d == 0:
                return line
            depth = d
        elif ch == ";" and not seen and d == 0:
            return line
    return index_at(starts, n - 1 if n else 0)


def index_file(path: Path) -> list[dict]:
    return index_text(read_text(path), path)


def index_tree(root: Path) -> list[dict]:
    items = []
    for path in iter_sources(root):
        items.extend(index_file(path))
    return items


def format_hit(root: Path, item: dict) -> str:
    return (
        f"{rel_path(root, item['path'])}:{item['line']}-{item['end']}  "
        f"{item['kind']:<7} {item['signature']}"
    )


def outline_line(item: dict) -> str:
    locus = str(item["line"]) if item["line"] == item["end"] else f"{item['line']}-{item['end']}"
    return f"{locus:>12}  {item['kind']:<7} {item['signature']}"


def cmd_where(root: Path, symbol: str) -> int:
    exact = []
    partial = []
    folded = symbol.casefold()
    for item in index_tree(root):
        if item["name"] == symbol:
            exact.append(item)
        elif len(symbol) >= 3 and folded in item["name"].casefold():
            partial.append(item)
    hits = exact
    if not hits:
        if not partial:
            print(f"nada para «{symbol}»", file=sys.stderr)
            return 1
        print("sin exacto; parcial:")
        hits = partial
    hidden = max(0, len(hits) - WHERE_CAP)
    for item in hits[:WHERE_CAP]:
        print(format_hit(root, item))
    if hidden:
        print(f"… y {hidden} más")
    return 0


def cmd_outline(root: Path, spec: str) -> int:
    try:
        path = resolve_file(root, spec)
    except LookupError:
        return 2
    except FileNotFoundError:
        print(f"no está el archivo {spec}", file=sys.stderr)
        return 1
    lines = read_lines(path)
    items = index_file(path)
    print(f"{rel_path(root, path)}  {len(lines)} líneas")
    impls = [item for item in items if item["kind"] in {"impl", "mod", "trait"}]
    rest = [item for item in items if item["kind"] not in {"impl", "mod", "trait"}]
    hidden = max(0, len(rest) - OUTLINE_CAP)
    for item in rest[:OUTLINE_CAP]:
        print(outline_line(item))
    if hidden:
        print(f"… y {hidden} símbolos más. where NOMBRE")
    if len(impls) > OUTLINE_IMPL_CAP:
        print(f"{len(impls)} impl/mod/trait. where NOMBRE")
        for item in impls[:OUTLINE_IMPL_CAP]:
            print(outline_line(item))
    else:
        for item in impls:
            print(outline_line(item))
    if not items:
        print("sin símbolos")
    return 0


def pick_items(indexed: list[dict], symbol: str) -> list[dict]:
    return [item for item in indexed if item["name"] == symbol]


def cmd_slice(root: Path, spec: str, symbol: str, full: bool) -> int:
    try:
        path = resolve_file(root, spec)
    except LookupError:
        return 2
    except FileNotFoundError:
        print(f"no está el archivo {spec}", file=sys.stderr)
        return 1
    items = pick_items(index_file(path), symbol)
    if not items:
        print(f"«{symbol}» no está en {rel_path(root, path)}", file=sys.stderr)
        return 1
    items = sorted(items, key=lambda item: item["line"])
    lines = read_lines(path)
    shown = items[:3]
    for item in shown:
        begin = item["line"] - 1
        while begin > 0 and (
            lines[begin - 1].strip().startswith("///")
            or lines[begin - 1].strip().startswith("#[")
        ):
            begin -= 1
        end = item["end"] - 1
        print(f"{rel_path(root, path)}:{item['line']}-{item['end']}  {item['kind']} {item['name']}")
        last = end
        if not full and end - begin + 1 > SLICE_CAP:
            last = begin + SLICE_CAP - 1
        for number in range(begin, last + 1):
            print(f"{number + 1}|{lines[number]}")
        if last < end:
            print(f"… cortado, líneas {last + 2}-{end + 1}. slice --full para el resto")
    if len(items) > len(shown):
        extra = ", ".join(str(item["line"]) for item in items[len(shown) :])
        print(f"… hay más «{symbol}» en líneas {extra}")
    return 0


def cmd_refs(root: Path, symbol: str) -> int:
    if not re.fullmatch(r"[A-Za-z_][\w]*", symbol):
        print("refs pide un identificador", file=sys.stderr)
        return 1
    pat = re.compile(rf"\b{re.escape(symbol)}\b")
    hits = []
    hidden = 0
    for path in iter_sources(root):
        for number, raw in enumerate(read_lines(path), 1):
            if not pat.search(raw):
                continue
            if len(hits) >= REFS_CAP:
                hidden += 1
                continue
            text = raw.strip()
            if len(text) > 160:
                text = text[:157] + "..."
            hits.append(f"{rel_path(root, path)}:{number}  {text}")
    if not hits:
        print(f"sin usos de «{symbol}»", file=sys.stderr)
        return 1
    print("\n".join(hits))
    if hidden:
        print(f"… y {hidden} más")
    return 0


def cmd_replace(
    root: Path,
    spec: str,
    symbol: str,
    body_file: Path | None,
    line: int | None,
    dry_run: bool,
) -> int:
    try:
        path = resolve_file(root, spec)
    except LookupError:
        return 2
    except FileNotFoundError:
        print(f"no está el archivo {spec}", file=sys.stderr)
        return 1
    items = pick_items(index_file(path), symbol)
    if line is not None:
        items = [item for item in items if item["line"] == line]
    if not items:
        print(f"«{symbol}» no está en {rel_path(root, path)}", file=sys.stderr)
        return 1
    if len(items) > 1:
        print(f"hay más de un «{symbol}». pasá --line N", file=sys.stderr)
        for item in items:
            print(format_hit(root, item), file=sys.stderr)
        return 2
    if body_file is not None:
        new_text = body_file.read_text(encoding="utf-8")
    else:
        new_text = sys.stdin.read()
    if not new_text.strip():
        print("el bloque nuevo está vacío", file=sys.stderr)
        return 1
    new_lines = new_text.splitlines()
    lines = read_lines(path)
    item = items[0]
    start = item["line"] - 1
    end = item["end"]
    old = lines[start:end]
    updated = lines[:start] + new_lines + lines[end:]
    diff = list(
        difflib.unified_diff(
            old,
            new_lines,
            fromfile=f"a/{rel_path(root, path)}",
            tofile=f"b/{rel_path(root, path)}",
            lineterm="",
        )
    )
    shown = diff[:DIFF_CAP]
    print("\n".join(shown) if shown else "sin cambios")
    if len(diff) > DIFF_CAP:
        print(f"… diff cortado, {len(diff) - DIFF_CAP} líneas más")
    if dry_run:
        return 0
    path.write_text("\n".join(updated) + "\n", encoding="utf-8")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="livenyan-rs.py",
        description="Ubica un símbolo Rust de livenyan y devuelve solo ese bloque.",
    )
    parser.add_argument("--root", type=Path, default=None)
    sub = parser.add_subparsers(dest="cmd", required=True)

    where = sub.add_parser("where", help="definición: fn, struct, impl, const, mod")
    where.add_argument("symbol")

    outline = sub.add_parser("outline", help="mapa de líneas, sin cuerpo")
    outline.add_argument("file")

    slice_cmd = sub.add_parser("slice", help="solo el bloque de ese símbolo")
    slice_cmd.add_argument("file")
    slice_cmd.add_argument("symbol")
    slice_cmd.add_argument("--full", action="store_true")

    refs = sub.add_parser("refs", help="usos, con tope")
    refs.add_argument("symbol")

    replace = sub.add_parser("replace", help="sustituye el bloque y devuelve el diff, con tope")
    replace.add_argument("file")
    replace.add_argument("symbol")
    replace.add_argument("--from", dest="body", type=Path, default=None)
    replace.add_argument("--line", type=int, default=None)
    replace.add_argument("--dry-run", action="store_true")

    args = parser.parse_args(argv)
    root = (args.root or repo_root()).resolve()
    if args.cmd == "where":
        return cmd_where(root, args.symbol)
    if args.cmd == "outline":
        return cmd_outline(root, args.file)
    if args.cmd == "slice":
        return cmd_slice(root, args.file, args.symbol, args.full)
    if args.cmd == "replace":
        return cmd_replace(root, args.file, args.symbol, args.body, args.line, args.dry_run)
    return cmd_refs(root, args.symbol)


if __name__ == "__main__":
    sys.exit(main())
