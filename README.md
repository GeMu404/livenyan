# livenyan

Motor nativo en Rust + SDL3 para juegos hechos con LiveMaker.
Lee el VF, interpreta el LSB y dibuja escena, texto, menús, audio y vídeo.

No es un clon del runtime de Windows. Sigue el repertorio del manual
(comandos, props, novel system) con un pipeline propio: decode nativo,
letterbox SDL, fuentes del host. Esas divergencias van marcadas en
[`COMPATIBILITY.md`](./COMPATIBILITY.md).

Los formatos de archivo salen de lo documentado por
[pylivemaker](https://github.com/pmrowla/pylivemaker).
Qué comando está hecho, a medias o inventado: [`COMPATIBILITY.md`](./COMPATIBILITY.md).
Menú, LFT y media: [`LIVEMAKER-INTERFACE-REFERENCE.md`](./LIVEMAKER-INTERFACE-REFERENCE.md).

Que un título arranque no significa que sea jugable de punta a punta.
El soporte depende de los comandos y formatos ya implementados.

## Compilar

Arch Linux:

```sh
sudo pacman -S --needed rust sdl3 ffmpeg fontconfig noto-fonts-cjk
cargo build --release
```

Hace falta SDL ≥ 3.4: el present usa `SDL_SetDefaultTextureScaleMode`,
que no está en 3.2. Sin SDL 3.4 del sistema (o en Windows):

```sh
cargo build --release --features static-sdl
```

Eso pide `cmake` y compiladores de C y C++; usa el SDL de `sdl3-sys`.

Renderer por defecto: automático (`window.renderer` / `--renderer` vacío).
Se puede forzar `opengl`, `vulkan`, `software`, `gpu`, etc. Si el driver
no está, cae al automático. El backend Vulkan/ash y NVIDIA Optical Flow
quedaron en el tag `archive/vulkan-optical-flow`.

Escalado: `scale_filter` / `--scale-filter` / Opciones.
**Linear**, **Nearest**, **Sharp**, o **Native** (ventana = resolución
lógica 1:1, sin HiDPI ni letterbox interno; para Lossless Scaling /
Magpie / Gamescope). Aliases: `1x`, `ls`, `external`.
El motor no hace upscale.

Binario: `target/release/livenyan`

## Uso

```sh
livenyan /ruta/juego.exe          # VF dentro del exe, sin extraer
livenyan /ruta/al/juego/          # carpeta (.exe/.dat/.ext) o ya extraído
livenyan --info juego.exe
livenyan --dump-lsb juego.exe 00000001.lsb
livenyan --dump-texts ./traduccion juego.exe
livenyan --trace --steps 20000 juego.exe
livenyan juego.exe --debug-layout
livenyan juego.exe --fps-meter
```

`--info`, `--dump-lsb` y `--trace` no imprimen texto del juego;
`--show-text` lo muestra.

`--dump-texts DIR` escribe `texts.toml` con diálogos `TextIns`, opciones
estáticas de menú y subtítulos LCM. El cargador aplica esos tipos.
Cada entrada tiene `id` y `text`. Se traduce cambiando `text`.
Los marcadores `{{LV:TIPO:N}}` van exactamente una vez; se pueden mover
en la frase. Si faltan o se alteran, esa entrada no se aplica.
Si el juego mete la opción elegida como variable, se muestra la
traducción del menú y el script sigue viendo el valor original.
Al volver a exportar se conservan los textos con el mismo ID.
También se exporta desde Opciones.

Para cargar idiomas: un `.toml` por idioma en `translations/` junto al
juego (`translations/es.toml`, `translations/en.toml`).
`name = "Español"` junto a `version = 1` pone el nombre en el selector.
Si no hay catálogos, el juego arranca en el original.
El selector empieza en el primer idioma; las flechas cambian.
IDs de otros tipos de texto se ignoran.

`--debug-layout` dibuja cajas por tipo de objeto y los límites de
botones `.lpm`. Oculta imágenes y animaciones. El texto del juego
sigue en sus cajas, con el mismo formato que el render normal.

Los `Movie` prefieren `{stem}.gal` (GaleX, sin proceso). Si no hay, el WMV
se decodifica con `ffmpeg` en el `PATH`.
Repetición, pausa y stop siguen las props y comandos del script.
Se respetan los timestamps. Si showinfo no da `pts_time`, el clip sigue a 30 fps.
El VM guarda un búfer acotado alrededor del playhead.
El audio del WMV no se reproduce.
Los archivos de video se leen al iniciar cada reproducción y no se retienen
en la caché CPU de assets.

Las texturas SDL de imágenes comparten una caché GPU LRU.
Los cuadros GAL animados actualizan texturas reutilizables por objeto
(dos slots cuando hay fundido), en vez de crear y destruir una textura
SDL por cuadro. El presupuesto LRU de texturas no es un límite global de RAM.
Las decodificaciones de imágenes se ejecutan de a una para no superponer
sus buffers temporales; scripts y audio siguen en el pool de workers.
La caché CPU aplica LRU también a scripts parseados.
Al cambiar de escena se sueltan recursos recientes.
Una textura ya usada en el frame no se echa mientras se dibuja.
Si la escena pasa el presupuesto, la caché puede pasarse un rato
para no hacer desaparecer lo visible.
Cada cinco segundos, con `LIVENYAN_LOG=info`, sale una estimación
de uso por categoría (GAL/imágenes, vídeo, UI, destino de escena).
Es tamaño RGBA estimado, no una lectura del driver.

Otras opciones: `--res 1024x768`, `--font RUTA`, `--entry NOMBRE`,
`--threads N`, `--fullscreen`, `--mute`, `--config RUTA`, `--renderer DRIVER`.

El borde superior abre la barra: Salir, Pantalla completa, Opciones.
Opciones enciende o apaga el fundido de GAL animados.
Cubre objetos o grupos de imagen que ocupen al menos un tercio
de la resolución lógica. El grupo sale de un `TAG` explícito
(también cero), de hermanas bajo el mismo `PARENT`, o de animaciones
superpuestas con la misma secuencia de duraciones.
Se mide el rectángulo unido; no se usan nombres del juego.
En dos frames opacos se pinta primero el base y se mezcla el siguiente.
Frames con alfa, controles, menús, texto y vídeo no entran en ese fundido.
Con el fundido activo se usa VSync y el reloj del monitor.
Si el renderer no deja VSync, el limitador mira la frecuencia actual.
La preferencia queda en `$XDG_CONFIG_HOME/livenyan/ui-preferences.toml`.

FPS: `--fps-meter`, F3, o Opciones.
Muestra frames presentados (media de medio segundo) y el refresco detectado.

Arranque: `LIVENYAN_LOG=info livenyan juego.exe`.

### Perfil de memoria (Linux)

Para registrar una sesión real junto con sus procesos hijos (incluido FFmpeg), lanza el
juego mediante `python3 tools/profile-memory.py -- target/release/livenyan /ruta/juego.exe`.
El perfilador inicia el proceso y el muestreo juntos, no toma capturas y guarda en `/tmp`
una carpeta `livenyan-memory-*` con:

- `run.log`: log del motor en nivel `info` (incluye cachés, texturas estimadas y, cada
  cinco segundos, PCM retenido y bytes encolados en los canales de audio).
- `processes.tsv`: cada segundo, RSS, PSS, memoria privada/compartida, anónima, swap,
  CPU y cantidad de hilos por proceso de la sesión.
- `mappings.tsv`: cada 10 segundos, desglose de RSS/PSS por heap, mappings anónimos,
  stacks y archivos/mapeos compartidos.

Los valores de `processes.tsv` separan el RSS real del proceso de la suma de procesos
hijos; no sumes ambos como si fueran memoria privada única. `mappings.tsv` ayuda a ubicar
la memoria, pero las asignaciones del heap no identifican por sí solas el tipo de objeto
Rust que las reservó.

### Depuración

| Opción | Qué hace |
|---|---|
| `--trace [--steps N]` | VM sin ventana, N pasos (5000 por defecto) |
| `--pick N` | con `--trace`: opción de menú (0 = primera habilitada) |
| `--trace-conds` | con `--trace`: If/Elseif/While y sus valores |
| `--gal-stats RUTA` | estadísticas de un GAL; no muestra la imagen |
| `--snapshot-frame N SALIDA.png` | render oculto hasta el frame N (60 fps) y sale |

| Variable | Qué hace |
|---|---|
| `LIVENYAN_LOG` | nivel de `env_logger` (`warn` por defecto) |
| `LIVENYAN_CONDS` | parte del nombre de un script: condiciones al log `debug` |
| `LIVENYAN_TEST_GAME_DIR`, `LIVENYAN_TEST_FONT` | tests `#[ignore]` ([Pruebas](#pruebas)) |

- Configuración: `$XDG_CONFIG_HOME/livenyan/config.toml` (`config.example.toml`).
- Partidas: `$XDG_DATA_HOME/livenyan/<juego>/`.
- Los archivos del juego no se tocan.

## Ventana

Redimensionable. Se dibuja a la resolución lógica y se presenta con
letterbox; el ratón va a coordenadas lógicas.
F11 o Alt+Enter: pantalla completa.
SDL3 usa Wayland si está; no se fuerza X11.
Sin VSync, el bucle limita a 60 FPS.

## Estado

El detalle está en `COMPATIBILITY.md`. Resumen de lo que hay hoy:

- VF (exe/dat/partido, zlib, cifrado LM Pro) y LSB.
- VM: Calc, If, Call/Exit, Jump, bucles, Wait, variables.
- Objetos: imagen, mensaje, caja, tile, botón, Edit, Memo,
  Particle, Fire, Wave, mapa, slider, scrollbar, gauge.
  SetProp/GetProp, ObjDel, PropMotion.
- TextIns con máquina de escribir e imagen GAL inline.
  Historial, CallHist, ClrHist. Eventos PAUSE, MESOFF, PLAYMOVIE, STOPMOVIE.
- Menús y PrevMenu. Clic, hover, RCLICKSCRAP, MenuClose.
- Flip 表/裏. Wipes NONE/FADE, WHITE/BLACK/FLASH,
  y recortes (blinds, cortinas, scroll, grid, dither, sudare,
  spot, círculo, crack, abanico, bloques, máscara).
  Mosaico, giro, ripple, blur, twist, zoom y rubber siguen en fundido.
- Cinema/LCM de imagen: duración del archivo, rotación y recorte del clip.
  Sin LCM usable, placeholder en milisegundos.
- WMV por ffmpeg, sin audio. WAV/OGG por SDL3.
  MIDI sintetizado (I16), no el mapper de Windows.
- GameSave/GameLoad: escena, pila, globals, cabinets. Slots viejos cargan.
- Temporizadores, ONPLAYEND, PAUSED.

A medias o sin hacer, entre otras cosas: audio del vídeo,
Particle con SOURCE `.lmt` por partícula, eventos de texto sin inventariar,
y confirmar a ojo menú, save y cinema en un título real.
`--debug-layout` sirve para el layout; los gráficos los mira quien prueba.

WAV/OGG salen por el dispositivo predeterminado de SDL3.
SDL convierte formatos y sigue el cambio de salida del sistema.
El log de inicio dice qué dispositivo quedó.

## Pruebas

Fixtures sintéticos, sin datos de un juego:

```sh
pip install pylivemaker
python3 tools/gen_fixtures.py tests/fixtures
cargo test
```

Tests que piden recursos no versionados van con `#[ignore]`:

```sh
cargo test -- --ignored
```

| Variable | Contenido |
|---|---|
| `LIVENYAN_TEST_GAME_DIR` | carpeta `data` de un juego LiveNovel (lee `ノベルシステム/画像/btn.gal`) |
| `LIVENYAN_TEST_FONT` | ruta a `ume-tgo4.ttf` (Ume Gothic) |

## Créditos

Formatos VF/LSB/GAL y tablas de comandos: [pylivemaker](https://github.com/pmrowla/pylivemaker)
(Peter Rowlands), GPL-3.0. El manual en `docs/livenovel/` es la copia de ese árbol.

Pistas de comportamiento, reimplementadas aquí y contrastadas con el manual
cuando hay cita. No son código copiado:

- [livemaker_player](https://github.com/tabing010102/livemaker_player)
- el port Android de livenyan
- [retrom-project/livenyan](https://github.com/retrom-project/livenyan)

El detalle de cada pista está en [`COMPATIBILITY.md`](./COMPATIBILITY.md).

## Licencia

GPL-3.0-or-later (derivado de pylivemaker, GPL-3.0). Ver `LICENSE`.
