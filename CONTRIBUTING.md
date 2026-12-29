# Contribuir

livenyan es el motor, no un juego.
Un cambio de semántica se anota en [`COMPATIBILITY.md`](COMPATIBILITY.md)
con la fuente (manual, experimento) o con la etiqueta que toque.
Sin fuente: `no confirmado` o `inventado (hueco)`.
Una divergencia a propósito se llama `interpretación livenyan`, con el motivo.
No se vende como LiveMaker.

Antes de tocar un comando o una prop: `COMPATIBILITY.md`,
el HTML de `docs/livenovel/` que cite, y
[`LIVEMAKER-INTERFACE-REFERENCE.md`](LIVEMAKER-INTERFACE-REFERENCE.md)
si es menú, LFT o media.

## Commits

- Español, imperativo, asunto de 72 caracteres como máximo.
- Ámbito en minúsculas: `vm:`, `gal:`, `lpm:`, `lcm:`, `texto:`, `render:`,
  `audio:`, `video:`, `docs:`, `tests:`, `build:`.
- Un asunto por commit. El cuerpo dice por qué y cita el manual
  (`docs/livenovel/…`) o la entrada H\*/I\* de `COMPATIBILITY.md`.
- Trailers de coautoría (`Co-authored-by:`) están bien.
  En el código no van rastros de herramientas.
- Plantilla: `git config commit.template .gitmessage`.

Ejemplo:

```
gal: leer la duración del frame de la cabecera Gale

Los bytes 4..8 tras la máscara dan valores de ms plausibles (H23).
Sin ellos las animaciones iban a ritmo fijo.
```

## Comentarios

El comentario dice lo que el código no puede decir: el porqué, la fuente o la duda.
Una suposición sin fuente lleva su etiqueta (`no confirmado`, `inventado`, `experimento`…)
y, si puede mover comportamiento, su H\* en `COMPATIBILITY.md`.

No van banners, listas que repiten el código, ni el relato de
«antes pasaba X». Eso va en el commit.

`unsafe` lleva `// SAFETY:` y el invariante.
`#[allow(clippy::…)]` lleva el motivo en la misma línea.

## Contenido del juego

No se sube nada de un juego: textos, imágenes, capturas, assets extraídos,
ni nombres de scripts u objetos de un título concreto.
Tampoco se desensamblan binarios del juego ni se copia código de sus DLL.

Los tests usan fixtures sintéticos.
Lo que necesite un juego real va con `#[ignore]` y una variable de entorno
(README → Pruebas).

Layout visual: `--debug-layout`.
Un asset gráfico real lo mira quien prueba; no se pega en el repo.

## Antes de subir

```
cargo fmt --check
cargo clippy --all-targets
cargo test --lib
```
