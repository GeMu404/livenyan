# Compatibilidad LiveMaker → livenyan

Base de conocimiento del motor: **qué hay**, **cómo**, **comportamiento esperado**, **fuente**, **huecos**.

Antes de implementar o “arreglar” semántica: leer esto + [`LIVEMAKER-INTERFACE-REFERENCE.md`](LIVEMAKER-INTERFACE-REFERENCE.md) + la página citada bajo `docs/livenovel/`. No subir el repo entero al contexto: este archivo es el índice.

## Postura del proyecto (no es 1:1)

livenyan es una **interpretación moderna y óptima** del *repertorio* LiveMaker (comandos, props, novel system), no un emulador bit-a-bit del runtime de Windows.

- **Compatibilidad de contenido:** los scripts/LSB deben poder expresar la misma historia y lógica.
- **Libertad de implementación:** timing, decode, escalado, tipografía del host, I/O, etc. pueden **divergir a propósito** si mejora latencia, claridad o mantenimiento.
- **No confundir** “mejor que el original” con “no sabemos qué hacía el original”.

### Cómo etiquetar un cambio

| Etiqueta | ¿Qué es? | ¿Objetivo 1:1? | Ejemplo |
|----------|----------|----------------|---------|
| **fuente primaria** | Comportamiento tomado del manual / enum documentado | Seguir el manual | `PCReset` AllClear |
| **experimento** | Medido vs motor original | Acercarse o documentar delta | Comparar un wipe |
| **no confirmado** | Inferencia; manual calla | No venderlo como LM | Orden args `TEXTSPD` |
| **interpretación livenyan** | Divergencia **deliberada** (UX/perf/portabilidad). Diseño estable. | **No** — es la forma livenyan | Vídeo a tamaño nativo (menos latencia que forzar escala al lienzo en ffmpeg) |
| **inventado (hueco)** | Relleno para no romper flujo mientras falta diseño/datos | Sustituir o confirmar | Wipe desconocido → fade; `SAVESCREEN` → `true` |
| **temporal** | Apaño con fecha de caducidad explícita | Reemplazar | Placeholder Cinema ms fijos *hasta* LCM usable |

**No uses “parche” ni “fix temporal”** para una interpretación deliberada: eso ensucia el mapa.  
**Sí usa `temporal`** solo si el comentario/commit dice qué lo reemplaza.

Al documentar una **interpretación**: anota *qué hacía / haría LM (si se sabe)*, *qué hace livenyan*, *por qué* (latencia, Linux, SDL…).

## Cómo usar (humanos y agentes)

