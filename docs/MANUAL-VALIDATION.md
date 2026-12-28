# Validación manual de la superficie de la CLI

Este documento es el **procedimiento operativo** de la validación end-to-end que
[docs/GOAL.md](GOAL.md) §"Validación E2E" define a nivel de política: el recorrido
manual `instalar → setup → síntesis real → desinstalar` que el propietario
ejecuta en Windows sobre cada release, y que sirve de guion para el feedback de
usuarios reales en Linux y macOS. Qué cubre el smoke test automatizado del
pipeline y por qué la matriz de comandos de abajo queda fuera de CI está en
[Validación E2E](GOAL.md#validación-e2e); la provisión de modelos, en
[`setup`](CLI/commands/SETUP.md); y los artefactos del release, en
[Formato de los artefactos](DISTRIBUTION.md#formato-de-los-artefactos). Las rutas
interactivas exigen además un micrófono y una terminal con una persona pulsando
teclas.

La secuencia está en orden lógico: cada paso asume que el anterior pasó. Se puede
partir de una instalación con modelos provisionados o de una instalación con
`--no-setup` o `setup_failed`, cuyos modelos se provisionan en el paso 3. Esta
guía valida el artefacto instalado de usuario final; el ciclo de limpieza,
aprovisionamiento y puerta de release desde el repositorio está en
[Aprovisionamiento de los recursos antes de cortar](RELEASING.md#aprovisionamiento-de-los-recursos-antes-de-cortar).
Ejecutar desde la sesión que instaló el programa o desde una terminal nueva:
la integración del `PATH` es persistente —bloque delimitado en los perfiles de
shell en Linux y macOS, valor `Path` de `HKCU\Environment` en Windows— y por eso
una terminal ya abierta no la ve. Solo la sesión que ejecutó el bootstrap
recibe el `PATH` en el acto; con `--no-modify-path` no se integra nada y hay que
invocar el binario por su ruta completa.

## Cómo leer esta guía

Cada comprobación declara su **resultado esperado** y su **exit code**. Tras cada
comando, léelo según tu shell:

| Shell | Leer exit code |
|---|---|
| Git Bash / POSIX (Linux, macOS) | `echo $?` |
| PowerShell | `$LASTEXITCODE` |
| cmd | `echo %ERRORLEVEL%` |

> Los comandos se muestran para una shell POSIX. En Windows (`cmd`/PowerShell)
> son equivalentes salvo `which ai-voice-interconnector`, que allí es `where ai-voice-interconnector`.

La prueba del bootstrap desde el repositorio no forma parte del recorrido del
artefacto instalado descrito aquí; sigue la secuencia de limpieza y
aprovisionamiento indicada en [RELEASING.md](RELEASING.md#aprovisionamiento-de-los-recursos-antes-de-cortar).

**Prerrequisitos por escenario** — los iconos al inicio de cada sección o ficha indican qué hace falta además del binario instalado:

| Icono | Requiere |
|---|---|
| 🧠 | Modelos provisionados (`setup` ejecutado) |
| 🔊 | Dispositivo de salida de audio (altavoz/auriculares) |
| 🎤 | Micrófono de entrada |
| 🖥️ | Terminal interactiva **real** (TTY) — no una tubería ni `< archivo` |
| 🗣️ | Un archivo de audio de referencia (muestra de voz o clip a transcribir/doblar) |

Las secciones **1-4** permiten detectar y resolver la falta de modelos; a partir
de **5** deben estar provisionados (🧠). Las rutas de **§8 (transcripción/doblaje)**
y **§9 (interactivas)** son las que CI no puede ejercitar y el núcleo de esta
validación.

## Tabla de contenidos

- [Cómo leer esta guía](#cómo-leer-esta-guía)
- [1. Entorno y versión](#1-entorno-y-versión)
- [2. Diagnóstico del entorno](#2-diagnóstico-del-entorno)
- [3. Provisión de recursos](#3-provisión-de-recursos)
- [4. Dispositivos de audio](#4-dispositivos-de-audio)
- [5. Síntesis y reproducción](#5-síntesis-y-reproducción)
- [6. Gestión de voces](#6-gestión-de-voces)
- [7. Gestión de audios sintetizados](#7-gestión-de-audios-sintetizados)
- [8. Transcripción y doblaje (no interactivos)](#8-transcripción-y-doblaje-no-interactivos)
  - [Limpieza de ruido de la entrada](#limpieza-de-ruido-de-la-entrada)
  - [Limpieza de archivos (`speech denoise`)](#limpieza-de-archivos-speech-denoise)
- [9. Rutas interactivas de audio (push-to-talk y `--play`)](#9-rutas-interactivas-de-audio-push-to-talk-y---play)
  - [9.1 Push-to-talk (`speech transcribe --mic` / `speech dub --mic` sin `--duration`)](#91-push-to-talk-speech-transcribe---mic--speech-dub---mic-sin---duration)
  - [9.2 Bucle interactivo de `speech synthesize --play`](#92-bucle-interactivo-de-speech-synthesize---play)
  - [9.3 Progreso de la instalación interactiva](#93-progreso-de-la-instalación-interactiva)
- [10. Daemon](#10-daemon)
  - [10.1 Interfaz gráfica (`app`)](#101-interfaz-gráfica-app)
- [11. Casos de error por exit code canónico](#11-casos-de-error-por-exit-code-canónico)
- [12. Protocolo del indicador de progreso](#12-protocolo-del-indicador-de-progreso)
  - [12.1 La etapa no queda pegada a la línea siguiente](#121-la-etapa-no-queda-pegada-a-la-línea-siguiente)
  - [12.2 El cierre aparece una sola vez](#122-el-cierre-aparece-una-sola-vez)
  - [12.3 La cancelación se dice una sola vez](#123-la-cancelación-se-dice-una-sola-vez)
  - [12.4 Una etapa, una línea en no-TTY](#124-una-etapa-una-línea-en-no-tty)
  - [12.5 El tiempo visible avanza durante una espera real](#125-el-tiempo-visible-avanza-durante-una-espera-real)

## 1. Entorno y versión

```bash
# Verificar que el comando está en el PATH (Windows: where ai-voice-interconnector)
which ai-voice-interconnector

# Versión legible por humano
ai-voice-interconnector version

# Versión en JSON (contrato legible por máquina)
ai-voice-interconnector version --json
```

**Esperado**: `which`/`where` resuelve la ruta del binario; `version` imprime la versión a stdout (**exit 0**); `--json` imprime un objeto con el mismo dato.

## 2. Diagnóstico del entorno

```bash
# Diagnóstico completo: audio, modelo, dispositivos
ai-voice-interconnector doctor

# Diagnóstico en JSON
ai-voice-interconnector doctor --json
```

**Esperado**: `doctor --json` emite el informe por stdout; sin `--json`, todas las
comprobaciones van por stdout (`  ✓ <etiqueta>: <detalle>` o `  ✗ <etiqueta>: <detalle> → <indicación>`),
y el cierre `✓ Diagnóstico sin problemas.` o el `Error: N comprobaciones fallan.` van por stderr. Con los modelos provisionados
y los demás chequeos correctos, `doctor` termina con **exit 0**. Si faltan
modelos, termina con **exit 1** y `doctor --json` incluye `models_provisioned`
en `failed`, con los modelos ausentes en `models.missing`: es el diagnóstico
previo al paso 3, no un fallo de esta validación. Cualquier otro chequeo
fallido también produce **exit 1** y debe resolverse por separado; no
atribuirlo a la falta de modelos.

## 3. Provisión de recursos

🧠 (esta sección la genera) — ejecutar `setup` si faltan modelos tras
`--no-setup` o `setup_failed`; con los modelos ya provisionados, también permite
comprobar la idempotencia.

```bash
# Descarga los 6 modelos pinneados a la caché exclusiva de la aplicación (idempotente)
ai-voice-interconnector setup

# Confirmar que el entorno quedó sano antes de continuar
ai-voice-interconnector doctor --json
```

**Esperado**: `setup` descarga (o confirma en caché) los seis modelos y termina
con **exit 0**; una segunda ejecución no vuelve a descargar. `doctor` es integral y no admite excepciones por canal: en
`unmanaged`, la ausencia de receipt y la falta de resolución PATH producen exit
1. Para validar recursos del bootstrap usa `cargo xtask verify-resources --json`;
para validar `doctor` con exit 0, usa una instalación registrada y un PATH que la
resuelva.

## 4. Dispositivos de audio

```bash
# Listar los dispositivos de salida (render) y la entrada y la salida predeterminadas
ai-voice-interconnector devices

# En JSON
ai-voice-interconnector devices --json
```

**Esperado**: `Salidas de audio:` y la lista de dispositivos de salida a stdout
(la salida predeterminada lleva ` · predeterminada`), seguida de la línea
`Entrada predeterminada: <nombre>` (o `ninguna`); en JSON, `devices` más
`default_input` y `default_output` (`null` si el sistema no tiene ese
dispositivo); **exit 0**.

## 5. Síntesis y reproducción

🧠 🔊

`say` sintetiza y reproduce **sin** persistir. `synthesize` persiste un audio sintetizado
reutilizable: **por defecto** guarda siempre; **con `--play`** la persistencia es
condicional al bucle interactivo (ver §9).

```bash
# Reproducir con la voz de fábrica 'default' (no persiste)
ai-voice-interconnector speech say --text "Hola mundo, esto es una prueba de síntesis de voz."

# Sintetizar y guardar como audio sintetizado reutilizable (sin --play: persiste siempre)
ai-voice-interconnector speech synthesize --text "Guardando a archivo." --label prueba

# Forzar modo directo (sin daemon)
ai-voice-interconnector speech say --text "Modo directo." --no-daemon
```

**Esperado**: en `say` se oye el audio **empezando antes de que termine la síntesis** (con el daemon, en torno a 1 s; en modo directo, un poco más por el arranque del motor), continuo y sin cortes, y **no** queda audio sintetizado (no aparece en `speech list`), **exit 0**; cierra con `✓ Reproducción completada en … · latencia …`. En `synthesize` sin `--play` se persiste el audio sintetizado `prueba` (aparece en `speech list`), imprime su ruta por stdout y cierra con `✓ Síntesis completada en … · … de audio`, **exit 0**. `--no-daemon` produce el mismo resultado por la vía directa.

## 6. Gestión de voces

🧠 · el clonado requiere 🗣️ (una muestra de habla ≥10 s) y el modelo `dpdfnet2`, porque la muestra siempre se limpia de ruido

```bash
# Listar voces disponibles (debe aparecer 'default' de fábrica)
ai-voice-interconnector voice list
ai-voice-interconnector voice list --json

# Registrar una voz de usuario con una sola muestra (--speech-reference, ≥10s,
# es el único audio de referencia)
ai-voice-interconnector voice clone --name mi_voz --speech-reference habla.wav

# La referencia puede venir en cualquier formato admitido (WAV, FLAC, MP3,
# Ogg Vorbis o M4A): clona desde la muestra FLAC versionada y sintetiza
# con la voz creada
ai-voice-interconnector voice clone --name mi_voz_flac --speech-reference tests/assets/reference-formats/sample.flac
ai-voice-interconnector speech say --text "Clonada desde FLAC." --voice mi_voz_flac

# Verificar que aparece la nueva voz
ai-voice-interconnector voice list

# Sintetizar con la voz registrada
ai-voice-interconnector speech say --text "Esta es mi voz clonada." --voice mi_voz

# Guardar síntesis con voz registrada como audio sintetizado reutilizable
ai-voice-interconnector speech synthesize --text "Guardando con mi voz." --label saludo --voice mi_voz

# Re-clonar la voz con otra referencia: pide confirmación porque tiene audios sintetizados
ai-voice-interconnector daemon start
ai-voice-interconnector speech say --text "Antes de re-clonar." --voice mi_voz --daemon
ai-voice-interconnector daemon status --json
ai-voice-interconnector voice clone --name mi_voz --speech-reference otra.wav --force --daemon
ai-voice-interconnector speech say --text "Después de re-clonar." --voice mi_voz --daemon
ai-voice-interconnector daemon status --json

# Volver a sintetizar el audio sintetizado borrado y eliminar la voz de usuario
ai-voice-interconnector speech synthesize --text "Guardando con mi voz." --label saludo --voice mi_voz
ai-voice-interconnector voice remove --name mi_voz

# Confirmar que se eliminó
ai-voice-interconnector voice list
```

**Esperado**: `clone` registra la voz (aparece en `voice list`), **exit 0**; `say`/`synthesize --voice mi_voz` usan su timbre; `remove` pregunta siempre (tenga o no audios sintetizados), la elimina y deja de aparecer, **exit 0**. Intentar `voice remove` sobre la voz de fábrica (`default`) sale con **exit 2**.

**Re-clonado.** `voice clone --force` sobre `mi_voz`, que tiene el audio sintetizado `saludo`, muestra por stderr el plan (la voz y sus audios sintetizados, con rutas y tamaños) y pregunta `¿Sobrescribir la voz mi_voz y borrar sus 1 audio sintetizado? [s/N]`; responder `n` sale con **exit 0**, imprime `Cancelado; no se ha borrado nada.` y no cambia nada. Al responder `s`, el cierre por stderr dice `✓ Voz mi_voz clonada en N s · se borraron 1 audio sintetizado anterior`, `speech list --voice mi_voz` queda vacío y `--json` lleva `"removed_speech": ["saludo"]`. Sin terminal (por ejemplo, con `< /dev/null`) y sin `--yes` sale con **exit 2** (`confirmation_required`) sin cambiar nada. **El residente recarga la voz:** el `say` posterior suena con el timbre de `otra.wav`, no con el de `habla.wav`, y el `pid` del residente (`resident_pid` en `daemon.pid`) cambia respecto del anterior al re-clonado; dos `say` seguidos con la voz sin cambios conservan el mismo.

**Clonado: progreso y comprobaciones previas.** Repite `voice clone` con `--no-daemon` y con `--daemon` en una terminal real y comprueba en **stderr**: (1) el tiempo de la fila «Clonando la voz…  <t> · puede tardar varios minutos» **avanza** también en la ruta directa y la fila de clonado no se duplica por el daemon; (2) ninguna etapa muestra «(daemon)» (solo la línea de contexto nombra la ruta); (3) la etapa «Eliminando el ruido…» aparece antes de clonar en las dos rutas. Con la voz ya registrada y sin `--force`, `voice clone --mic --name mi_voz` sale con **exit 6** (`voice_exists`) **antes** de abrir el micrófono, en las dos rutas.

**Purga de voces incompatibles.** Sustituye el `reference.qvoice` de una copia desechable de una voz clonada por un perfil de otra versión (o deja su carpeta sin perfil) en el almacén de la instalación de prueba y ejecuta `voice list`: por stderr sale un único aviso «Se eliminaron voces incompatibles con el motor de síntesis instalado: <nombres>. Vuelve a clonarlas con `voice clone`.», la voz y sus locuciones ya no están, y con `--json` el aviso va en `warnings`. La voz `default` nunca se purga: se reinstala desde el asset embebido si difiere.

## 7. Gestión de audios sintetizados

🧠 · reproducir requiere 🔊

El almacén de audios sintetizados (`speech synthesize` los persiste; estas sub-acciones
operan sobre ellos sin re-sintetizar).

```bash
# Listar audios sintetizados guardados (todas las voces; --voice/-v opcional filtra por voz)
ai-voice-interconnector speech list
ai-voice-interconnector speech list --json
ai-voice-interconnector speech list --voice mi_voz
ai-voice-interconnector speech list --voice mi_voz --json

# Sondas del filtro: identificador ilegal → exit 2, voz inexistente → exit 3
ai-voice-interconnector speech list --voice 'mala voz!' ; echo "exit=$?"
ai-voice-interconnector speech list --voice voz_que_no_existe ; echo "exit=$?"

# Reproducir un audio sintetizado guardado sin re-sintetizar
ai-voice-interconnector speech play --label prueba

# Eliminar un audio sintetizado guardado (pregunta antes de borrar; --yes omite la pregunta)
ai-voice-interconnector speech remove --label prueba
```

**Esperado**: `list` muestra por stdout `Audios sintetizados guardados:` y los audios persistidos (o `No hay audios sintetizados guardados.`), **exit 0**; `play` reproduce sin re-sintetizar, avanza el contador de `Reproduciendo…` hasta el final y cierra con `✓ Reproducción completada en …`, **exit 0**; `remove` pregunta `¿Borrar este audio sintetizado? [s/N]` (responder `n` imprime `Cancelado; no se ha borrado nada.` y sale con **exit 0**), y al responder `s` lo borra (deja de aparecer en `list`) con `✓ Audio sintetizado prueba de la voz default borrado.`, **exit 0**. Sin terminal y sin `--yes`, `remove` sale con **exit 2** (`confirmation_required`) y una línea `Solución:` con la orden y `--yes`. `play`/`remove` con una etiqueta inexistente salen con **exit 3**.

## 8. Transcripción y doblaje (no interactivos)

🧠 🗣️ · el doblaje reproduce, así que también 🔊 · requiere un build con la
feature `full` (o `native-stt`); los artefactos de release ya la traen.

Estas rutas usan un **archivo** de entrada (`--audio`), sin micrófono ni
interacción; validan el pipeline de transcripción y de doblaje de forma
scriptable. La captura por micrófono se valida en §9.

```bash
# Transcribir un WAV a texto (--source-language es obligatorio)
ai-voice-interconnector speech transcribe --audio clip.wav --source-language es

# En JSON ({"text","source_language"})
ai-voice-interconnector speech transcribe --audio clip.wav --source-language es --json

# En JSON con marcas temporales por palabra ({"text","source_language","words"})
ai-voice-interconnector speech transcribe --audio clip.wav --source-language es --word-timestamps --json

# Doblaje voz→voz desde archivo: transcribe → traduce → sintetiza → reproduce
# (--target-language por defecto es)
ai-voice-interconnector speech dub --audio clip_en.wav --source-language en --target-language es --voice mi_voz
```

**Esperado**: `transcribe` imprime el texto reconocido a **stdout** (o el objeto JSON con `--json`) y cierra con `✓ Transcripción completada en …` por stderr, **exit 0**. Con `--word-timestamps`, el JSON añade `words` con una entrada no vacía por palabra y tiempos crecientes; sin el flag, `words` no aparece. La lista debe coincidir entre `--no-daemon` y `--daemon`. `dub` transcribe, traduce si los idiomas difieren, sintetiza con `--voice` y reproduce **mientras sintetiza** (la voz empieza antes de que termine la síntesis y suena continua), **exit 0**; `Transcripción: …` y, si difieren los idiomas, `Traducción: …` salen por stdout **antes** de que empiece a sonar el audio, y el cierre es `✓ Doblaje completado en … · latencia …`. Un `--audio` inexistente sale con **exit 3**, igual que un `--mic` sin entrada predeterminada (`no_input_device`) o un `dub` sin salida predeterminada (`no_output_device`); un fallo del pipeline de transcripción, **exit 10**; de traducción, **exit 9**.

**Doblaje y traducción: paridad y progreso.** Con `speech dub` en una terminal real, repite con `--no-daemon` y `--daemon`: el tiempo de cada etapa (incluida «Eliminando el ruido…») avanza en la ruta directa, el contador de «Reproduciendo…» avanza hasta el final del audio, y ninguna etapa muestra «(daemon)» (solo la línea de contexto nombra la ruta). Un `dub` con una voz inexistente sale con **exit 3** (`voice_not_found`) antes de leer el audio o abrir el micrófono, en las dos rutas. La paridad del texto traducido se comprueba con una entrada de dos oraciones y dos párrafos: `translate --text "<texto>" --source-language es --target-language en` con `--no-daemon` y con `--daemon` debe dar el **mismo** texto, igual que el sidecar de `speech synthesize --text "<texto>" --label p --source-language es --target-language en` (`speech list --json`) por las dos rutas. `translate --daemon` no tiene un tope total de 1500 ms: usa el mismo criterio que `speech transcribe --daemon`, y sin daemon sale con **exit 5** (`daemon_unreachable`).

### Limpieza de ruido de la entrada

`transcribe`, `dub`, `voice clone` y la sesión en vivo limpian siempre el audio que
reciben, sin opción para pedirlo. Repite los comandos anteriores con una grabación
hecha en una sala ruidosa.

**Esperado**: cada comando muestra la etapa «Eliminando el ruido…», más o menos
0,06 s por segundo de audio, y termina con los mismos códigos que con una grabación
limpia. Sin `dpdfnet2` provisionado falla con **exit 4** (`model_missing`), sin
seguir con el audio sin limpiar.

### Limpieza de archivos (`speech denoise`)

Es el subcomando de limpieza, local y sin daemon. Exige el feature `native-denoise`
(incluido en `full`, que es el de los artefactos) y el mismo modelo, y usa el FFmpeg
incluido en el paquete: no lo busca en `PATH`.

```bash
# Limpiar un archivo y dejarlo en un directorio propio
ai-voice-interconnector speech denoise clip.wav --output-dir limpio

# Ver el plan sin procesar nada
ai-voice-interconnector --json speech denoise clip.wav --dry-run
```

**Esperado**: escribe la versión limpia en el directorio indicado, con los mismos
canales que la entrada, imprime la ruta
de cada archivo generado por **stdout**, muestra por stderr una etapa por archivo
con el nombre del archivo y su porcentaje y cierra con `✓ Eliminación de ruido completada en … · N archivos limpios`,
**exit 0**; `--dry-run` abre con la cabecera `Eliminación de ruido · N archivos`, muestra el plan
por stdout sin escribir (`<entrada> → <salida> (se procesaría)`) y cierra con
`✓ Simulación completada · no se ha borrado nada`. Una entrada inexistente
sale con **exit 3**; una entrada sin audio o un destino ya existente sin
`--overwrite`, con **exit 2**; modelo ausente, con **exit 4**; FFmpeg ausente o
error de E/S, con **exit 1**.

## 9. Rutas interactivas de audio (push-to-talk y `--play`)

🖥️ 🎤 🔊 🧠 · **no ejercitables por CI**: exigen una terminal real y una persona
pulsando teclas. Son el motivo principal de esta validación manual.

El diseño y los principios están en [UX de audio interactivo](DESIGN.md#ux-de-audio-interactivo).

### 9.1 Push-to-talk (`speech transcribe --mic` / `speech dub --mic` sin `--duration`)

**Guarda sin TTY** (rápida, no necesita micrófono ni modelos cargados para
rechazar). Redirige stdin para que **no** sea terminal:

```bash
ai-voice-interconnector speech transcribe --mic --source-language es < /dev/null ; echo "exit=$?"
```
**Esperado**: **exit 2** (`usage_error`), `Error:` en **stderr** que explica que `--mic` necesita `--duration` sin terminal. **Sin panic ni backtrace**.

**Duración fija sigue intacta** (no interactiva, no push-to-talk):

```bash
ai-voice-interconnector speech transcribe --mic --duration 3 --source-language es ; echo "exit=$?"
```
**Esperado**: graba 3 s fijos y transcribe a **stdout**, **exit 0**; sin panic. Durante la grabación, en una terminal real, stderr muestra `● Grabando…  <t> · máximo 0:03 · <medidor>` con el medidor de nivel, y el tiempo avanza; al terminar queda la etapa `✓ Audio grabado`. Sin terminal solo aparece una vez `● Grabando… · máximo 0:03`. Si no hablas (silencio), aparece bajo la etapa `Audio grabado` el aviso `⚠ No se detectó voz en la grabación (nivel máximo … dBFS); comprueba que el micrófono no esté silenciado.` y el comando continúa.

**Ruta feliz push-to-talk** — en una terminal interactiva real:

```bash
ai-voice-interconnector speech transcribe --mic --source-language es
```
**Esperado**:
1. En **stderr** aparece, en una sola línea que se repinta: `● Grabando…  <t> · máximo 5:00 · <medidor> · Enter para detener`, con el `●` en rojo.
2. Hablas; el tiempo avanza y el medidor de nivel sube mientras hablas.
3. Pulsas **Enter** → se detiene y transcribe a **stdout** el texto reconocido, **exit 0**.

**Techo de seguridad** (Enter olvidado) — baja el tope con la variable de entorno y **no** pulses Enter:

```bash
AVI_PUSH_TO_TALK_MAX_SECS=5 ai-voice-interconnector speech transcribe --mic --source-language es
```
**Esperado**: a los 5 s la captura se corta sola, en **stderr** aparece bajo la etapa `Audio grabado` el aviso `⚠ Se alcanzó el límite de grabación (0:05); se detiene.`, transcribe lo grabado y sale con **exit 0** (el techo **no** es error).

**`dub` se comporta igual**: repite las cuatro comprobaciones con `speech dub --mic --source-language … --target-language …`. Las cuatro vías (transcribe/dub × directo/daemon) comparten la misma captura.

### 9.2 Bucle interactivo de `speech synthesize --play`

**Guardas** (rápidas):

```bash
# --play con --json es incompatible:
ai-voice-interconnector speech synthesize --text "hola" --label p1 --play --json ; echo "exit=$?"
# --play sin TTY:
ai-voice-interconnector speech synthesize --text "hola" --label p1 --play < /dev/null ; echo "exit=$?"
```
**Esperado**: ambos **exit 2** (`usage_error`); el segundo con un `Error:` que explica que `--play` requiere una terminal interactiva. No sintetiza ni guarda.

**Ruta feliz del bucle** — terminal real:

```bash
ai-voice-interconnector speech synthesize --text "Prueba del bucle interactivo." --label demo_loop --play
```
**Esperado**: sintetiza **una vez** y la toma **suena mientras se sintetiza** (la voz empieza antes de que termine la síntesis y suena continua); al terminar no se repite al entrar al menú, y en **stderr** se muestra:
```
¿Qué quieres hacer con esta toma?
  1) Reproducir otra vez
  2) Aceptar y guardar
  3) Rechazar y regenerar
  4) Rechazar y descartar
Opción [1-4]:
```
Prueba cada opción:
- **`1`** → vuelve a reproducir la **misma** toma (sin re-sintetizar) y reaparece el menú.
- **`3`** → vuelve a mostrar la etapa «Sintetizando…», **re-sintetiza** una toma nueva que también suena mientras se sintetiza, y reaparece el menú sin que la línea de progreso quede pegada a él. Elige `3` varias veces: **cada toma debe sonar distinta** de las anteriores. Repite todo el procedimiento con `--no-daemon` y con `--daemon` para cubrir la ruta directa y la del daemon: en las dos debe mostrarse la misma etapa, el tiempo de la etapa debe avanzar en la ruta directa y ninguna etapa debe mostrar «(daemon)». Con `--source-language es --target-language en` aparece además la etapa «Traduciendo…» también por el daemon.
- **`2`** → guarda el audio sintetizado (**exit 0**), imprime su ruta por stdout y cierra con `✓ Síntesis completada en …`; verifícalo con `ai-voice-interconnector speech list --json` (debe aparecer `demo_loop`).
- **`4`** o **Ctrl-D (EOF)** → imprime `✓ Audio descartado; no se ha guardado.` y sale **exit 0** **sin** guardar nada.

**Recomprobación de colisión al guardar** (con una etiqueta que ya exista, sin `--force`):

```bash
ai-voice-interconnector speech synthesize --text "Otra toma." --label demo_loop --play
# entra al bucle y elige la opción 2 (guardar)
```
**Esperado**: al elegir `2`, **exit 6** (`label_exists`), sin sobrescribir — la colisión se recomprueba **en el instante de guardar**, no solo al inicio. Con `--force` en el comando, la opción `2` sí sobrescribe (**exit 0**). `--skip-existing` no aplica aquí: es incompatible con `--play` (**exit 2**).

### 9.3 Progreso de la instalación interactiva

🖥️ · conexión para descargar los seis modelos · Windows PowerShell en una ventana nueva y sin redirigir la salida. Antes de empezar, la instalación anterior debe desinstalarse con su propio binario y la caché de modelos debe estar vacía.

Para validar el procedimiento de release desde cero en la máquina de desarrollo
(sin instalar el artefacto publicado), sigue el apartado
[Aprovisionamiento de los recursos antes de cortar](RELEASING.md#aprovisionamiento-de-los-recursos-antes-de-cortar).
Este escenario usa la secuencia de limpieza por capas, semilla de producto y
aprovisionamiento que detalla el apartado vinculado; no debe confundirse con
esta prueba de instalación del usuario final mediante el bootstrap publicado.

```powershell
# Si aún hay una instalación, desinstálala con su binario actual.
ai-voice-interconnector self uninstall --yes
# En una ventana NUEVA de Windows PowerShell, sin redirección:
irm https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/latest/download/install.ps1 | iex
$LASTEXITCODE
ai-voice-interconnector self uninstall --dry-run
ai-voice-interconnector cleanup --all --dry-run
```

**Criterio de aceptación:** el bootstrap muestra `Descargando <archivo>...`, tamaño y segundos con `checksum verificado.`, y separa su bloque con una línea en blanco. El plan muestra `3,7 GB` y el prompt `¿Instalar el programa? [S/n] ` deja un espacio antes de la respuesta. La provisión hace de cada modelo una etapa `downloading` numerada `[i/N]`, con el nombre del modelo desde que se abre: su fila viva muestra en el detalle el porcentaje, el total real del modelo (no el de un archivo pequeño), el tamaño y la velocidad de los últimos 3 s, avanza con los bytes recibidos por la red (sin saltos del 69 % al 100 %) y se repinta de forma continua aunque no lleguen bytes. Al completarse cada modelo queda una fila permanente `[i/N] ✓ nombre` con duración, tamaño y velocidad media. Sin TTY cada etapa se anuncia una vez (`● nombre · descargando`) y deja un latido cada 10 s. No existe una línea «Total:» propia de la provisión: el cierre es `✓ ai-voice-interconnector <versión> instalado en <total>`, y nada más debajo (los detalles `PATH: …` y `Modelos: …` viven solo en el resumen previo a la confirmación). No debe haber líneas pegadas ni rellenadas con espacios al copiar la salida. `El comando ya está disponible en esta ventana.` aparece después del éxito. La instalación termina con **exit 0**. Las dos simulaciones abren con su cabecera, escriben su plan por stdout —cada ruta una vez, con su categoría en español y tamaños con coma— y cierran con un único `✓ Simulación completada · no se ha borrado nada`; no abren ninguna etapa de borrado y no modifican el disco.

## 10. Daemon

🧠 · síntesis vía daemon requiere 🔊

```bash
# Iniciar el daemon en segundo plano
ai-voice-interconnector daemon start

# Ver estado
ai-voice-interconnector daemon status

# Síntesis vía daemon (automático si está corriendo)
ai-voice-interconnector speech say --text "Síntesis con modelo en memoria." --daemon

# Reiniciar
ai-voice-interconnector daemon restart

# Detener
ai-voice-interconnector daemon stop

# Confirmar que se detuvo
ai-voice-interconnector daemon status
```

**Esperado**: `start` deja el daemon corriendo (`status` lo confirma), **exit 0**, con las etapas `✓ Daemon iniciado` y `✓ Motor listo` y el cierre `✓ Daemon listo en … · pid N` (si el calentamiento no termina en su plazo, el cierre es `✓ Daemon en marcha en … · pid N · …` con la causa en la misma línea); `say --daemon` sintetiza con el modelo ya en memoria (más rápido que la vía directa), **exit 0**; `restart`/`stop` gestionan el ciclo de vida, **exit 0**. Un `--daemon` explícito contra un daemon inalcanzable sale con **exit 5**.

**Esperas de la síntesis.** En una terminal real, con el daemon en marcha: (1) lanza un `say --daemon` con un texto largo y, mientras suena, otro `say --daemon` en una segunda terminal: el segundo muestra `● Sintetizando…  <t> · esperando turno` y después la misma fila sin ese detalle, **sin** ninguna línea `✓ Audio sintetizado` intermedia, y su `primer audio` incluye la espera; (2) un `say --daemon -v <otra_voz_clonada>` tras haber usado `default` muestra `● Sintetizando…  <t> · cargando la voz` mientras el motor arranca con la otra voz.

**Cero huérfanos tras `stop`** (comprobación a nivel de SO): sin procesos
`ai-voice-interconnector` ni `evolutivex-voice-engine` residuales, puerto `8765` y puerto del residente (el `resident_port` que anotaba `daemon.pid`) cerrados y
`daemon.pid` sin PID vivo. El procedimiento usa los defaults (puerto 8765, `data_dir()` global);
con `AVI_DAEMON_PORT=0` el puerto es efímero y con `AVI_DATA_DIR` el pidfile es por instancia
(aislamiento de tests, no de este recorrido).

**Kill duro del daemon con un clonado en curso** 🗣️ (una muestra de habla ≥10 s). El
motor `evolutivex-voice-engine` termina solo cuando muere quien lo lanzó, porque la entrada estándar
que éste le mantiene abierta se cierra. Las pruebas automáticas cubren el kill duro del
daemon sin clonado; el clonado interrumpido se verifica a mano, porque una prueba
automática no distingue si el motor del clonado murió por el kill o terminó solo.

```bash
# Arrancar el daemon y anotar su PID (solo el del daemon, no el de su árbol)
ai-voice-interconnector daemon start --json

# En otra terminal: lanzar un clonado por la vía daemon, sin esperar a que termine
ai-voice-interconnector voice clone --name voz_kill --speech-reference habla.wav --daemon

# Sin esperar a que el clonado termine, matar solo el PID del daemon (sin su árbol)
kill -9 <PID_DEL_DAEMON>

# Pasados 10 s: no debe quedar ningún motor ni voz alguna con ese nombre
sleep 10
pgrep -f evolutivex-voice-engine
ai-voice-interconnector voice list
```

En PowerShell los mismos pasos:

```powershell
ai-voice-interconnector daemon start --json
ai-voice-interconnector voice clone --name voz_kill --speech-reference habla.wav --daemon
Stop-Process -Id <PID_DEL_DAEMON> -Force   # sin /T: no se mata el árbol
Start-Sleep -Seconds 10
Get-Process evolutivex-voice-engine -ErrorAction SilentlyContinue
ai-voice-interconnector voice list
```

**Esperado**: en 10 s no queda ningún proceso `evolutivex-voice-engine` y `voice list` no muestra
`voz_kill`; tampoco existe un directorio `voz_kill` —ni vacío— dentro de `voices/` del
almacén de datos. Un clonado que no llegó a terminar no deja una voz a medias: la
referencia se prepara junto a `voices/` y se renombra de una vez. Si el motor tarda más
de 10 s en morir, o queda una voz vacía, es un fallo. Limpieza posterior: `daemon stop`
retira el `daemon.pid` y el `daemon.ready` que dejó el daemon muerto.

Un clonado interrumpido puede dejar en el scratch del daemon
`<caché>/tmp/<token>/` el directorio `avi_daemon_clone_<sufijo>` (con la
referencia y el `.qvoice` parcial).
El siguiente proceso que crea su scratch barre los directorios hermanos cuyo
dueño está muerto; `cleanup --all` también recoge el scratch huérfano. Los
scratch de dueño vivo o no observable se conservan. Si el proceso muere durante
el renombrado de la referencia, puede quedar junto a `voices/` un directorio
`.staging-<token>-<nombre>`: la recuperación lo clasifica por identidad
y lo borra solo si confirma que su dueño murió. En macOS, un motor podría tardar
en morir como mucho lo que dura un clonado si el daemon lanzó dos procesos a la
vez (riesgo teórico, sin verificar).

> Nota de cobertura: algunas variantes del reclamo de puerto/PID (cierre del
> puerto del motor residente tras la cosecha de la instancia de prueba)
> solo se alcanzan de forma fiable en Linux/CI o en entornos rápidos, no en la
> validación local de Windows; no las esperes en este recorrido.

### 10.1 Interfaz gráfica (`app`)

Con Chrome o Edge 159 o superior y los permisos de cámara y micrófono reales (la automatización usa dispositivos falsos y no cubre esta parte):

```bash
# Abrir la interfaz: arranca el daemon si hace falta y abre el navegador
ai-voice-interconnector app
```

1. **Sin navegador compatible**: en un navegador no Chromium la preparación muestra el mensaje de bloqueo y no inicia la sesión. **Permisos denegados**: al bloquear cámara o micrófono, la captura no inicia y explica cómo permitirlos; al permitirlos desde el navegador, la sesión empieza sola. Con ellos ya bloqueados, la misma ayuda aparece en la preparación.
2. **Sesión real con escucha**: con audífonos, prepara voz e idioma, habla en español e inglés, cambia de modo en una pausa, marca una toma, silencia y reactiva la escucha y detén la sesión con salida pendiente. Confirma sin retroalimentación audible de tu voz por los audífonos y con la salida artificial íntegra; escucha palabra a palabra la comprensión en ambos idiomas y anota cualquier corte. Repítelo con un ruido de fondo, por ejemplo un ventilador: al detener, la aplicación avisa de que prepara la sesión y abre sola la revisión, el vídeo se oye sin ese ruido y en `data/sessions/<id>/` no queda ningún `capture.*`.
3. **Revisión y exportación**: elige la sesión completa, una toma y un fragmento libre, atiende los avisos de límite y genera las cuatro versiones; comprueba que los MP4 quedan en `AI Voice-InterConnector/<id de sesión>/` dentro de la carpeta Vídeos y que se reproducen (H.264 y AAC). Conserva una sesión para después y reábrela desde «Sesiones guardadas»; descarta otra sin guardar vídeos y confirma que deja de ofrecerse.
4. **Parada ordenada**: con una sesión en vivo activa, ejecuta `daemon stop` desde otra terminal: la sesión se vacía y se finaliza antes de que el daemon se apague. Repite cerrando la pestaña a mitad de sesión: el daemon vacía y finaliza igual, y la sesión puede revisarse.
5. **Recuperación tras matar el proceso**: mata el daemon a mitad de una captura y, en otra ocasión, a mitad de una generación; al reabrir con `app`, la captura ofrecida como recuperable se puede recuperar o descartar (el último instante puede faltar) y la versión interrumpida queda marcada como fallida por interrupción, reintentable, sin entregar un MP4 parcial.
6. **Lecturas de voz real**: las usa la prueba `live_session_gate_real_voice` y no se versionan. Son una lectura de un minuto por idioma con su texto, en `%USERPROFILE%\Documents\AVI-validacion`: `lectura-es.wav`, `lectura-es.txt`, `lectura-en.wav` y `lectura-en.txt`. Se eligen con `AVI_GATE_REAL_AUDIO`, `AVI_GATE_REAL_TEXT` y `AVI_GATE_REAL_DIRECTION` (`es-en` o `en-es`).
7. **Limpieza**: `ai-voice-interconnector cleanup --sessions` borra el material temporal de las sesiones, pero los MP4 ya exportados a la carpeta Vídeos permanecen.

## 11. Casos de error por exit code canónico

Una sonda por cada código de salida de dominio que el binario produce. El
significado de cada código, su `reason` y el canal por el que sale están en
[Códigos de salida](CLI/README.md#códigos-de-salida); aquí solo se lista cómo
provocarlo a mano.

| Exit | Sonda |
|---|---|
| **1** | `speech transcribe --audio <wav.tomlado en exclusiva por otro proceso>`: existe como fichero (`validate_audio_arg` pasa) pero leerlo falla por E/S |
| **2** | `speech synthesize --text x --label y --play --json` (flags incompatibles); `speech transcribe --mic --source-language es < /dev/null` (mic sin duración ni TTY); `voice remove --name default` (voz de fábrica); `speech play --voice default --daemon` (`--daemon` en un comando que no lo declara); `speech transcribe --audio a.wav --duration 5 --source-language es` (`--duration` sin `--mic`) |
| **3** | `speech play --label etiqueta_que_no_existe`; `voice remove --name voz_que_no_existe`; `speech transcribe --audio no_existe.wav --source-language es` |
| **4** | cualquier síntesis/transcripción **sin** haber corrido `setup`; también `dub`/`say`/`synthesize`/`translate` con idiomas distintos y el modelo de traducción del par sin provisionar |
| **5** | `speech say --text x --daemon` con el daemon detenido |
| **6** | `speech synthesize --text x --label ya_existe` sin `--force` (colisión de etiqueta); `voice clone --name mi_voz --speech-reference habla.wav` dos veces sin `--force` |
| **9** | `dub`/`say`/`synthesize`/`translate` con idiomas que difieren, el modelo de traducción **ya provisionado**, y la inferencia falla en tiempo de ejecución |
| **10** | difícil de sondear a mano: un `--audio` inexistente sale con 3, ilegible con 2 y con error de E/S con 1. Se alcanza con un modelo provisionado y corrupto, o forzando un fallo de la captura |
| **11** | `setup` o `self install` sin red (o con la descarga de modelos bloqueada): instala igual y sale 11 |
| **12** | `self update` sobre una copia del canal `homebrew`: no toca nada y remite a `brew upgrade --cask` |
| **13** | `self update` en el que la copia nueva no puede reemplazar la anterior (permisos o proceso reteniendo el ejecutable): restaura y deja la versión previa en pie |
| **14** | `self install` o `self uninstall` con el enlace del `PATH` ya tomado por otro programa |
| **15** | `self install`/`self update` cuyo archivo comprimido no trae el ejecutable esperado |
| **16** | `cleanup`, `self install`, `self uninstall` o `self update` con un daemon registrado **vivo** que no se puede parar (mismo camino que el `still_running` de `daemon stop`) |
| **17** | dos comandos de ciclo de vida simultáneos sobre la misma raíz (p. ej. un `self install` lento y un `cleanup`), o un comando de uso en curso: el segundo no entra en cola |
| **18** | `self update` con un triple del host fuera de la tabla soportada (falla antes de tocar la red); los instaladores emiten el mismo `reason` en su mensaje, pero **ellos salen con 1**, no con 18 |
| **19** | `self update` cuyo artefacto descargado no arranca en este sistema o no responde a `--version` |
| **20** | `self update` sin red al resolver la última versión o al descargar el artefacto |
| **21** | `self update` contra un `SHA256SUMS.txt` manipulado (o el artefacto alterado en tránsito); el staging se borra sin tocar la instalación |
| **22** | `self uninstall` con el directorio de programa tomado (un proceso vivo lo tiene abierto o faltan permisos): borra el estado de usuario y deja el directorio |
| **23** | `cleanup` con una ruta tomada por otro proceso: borra el resto y deja esa ruta |
| **24** | `self uninstall` con una ruta del estado tomada por otro proceso: completa el resto y deja esa ruta |
| **130** | **Ctrl+C** durante `daemon start`/`restart`/`serve` o durante una síntesis: sale 130 con el estado preservado y el árbol del daemon reclamado |

```bash
# Ejemplos directos:
ai-voice-interconnector speech say --text "Prueba." --voice voz_que_no_existe ; echo "exit=$?"   # 3
ai-voice-interconnector voice remove --name voz_que_no_existe ; echo "exit=$?"                    # 3
ai-voice-interconnector speech play --label etiqueta_que_no_existe ; echo "exit=$?"               # 3
```

**Esperado**: cada sonda sale con el exit code de su fila y un mensaje en español a stderr; ninguna produce panic ni backtrace.

## 12. Protocolo del indicador de progreso

El indicador escribe por stderr y es el **único dueño de su línea**: cuando el producto necesita escribir, cede la línea y la vuelve a tomar. Estas comprobaciones exigen una **terminal real** (no vale redirigir stderr a un fichero: sin terminal no hay línea que ceder ni línea que se pegue).

### 12.1 La etapa no queda pegada a la línea siguiente

Con un comando que capture el micrófono, en una terminal de verdad:

```bash
ai-voice-interconnector speech transcribe --mic --source-language es
```

**Esperado**: la fila `● Grabando…  <t> · máximo m:ss · <medidor> · Enter para detener` se repinta en su
**propia línea**, con el `●` en rojo, y al terminar queda la etapa `✓ Audio grabado` y la etapa
«● Transcribiendo…» no queda pegada a ninguna otra. Lo mismo con el menú de
`speech synthesize --play`: las opciones se leen en su propia línea, y la
etapa no las arrastra.

### 12.2 El cierre aparece una sola vez

```bash
ai-voice-interconnector speech say --text "Prueba." --voice default --no-daemon
```

**Esperado**: el cierre `✓ Reproducción completada en … · latencia …`
aparece **una vez**, por stderr; stdout queda vacío y **no** hay ninguna línea
`[ok]` ni `[error]`. El estado se dice una sola vez.

### 12.3 La cancelación se dice una sola vez

```bash
ai-voice-interconnector voice remove --name una_voz_que_exista
```

y responde `n` a la confirmación.

**Esperado**: la pregunta `¿Borrar la voz una_voz_que_exista? [s/N]` y, tras
responder `n`, «Cancelado; no se ha borrado nada.» aparece **una sola vez**, por
stderr. No hay un segundo «Cancelado» por stdout.

### 12.4 Una etapa, una línea en no-TTY

```bash
ai-voice-interconnector self update 2> salida.txt
```

**Esperado**: el fichero `salida.txt` no acumula líneas de la etapa repetidas:
una etapa permanente se anuncia una vez (`● <texto>`), emite como mucho un
latido cada 10 s y deja su línea `✓` al terminar (salvo que sea la única
etapa de trabajo del comando, que deja solo el cierre); una transitoria no escribe
nada, y la actividad posterior no abre líneas nuevas. Sin color. Con
`AVI_NO_PROGRESS=1` desaparecen las líneas de etapa, pero no la cabecera ni el
cierre. Vale cualquier comando con una espera larga:
también `translate --daemon` o `speech transcribe --daemon` con la salida
redirigida.

### 12.5 El tiempo visible avanza durante una espera real

```bash
ai-voice-interconnector self update
```

**Esperado**: durante la descarga, el tiempo de la etapa **avanza** —los
segundos suben en la terminal— y no se queda en `0,0 s`. Es la
comprobación que distingue una espera viva de una detenida.

**También en las rutas directas**: lo mismo debe verse durante el trabajo
bloqueante —síntesis, clonado, transcripción, traducción y limpieza de
ruido con `--no-daemon`— y durante la grabación y la reproducción,
porque un hilo repinta la línea mientras el trabajo corre. No hay excepción
de reloj detenido: ningún tramo de más de 1 s sin bytes nuevos mientras el
comando trabaja. Si el producto escribe un aviso mientras la etapa está
abierta, el aviso (`⚠ …`) aparece bajo esa etapa, en su propia línea, y la
etapa se vuelve a pintar en el siguiente repintado.
