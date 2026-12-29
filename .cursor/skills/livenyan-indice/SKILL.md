---
name: livenyan-indice
description: >-
  Busca símbolos Rust, filas de COMPATIBILITY.md y páginas del manual LiveNovel
  con herramientas de índice. Usar al buscar, leer o citar código, COMPATIBILITY,
  docs/livenovel, Flip, LSB, o cuando haga falta un archivo grande de livenyan.
---

# Índice de livenyan

No abras un `.rs` entero, no vuelques `COMPATIBILITY.md` y no leas el HTML Shift_JIS del manual. Usá las herramientas de `tools/agente/`. Si responden, no recorras el árbol con `rg`/`find` amplios.

## Rust

`tools/agente/livenyan-rs.py`

- `where NOMBRE` — definición de fn, struct, impl, const, mod
- `outline ARCHIVO` — mapa de líneas, sin cuerpo
- `slice ARCHIVO NOMBRE` — solo ese bloque (`--full` si hace falta el resto)
- `refs NOMBRE` — usos, con tope
- `replace ARCHIVO NOMBRE --from CUERPO` — sustituye el bloque y devuelve el diff, con tope. Si el nombre está repetido, `--line N`. `--dry-run` no escribe.

## Manual

`tools/agente/livenyan-manual.py`

- `pages` — lista `docs/livenovel/*.html`
- `find TERMINO` — hits con tope, texto ya decodificado
- `slice PAGINA [TERMINO]` — entorno del término, no el HTML

## Compatibilidad

`tools/agente/livenyan-compat.py`

- `headings` — secciones de `COMPATIBILITY.md`
- `find TERMINO` — filas, H\*, I\*, W\*

Semántica ambigua: citar la salida de `livenyan-manual.py` o la fila de `livenyan-compat.py`. Sin cita: `no confirmado`.