1. Buscar el comando / tag / decisión por nombre.
2. Mirar **Estado** y **Fuente** (incl. interpretación vs inventado).
3. Cambio ambiguo de *semántica de script*: cita manual/strings/experimento; actualizar la fila.
4. Cambio de *pipeline/UX*: marcar **interpretación livenyan** + motivo; no fingir que el manual lo pide.
5. No promover inventado/temporal a “así es LiveMaker” ni a interpretación sin escribir el porqué.
6. Si un script repite un patrón ya visto, citar el **H\*** de [Hallazgos](#hallazgos-comportamiento-aún-movible) antes de copiar la propiedad a otro objeto.

### Estados (cobertura)

| Estado | Significado |
|--------|-------------|
| `ok` | Suficiente para scripts reales; puede incluir interpretación documentada. |
| `partial` | Subset útil; falta o approx en otra parte. |
| `placeholder` | Mantiene el flujo; efecto real incompleto (**suele ser temporal/inventado**). |
| `noop` | Aceptado sin efecto (documentado). |
| `unimpl` | `unimpl:*` / ignorado. |

### Tiers de fuente / decisión

`fuente primaria` · `experimento` · `no confirmado` · **`interpretación livenyan`** · `inventado (hueco)` · `temporal`

Citas: `docs/livenovel/…`, `docs/live-dll-strings.txt`, fixture/`--trace`, o párrafo “por qué divergimos” en esta tabla.

### Código de anclaje

| Área | Dónde mirar |
|------|-------------|
| Dispatch LSB | `src/vm/mod.rs` (`step`) |
| Flujo / Reset | `src/vm/step_flow.rs` |
| Flip / texto cmd | `src/vm/step_text.rs`, `src/vm/wipe.rs` |
| Objetos nuevos | `src/vm/step_obj.rs` |
| Tags en texto | `src/vm/text_hist.rs` → `system_text_event` |
| Velocidad texto | `src/vm/media.rs` (`cps_of`) |
| Props / menú | `LIVEMAKER-INTERFACE-REFERENCE.md`, `src/vm/menu.rs` |

---

## Comandos LSB (`CmdType`)

Ids: `src/lsb/names.rs`. Parse: `src/lsb/mod.rs`.

| Id | Cmd | Estado | Esperado (LiveMaker / manual) | livenyan hoy | Fuente / notas |
|----|-----|--------|-------------------------------|--------------|----------------|
| 0–2 | If / Elseif / Else | `ok` | Bifurcación por Calc | Igual | flujo estándar |
| 3 | Label | `ok` | Marca | Trace / destino Jump | |
| 4 | Jump | `ok` | Salto a Page[:Label] | `goto_script`. Un salto hacia atrás en el mismo script cede el paso lógico de 16 ms: **interpretación livenyan** (el manual no habla de frames; sin ese corte un bucle de mapa avanza una vez por present y a 144 Hz el paso queda más corto que `PropMotion`) | `object.html` tiempo de `PropMotion` en ms; tasa del runtime original **no confirmado** |
| 5 | Call | `ok` | Llamada con stack | Stack + `@ParamStr` / `@ParamCount` | `sequence.html`: args por `@ParamStr[0…]`. Pista: livemaker_player COMP-0010 |
| 6 | Exit | `ok` | Return si Calc | `do_return` | |
| 7 | Wait | `ok` / `no confirmado` | Espera tiempo / cond | Implementado; Wait 0 edge. El Wait 0 literal cede un paso lógico de 16 ms, no un present | Comentarios en `step_wait` |
| 8–10 | BoxNew / ImgNew / MesNew | `ok` / `no confirmado` | Crear componentes | `step_obj_new`. Recrear un visual conserva el anterior como `nombre_2` (manual calla; pista livemaker_player `16DA58`). Imagen y tile: `PR_BRIGHTNESS` 0 igual, 255 blanco, -255 negro | `graphic.html` 明るさ |
| 11 | Timer | `ok` | Temporizador | Timers + eventos | |
| 12 | Movie | `ok` / `partial` | Vídeo | GaleX anim si magic/stem `.gal` (piso); si no ffmpeg CLI; decode **nativo** (I1, I17). `ALPHA`≤0 al crear → 255 (**experimento**). Sin `pts_time` de showinfo, pacing a 30 fps | Manual size; **interpretación** latencia/port |
| 13 | Flip | `partial` | 表/裏 + wipe | `FL_OUT`/`FL_STAY` según `graphic.html`. Padre `BACKSURFACE` nace en 裏. Targets vacío: `FL_STAY` intercambia superficies; `FL_OUT` superpone 裏. `Delete` borra 裏. Mensajes y sus padres no cambian de superficie si targets vacío (**I12**). FL_OUT sin Delete → `back`; **experimento** (H3) MESOFF/FACE→再生中: `SetProp VISIBLE=1` desarchiva. NONE/FADE; WHITE/BLACK cambian de superficie a mitad del tiempo, cuando el color cubre; FLASH cambia al empezar; overlay (I7); recortes de I6, incluida la máscara; mosaico y wipes de píxel en fade (I6) | `graphic.html` / novel MESOFF. Pista de superficies: port Android livenyan y retrom; cerrado con el manual |
| 14 | Calc | `ok` | Evaluar expresión | | |
| 15–16 | VarNew / VarDel | `ok` | Vars + Scope | Scope 0\|3 → globals; 1\|2 locals | Reset conserva scope 3 |
| 17–18 | GetProp / SetProp | `ok` | Props objeto | Missing SetProp = no-op LM. `PR_ALPHA` 0–254 mezcla, 255 opaco, 256–511 aditivo (`graphic.html`). Intensidad aditiva `alpha-256`: **no confirmado**. `PR_ANGLE` (256 = 360°) y `PR_FLOATANGLE` (2π = 360°) se reescriben entre sí; el dibujo rota alrededor de `PR_OFFSET*` y voltea con `PR_FLIPH`/`PR_FLIPV`. El sentido horario es el de SDL: **no confirmado**. `PR_CLIP*` recorta el componente y sus hijos. `PR_INDEX` elige el frame GAL (0～) | `graphic.html` |
| 19 | ObjDel | `ok` | Borrar + cascada | `scrap_component` | |
| 20 | TextIns | `ok` | Insertar texto TpWord | Plan Pending + plays | `<PG>` coalesce: `script.html` |
| 21 | MovieStop | `ok` | Parar película | | |
| 22 | ClrHist | `ok` | Limpiar historial | | |
| 23 | Cinema | `partial` / `no confirmado` | LiveCinema / LiveMotion | LCM/LMT de imágenes: cada clip dura lo que marca el archivo (60 fps). `PR_REPEAT` / MODE `R` (`script.html` リピート再生; `media.html` PR_REPEAT): si el final retoma una fuente ya vista, ese final sigue y un comienzo como la reacción al clic se ve una vez; si el último clip estrena fuente, la línea entera vuelve a empezar (**experimento** test2, **no confirmado**). Predecesor hacia adelante y sonidos en `(after, through]`. `.lmt` usa el mismo layout (`graphic.html` SOURCE de moción). SOURCE `.lmt` ignora ALPHA, zoom, centro, brillo y coordenadas de zoom del host (`graphic.html` / `interface.html` / `text.html`). Un Cinema con SOURCE `.lmt` entra en la misma regla: **no confirmado**. `PR_FLIPH`/`PR_FLIPV` y `PR_ANGLE`/`PR_FLOATANGLE` se dibujan alrededor de `PR_OFFSET*` (`graphic.html`). El sentido horario es el de SDL: **no confirmado**. `PR_CLIP*` recorta el componente y sus hijos; ancho o alto 0 deja el recorte apagado (`graphic.html`). El origen relativo al componente es **no confirmado**. `PR_INDEX` elige el frame GAL (0～, `graphic.html`). `PR_PAUSED` / `PR_ANIPAUSED` congelan el reloj del GAL y del cinema (`graphic.html`). `PR_AUTOSCRAP` con `PR_REPEAT` falso borra el componente al último frame (`media.html` / `graphic.html`). El clip LCM rota en grados y recorta la fuente (pista livemaker_player; **no confirmado**). Sin archivo usable, placeholder en ms | `graphic.html` PR_REPEAT / SOURCE; **experimento** test2. Pistas: livemaker_player `lcm.md` / `lmt.md` / `cinema.md` |
| 24 | Caption | `ok` | Caption | | |
| 25–26 | Menu / MenuClose | `ok` / `partial` | Menús | El script sigue tras el comando (SetCheck, Flip). El menú queda modal hasta cerrarlo; el clic dispara ONSELECT en el acto. `PR_IGNOREMOUSE` deja pasar el clic al panel. El manual no da enteros (`graphic.html` IM_*). 0 recibe, 1 ignora todo, 4 en la caja de mensaje deja pasar el clic izquierdo. En un botón, 4 no se traga el clic izquierdo: el OK de un diálogo de entrada lo declara así. 2 y 8: **no confirmado**. El texto se dibuja en el orden de la escena: un hermano con más prioridad (el deslizador) queda encima | interface.html; `graphic.html` マウス透過 |
| 27 | Comment | `ok` | Ignorar | | |
| 28 | TextClr | `ok` | Vaciar texto caja | | |
| 29 | CallHist | `ok` | Volcar historial | | |
| 30 | Button | `ok` | Botón | | |
| 31–35 | While* / Break / Continue | `ok` | Bucles | WhileInit y un WhileLoop con trabajo siguen en el mismo paso lógico. Una vuelta que solo sondea control (While/If/WhileLoop) cede ese paso de 16 ms: **interpretación livenyan** (el menú de espera no trae Wait; el presupuesto no debe cortarlo). El presupuesto corta un bucle que no cede | `sequence.html`「ループ」; pista: port Android / livemaker_player COMP-SAVEFLOW-01 |
| 36–37 | ParticleNew / FireNew | `partial` | FX | Particle: modos `PM_*` y params de `graphic.html`. El paso de 60 Hz y las curvas son **interpretación livenyan**. Los enteros `PM_*` 0–4: **no confirmado**. SOURCE `.lmt` todavía no anima cada partícula. Fire: `PR_POWER` y tamaño `ORIG*`×zoom (`graphic.html`). Difusión, paleta y paso de 40 ms: **interpretación livenyan**. ORIG ausente → 8: **no confirmado**. Lado del búfer tope 1024 para que `w*h` no desborde: **interpretación livenyan** | `graphic.html` |
| 38–39 | GameSave / GameLoad | `ok` | Save slots | Snapshot de globals (con arrays), escena, cabinets, pila y grupos `PushVar`. Tras cargar se reanuda en la línea siguiente al `GameSave`; si `Page` no está vacío se llama esa página (`file.html` ロード後コール先). Slots `NySave103`/`NySave104` siguen cargando; `NySave105` guarda el `CmdType` de cada objeto. `NySave103` no tiene PC: el salto legado a `Page` se conserva. Un slot 104/105 con snapshot truncado o ilegible no carga: warn y error, sin caer al salto legado. Guardar no reescribe un `save.dat` dañado: si falta la cabecera VF o una entrada no se lee, la escritura falla y el archivo queda igual | `file.html` 現在の状態 |
| 40 | PCReset | `ok` | PC → Page; AllClear = stack | `step_pc_reset` | **fuente primaria** `sequence.html`「PCリセット」 |
| 41 | Reset | `ok` / `no confirmado` | Wipe escena + vars (≠ status) + stack → Page | `step_reset`; status = scope 3. Conserva el búfer `PushVar` (manual calla; pista livemaker_player) | **fuente primaria** `sequence.html`「リセット」 |
| 42 | Sound | `ok` / `partial` | Audio canal | Cada canal conserva su volumen; `PR_VOLUME` 0–1000 y `PR_PAN`/`BALANCE` −10000–10000 (`media.html`). Curva de pan lineal: **no confirmado**. MIDI (`.mid`/`.midi`) se sintetiza a PCM (**I16**); `tutorial01.html` lista MIDI entre los sonidos | SDL3 |
| 43 | EditNew | `ok` | Edit | | |
| 44 | MemoNew | `ok` / `interpretación` | Memo multilínea | Edición como Edit, con salto de línea, flechas y Home/End de la línea (`interface.html` 複数行). El caret y el ancho estimado son la misma regla del Edit: **interpretación livenyan** | `interface.html` |
| 45 | Terminate | `ok` | Fin programa | `State::Ended` | |
| 46 | DoEvent | `ok` | Despachar cola / yield | | |
| 47 | ClrRead | `ok` | Olvidar TextIns leídos | | |
| 48 | MapImgNew | `ok` | Imagen mapa | | |
| 49 | WaveNew | `ok` / `interpretación` | Wave | Los hijos se desplazan en X. AMP, WAVELEN y DELAY (`graphic.html`). La senoide es **interpretación livenyan** | `graphic.html` |
| 50–54 | Tile / Slider / Scrollbar / Gauge / CGCaption | `ok` / `partial` | UI | Scrollbar/menú: interface ref. Gauge: recorta la primera celda a `PR_VALUE` entre `PR_MIN` y `PR_MAX` (`interface.html`). El largo de celda sale de `BARSIZE` del LSB; el manual no lo nombra (**no confirmado**). La barra de disminución y `PR_DURATION` siguen pendientes. CGCaption: glifos de `PR_MAPTEXT` / `PR_GLYPHWIDTH` / `PR_GLYPHHEIGHT` (`text.html`). El present recorta cada celda de la hoja con UV; no rasteriza la fuente. `PR_WIDTH` 0 usa el ancho del texto; si no, `HA_RIGHT` tomaría el resto de la pantalla (**no confirmado**) | `interface.html` ゲージ作成; `text.html` 画像キャプション作成 |
| 55 | MediaPlay | `ok` / `partial` | Play media | | |
| 56 | PrevMenuNew | `ok` | PrevMenu .lpm | | |
| 57 | PropMotion | `ok` / `no confirmado` | Animar prop numérica | `MT_NORMAL` lineal. `MT_INC`/`MT_DEC` usan `t²` y `1-(1-t)²` (**interpretación livenyan**): `object.html` solo dice 加速/減速. Los enteros 0/1/2 son pista del compilador. El nombre vive en `Exists` hasta que termina (`object.html`). `Paused` del LSB (≥108) congela el avance; despausar con `SetProp PAUSED`: **no confirmado** | `object.html` |
| 58 | FormatHist | `ok` | Formato historial | | |
| 59–60 | SaveCabinet / LoadCabinet | `ok` | Guardar/restaurar objs de 裏 | Solo componentes de 裏; el mismo nombre reutiliza el cabinet; LoadCabinet vuelve a 裏 | `object.html` |
| 61–63 | IFDEF / IFNDEF / ENDIF | `noop` | Preprocesador chart | No-op si aparecen en LSB | Runtime **no confirmado** |

---

## Tags / sysevents de texto (`\x01NAME`…)

Dispatch: `system_text_event` en `src/vm/text_hist.rs`. Manual: `docs/livenovel/script.html`.

| Tag | Estado | Esperado | livenyan | Fuente / notas |
|-----|--------|----------|----------|----------------|
| PAUSE | `ok` | Clic / TEXTPAUSED + ONNOTIFY | Igual | `script.html` / novel system |
| TEXTCLEAR | `ok` | Vaciar caja | Igual | |
| MESON / MESOFF | `ok` | Visibilidad vía novel system | Solo ONNOTIFY | No hardcodear VISIBLE |
| WAITPLAY | `ok` | Esperar efecto/obj | `wait_for` + click skip | |
| PLAYMOVIE / STOPMOVIE | `ok` / `partial` | Vídeo inline | Objeto `ムービー` + ffmpeg | |
| CREATECG / CHANGECG / DELETECG | `partial` | CG / color / alín | `CREATECG` coloca con X/Y (`script.html` IMAGE; omitido = C). `CHANGECG` no trae X/Y (`CHGIMG`): conserva el TAG del `CREATECG` y recoloca con el tamaño nuevo. `CHGIMG` cambia el archivo de la imagen que ya está en pantalla: `CHANGECG` no recrea el objeto ni lo pasa delante | Resto **sin verificar** (H7). El TAG y el recentrado salen del manejador de eventos LiveNovel |
| PLAYSND / STOPSND | `ok` | SE/BGM canales | | |
| TEXTSPD | `ok` / `partial` | TIME ms/char; ABSOLUTE | Override `text_char_ms` | Orden args **no confirmado**; relativo = **I8** |
| TXSPF / TXSPN / TXSPS | `ok` | Fast / normal / slow | 0 ms / clear+256 / ×3 baseline | **I8** |
| SYSMENUON/OFF SAVELOADON/OFF | `partial` | Permisos menú/save | ONNOTIFY only | Puede no bastar |
| OPENURL | `ok` | Abrir URL | `xdg-open` / `open` / `cmd start` | `script.html` + Func OPENURL |
| WALLPAPER | `noop` | Wallpaper SO | Ignore + warn | Como SETWALLPAPER false |
| WAITFOR | `ok` | Esperar componente | Como WAITPLAY + CLICKABORT | `script.html` |
| QUAKE / STOPQUAKE | `ok` / `partial` | Temblor Q/W/B | Offset dibujo | Orden args **no confirmado**; Q = **I9** |
| *(otros)* | `unimpl` | — | `unimpl:text sysevent` | Inventariar con `--trace` |

`<PG>` / `<PS>`: glifos Return, no sysevent. Con diálogo (`Glyph::Char`): clic según `script.html`. Coalesce `<PS>`/`{PAUSE}`+`<PG>`: fusión **inventada**. `<PG>` con `cur` vacío (p. ej. tras `{PAUSE}`/`TEXTCLEAR` o STOPSND): solo Clear, sin clic — **experimento** (H10). Sin caracteres en todo el TextIns (logo): `<PG>` solo Clear — **experimento** (si no, negro + clic muerto tras logo/Iniciar).

---

## Interpretaciones livenyan (divergencia deliberada)

Diseño estable: **no** son bugs ni “hasta que haya 1:1”.

| ID | Área | LM / ingenuo | livenyan | Por qué |
|----|------|--------------|----------|---------|
| I1 | Decode Movie/Cinema frames | Escalar en ffmpeg al tamaño lógico/pantalla (latencia alta) | Decode a **tamaño nativo**; escala en present/SDL | Menos CPU al abrir; letterbox/sharp ya escalan |
| I2 | Present | Ventana GDI LiveMaker | El VM arma un `Frame` de quads. La textura se sube una vez; el present muestrea y no decodifica. Letterbox SDL3 + `scale_filter`. El present recorta al rectángulo del letterbox: un quad fuera del lienzo lógico no pinta las franjas. Escritorio: SDL GPU. Vita: el mismo `Frame` en SDL Renderer | Portabilidad / nitidez moderna. El decode queda en workers. En la ventana GDI lo que salía de pantalla no se veía |
| I2b | Present nativo | Ventana a tamaño de monitor / GDI | `scale_filter=native`: ventana = lógico, sin HiDPI ni letterbox; el escalado lo hace LS/Magpie/Gamescope | Un solo escalado externo (sin doble upscale) |
| I3 | Tipografía host | ＭＳ ゴシック | Noto CJK u otra si falta | Linux/Windows sin fuentes JP |
| I4 | `TOSCREEN*` / coords | Espacio ventana Windows | Identidad en espacio lógico | El letterbox lo resuelve el present |
| I5 | Renderer | DirectDraw/GDI/etc. | SDL GPU en escritorio (Vulkan/D3D12/Metal); SDL Renderer en Vita y si GPU no abre | Mantenibilidad; OF archivado. SDL GPU oficial no cubre el homebrew de Vita |
| I6 | Flip wipe ≠ NONE/FADE/WHITE/BLACK/FLASH | Wipe geométrico LM | Recorte de blinds, cortinas, scroll, grid, dither, sudare, spot, círculo, crack, abanico, bloques y máscara. Param1/Param2 según `graphic.html`. Máscara: umbral por gris, **interpretación**. Mosaico, giro, ripple, blur, twist, zoom y rubber siguen en fundido | Recorte predecible sin framebuffer de atrás |
| I7 | WP_WHITE/BLACK/FLASH | Blanco/negro: frente, color, atrás. Flash: blanco y atrás | Overlay RGBA, sin tocar `ALPHA`. El cambio de superficie va a mitad en blanco/negro y al inicio en flash | `graphic.html` + present SDL |
| I8 | TEXTSPD relativo / TXSPS | ? | Baseline 60 cps; slow ×3 | Números estables livenyan |
| I9 | QUAKE tipo Q | ? | Hash ruido acotado | Suficiente para “temblor” |
| I10 | GETDISPLAYMODE | Modos Win32 | Siempre `0` (ventana lógica) | Sin exclusive FS LM |
| I11 | Clic / hover | Rectángulo WIDTH×HEIGHT | Si la prop es ≤ 0, el tamaño del archivo (imagen, botón, tile) y luego zoom | El novel system no guarda esas props; si no, la miniatura se ve y no recibe el clic |
| I12 | Flip sin targets | `graphic.html`: `FL_STAY` vacío intercambia 表/裏; `FL_OUT` vacío superpone 裏; `Delete` borra 裏 | Superficies reales (`BACKSURFACE` = 裏). Mensajes y sus padres no cambian de superficie. El fundido dura `Time` y no escribe `ALPHA` | El intercambio crudo apaga el cuadro del novel system |
| I13 | Present al cambiar de escena | El cuadro anterior se queda hasta que decodifica cada imagen nueva (mapa, countdown, overlays) | Se presenta cuando cada imagen visible que el cuadro va a dibujar ya está en GPU, o falló. Solo espera archivos de imagen; un SOURCE `.lcm` o `.lmt` no retiene el cuadro. Mientras falta alguna, la ventana conserva el cuadro ya presentado y no omite el GAL. El hilo de present no lee disco ni decodifica. Un GAL animado reescribe el slot con el frame pedido y el siguiente en RAM. El tope GPU conserva las texturas visibles; el calentamiento del script queda en CPU y no desaloja la escena. El script del Flip no espera a la carga | Presentar solo la banda de fondo dejaba el primer dibujo de algunos GAL sin tamaño ni textura: el sprite desaparecía un instante. Esperar a las imágenes visibles evita ese hueco; un corte de escena puede conservar el cuadro anterior hasta que esas imágenes estén listas |
| I14 | Texto de contorno al agrandar | Raster a `FONTHEIGHT` y estirar el framebuffer | El texto de contorno se rasteriza al tamaño del letterbox y se dibuja en coords lógicas; el present escala el `Frame` 1:1 a ese rectángulo. `.lft` no se agranda. `scale_filter=native` se queda a 1×. SaveScreen baja a lógico con nearest | `text.html` (`フォントの高さ`). Ume/TTF se ve suave en ventana grande; Native deja un solo escalado externo |
| I15 | Idle tras clic | El idle del cuadro sondea `@RClick` al volver el handler | Si el idle del inicio del frame no corrió porque había un evento, se dispara otra vez antes de borrar el flanco | Sin eso el menú de botón derecho abre y el mismo clic avanza el texto. Pista: port Android de livenyan |
| I16 | MIDI | Mapper Win32 / DLS del sistema | Sintetizador propio (seno + ruido en el canal 10). `@MidiPort` / `@MidiPorts` exponen un solo puerto `livenyan` | Linux no tiene el mapper ni `gm.dls`. El timbre no es el de Windows |
| I17 | Movie backends | Solo WMV + proceso `ffmpeg` | Dispatcher: GaleX multi-frame+delays (sin `Command`) o ffmpeg CLI si el host lo tiene; al resolver asset se prefiere `{stem}.gal` | Desktop sin PATH; scripts siguen apuntando a `.wmv` |
| I18 | Paso lógico del script | Un present = un ceder de Wait 0 / salto atrás / While de sondeo | Motions y GAL siguen `now`. El script cede como mucho cada 16 ms, aunque el monitor vaya a 144 Hz | Si no, el bucle de mapa suma una casilla por cada present y el paso deja de seguir el reloj. 16 ms = `--trace`. Tasa original **no confirmado** |
| I19 | Precarga de escena | El runtime pide el recurso cuando el comando lo nombra | Antes de jugar se arma un árbol de LSB: cada script guarda las imágenes que nombra y los scripts que abre. Al entrar al script el almacén de present pide esas imágenes a workers, detrás de las visibles. La caché de assets no vuelve a decodificar esos píxeles: el reloj del VM solo lee las duraciones de frame. No hay caché RGBA en disco. Un nombre calculado en runtime sigue el pedido corto | El Flip no puede esperar a que el script cargue la escena para recién entonces componerla. Escribir todos los frames descomprimidos inflaba disco y el draw leía ese archivo |

## Huecos / temporales (ejecución posible, deuda o duda)

| ID | Área | Qué hace | Clase | Cómo seguir |
|----|------|----------|-------|-------------|
| W1 | *(cerrado → I6/I7)* | — | — | — |
| W2 | *(cerrado → I12)* | — | — | — |
| W3 | Cinema sin LCM | Placeholder ms | **temporal** | LCM + duración real |
| W4 | *(cerrado)* Particle/Fire/Wave/Memo | — | — | Wave deforma a los hijos; la fórmula sigue siendo interpretación |
| W5 | SAVESCREEN | GaleX on-demand | `ok` / **interpretación** | Readback **solo** si hay pedido; TRUE diferido hasta render; encode zlib en CPU |
| W5b | COPYFILE | mem:/save:/host | `ok` | calc.html; VFS `mem_files` + blob en `save.dat` |
| W6 | SETWALLPAPER / tag | `false` / ignore + warn | interpretación “no wallpaper host” | Opcional API DE |
| W7 | IFDEF* | no-op | no confirmado | ¿Aparecen en LSB? |
| W8 | TextIns caja ausente | Stand-in | inventado | OK si novel system lo asume |
| W9 | *(cerrado)* | Call usa `@ParamStr` | **fuente primaria** `sequence.html` | — |
| W10 | Props WIDTH/HEIGHT Movie | Ignorados | **I1** | Mantener |
| W11 | *(cerrado)* LCM angle/clip | Se aplican al sprite | Pista livemaker_player `lcm.md` / `cinema.md`: grados y recorte de fuente. El manual no describe el LCM: **no confirmado** | |
| W12 | LFT U+0020 / TTF | Síntesis / Noto | inventado + I3 | |
| W13–W15 | *(cerrado → I8/I9)* | — | — | — |
| W16 | SYSMENU* | Solo ONNOTIFY | inventado | Trace novel system |
| W17 | WP_* ids | Orden graphic.html | no confirmado | Dump ids. Pista livemaker_player: WHITE/BLACK/FLASH = 12/13/14, igual que la tabla |

---

## Funciones Calc (`Func::*`) — stubs conocidos

| Func | Estado | Notas |
|------|--------|-------|
| OPENURL | `ok` | Abre URL del SO |
| SETWALLPAPER | `noop` | `false` + warn (sin API escritorio) |
| SAVESCREEN | `ok` | GaleX200 desde framebuffer; mem:/save:/host; readback on-demand |
| COPYFILE | `ok` | mem:/save:/host (calc.html) |
| FIXSTR | `ok` | Quita lead SJIS huérfano / `U+FFFD` tras Copy por bytes |
| COPY (bytes) | `ok` | Índices CP932; JCopy = caracteres (**fuente primaria** calc.html) |
| ADDDELIMITER | `ok` | Si la cadena no está vacía, añade el separador al final (**fuente primaria** calc.html) |
| INDEXOFMENU | `ok` | Índice del texto en el menú, o -1 (**fuente primaria** calc.html) |
| INPRIMARY | `ok` | TRUE si el componente está en 表 (`calc.html`) |
| COPYMEM | `ok` | Copia var2 en var1 si tipo y tamaño coinciden (`calc.html`) |
| HANTOZEN | `ok` | Semiancho ASCII → ancho completo (`calc.html`) |
| ENCODEDATE / ENCODETIME | `ok` / `no confirmado` | Fecha+hora sumables como el manual; origen TDateTime 1899-12-30 |
| DECODEDATE / DECODETIME / GETYEAR…GETWEEKJSTR | `ok` | Partes de fecha/hora; domingo = 1; inglés completo y japonés de un carácter (`calc.html`) |
| ZENTOHAN / ISPATHDELIMITER | `ok` | El ejemplo de ZenToHan; el delimitador es el byte CP932 1-based (`calc.html`) |
| GETVARTYPE | `ok` | `PT_INT`…`PT_STR` = 1…4 (ParamType del LSB; `calc.html` nombra los tipos) |
| ASSIGNTEMP | `ok` | `@Temp` lee y escribe la variable enlazada (`calc.html`) |
| DELETESTACK | `ok` / `no confirmado` | Índice 0～ en orden de apilado; no quita el frame actual (pista livemaker_player) |
| LISTSAVECAPTION | `ok` | Títulos y números de slots con caption; devuelve el recuento (`calc.html`) |
| CREATEOBJECT / DELETEOBJECT | `ok` / `no confirmado` | Crea/borra el componente. `LT_BOX` = 2 por índice NativeKinds (pista livemaker_player) |
| LISTCOMPO | `ok` / `no confirmado` | Tipo (`LT_NONE` = todas), padre (`""` = 表, `BACKSURFACE` = 裏, omitido/`ALL` = todos), recursivo omitido = FALSE (`calc.html`). Sin coincidencias: array vacío (el runtime que deja una celda vacía es pista livemaker_player). Los números `LT_*` siguen el índice NativeKinds |
| `@MouseX` / `@MouseY` | `ok` | Enteros del cursor; se pueden escribir (`calc.html`). El valor escrito no mueve el ratón del host: **interpretación livenyan** |
| SELECT* / EXTRACTFILE / IME / ALERT | `noop` | Sin UI de host: FALSE + warn |
| STRINGTOARRAY | `ok` | Parte por salto o separador; vacío → una celda (`calc.html`) |
| SETARRAY / GETARRAYSIZE | `ok` | SetArray fija tamaños, también 2D. GetArraySize sin dim = celdas; dim 0 = último índice (`calc.html`). Cada dimensión ≤ 1e6; el producto parcial ≤ 1e6 celdas y como mucho 32 dimensiones. Un 0 al final no salta el tope. Si se pasa, no redimensiona: **interpretación livenyan** |
| GETCINEMAPROP / SETCINEMAPROP | `partial` / `no confirmado` | Clip con nombre (`script.html`). Solo `COP_SOURCE` (`calc.html`). El número 65 es pista livemaker_player. El nombre del clip está en LCM/LMT v113 |
| ADDARRAY / INSERTARRAY / DELETEARRAY / TRIMARRAY | `ok` | Concatenan o recortan 1D según los ejemplos de `calc.html` |
| GETDISPLAYMODE | `ok` | Siempre 0 (**I10**) |
| DB* | `ok` / `partial` | Subset en `src/db.rs`. `DBCreateTable` deja la tabla activa (`calc.html`). El TSV usa la primera línea como campos: el nombre es el primer token (`nombre tipo longitud`, `calc.html`). `DBClearTable` borra todas las tablas; `DBClearRecord` borra los registros y deja los campos (`calc.html`). Nombre omitido: tabla activa. Nombre inexistente: FALSE, sin tocar la activa (**no confirmado** si LiveMaker hace otra cosa) |
| Resto unimpl | `unimpl` | `unimpl:func …` en `--trace` |

---

## Pendiente priorizado (sin juego vs con juego)

### Se puede avanzar con manual + fixtures

- Wipes de mosaico, giro, ripple, blur, twist, zoom y rubber, o dejar el fundido I6.
- Banco GM/SF2 para MIDI, o dejar I16.
- VFS `mem:` / `save:` + encoder GAL (SaveScreen).
- Fixtures sintéticos extra; ampliar tabla con nuevos `unimpl:`.

### Necesita juego buildado o original (`--trace` / ojos)

1. Inventario real `unimpl:cmd` / `unimpl:text` / `unimpl:func` (p. ej. GTE·SP **exportado**).
2. Confirmar W16 (SYSMENU). W1, W2 y W13–W15 cerrados.
3. Cinema/LCM en un título que lo use.
4. Paridad visual menú/save (wireframe + usuario mira assets).

---

## Hallazgos (comportamiento aún movible)

Cruce de este índice y de [`LIVEMAKER-INTERFACE-REFERENCE.md`](LIVEMAKER-INTERFACE-REFERENCE.md). Un **H\*** es una observación que hoy sostiene un comportamiento. Si otro script la repite, se cita el H y se dice qué propiedad más entra. Si no se sostiene, el comportamiento de la columna «Qué mueve» cambia.

**No entran** I1–I13 ni W4, W5, W6: son interpretación deliberada. Un hallazgo nuevo no las reescribe.

| ID | Hallazgo | Qué mueve hoy | Si no se sostiene, o si aparece en otro objeto |
|----|----------|---------------|--------------------------------------------------|
| H1 | *(cerrado)* `Call` publica `@ParamStr[0…]` (`sequence.html`) | La página llamada lee `@ParamStr` | Si un script leyera `ParamN`, habría que reabrir |
| H2 | `Wait` 0 tiene un edge distinto (**no confirmado**) | `step_wait` | Cambia el frame de espera o el salto de la condición |
| H3 | `SetProp VISIBLE=1` desarchiva el objeto y su descendencia, sin Flip de entrada. **Experimento** en un juego LiveNovel, MESOFF/FACE → 再生中 | Archivo en ese Flip | No copiarlo a otro objeto que escriba `VISIBLE` hasta repetir el caso |
| H4 | Cinema sin LCM usa milisegundos fijos (**temporal**, W3) | Duración del placeholder | Con LCM usable, el clip y el tiempo sustituyen el placeholder |
| H5 | *(cerrado)* `GameSave` guarda escena, cabinets, pila y globals (`file.html`) | `GameLoad` restaura ese snapshot | Un slot `NySave103` sigue sin escena |
| H6 | `IFDEF` / `IFNDEF` / `ENDIF` en el LSB son no-op (**no confirmado**, W7) | Esas ramas se ejecutan | Si el runtime los honra, la rama cortada deja de correr |
| H7 | `CREATECG` / `CHANGECG` / `DELETECG`: subset de args; el resto **sin verificar**. La alineación de `CHANGECG` ya no se lee de sus args: se conserva el TAG y se recoloca | Color, TAG y lo no leído | Un arg aún no leído pintaría o movería el CG de otra forma |
| H8 | Orden de args de `TEXTSPD` **no confirmado** | Qué número es TIME y cuál ABSOLUTE | El ritmo cambia si el orden está cruzado. La curva 60 cps / ×3 es I8 y se queda |
| H9 | Orden de args de `QUAKE` **no confirmado** | Qué valor es Q, W o B | El tipo de temblor se asigna a otro eje. El hash de Q es I9 y se queda |
| H10 | `<PS>` / `{PAUSE}` + `<PG>` se funden (**inventado**). `<PG>` con `cur` vacío solo hace Clear (**experimento**, tras STOPSND). TextIns sin caracteres: `<PG>` solo Clear (**experimento**, logo y título) | Clic de página frente a Clear | Si el original pide clic, el logo o el mensaje esperan o avanzan solos |
| H11 | `SYSMENU*` / `SAVELOAD*` solo lanzan ONNOTIFY (W16) | Permiso de menú y de save | Si además baja un flag, el menú seguiría abriéndose con solo el notify |
| H12 | Orden de ids `WP_*` tomado de `graphic.html` (**no confirmado**, W17) | Qué wipe es WHITE, BLACK, FLASH o un recorte | Un id mal leído cambia el overlay o la tira. Mosaico y los wipes de píxel siguen en el fundido de I6 |
| H13 | `TextIns` sin caja usa un stand-in (**inventado**, W8) | Dónde cae el texto | Si el novel system no crea caja, ese texto no debería pintarse |
| H14 | *(cerrado)* LCM angle/clip se dibujan (W11) | Transform del cinema | Si los grados o el recorte no son esos, el frame gira o se corta distinto |
| H15 | Origen de `TOPINDEX` y el fuera de rango: **no confirmado**. Choices en base 0 y clamp: **inventado** (interface ref) | Primera fila visible y el índice que el script lee | Origen 1, o un fuera de rango sin clamp, mueve la lista y el valor devuelto |
| H16 | `WIDTH` ausente o ≤ 0: ancho intrínseco medido **antes** de `ONOPENING` (**inventado**). El manual calla | `GetProp(Sender, WIDTH)` en la apertura, y el ancho dibujado | Si LiveMaker deja 0, el script de apertura lee 0 |
| H17 | `LEFT` ausente centra el menú (**inventado**). Posición omitida: **no confirmado** | Dónde aparece el menú | Si la omisión es el origen del padre, el menú pasa a esa esquina |
| H18 | Troceado, orientación y escala de `SCROLLSOURCE`: **no confirmado**. Hit-test de flecha, página y grip: sin hacer. `OT_HORIZONTAL` / `OT_VERTICAL` del Scrollbar no mandan el `SCROLLSOURCE` del menú | Clic en la barra y el eje del menú | Confirmar el troceado mueve el grip. Confirmar el eje tumba la barra de un menú horizontal |
| H19 | Una lista Save/Load midió 140×20 y se partió en siete celdas de 20×20. Un solo asset | Solo esa imagen | Reusarlo en otro menú parte mal la tira |
| H20 | Layout `.lft` leído en versión `100`. El DIB se lee de abajo arriba (pista livemaker_player `lft.md`; **no confirmado** fuera). U+0020 ausente: el avance del espacio se sintetiza (**inventado**, W12) | Glifos y el ancho del espacio | Otra versión, o un espacio real en el `.lft`, cambian el avance |
| H21 | Los exports de `live.dll` son la superficie nativa de media. Mapearlos 1:1 a comandos LSB o a nombres de prop: **no confirmado** | Qué símbolo atendería un comando de media | Ese mapeo cambiaría el dispatch. Hoy no se hace |
| H22 | Botones `.lpm`: si los dos primeros enteros coinciden con el tamaño de la imagen son tamaño y la posición sale de unk15/unk16; si no, son la posición (**no confirmado**) | Dónde cae cada botón de PrevMenu | Si el criterio es otro, los botones se desplazan |
| H23 | Gale binario: bytes 4..8 de la cabecera de frame = duración en ms (**experimento**, valores plausibles en un juego) | Ritmo de animaciones `.gal` | Si el campo es otra cosa, la animación corre a otro ritmo |
| H24 | Índice numérico de `ObjProp` en base 0 (PropertyType = índice + 1) (**experimento**: PARENT, LEFT y TOP cuadran) | Qué prop lee un `GetProp` numérico | Con otra base se leería la prop vecina |

## Mantenimiento

Al tocar compatibilidad:

1. Actualizar la fila aquí (estado + “livenyan hoy” + fuente).
2. Si es interface/menú/LFT fino → también `LIVEMAKER-INTERFACE-REFERENCE.md`.
3. Marcar workarounds nuevos en la tabla W*.
4. Si el comportamiento puede moverse con una observación nueva, añadir o citar un H*.
5. Tests: preferir fixture/`--lib` sin assets gráficos reales.

Última pasada: 2026-10-29 — tabla de hallazgos H1–H21 (comportamiento aún movible).
