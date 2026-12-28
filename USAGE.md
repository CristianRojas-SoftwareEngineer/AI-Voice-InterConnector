# Guía de uso de AI Voice-InterConnector

## Tabla de contenidos

- [Modelos (`setup`)](#modelos-setup)
- [Comandos](#comandos)
  - [Salida en la terminal](#salida-en-la-terminal)
  - [Referencia de esquemas `--json`](#referencia-de-esquemas---json)
  - [`version`](#version)
  - [`doctor`](#doctor)
  - [`devices`](#devices)
  - [El grupo `speech`](#el-grupo-speech)
    - [`speech synthesize`](#speech-synthesize)
    - [`speech say`](#speech-say)
    - [`speech play`](#speech-play)
    - [`speech list`](#speech-list)
    - [`speech remove`](#speech-remove)
    - [`speech transcribe`](#speech-transcribe)
    - [`speech denoise`](#speech-denoise)
    - [`speech dub`](#speech-dub)
  - [El grupo `voice`](#el-grupo-voice)
    - [`voice clone`](#voice-clone)
    - [`voice list`](#voice-list)
    - [`voice remove`](#voice-remove)
  - [`translate`](#translate)
  - [`cleanup`](#cleanup)
- [Ciclo de vida de la instalación (`self`)](#ciclo-de-vida-de-la-instalación-self)
  - [Instalar y reparar: `self install`](#instalar-y-reparar-self-install)
- [Actualizar de versión](#actualizar-de-versión)
- [Modo daemon](#modo-daemon)
  - [Gestión del daemon](#gestión-del-daemon)
  - [Interfaz gráfica (`app`)](#interfaz-gráfica-app)
  - [Uso con daemon](#uso-con-daemon)
- [Clonación de voz: recorrido completo](#clonación-de-voz-recorrido-completo)
- [Experiencia unificada entre sistemas operativos](#experiencia-unificada-entre-sistemas-operativos)
- [Formato de audio](#formato-de-audio)
- [Variables de entorno (`AVI_*`)](#variables-de-entorno-avi_)
- [Solución de problemas](#solución-de-problemas)
  - ["El nombre de voz '…' no es válido" (exit 2)](#el-nombre-de-voz--no-es-válido-exit-2)
  - [`speech synthesize` sale con exit 6 `label_exists`](#speech-synthesize-sale-con-exit-6-label_exists)
  - ["Falta el modelo de …" (exit 4)](#falta-el-modelo-de--exit-4)
  - ["GLIBC_2.28 not found" (o similar) al ejecutar el binario en Linux](#glibc_228-not-found-o-similar-al-ejecutar-el-binario-en-linux)
  - [El binario no arranca en macOS (`binary_incompatible`)](#el-binario-no-arranca-en-macos-binary_incompatible)
  - ["La voz 'x' no existe." (exit 3)](#la-voz-x-no-existe-exit-3)
  - ["Los motores están ocupados" (`engines_reserved`, exit 6)](#los-motores-están-ocupados-engines_reserved-exit-6)
  - [`app` no pudo abrir el navegador (`browser_unavailable`, exit 1)](#app-no-pudo-abrir-el-navegador-browser_unavailable-exit-1)
  - ["La voz 'x' ya existe"](#la-voz-x-ya-existe)
  - ["El modelo Base de clonado TTS no está provisionado"](#el-modelo-base-de-clonado-tts-no-está-provisionado)
  - ["La voz 'x' no se puede eliminar." (exit 2)](#la-voz-x-no-se-puede-eliminar-exit-2)
  - [Sin audio de salida](#sin-audio-de-salida)
  - [El sistema bloquea el primer arranque (binarios sin firmar)](#el-sistema-bloquea-el-primer-arranque-binarios-sin-firmar)

AI Voice-InterConnector es un sistema de voz con IA 100 % local en español e inglés:
transcripción, síntesis con clonación de voz, traducción y doblaje. Esta guía recorre cada caso de uso desde la perspectiva
del usuario: qué comando ejecutar, qué ocurre y qué salida esperar.

Todos los comandos funcionan **de forma idéntica en Windows, Linux y macOS**: la
misma sintaxis, la misma salida y los mismos códigos de retorno. Las diferencias
por plataforma (backend de reproducción, nombres de dispositivo, ubicación de
datos, señales del daemon, rendimiento de la traducción y dependencias del
sistema) se detallan en [Experiencia unificada entre sistemas operativos](#experiencia-unificada-entre-sistemas-operativos).

Para instalar, ver [Instalación en el README](README.md#instalación). Si trabajas desde el código fuente, sustituye `ai-voice-interconnector` por `cargo run --`; ver [CONTRIBUTING.md](CONTRIBUTING.md).

## Modelos (`setup`)

`setup` descarga **los 6 modelos** desde HuggingFace Hub de forma nativa
(crate `hf-hub`, TLS rustls) a la **caché exclusiva de la aplicación**
(rutas por SO y efecto de `HF_HUB_CACHE`/`HF_HOME` en
[Ubicaciones en disco por SO](docs/BUILD.md#ubicaciones-en-disco-por-so)):

| Modelo | Repo HF | Uso |
|---|---|---|
| `opus-mt-tc-big-es-en` | `CristianRojaas/opus-mt-tc-big-es-en-ct2-int8` | Traducción español → inglés (derivado int8 de OPUS-MT tc-big de Tatoeba-MT, CC-BY-4.0, ya convertido a CTranslate2) |
| `opus-mt-tc-big-en-es` | `CristianRojaas/opus-mt-tc-big-en-es-ct2-int8` | Traducción inglés → español (derivado int8 de OPUS-MT tc-big de Tatoeba-MT, CC-BY-4.0, ya convertido a CTranslate2) |
| `parakeet-tdt-v3` | `CristianRojaas/parakeet-tdt-0.6b-v3-onnx-int8` | STT (ONNX int8, derivado de NVIDIA Parakeet TDT 0.6B v3, CC-BY-4.0) |
| `dpdfnet2` | `CristianRojaas/dpdfnet2-48khz-hr-f16` | Limpieza de ruido de todo audio que entra: transcripción, doblaje, sesión en vivo, clonación y `speech denoise` (pesos de DPDFNet, de Ceva-IP, convertidos a 16 bits; Apache-2.0) |
| `qwen3-tts-0.6b-base` | `CristianRojaas/qwen3-tts-12hz-0.6b-base` | Clonado de voz y síntesis de todas las voces (copia sin cambios de Qwen3-TTS 0.6B Base, Apache-2.0) |
| `silero-vad-v6.3` | `CristianRojaas/silero-vad-v6.3-onnx` | Detector de actividad vocal (VAD) de la sesión en vivo (copia sin cambios de Silero VAD v6.3, MIT) |

Las revisiones están pineadas por commit hash en `MODEL_REVISIONS`
(`crates/avi-shared/src/paths.rs`): mismo binario → mismos pesos. Tamaño de la descarga y detalle de cada modelo en [`setup`](docs/CLI/commands/SETUP.md); el espacio en disco, en [Requisitos del README](README.md#requisitos). Una descarga interrumpida no se reanuda: `setup` repite el archivo completo.

```bash
ai-voice-interconnector setup                        # descarga los 6 modelos (idempotente)
ai-voice-interconnector setup --force-update         # re-descarga los 6 modelos sobre la copia existente
ai-voice-interconnector setup --force-update --yes   # ídem, sin confirmación interactiva
```

**Qué esperar:** todo sale por stderr con la estructura de [Salida en la terminal](#salida-en-la-terminal): la cabecera (`Setup · descarga de modelos`, `Setup · descarga forzada` con `--force-update` y `Setup` cuando no falta nada), un párrafo que dice cuántos modelos necesita la aplicación y cuánto espacio en disco suman (con una línea de lo que falta cuando algunos ya están descargados), la pregunta `¿Deseas continuar con la descarga? [S/n]` y, con `--force-update` y el daemon en marcha, la etapa `Deteniendo el daemon…` antes de las descargas. `--force-update` no borra nada antes: si la descarga falla por la red o el disco, los modelos que ya tenías siguen sirviendo. Detiene el daemon y no lo reinicia, y si hay otra orden en curso termina con `lifecycle_locked` (17) sin tocar nada. En una terminal de al menos 100 columnas, las descargas se pintan como una tabla que se repinta en el sitio, con una fila por modelo y las columnas `N°`, `MODELO`, `ESTADO`, `PROGRESO`, `VELOCIDAD`, `TIEMPO` y `DESCARGA`; entre 66 y 99 columnas se muestra una forma compacta de una línea por modelo. En una terminal más estrecha, sin terminal o con `AVI_NO_PROGRESS`, cada modelo que falta es una fila con su nombre desde que empieza: con terminal, la fila viva muestra el porcentaje, el tamaño descargado y la velocidad de los últimos 3 s, y al terminar deja la nota `<tamaño> · <velocidad>/s`; sin terminal, la fila se anuncia una vez y deja un latido cada 10 s con lo descargado hasta ese momento. No hay barras ni tiempo restante. El cierre suma el espacio en disco de los modelos descargados. Ejemplo con stderr redirigido a un archivo (`setup --yes 2> log`), con los seis modelos por descargar:

```
Setup · descarga de modelos

Esta aplicación necesita 6 modelos de IA que colaboran en distintas funciones;
en total suman unos 3,7 GB de espacio en disco.
  [1/6] ● opus-mt-tc-big-es-en · descargando
  [1/6] ✓ opus-mt-tc-big-es-en 5,6 s · 245,0 MB · 14,8 MB/s
  [2/6] ● opus-mt-tc-big-en-es · descargando
  [2/6] ✓ opus-mt-tc-big-en-es 4,5 s · 245,4 MB · 18,2 MB/s
  [3/6] ● parakeet-tdt-v3 · descargando
  [3/6] ● parakeet-tdt-v3      10,1 s · descargando · 67 % · 453,7 MB/670,6 MB · 61,1 MB/s
  [3/6] ● parakeet-tdt-v3      20,2 s · descargando · 94 % · 631,7 MB/670,6 MB · 2,5 MB/s
  [3/6] ✓ parakeet-tdt-v3      30,1 s · 670,6 MB · 22,3 MB/s
  [4/6] ● dpdfnet2 · descargando
  [4/6] ✓ dpdfnet2             1,7 s · 5,2 MB · 3,1 MB/s
  [5/6] ● qwen3-tts-0.6b-base · descargando
  [5/6] ● qwen3-tts-0.6b-base  10,2 s · descargando · 16 % · 418,3 MB/2,5 GB · 72,9 MB/s
  [5/6] ● qwen3-tts-0.6b-base  20,3 s · descargando · 42 % · 1,1 GB/2,5 GB · 65,5 MB/s
  [5/6] ● qwen3-tts-0.6b-base  30,4 s · descargando · 65 % · 1,7 GB/2,5 GB · 30,6 MB/s
  [5/6] ● qwen3-tts-0.6b-base  40,4 s · descargando · 83 % · 2,1 GB/2,5 GB · 47,1 MB/s
  [5/6] ✓ qwen3-tts-0.6b-base  44,3 s · 2,5 GB · 56,8 MB/s
  [6/6] ● silero-vad-v6.3 · descargando
  [6/6] ✓ silero-vad-v6.3      0,5 s · 2,2 MB · 4,4 MB/s
──────────────────────────────────────────────────
✓ Setup completado en 1 min 29 s · 6 modelos, 3,7 GB de espacio en disco
```

Con los modelos ya provisionados no descarga nada y cierra enseguida (`already_provisioned` con `--json`):

```
Setup

Esta aplicación necesita 6 modelos de IA que colaboran en distintas funciones;
en total suman unos 3,7 GB de espacio en disco.

✓ Los 6 modelos ya estaban descargados.
```

Las duraciones y los tamaños son orientativos. Una descarga
interrumpida se repite entera. La provisión se decide solo por presencia del snapshot HF (no hay
índice `manifest.json` que consultar): si lo vuelves a ejecutar con los
snapshots presentes, termina al instante sin descargar nada. Si la provisión falla al
final de una instalación, el programa **queda instalado** y el comando sale con `11`
(`setup_failed`): es un éxito parcial. Si la causa es un fallo de red (`network_error`)
basta reintentar con `setup`; si Hugging Face rechaza un modelo fijado
(`model_unavailable`), reintentar no lo resuelve y hace falta una versión que vuelva a
fijarlo. Un disco lleno sale como `io_error` (1) y un hash que no coincide como
`checksum_mismatch` (21): reintentar no arregla ninguno de los dos. `setup` no requiere cuenta: descarga sin credenciales e ignora `HF_TOKEN`,
`HF_TOKEN_PATH` y el token guardado. Pide una sola confirmación antes de actuar: con `--force-update` es destructiva (anuncia que se volverán a descargar los modelos, que se detendrá el daemon si está en marcha y el tamaño de la selección completa, y pregunta `¿Deseas continuar? [s/N]`; sin terminal exige `--yes`) y sin él solo informa el tamaño y pregunta `¿Deseas continuar con la descarga? [S/n]`; si la cancelas no se detiene el daemon ni se descarga nada y, tras el separador, solo aparece `Cancelado.` (o `Cancelado; no se ha borrado nada.` con `--force-update`). La limpieza
posterior corresponde a `cleanup` (datos) o `self uninstall` (además programa y PATH).

> **Importante**: hasta que los modelos estén provisionados, `speech say` y `daemon start`
> **abortan de inmediato** (exit 4) con `Error: Falta el modelo …` y la línea `Solución:` que indica `ai-voice-interconnector setup`. Nunca
> disparan una descarga silenciosa.

## Comandos

Tanto los comandos de lectura (`version`, `doctor`, `devices`, `voice list`,
`daemon status`) como los de escritura (`voice clone`, `voice remove`, `setup`,
`cleanup`) aceptan `--json` para salida legible por máquina, útil al invocar
`ai-voice-interconnector` desde otro programa: ningún comando obliga a parsear texto.

El programa sin subcomando muestra la ayuda (exit 0); un grupo sin subcomando
(`speech`, `voice`, `daemon`, `self`) sale con 2 mostrando la ayuda del grupo.
La regla está en [CONTRACT §9](docs/CLI/CONTRACT.md).

Todo payload `--json` incluye el campo **`"schema_version"`**, que identifica la
forma del esquema; su valor vigente y la regla de cuándo sube están en
[las dos versiones de esquema](docs/CLI/CONTRACT.md#las-dos-versiones-de-esquema).
Es un campo aditivo: añadir claves nuevas no lo incrementa. Un consumidor puede
leerlo para detectar cambios de contrato.

Un `reason` desconocido se trata como ausente y se decide por el código de
salida: añadir un `reason` no sube `schema_version`, así que un consumidor debe
tolerar los que aún no conoce. La regla normativa está en
[el canal de la causa fina](docs/CLI/CONTRACT.md#el-canal-de-la-causa-fina-y-la-regla-que-decide-entre-código-y-razón).

**Ojo: el protocolo del daemon tiene su propia versión**, declarada en
[las dos versiones de esquema](docs/CLI/CONTRACT.md#las-dos-versiones-de-esquema).
Son dos contratos independientes —el envelope de la CLI y el IPC del daemon— y suben por separado; el
número de cada uno se lee de su propia constante, `CLI_SCHEMA_VERSION` y
`DAEMON_SCHEMA_VERSION` (`crates/avi-core/src/json_emitter.rs`), y el historial de
subidas de cada uno vive en el [CHANGELOG](CHANGELOG.md).

### Salida en la terminal

Todo comando que trabaja por etapas escribe por stderr la misma estructura, con y sin `--json`:

1. la **cabecera**, una línea de contexto (por ejemplo `Doblaje es → en · voz default · archivo a.wav · daemon`) que se escribe después de validar la invocación y antes de tocar recursos, de modo que un error de invocación sale sin ella;
2. el **mapa de fases** (`Entrada → Voz`), si hay dos o más;
3. las **fases**, cada una con sus etapas numeradas `[n/N]` (la numeración y el nombre de la fase solo aparecen si hay dos o más etapas). Toda etapa tiene una sola forma de fila, `[n/N] <símbolo> <texto>  <duración> · <detalle>`, con la duración siempre en la misma columna: el texto es el gerundio (`Leyendo el audio…`) mientras la etapa está en curso, falla, se interrumpe o se omite, y el participio (`Audio leído`) al terminar; en las listas de modelos y archivos es el nombre del elemento en todos los estados; la única excepción es la descarga de los modelos en una terminal ancha, que pinta una tabla repintada en el sitio en lugar de una fila por modelo;
4. un **separador** de 50 `─`;
5. el **cierre** `✓ <acción> en <duración total>`, con ` · <dato>` por cada dato extra y, debajo, el desglose por fase cuando hay fases.

El **respiro** es una sola regla en toda la salida: una línea en blanco separa el bloque de arriba del de abajo siempre que ya se haya escrito algo y lo último no sea otra línea en blanco ni el separador. Así la cabecera (y su mapa de fases) queda separada del cuerpo, cada fase de la anterior, el plan de una confirmación de su pregunta y el cierre del cuerpo. Con la salida de stderr en una terminal, los avisos, el `Error:` con su `Solución:` y las líneas de un plan se ajustan al ancho de la terminal, con la continuación alineada bajo el texto; una ruta o una URL más ancha que la columna no se parte. Sin terminal, cada uno de esos textos va en una sola línea, sin ajuste.

Un ejemplo con una referencia corta (`voice clone`), que muestra el mapa de fases, un aviso bajo la etapa que lo causa y el cierre con desglose:

```
Clonación de la voz muestra-corta · archivo clip3.wav · local

Entrada → Voz

Entrada
  [1/4] ✓ Audio leído           0,0 s
        ⚠ La referencia dura 2,9 s; se recomienda al menos 5 s de habla continua para una huella de voz fiable.
  [2/4] ✓ Ruido eliminado       0,8 s

Voz
  [3/4] ✓ Voz clonada           1,2 s
  [4/4] ✓ Voz guardada          0,0 s
──────────────────────────────────────────────────
✓ Voz muestra-corta clonada en 2,0 s
  Entrada 0,8 s · Voz 1,2 s
```

Las duraciones de todas las muestras de esta guía son orientativas: dependen del equipo y de si el daemon está caliente.

| Símbolo | Significado |
|---|---|
| `●` | Etapa en curso. Con terminal se repinta con su duración (la de la grabación va con el `●` en rojo); sin terminal se anuncia una vez y deja un latido cada 10 s |
| `✓` | Etapa o comando terminado (verde) |
| `✗` | Etapa fallida (rojo); el separador y el `Error:` siguen a continuación |
| `○` | Etapa omitida: deja en blanco el hueco de la duración y pone su motivo en la columna del detalle (`○ Deteniendo el daemon…        · no había ningún daemon en marcha`) |
| `⚠` | Aviso, sangrado bajo la etapa que lo causa; solo si el comando no tiene ninguna etapa sale como línea `Aviso: <texto>` |
| `│` | Resultado de la etapa (un texto, una ruta); fuera de la terminal lleva su etiqueta (`Transcripción:`, `Traducción:`, `Audio:`) |
| `·` | Separa los datos de una línea (cabecera, nota de etapa, cierre) |

Las duraciones se escriben `0,7 s`, `2 min 35 s` y `1 h 02 min`. Una etapa de trabajo única no deja su línea numerada y queda solo el cierre. Las etapas transitorias (validación, envío al daemon) no dejan línea.

**Qué va por cada flujo.** `--json` solo cambia stdout: con `--json`, stdout lleva un único objeto JSON y stderr lleva exactamente lo mismo que sin él (cabecera, etapas, avisos, separador y cierre). Sin `--json`, stdout lleva solo los resultados (textos, listas, rutas y planes de `--dry-run`) y stderr el resto, incluidos los planes que preceden a una confirmación, las preguntas y los errores (`Error: <qué pasó>.` y, cuando hay remedio, `Solución: <qué hacer>.`).

**Fuera de la terminal.** Con stdout redirigido a un archivo o a una tubería, stdout lleva el resultado con su etiqueta (`Transcripción: <texto>`) y los resultados salen además por stderr como `│ <texto>`, para que un log los conserve. Con `> salida.txt 2>&1` los resultados salen por tanto dos veces, con etiqueta; con `2> log` y stdout en la terminal, el log no los lleva. **`--json` con `2>&1` mezcla el envelope con el progreso y no está soportado**: lee solo stdout. Sin terminal, cada etapa en curso se anuncia una vez (`● dpdfnet2 · descargando`) y deja un latido cada 10 s.

**Cancelación y Ctrl+C.** Si contestas que no a una pregunta, la salida termina con el separador y una sola línea, sin cuerpo (`Cancelado; no se ha borrado nada.` en los comandos que borran, `Cancelado.` en los que no), con exit 0 y, con `--json`, `status` `cancelled`. Ctrl+C durante una etapa la deja como `✗ <Etapa> · interrumpido`, sigue el separador y `Interrumpido en <duración>`, y el comando sale con 130; en la pregunta escribe `Interrumpido; no se ha modificado nada.` y también sale con 130.

**Variables.** `AVI_NO_PROGRESS=1` silencia solo las etapas, no la cabecera, los resultados ni el cierre. `NO_COLOR` quita solo el color (que de todos modos solo se emite en una terminal; redirigida, la salida nunca lo lleva).

**Windows.** Se recomienda Windows Terminal. En PowerShell 5.1, redirigir stderr (`2> log` o `2>&1`) hace que cada línea que el programa escribe en stderr se trate como un error del shell, aunque el comando haya ido bien: para scripts usa `--json` y lee solo stdout.

### Referencia de esquemas `--json`

Los payloads siguientes son **parte del contrato programático**: sus claves son
estables (los cambios solo pueden ser aditivos mientras `schema_version` sea
`"7"`). En todos los casos, stdout contiene exactamente un objeto JSON y stderr lleva lo mismo que sin `--json`: la cabecera, las etapas, los avisos y el cierre (ver [Salida en la terminal](#salida-en-la-terminal)).
El `error` de un payload de error termina siempre en `.`, `?` o `!` y puede llevar al final
` Detalle: <texto técnico de la biblioteca>`; la línea `Solución:` es solo del texto humano. La clave `schema_version` (string) se omite de
las tablas por brevedad: está presente en todos. Estos esquemas se repiten a
propósito aquí y en la página de cada comando en [`docs/CLI/commands/`](docs/CLI/commands/),
para que quien consume la salida de un comando lo tenga a mano sin cambiar de documento.

**Claves comunes.** Todo envelope de un comando con etapas lleva, además de su payload propio, estas claves, calculadas por la misma fuente que pinta el texto de stderr (por eso coinciden con él). También se omiten de las tablas por brevedad:

| Clave | Contenido |
|---|---|
| `context` | Los pares tipados de la cabecera (por ejemplo `route`, `source_language`, `voice`, `file`). Es `{}` si el comando tiene cabecera pero ningún par, y está ausente si no tiene cabecera |
| `total_ms` | Duración total de la operación en milisegundos, contada desde que se confirma (tras la pregunta). Solo aparece si hay etapas |
| `stages` | Lista de etapas en orden de ejecución, solo con etapas. Cada elemento lleva `stage` (el identificador, como `reading` o `synthesizing`), `phase` (el identificador de la fase, o `null`), `start_ms` y `end_ms` (relativos al inicio tras confirmar) y, si procede, `failed: true` (la etapa falló), `skipped: true` (se omitió) o `transient: true` (no dejó línea en el texto). Las etapas de una misma fase pueden solaparse, como la síntesis y la reproducción en streaming |
| `warnings` | Los textos de los avisos `⚠`, en orden. Siempre presente cuando hay etapas; sin etapas, solo si hay avisos |

El envelope de error conserva `error` y `reason` y suma estas mismas claves. Las consultas (`voice list`, `speech list`, `devices`, `daemon status`, `--version`, `--help` y `self update --check`) no llevan `status`. Un comando cancelado lleva `stages: []`. Un comando sin cabecera ni etapas (el `translate` de mismo idioma) no lleva ninguna de las cuatro. La definición normativa está en [las claves comunes del envelope](docs/CLI/CONTRACT.md#las-claves-comunes-del-envelope).

**`speech synthesize --json`** — el bucle interactivo de `--play` es
incompatible con `--json` (exit 2 si se combinan), así que bajo `--json` el
audio sintetizado está en el almacén siempre que la salida sea 0. El payload es idéntico
campo a campo en modo directo y vía daemon.

| Clave | Tipo | Significado |
|-------|------|-------------|
| `status` | string | `"synthesized"` si se guardó, o `"skipped"` si `--skip-existing` conservó el audio sintetizado existente sin sintetizar |
| `audio_path` | string | Ruta del WAV en el almacén (`speech/<voz>/<etiqueta>.wav`): la guardada o la que ya existía |
| `voice` | string | Nombre de la voz efectivamente usada (`"default"` si no se dio `--voice`) |

**`speech say --json`** — no persiste nada y **no informa de ruta**: el audio suena
según se sintetiza y no pasa por ningún archivo.

| Clave | Tipo | Significado |
|-------|------|-------------|
| `status` | string | Siempre `"reproduced"` |
| `voice` | string | Nombre de la voz efectivamente usada (`"default"` si no se dio `--voice`) |
| `first_audio_ms` | número | Milisegundos desde que se abre la etapa de síntesis hasta que suena la primera muestra; incluye la espera de turno, el calentamiento del motor y la carga de la voz |
| `latency_ms` | número | Milisegundos desde que el comando tiene toda su entrada hasta esa misma primera muestra; `say` no tiene fase de entrada, así que cuenta desde que abre su primera etapa visible (la traducción si los idiomas difieren, si no la síntesis). Es lo que espera quien usa el comando antes de oír algo |
| `stalls` | número | Veces que la cola de reproducción se vació con la entrega en curso y la voz se pausó; `0` si sonó continua |

**`speech play --json`** / **`speech remove --json`** — identifican el audio sintetizado y el resultado.

| Clave | Tipo | Significado |
|-------|------|-------------|
| `status` | string | `"played"` / `"removed"` / `"cancelled"` (solo `remove`, si cancelas la confirmación: exit 0, nada borrado) |
| `voice` | string | Nombre de la voz del audio sintetizado |
| `label` | string | Etiqueta del audio sintetizado |

**`speech list --json`**

| Clave | Tipo | Significado |
|-------|------|-------------|
| `speech` | array de objetos | Un objeto por audio sintetizado guardado: `voice` (string), `label` (string), `text` (string, texto completo sin truncar), `created_at` (string, ISO 8601 UTC), `duration_secs` (number); los tres son `null` si el audio sintetizado no tiene sidecar de metadatos |

**`daemon start` / `stop` / `restart --json`** — payload de resultado de la
acción (no de estado; para eso está `daemon status --json`). Los mensajes
informativos van a stderr. El éxito o fallo lo transporta el exit code: un
fallo emite el payload de error (`error`) y sale no-cero, no una clave `ok`.
Además de las claves comunes, `context` lleva `addr` (y, en `start` y `restart`, `warm_voice` y `auto_restart`). `already_running` y `not_running` no llevan etapas.

| Clave | Tipo | Significado |
|-------|------|-------------|
| `status` | string | `start`: `"started"` (arrancado) o `"already_running"` (ya sano, sin tocarlo). `restart`: `"restarted"`. `stop`: `"not_running"` si no había daemon, `"shutdown_sent"` si lo había y se verificó detenido, `"still_running"` si el daemon o su residente siguen vivos (veredicto, exit 5) |
| `daemon` | string | `"running"` en `start`/`restart`; `"stopped"` en `stop` |
| `pid` | number | Solo en `start`/`restart` con éxito, si el gestor expone el PID del daemon lanzado |
| `was_running` | boolean | Solo en `stop`: el veredicto del motor sobre si había daemon antes de parar |
| `daemon_fully_stopped` | boolean | Solo en `stop`: el veredicto completo de la verificación a nivel de sistema (sin respuesta, sin PID vivo y sin residente vivo) |

`daemon serve` (servidor en primer plano) acepta `--json`, pero no tiene payload
de éxito: una vez en servicio no escribe nada en stdout, y solo emite el envelope
de error si falla antes de quedar en servicio. Su contrato de datos es el stream
NDJSON de `/synthesize`.

**Ayuda `--json`** (`--help`, `-h` o el programa sin subcomando) — la ayuda es
una respuesta válida y sale como payload, no como texto.

| Clave | Tipo | Significado |
|-------|------|-------------|
| `help` | string | El texto de la ayuda del nivel invocado, el mismo que ve una persona con `--help` |

**`version --json`** — `--json --version` y `--json -V` emiten el mismo payload.

| Clave | Tipo | Significado |
|-------|------|-------------|
| `name` | string | Siempre `"ai-voice-interconnector"` |
| `version` | string | Versión del programa (p. ej. `"X.Y.Z"`) |

**`doctor --json`**

| Clave | Tipo | Significado |
|-------|------|-------------|
| `version`, `target`, `channel` | string | Versión del binario, tripla del host y canal de instalación |
| `install` | objeto | `dir`, `data_dir` (raíz de datos efectiva), `receipt` (`valid`/`absent`/`invalid`) y `version` |
| `path` | objeto | Resolución y duplicados en el `PATH`, integración y coexistencia |
| `pending` | objeto | Restos de operaciones anteriores (transacción, aparcados, stagings, temporales) |
| `models` | objeto | `root`, `shared_root`, `provisioned`, `missing` (modelos sin provisionar), `size_bytes` |
| `checks` | array de objetos | `{name, ok, detail}` por chequeo |
| `failed` | array de strings | Nombres de los chequeos fallidos (vacío si todo correcto); exit 1 si no está vacío |
| `status` | string | Solo con `--repair`: `"repaired"`. Sin `--repair` no hay `status` ni claves comunes: el reporte no es el resultado de una acción |

Con comprobaciones fallidas, el `Error:` y su `Solución:` salen por stderr también con `--json`; stdout lleva solo el reporte.

**`devices --json`**

| Clave | Tipo | Significado |
|-------|------|-------------|
| `devices` | array de objetos | Un objeto por dispositivo de salida: `id` (number), `name` (string o `null` si el backend no lo expone), `latency` (number o `null`, segundos; `null` si el backend no la expone) |
| `default_input` | objeto o `null` | Entrada predeterminada (micrófono) que usaría la captura: `{ "name" }` (string o `null` si el backend no lo expone), o `null` si el sistema no tiene ninguna |
| `default_output` | objeto o `null` | Salida predeterminada que usaría la reproducción: `{ "name" }` (string o `null` si el backend no lo expone), o `null` si el sistema no tiene ninguna |

**`voice list --json`**

| Clave | Tipo | Significado |
|-------|------|-------------|
| `voices` | array de strings | Nombres de las voces disponibles (fábrica + usuario) |

**`daemon status --json`**

| Clave | Tipo | Significado |
|-------|------|-------------|
| `daemon` | string | `"running"` si `/health` responde; `"stopped"` en caso contrario (exit 0) |
| `engine` | string | Solo con `running`: motor reportado por el daemon |

**`setup --json`**

| Clave | Tipo | Significado |
|-------|------|-------------|
| `status` | string | `"completed"`, `"already_provisioned"` (los modelos ya estaban descargados: sin etapas) o `"cancelled"` si cancelas la confirmación (exit 0, `models_provisioned` vacío, nada descargado; `stages: []`) |
| `models_provisioned` | array de strings | Los 6 modelos (`opus-mt-tc-big-*`, `parakeet-tdt-v3`, `qwen3-tts-0.6b-base`, `dpdfnet2`, `silero-vad-v6.3`) |

`context` lleva `models` (cuántos modelos tiene la selección) y `force_update`.

**`cleanup --json` / `self uninstall --json`**

| Clave | Tipo | Significado |
|-------|------|-------------|
| `status` | string | `cleanup`: `"cleanup_complete"` / `"planned"` (simulacro) / `"cancelled"` (cancelación de la confirmación, exit 0). `self uninstall`: `"uninstalled"` / `"removal_scheduled"` (Windows, borrado diferido) / `"not_installed"` (idempotencia) / `"planned"` (simulacro) / `"cancelled"` |
| `reason` | string \| null | `null` en el desenlace normal; con `--json`, un fallo emite el objeto `error` + `reason` de §10 del contrato |
| `removed` | array de strings | Rutas efectivamente eliminadas; **vacío con `--dry-run`** (una simulación no borra nada) y si no había nada |
| `planned` | array de strings | Lo que la operación iba a borrar, también en el borrado real: simulacro y ejecución salen del mismo cálculo, así que no pueden divergir. Con `--dry-run` es el plan, y su `status` es `"planned"` |
| `preserved` | array de objetos | `{path, reason}` con lo que el plan conserva a propósito; siempre presente |
| `failed` | array | Destinos que no se pudieron borrar (vacío si todo fue bien); `cleanup` con `failed` no vacío sale con 23 (`cleanup_incomplete`) y `self uninstall` con restos, con 22 (`program_dir_kept`) o 24 (`uninstall_incomplete`) |
| `kept` | array de strings | Solo `cleanup`: lo que queda a la espera del borrado diferido (por ejemplo, un archivo en uso) |
| `unreadable` | array de strings | Solo `cleanup`: directorios del barrido que existen y no se pudieron listar |
| `path_reverted` | boolean | Solo `self uninstall`: `true` si se revirtió la integración de `PATH` registrada en el recibo |

El simulacro **no lleva `dry_run` como clave del payload**: con `status` `"planned"` y su recibo `planned`, la
clave sería redundante (`context.dry_run` sí informa de ello, como parte de la cabecera).

**`self install --json`**

| Clave | Tipo | Significado |
|-------|------|-------------|
| `status` | string | `"installed"`, `"repaired"` (reparación: el ejecutable se invoca desde el propio directorio de programa) o `"cancelled"` (cancelación de la confirmación, exit 0) |
| `context` | objeto | Además de lo común: `mode` (`install` o `repair`), `modify_path` (boolean; `false` con `--no-modify-path`) y `version` |
| `reason` | string \| null | `null` en éxito; `"setup_failed"` si el programa quedó instalado pero la provisión no se completó (**exit 11**, éxito parcial) |
| `install_dir` / `version` / `channel` | string | Lo que queda en el recibo de la instalación |
| `path_integrated` | boolean | Si la integración de `PATH` está en pie (estado, no diff de esta pasada) |
| `models` | string | `"skipped"` (`--no-setup`), `"already_provisioned"`, `"provisioned"` o `"failed"` |
| `models_cause` | objeto | **Solo si `models` es `"failed"`**: `{reason, message}` con `model_unavailable` (Hugging Face rechaza el modelo fijado; reintentar no lo resuelve), `checksum_mismatch` (el hash no coincide), `io_error` (fallo del disco local), `network_error` (fallo de transporte; reintentar con `setup` puede resolverlo) o `download_failed` (residuo sin tipo) |

**`self update --json`**

| Clave | Tipo | Significado |
|-------|------|-------------|
| `status` | string | `"updated"` (reemplazo aplicado), `"already_up_to_date"` (sin descarga, exit 0) o `"cancelled"`. **`--check` no lleva `status`**: es una consulta |
| `reason` | string \| null | `null` en éxito; `"setup_failed"` si el programa quedó actualizado pero la provisión no se completó (**exit 11**, éxito parcial) |
| `previous_version` / `version` | string | Solo en `"updated"`: versión anterior y versión objetivo del reemplazo |
| `current` / `latest` / `update_available` | string, string, boolean | Con `--check`, `"already_up_to_date"` y `"cancelled"`: versión instalada y versión disponible. `update_available` (si hay actualización) solo lo lleva `--check` |
| `channel` | string | Canal de la instalación registrada |
| `models_cause` | objeto | **Solo en el parcial**: causa anidada del fallo de provisión |

**`voice clone --json`**

| Clave | Tipo | Significado |
|-------|------|-------------|
| `status` | string | `"cloned"`, o `"cancelled"` si cancelas la confirmación de `--force` |
| `name` | string | Nombre de la voz registrada |
| `speech` | string | Ruta absoluta del `.qvoice` generado (`reference.qvoice`) |
| `precomputed` | boolean | Ruta local: siempre `false` (motor efímero, sin residente que calentar). Ruta daemon: `true` (warm-on-clone iniciado; completitud en `GET /health`) |
| `removed_speech` | array de strings | Etiquetas de los audios sintetizados que se borraron al sobrescribir la voz con `--force` (`[]` si no tenía) |

Si el usuario cancela la confirmación de `--force`, `status` es `"cancelled"`, `removed_speech` es `[]` y `stages` es `[]`; no lleva `speech` ni `precomputed`.

**`voice remove --json`**

| Clave | Tipo | Significado |
|-------|------|-------------|
| `status` | string | `"removed"` |
| `voice` | string | Nombre de la voz eliminada |
| `removed_speech` | array de strings | Etiquetas de los audios sintetizados que se borraron con la voz (`[]` si no tenía) |

Si el usuario cancela la confirmación, `status` es `"cancelled"` y `removed_speech` es `[]`.

**`translate --json`**

| Clave | Tipo | Significado |
|-------|------|-------------|
| `status` | string | Siempre `"translated"` |
| `translated` | string | Texto traducido (igual al de entrada si origen y destino coinciden, passthrough) |
| `source_language` | string | El `--source-language` pedido |
| `target_language` | string | El `--target-language` pedido |

---

### `version`

Muestra la versión del programa.

```bash
ai-voice-interconnector version
ai-voice-interconnector version --json
```

**Qué esperar:**

```
ai-voice-interconnector X.Y.Z
```

---

### `doctor`

Verifica la instalación, el procesador y los modelos, y mide si este equipo genera
la voz a tiempo para el doblaje en vivo. No reproduce ni graba nada.

```bash
ai-voice-interconnector doctor
ai-voice-interconnector doctor --json
```

**Qué esperar** (entorno sano):

```
Diagnóstico:
  ✓ Recibo de instalación: recibo válido en <directorio-de-programa>
  ✓ Procesador: tiene AVX2, FMA y F16C
  ✓ Modelos: todos los modelos de la selección están provisionados
  ✓ Velocidad: genera cada segundo de voz en 0,45 s
✓ Diagnóstico sin problemas.
```

La **velocidad** es lo que tarda el equipo en generar un segundo de voz. Desde 0,8 s,
el doblaje en vivo tendrá pausas cuando trabaje otro programa a la vez; desde 1 s,
siempre. La línea lo avisa con `⚠`, pero no cuenta como fallo: el resto del programa
funciona igual. Mídela sin otros programas pesados en marcha. Con `--json` no se mide,
para responder enseguida.

Las comprobaciones salen por stdout con etiquetas en español (los identificadores
internos solo salen en `--json`); la línea final sale por stderr. Los chequeos que
ejecuta `doctor` están en
[su tabla de chequeos](docs/CLI/commands/DOCTOR.md#los-chequeos). Si alguno
falla, lo marca con `✗` y añade al final de su línea la indicación con la orden
concreta (por ejemplo, ``→ ejecuta `ai-voice-interconnector setup` ``), y el comando
escribe por stderr, también con `--json`, `Error: N comprobaciones fallan.` seguido de `Solución:` con las órdenes de las comprobaciones fallidas (o `Revisa las comprobaciones marcadas con ✗ en el diagnóstico` si ninguna trae orden):

```
Diagnóstico:
  ✗ Recibo de instalación: no hay recibo de instalación
  ✗ Comando en el PATH: el comando no resuelve a la instalación registrada
  ✓ PATH sin duplicados: sin entradas duplicadas en el PATH
  ✓ Restos pendientes: sin residuos de operaciones anteriores
  ✓ Procesador: tiene AVX2, FMA y F16C
  ✗ Modelos: faltan: opus-mt-tc-big-es-en, opus-mt-tc-big-en-es, parakeet-tdt-v3, dpdfnet2, qwen3-tts-0.6b-base, silero-vad-v6.3 → ejecuta `ai-voice-interconnector setup`
  ✓ Modelos íntegros: los modelos provisionados coinciden con sus blobs
  ✓ ONNX Runtime: ONNX Runtime cargada desde %LOCALAPPDATA%\Programs\ai-voice-interconnector\onnxruntime.dll
  ✓ FFmpeg: ffmpeg version 9.0.2-essentials_build-www.gyan.dev Copyright (c) 2000-2026 the FFmpeg developers en %LOCALAPPDATA%\Programs\ai-voice-interconnector\ffmpeg.exe
Error: 3 comprobaciones fallan.
Solución: Ejecuta `ai-voice-interconnector setup`.
```

`doctor --repair` abre con `Reparación de los restos pendientes`, ejecuta la etapa única `Borrando los restos…` (`Restos borrados` al terminar), cierra con `✓ Reparación completada en <total>` y después escribe el diagnóstico; con `--json` el envelope lleva además `status` `repaired` y las claves comunes.

El veredicto es el código de salida: 0 si todos los chequeos pasan (tras una
instalación correcta, `doctor` sale con 0) y 1 si alguno falla.
Referencia canónica: `docs/CLI/commands/DOCTOR.md`.

---

### `devices`

Lista los dispositivos de salida de audio disponibles y muestra la entrada
(micrófono) y la salida predeterminadas, que son las que usan la captura con
`--mic` y la reproducción.

```bash
ai-voice-interconnector devices
ai-voice-interconnector devices --json
```

**Qué esperar:**

```
Salidas de audio:
  [0] Altavoces (Realtek High Definition Audio) · latencia 10,0 ms · predeterminada
  [1] Auriculares · latencia 8,0 ms
Entrada predeterminada: Micrófono (Realtek High Definition Audio)
```

La salida predeterminada se marca con ` · predeterminada` en su propia línea.
Una entrada predeterminada que el sistema no tiene se muestra como `ninguna`, y
un nombre que el sistema no expone, como `desconocido` (una latencia que no
expone, como `latencia desconocida`).

---

### El grupo `speech`

Ocho sub-acciones sobre el habla: dos que sintetizan (`synthesize`, `say`), tres que gestionan el almacén de audios sintetizados guardados (`play`, `list`, `remove`), una que transcribe audio a texto (`transcribe`), una que compone el bucle voz→voz (`dub`) y una que limpia archivos de audio/vídeo (`denoise`). Cada una tiene una sola responsabilidad y el nombre declara su propósito.

| Sub-acción | Qué hace | Persiste | Necesita el modelo |
|---|---|---|---|
| `speech synthesize` | Sintetiza y guarda un audio sintetizado | sí | sí |
| `speech say` | Sintetiza y reproduce, no guarda | no | sí |
| `speech transcribe` | Transcribe audio a texto | no | sí |
| `speech dub` | Composición voz→voz: transcribe, traduce si procede, sintetiza y reproduce | no | sí |
| `speech denoise` | Limpia archivos de audio y la pista de audio de vídeo; no procesa imagen | no | sí, `native-denoise` |
| `speech play` | Reproduce un audio sintetizado guardado | no | no |
| `speech list` | Lista los audios sintetizados guardados | no | no |
| `speech remove` | Borra un audio sintetizado guardado (pregunta antes; `--yes` omite la pregunta) | no | no |

**En las que aceptan voz, `--voice/-v` es opcional**; si se omite, usa la voz de fábrica
`default`. **La voz y la etiqueta (`--label/-l`) se normalizan a minúsculas**
antes de resolver rutas: `--label Saludo` y `--label saludo` son el mismo
audio sintetizado (el archivo se llama `saludo.wav`), y lo mismo aplica al nombre de la
voz.

**Despacho al daemon (`synthesize`, `say`, `transcribe` y `dub`, las que
necesitan un modelo cargado):** tres modos, iguales a los de `voice clone`:
- Sin flags: sondea el daemon y lo usa si responde; si no, sintetiza en modo
  directo (carga el modelo al vuelo).
- `--daemon`: exige el daemon; si no está activo, sale con exit **5** en vez de
  degradar.
- `--no-daemon`: fuerza el modo directo, sin sondear.

**Precisión de síntesis:** el motor tiene un único perfil de precisión, siempre activo; no hay variable ni opción para elegirlo.

En las operaciones pesadas (`synthesize`, `say`, `voice clone`, `transcribe` y `dub`), la comunicación con el daemon opera mediante streaming NDJSON con latidos periódicos cada 500 ms y timeout de inactividad de 1500 ms (`STREAM_INACTIVITY_TIMEOUT`), evitando cuelgues o timeouts prematuros en tareas de larga duración. Los eventos del stream no llevan texto humano (solo `event`, `stage` y datos de la petición): el cliente traduce cada etapa a una etapa de su catálogo, con los mismos textos que en la ruta directa. El stream de `/dub` añade dos eventos con texto del usuario, `transcript` y `translation` (claves `event`, `text` y `schema_version`), que el cliente muestra en cuanto llegan.

**Salida en la terminal.** La estructura de stderr (cabecera, fases y etapas, separador y cierre), los símbolos, la salida fuera de la terminal y la cancelación están descritos en [Salida en la terminal](#salida-en-la-terminal). En este grupo, las esperas de la síntesis (turno, calentamiento del motor, carga de la voz) son textos vivos de la etapa de síntesis y nunca la cierran como hecha. El texto técnico de las bibliotecas solo aparece en el `error` de `--json` (tras ` Detalle:`).

`--daemon` y `--no-daemon` son mutuamente excluyentes: combinarlos sale con
exit **2** antes de cualquier trabajo. `speech play`, `speech list` y `speech
remove` no tocan el modelo ni el daemon: no declaran estos flags.

#### `speech synthesize`

Sintetiza texto y lo guarda en el almacén de audios sintetizados
(`data_dir()/speech/<voz>/<etiqueta>.wav`); a diferencia de
`speech say`, persiste por defecto. La excepción es `--play`: su bucle
interactivo permite rechazar y descartar la toma, en cuyo caso el comando
termina con exit 0 sin guardar nada (ver «El bucle de `--play`» más abajo).

```bash
ai-voice-interconnector speech synthesize --text "Bienvenido" --label saludo
ai-voice-interconnector speech synthesize --text "Bienvenido" --label saludo --voice mi_voz
```

**Qué esperar:** dos fases, `Voz` (la síntesis; con traducción, antes va la fase `Texto`) y `Guardado`. El resultado es la ruta del WAV persistido (`│ <ruta>` en la terminal; con stdout redirigido, `Audio: <ruta>`):

```
Síntesis es · voz default · etiqueta muestra · local

Voz → Guardado

Voz
  [1/2] ✓ Audio sintetizado  4,3 s

Guardado
  [2/2] ✓ Audio guardado     0,2 s
        │ %LOCALAPPDATA%\ai-voice-interconnector\data\speech\default\muestra.wav
──────────────────────────────────────────────────
✓ Síntesis completada en 4,6 s · 2,8 s de audio
  Voz 4,3 s · Guardado 0,2 s
```

Con `--skip-existing` sobre una etiqueta que ya existe, las dos etapas quedan omitidas, se conserva el audio y el cierre lo dice:

```
Síntesis es · voz default · etiqueta muestra · local

Voz → Guardado

Voz
  [1/2] ○ Sintetizando…            · ya existía

Guardado
  [2/2] ○ Guardando…               · ya existía
        │ %LOCALAPPDATA%\ai-voice-interconnector\data\speech\default\muestra.wav
──────────────────────────────────────────────────
✓ Ya existía; se conserva sin sintetizar de nuevo.
```

Con `--json`, el envelope lleva `status` `synthesized` (o `skipped`), `audio_path`, `voice` y las [claves comunes](#referencia-de-esquemas---json):

```json
{
  "audio_path": "%LOCALAPPDATA%\\ai-voice-interconnector\\data\\speech\\default\\muestra-json.wav",
  "context": {
    "label": "muestra-json",
    "route": "local",
    "source_language": "es",
    "target_language": "es",
    "voice": "default"
  },
  "schema_version": "7",
  "stages": [
    { "end_ms": 0, "phase": null, "stage": "validating", "start_ms": 0, "transient": true },
    { "end_ms": 5000, "phase": "voice", "stage": "synthesizing", "start_ms": 0 },
    { "end_ms": 5200, "phase": "save", "stage": "saving", "start_ms": 5000 }
  ],
  "status": "synthesized",
  "total_ms": 5200,
  "voice": "default",
  "warnings": []
}
```

Las duraciones son orientativas.

**Opciones:**
- `--text, -t` (requerido): Texto a sintetizar
- `--label, -l` (requerido): Etiqueta del audio sintetizado en el almacén (normalizada a minúsculas)
- `--voice, -v`: Nombre de la voz a usar (default: `default`)
- `--play`: Reproduce la toma y abre un menú interactivo; solo guarda al aceptar
- `--force, -f`: Sobrescribe el audio sintetizado si la etiqueta ya existe para la voz
- `--skip-existing`: Si la etiqueta ya existe para la voz, la conserva sin sintetizar y sale con exit **0** (`status` `skipped` con `--json`; en texto, la ruta del existente por stdout y `✓ Ya existía; se conserva sin sintetizar de nuevo.` por stderr). Incompatible con `--force` y con `--play`
- `--source-language`: Idioma del texto de entrada (`es` o `en`; por defecto igual a `--target-language`, sin traducir)
- `--target-language`: Idioma/modelo de síntesis (`es` o `en`; default `es`; si difiere del origen, el texto se traduce antes de sintetizar)
- `--temperature`: Override del muestreo (`0 < t <= 2.0`; sin el flag se usa la temperatura de producción)
- `--json`: Emite `{status, audio_path, voice}`

**Colisión de etiqueta:** sin `--force` ni `--skip-existing`, guardar sobre una
etiqueta que ya existe para la voz sale con exit **6** y `reason` `label_exists`,
sin pagar la síntesis (la comprobación es previa). Con `--skip-existing`, la
misma orden es idempotente: sale con exit **0** sin sintetizar ni tocar el
audio sintetizado existente, también con el daemon caído o el modelo sin provisionar. La
etiqueta se revalida también al guardar, por si quedó ocupada mientras se
sintetizaba o el bucle de `--play` esperaba una respuesta; la colisión la decide
el WAV, así que una ficha `.json` corrupta no la cambia. `--force` o
`--skip-existing` sobre una etiqueta libre son un no-op. El exit **6** es siempre
un fallo: no se guardó nada.

```bash
ai-voice-interconnector speech synthesize --text "Bienvenido" --label saludo --skip-existing
```

**Orden de validación:** `synthesize`, `say` y `dub` validan en el mismo orden por
las dos rutas: primero la invocación (exit **2**: flags, texto, nombres), después
el almacén (la voz existe, exit **3**; la etiqueta, exit **6**) y por último los
recursos (el modelo, exit **4**, o el daemon, exit **5**). Con dos fallos a la vez
se informa el primero de ese orden.

**Voz cambiada durante la síntesis:** el audio sintetizado se guarda solo si la voz sigue
siendo la misma con la que se sintetizó. Si se re-clonó o se eliminó mientras
tanto, no se guarda nada y sale con exit **6** y `reason` `voice_changed`: repite
la síntesis.

**El bucle de `--play`:** con `--play`, la toma suena mientras se sintetiza
(sin esperar a que termine) y, al terminar, aparece un menú de cuatro opciones
(por stderr; `--json` es incompatible con `--play`). El menú no repite la toma al
entrar:

```
¿Qué quieres hacer con esta toma?
  1) Reproducir otra vez
  2) Aceptar y guardar
  3) Rechazar y regenerar
  4) Rechazar y descartar
Opción [1-4]:
```

- **Reproducir otra vez**: repite el mismo WAV temporal completo, sin volver a sintetizar.
- **Aceptar y guardar**: persiste la toma que acabas de oír y termina con exit 0.
- **Rechazar y regenerar**: sintetiza una toma nueva (suena distinta de las anteriores y también suena mientras se sintetiza), vuelve a mostrar la etapa de síntesis (también vía daemon) y vuelve a preguntar. Si la síntesis falla con la toma ya sonando, se corta la reproducción y el comando termina con error: la toma incompleta no se ofrece ni se guarda.
- **Rechazar y descartar**: termina con exit 0 sin guardar nada y escribe `✓ Audio descartado; no se ha guardado.`.

Ctrl-D en la pregunta equivale a «rechazar y descartar». `speech synthesize
--play` requiere una terminal interactiva en la entrada estándar; sin ella,
sale con exit 2 antes de sintetizar.

#### `speech say`

Sintetiza texto y reproduce el audio por los altavoces a la vez, sin esperar a
que termine la síntesis (entrega en streaming), sin guardar nada en el almacén.

Sin `--voice`, `speech say` usa la voz de fábrica **`default`** (empaquetada,
de solo lectura), por lo que el ejemplo mínimo funciona recién instalado, sin
clonar nada:

```bash
# Reproducir con la voz de fábrica 'default'
ai-voice-interconnector speech say --text "Hola mundo"

# Usar una voz registrada
ai-voice-interconnector speech say --text "Hola mundo" --voice mi_voz
```

**Qué esperar:** en modo directo (sin daemon) se resuelve la voz, se sintetiza
con Qwen3-TTS y el audio suena por los altavoces según se genera: la voz empieza
en torno a un segundo tras la síntesis (más el arranque del motor en modo
directo), no al final. Con el daemon activo, el CLI delega vía HTTP y el modelo
ya está caliente en memoria. Salida típica en modo directo (stderr; stdout queda vacío); la síntesis y la reproducción corren en paralelo, y se informan dos medidas: el `primer audio`, en la fila de síntesis (desde que se abre esa etapa), y la `latencia`, en el cierre (desde que el comando abre su primera etapa visible, ya que `say` no tiene fase de entrada):

```
Lectura en voz alta es · voz default · local

  [1/2] ✓ Audio sintetizado  5,6 s · primer audio 3,1 s
  [2/2] ✓ Audio reproducido  4,8 s · en paralelo con la síntesis
──────────────────────────────────────────────────
✓ Reproducción completada en 8,2 s · latencia 3,1 s
```

Con `--json`, stdout lleva el envelope (`status` `reproduced`, `voice`, `first_audio_ms`, `latency_ms`, `stalls` y las claves comunes) y stderr lo mismo que arriba. Las duraciones son orientativas.

El audio no pasa por ningún archivo, así que el texto no dice ruta; quien quiera
el fichero en disco usa `speech synthesize`, que lo persiste y sí devuelve su
`audio_path`. Si la síntesis falla con la voz ya sonando, se corta la
reproducción y el comando termina con error. `say` es humo de punta a punta, sin
puerta de calidad sobre lo que sonó.

**Orígenes de voz:** todas las voces viven en `data_dir()/voices/<nombre>/`, en
un único nivel.
- **Fábrica**: `default`, clonada, cuyo `reference.qvoice` va embebido en el
  binario (`crates/avi-store/assets/default/`) y se materializa en el primer uso.
  No se puede eliminar.
- **Usuario**: voces registradas con `voice clone` (`reference.qvoice`).
  `voice clone --force` con el nombre de una voz existente, de fábrica incluida,
  sustituye su referencia en el mismo directorio.

**Opciones:**
- `--text, -t` (requerido): Texto a sintetizar
- `--voice, -v`: Nombre de la voz a usar (default: `default`)
- `--source-language`: Idioma del texto de entrada (`es` o `en`; por defecto igual a `--target-language`, sin traducir)
- `--target-language`: Idioma/modelo de síntesis (`es` o `en`; default `es`; si difiere del origen, el texto se traduce antes de sintetizar)
- `--temperature`: Override del muestreo (`0 < t <= 2.0`; sin el flag se usa la temperatura de producción)
- `--daemon`: Usar el daemon sin sondeo previo; si el daemon no responde, sale con 5 (`daemon_unreachable`), sin fallback a directo (ver [el despacho al daemon](docs/CLI/CONTRACT.md#5-el-despacho-al-daemon))
- `--no-daemon`: Forzar modo directo, sin sondear el daemon

`--daemon` y `--no-daemon` son **mutuamente excluyentes**: combinarlos produce
un error en stderr y exit 2 (`usage_error`), antes de cualquier trabajo.

**Ejemplos:**
```bash
# Usando voz registrada
ai-voice-interconnector speech say --text "Hola mundo" --voice mi_voz

# Forzar modo directo
ai-voice-interconnector speech say --text "Hola" --voice mi_voz --no-daemon
```

#### `speech play`

Reproduce un audio sintetizado ya guardado; no toca el modelo ni el daemon.
Abre con `Reproducción del audio sintetizado <etiqueta> · voz <voz>`, avanza el
contador de `Reproduciendo…` hasta el final y cierra con
`✓ Reproducción completada en <total>`, todo por stderr. Es su única etapa, así que
no deja la línea `✓ Reproducido`.

```bash
ai-voice-interconnector speech play --label saludo
ai-voice-interconnector speech play --label saludo --voice mi_voz --json
```

**Opciones:**
- `--label, -l` (requerido): Etiqueta del audio sintetizado (normalizada a minúsculas)
- `--voice, -v`: Nombre de la voz (default: `default`)
- `--json`: Emite `{"status", "voice", "label"}`

Una voz ilegal sale con exit **2** (`invalid_voice_name`), una etiqueta ilegal con
exit **2** (`invalid_identifier`) y una voz inexistente con exit **3**
(`voice_not_found`), antes de buscar la etiqueta. Son ilegales el nombre vacío,
los caracteres fuera de `[A-Za-z0-9._-]`, `.` y `..`. Una etiqueta inexistente de
una voz que existe sale con exit **3** (`speech_not_found`).

#### `speech list`

Lista los audios sintetizados guardados. `--voice/-v` es opcional, sin default:
con valor, filtra por esa voz (`SpeechCommands::List { voice:
Option<String> }`, del binario principal; lectura acotada vía
`SpeechStore::list_by_voice`, del almacén de voces); sin
el flag, lista todas las voces.

```bash
ai-voice-interconnector speech list
ai-voice-interconnector speech list --voice mi_voz
ai-voice-interconnector speech list --json
ai-voice-interconnector --json speech list --voice mi_voz
```

**Qué esperar:**

```
Audios sintetizados guardados:
  default  saludo  3,2 s  «Bienvenido»
  mi_voz  despedida  4,0 s  «Hasta luego, gracias por tu visita»
```

Sin ningún audio, una sola línea: `No hay audios sintetizados guardados.`. La lista
sale por stdout. El texto se muestra completo en la salida humana; el payload
`--json` (`{"speech": [...]}`) lo lleva también completo. Un audio sintetizado
sin sidecar de metadatos se muestra como `  <voz>  <etiqueta>  (sin metadatos)`. Un sidecar ilegible
o corrupto hace fallar `speech list` y `speech play` con exit **1**
(`speech_metadata_corrupt`); el mensaje nombra la etiqueta y la voz, y la
línea `Solución:` remite a `speech remove`, que borra el audio sintetizado sin leer el sidecar.

Con `--voice`, el nombre se valida antes de leer: una voz ilegal (vacía, con
caracteres fuera de `[A-Za-z0-9._-]`, `.` o `..`) sale con exit **2**
(`invalid_voice_name`) y una voz inexistente con exit **3** (`voice_not_found`).

**Opciones:**
- `--voice, -v`: Filtra por voz (default: todas las voces)
- `--json`: Emite `{"speech": [{"voice", "label", "text", "created_at", "duration_secs"}]}`

#### `speech remove`

Borra un audio sintetizado guardado (el WAV y su sidecar de metadatos, si existen).
Es destructivo, así que con terminal pregunta antes de borrar:

```bash
ai-voice-interconnector speech remove --label saludo
ai-voice-interconnector speech remove --label saludo --voice mi_voz
ai-voice-interconnector speech remove --label saludo --yes   # sin preguntar
```

```
Se borrará el audio sintetizado saludo de la voz default:
  <ruta del WAV>
¿Borrar este audio sintetizado? [s/N] s
✓ Audio sintetizado saludo de la voz default borrado.
```

Responder que no escribe `Cancelado; no se ha borrado nada.` y sale con exit **0**
(con `--json`, `{"status": "cancelled", "voice", "label"}`). Sin terminal y sin
`--yes`, sale con exit **2** (`confirmation_required`) y la línea `Solución:`
muestra la orden repetida con `--yes`.

**Opciones:**
- `--label, -l` (requerido): Etiqueta del audio sintetizado (normalizada a minúsculas)
- `--voice, -v`: Nombre de la voz (default: `default`)
- `--yes, -y`: No pedir confirmación
- `--json`: Emite `{"status", "voice", "label"}`

Una voz ilegal sale con exit **2** (`invalid_voice_name`), una etiqueta ilegal con
exit **2** (`invalid_identifier`) y una voz inexistente con exit **3**
(`voice_not_found`), antes de buscar la etiqueta, sin tocar ningún archivo. Una
etiqueta inexistente de una voz que existe sale con exit **3** (`speech_not_found`). El borrado masivo es tarea de
`cleanup --synthetic-speech` (ver más abajo).

---

#### `speech transcribe`

Transcribe a texto desde un archivo WAV (`--audio`) o desde el micrófono
(`--mic`). La **captura corre siempre en el cliente** (al daemon viajan las
muestras, nunca rutas); la transcripción en sí se despacha al daemon con el
mismo patrón de tres modos que la síntesis: sin flags sondea el daemon y lo usa
si responde, `--daemon` lo exige (exit 5 si no está activo) y `--no-daemon`
fuerza el modo directo. Es una sub-acción del grupo `speech`, aislada de la
síntesis y de `translate`: el STT solo transcribe (nunca traduce), así que si
necesitas el texto en otro idioma, encadena `translate` por separado.

`--audio` y `--mic` son **mutuamente excluyentes y uno de los dos es
obligatorio**. Con `--mic`, la grabación es **push-to-talk** por defecto
(termina al presionar Enter); `--duration N` fuerza una grabación de duración
fija en segundos y solo es válido junto a `--mic`. El push-to-talk tiene un
techo de seguridad configurable con la variable de entorno
`AVI_PUSH_TO_TALK_MAX_SECS` (default 300 s): al alcanzarlo, la grabación se
detiene, se avisa por stderr y se devuelve lo grabado hasta ese punto con
exit **0** (no es un error).

```bash
ai-voice-interconnector speech transcribe --audio grabacion.wav --source-language es
ai-voice-interconnector speech transcribe --audio grabacion.wav --source-language es --word-timestamps --json
ai-voice-interconnector speech transcribe --audio recording.wav --source-language en --json
ai-voice-interconnector speech transcribe --audio recording.wav --source-language en --daemon
ai-voice-interconnector speech transcribe --mic --source-language es
ai-voice-interconnector speech transcribe --mic --duration 5 --source-language en
```

**Qué esperar:** dos fases, `Entrada` (la lectura del archivo, o la grabación con `--mic`, y la eliminación del ruido) y `Texto` (la transcripción). El texto transcrito es el resultado (`│ <texto>` bajo la etapa en la terminal):

```
Transcripción es · archivo clip8.wav · local

Entrada → Texto

Entrada
  [1/3] ✓ Audio leído           0,2 s
  [2/3] ✓ Ruido eliminado       2,2 s

Texto
  [3/3] ✓ Audio transcrito      1,6 s
        │ los roles que requieren de liderazgo técnico, enfocado en el desarrollo, mantenimiento y evolución de sistemas backend junto a sus respectivas bases de datos.
──────────────────────────────────────────────────
✓ Transcripción completada en 4,0 s
  Entrada 2,4 s · Texto 1,6 s
```

Con stdout redirigido a un archivo, el archivo recibe `Transcripción: <texto>` y el mismo resultado sale además por stderr (ver [Salida en la terminal](#salida-en-la-terminal)); con `--json`, stdout lleva solo el envelope:

```json
{
  "context": {
    "file": "clip8.wav",
    "input": "file",
    "route": "local",
    "source_language": "es"
  },
  "schema_version": "7",
  "source_language": "es",
  "stages": [
    { "end_ms": 200, "phase": "input", "stage": "reading", "start_ms": 0 },
    { "end_ms": 2400, "phase": "input", "stage": "denoising", "start_ms": 200 },
    { "end_ms": 4000, "phase": "text", "stage": "transcribing", "start_ms": 2400 }
  ],
  "status": "transcribed",
  "text": "los roles que requieren de liderazgo técnico, enfocado en el desarrollo, mantenimiento y evolución de sistemas backend junto a sus respectivas bases de datos.",
  "total_ms": 4000,
  "warnings": []
}
```

Con `--word-timestamps`, el envelope incluye además `words`: una lista ordenada de `{word, start_sec, end_sec}` en segundos desde el inicio del audio. Con texto, `words` nunca es vacía. Las marcas permiten alinear texto y audio para subtítulos, resaltados, búsqueda o análisis.

Las duraciones son orientativas. Con `--mic`, la etapa de captura muestra por stderr `● Grabando…  <t> · máximo m:ss · <medidor>`
(con el `●` en rojo) y, en push-to-talk, ` · Enter para detener`; sin terminal
escribe una sola vez `● Grabando… · máximo m:ss`. El push-to-talk captura hasta
que el usuario presiona Enter (o hasta el techo `AVI_PUSH_TO_TALK_MAX_SECS`, que
avisa `Se alcanzó el límite de grabación`) antes de transcribir. Si la grabación
no contiene voz (el tramo más fuerte no supera −43 dBFS) avisa
`No se detectó voz en la grabación` y continúa (el aviso `⚠` queda bajo la etapa `capturing`). El texto transcrito sale por
stdout; la cabecera (`Transcripción es · archivo a.wav · local`), las etapas y el
cierre `✓ Transcripción completada en <total>` salen por stderr.

Con `--json`, emite `{"status": "transcribed", "text", "source_language"}` más las claves comunes y nada por stdout salvo ese objeto.
`source_language` es el valor de `--source-language` (`es` o `en`).

Si el audio no contiene voz reconocible, el comando sale con código 2 y
`empty_transcript` («No se reconoció voz en el audio.») con su línea
`Solución:`, en la vía directa y en la del daemon.

**Opciones:**
- `--audio`: Ruta del archivo WAV a transcribir (mutuamente excluyente con `--mic`; uno de los dos es requerido)
- `--mic`: Transcribe desde el micrófono en vez de un archivo (mutuamente excluyente con `--audio`; uno de los dos es requerido)
- `--duration N`: Duración fija de grabación en segundos, mayor que cero (el 0 sale con exit **2**, `usage_error`); solo válido junto a `--mic`
- `--source-language` (requerido): Idioma hablado en el audio (`es` o `en`)
- `--word-timestamps`: Añade `words: [{word, start_sec, end_sec}]` al envelope `--json`
- `--daemon` / `--no-daemon`: igual que en `speech say` (despacho de tres modos; la captura del audio siempre ocurre en el cliente)
- `--json`: Emite `{"status": "transcribed", "text", "source_language"}` y las claves comunes

La captura de micrófono usa el backend multiplataforma `cpal` (único, sin
ramas por sistema operativo): graba a la tasa y formato nativos del
dispositivo de entrada y luego normaliza a mono, remuestrea a 48 kHz y
convierte a int16. El WAV pasado con `--audio` pasa por esa misma
normalización sin importar la frecuencia de origen del archivo — ninguna de
las dos rutas requiere preparación previa.

Antes de transcribir se elimina siempre el ruido de fondo, sin que haya que
pedirlo: el reconocedor se equivoca menos. Añade unos 0,06 s por segundo de
audio, así que una grabación de un minuto tarda unos 4 s más.

`--duration` sin `--mic` sale con exit **2** (`usage_error`). Sin
terminal interactiva (no TTY) y sin `--duration`, `--mic` también sale con
exit **2**, porque no hay forma de detectar la pulsación de Enter. Un archivo
de audio inexistente (ruta `--audio`) sale con exit **3**. Si el modelo de
transcripción no está provisionado, falla con exit **4** y una línea `Solución:`
que indica `ai-voice-interconnector setup`; si la transcripción falla con
el modelo ya cargado, sale con exit **10**. En la ruta daemon, un fallo de
comunicación con el daemon (inactivo o inalcanzable) sale con
exit **5**.

---

#### `speech denoise`

Limpia archivos de audio o solo la pista de audio de vídeo. La imagen se conserva sin procesamiento.

```bash
ai-voice-interconnector speech denoise entrada.mp4
ai-voice-interconnector speech denoise voz.wav --output-dir limpios --json
```

No hay ajustes de sonido. La salida conserva los canales del archivo y su volumen se nivela hacia −16 LUFS, el habitual de la voz en la web; el formato depende solo de la extensión de la salida. El modelo DPDFNet debe estar provisionado con `setup`; FFmpeg se resuelve desde el paquete de AVI, sin fallback a `PATH`: el binario integrado debe declarar versión 6 o superior, con o sin el prefijo de `git describe` de los builds de Linux. El flag global `--json` emite un único envelope por stdout, sin excepción de formato: `status` `completed` (o `planned` con `--dry-run`), `files` (un objeto por archivo con `input`, `output`, `status` y `message`), `summary` (`ok`, `skipped` y `failed`) y las claves comunes, con una etapa `denoising` por archivo, que lleva el nombre del archivo en `name`. Si algún archivo falla, el envelope es el de error (`error`, `reason`, `files`, `summary` y las claves comunes, con las etapas fallidas marcadas `failed: true`) y el comando sale con el código del `reason` de su error representativo (el primer fallo que no sea de entrada o, si todos lo son, el primero); una validación previa al lote que falla emite el envelope `{error, reason}` habitual. En texto, abre con `Eliminación de ruido · N archivos`, muestra por stderr una etapa numerada por archivo, con su nombre en la fila, escribe la ruta de cada archivo generado como resultado `│` y cierra con `✓ Eliminación de ruido completada en <total> · N archivos limpios`:

```
Eliminación de ruido · 2 archivos

  [1/2] ✓ clip3.wav  3,7 s · 286,6 KB
        │ C:\Users\usuario\Audio\limpios\clip3_denoised.wav
  [2/2] ✓ clip8.wav  7,0 s · 766,6 KB
        │ C:\Users\usuario\Audio\limpios\clip8_denoised.wav
──────────────────────────────────────────────────
✓ Eliminación de ruido completada en 10,6 s · 2 archivos limpios
```

`--dry-run` no tiene etapas: escribe el plan por stdout (`<entrada> → <salida> (se procesaría)`) y cierra sin borrar nada:

```
Eliminación de ruido · 2 archivos

C:\Users\usuario\Audio\clip3.wav → C:\Users\usuario\Audio\limpios\clip3_denoised.wav (se procesaría)
C:\Users\usuario\Audio\clip8.wav → C:\Users\usuario\Audio\limpios\clip8_denoised.wav (se procesaría)

✓ Simulación completada · no se ha borrado nada
```

Con `--json`, la simulación emite un envelope `planned` con `files` (cada uno con `status` `dry-run`), `summary` y `context`, sin etapas. Las duraciones son orientativas. Un modelo ausente sale con exit **4** (`model_missing`), una ruta de entrada que no existe con exit **3** (`audio_not_found`) y un archivo sin audio con exit **2** (`invalid_audio`). Para opciones de lote, colisiones, formatos y límites, consulta la [referencia completa](docs/CLI/commands/SPEECH.md#speech-denoise).

---

#### `speech dub`

Composición voz→voz: transcribe la entrada hablada (archivo o micrófono),
traduce si `--source-language` difiere de `--target-language`, sintetiza con
la voz elegida y reproduce el resultado. Reutiliza las etapas de
`speech transcribe`, la traducción de `speech say`/`synthesize` y el despacho
de síntesis; no guarda nada en el almacén (no tiene `--label`). En modo texto
escribe la transcripción como resultado (`Transcripción: <texto>` por stdout si no es una terminal) en cuanto termina de transcribir y,
si los idiomas difieren, la traducción (`Traducción: <texto>`) en cuanto termina de traducir:
ambas salen antes de que empiece a sonar el audio. La cabecera, las etapas y el
cierre (`✓ Doblaje completado en <total> · latencia <t>`) salen por stderr; la
`latencia` es el tiempo desde que termina la fase `Entrada` hasta que suena la
primera muestra, y el `primer audio` de la fila de síntesis, el que va desde que
esa etapa se abre.
Con `--json` emite
`{"status":"dubbed","text","translated","first_audio_ms","latency_ms","stalls"}` más las claves comunes, donde `text` es la
transcripción y `translated` el texto sintetizado (siempre presente), y **sin
`audio_path`**: el audio suena según se sintetiza y no se guarda. Como `say`,
`dub` es humo sin puerta de calidad sobre lo que sonó. La síntesis ajusta el
tempo de la frase al audio de entrada (un `rate` interno entre 1,0 y 1,40,
sin opción pública), igual por la vía local y por el daemon, para que la voz
doblada no se alargue sobre su original y arrastre retraso.

`--audio` y `--mic` son **mutuamente excluyentes y exactamente una de las dos
es requerida**. Con `--mic`, la grabación es **push-to-talk** por defecto
(termina al presionar Enter); `--duration N` fuerza una grabación de duración
fija en segundos y solo es válido junto a `--mic`. El push-to-talk se corta en
el menor de dos techos: `AVI_PUSH_TO_TALK_MAX_SECS` (default 300 s) y el máximo
de audio de entrada del doblaje, 30 s. Con los valores por defecto el techo es
30 s: al vencer, detiene la grabación, avisa por stderr y continúa con lo
grabado (exit **0**). Un `--duration` superior a 30 s sale con **2**
(`audio_too_long`).

```bash
ai-voice-interconnector speech dub --mic --source-language es --target-language en -v mi_voz
ai-voice-interconnector speech dub --audio grabacion.wav --source-language en --target-language es
```

**Qué esperar:** elimina el ruido de tu habla, la transcribe al texto, lo traduce si procede y
reproduce la síntesis con la voz (`default` si no pasas `-v`) mientras se genera. Con `--mic`, la
etapa de captura muestra `● Grabando…  <t> · máximo m:ss · <medidor>` con un medidor de nivel (y, sin `--duration`, captura en
modo push-to-talk hasta que presiones Enter o hasta el techo
`AVI_PUSH_TO_TALK_MAX_SECS`) antes de transcribir; si no se detecta voz, avisa y continúa. Con un archivo y los idiomas distintos, la salida es:

```
Doblaje es → en · voz default · archivo clip8.wav · local

Entrada → Texto → Voz

Entrada
  [1/6] ✓ Audio leído           0,2 s
  [2/6] ✓ Ruido eliminado       2,1 s

Texto
  [3/6] ✓ Audio transcrito      1,9 s
        │ los roles que requieren de liderazgo técnico, enfocado en el desarrollo, mantenimiento y evolución de sistemas backend junto a sus respectivas bases de datos.
  [4/6] ✓ Texto traducido       0,5 s
        │ the roles that require technical leadership, focused on the development, maintenance and evolution of backend systems together with their respective databases.

Voz
  [5/6] ✓ Audio sintetizado     8,3 s · primer audio 2,4 s
  [6/6] ✓ Audio reproducido     9,7 s · en paralelo con la síntesis
──────────────────────────────────────────────────
✓ Doblaje completado en 17,0 s · latencia 4,8 s
  Entrada 2,3 s · Texto 2,4 s · Voz 12,3 s
```

Con `--json`, el envelope trae `text`, `translated`, `first_audio_ms`, `latency_ms`, `stalls` y, en `stages`, seis etapas (`reading`, `denoising`, `transcribing`, `translating`, `synthesizing` y `playing`), las dos últimas solapadas porque la reproducción corre en paralelo con la síntesis:

```json
{
  "context": {
    "file": "clip8.wav",
    "input": "file",
    "route": "local",
    "source_language": "es",
    "target_language": "en",
    "voice": "default"
  },
  "first_audio_ms": 2400,
  "latency_ms": 4800,
  "schema_version": "7",
  "stages": [
    { "end_ms": 200, "phase": "input", "stage": "reading", "start_ms": 0 },
    { "end_ms": 2300, "phase": "input", "stage": "denoising", "start_ms": 200 },
    { "end_ms": 4200, "phase": "text", "stage": "transcribing", "start_ms": 2300 },
    { "end_ms": 4700, "phase": "text", "stage": "translating", "start_ms": 4200 },
    { "end_ms": 13000, "phase": "voice", "stage": "synthesizing", "start_ms": 4700 },
    { "end_ms": 17000, "phase": "voice", "stage": "playing", "start_ms": 7100 }
  ],
  "stalls": 0,
  "status": "dubbed",
  "text": "los roles que requieren de liderazgo técnico, enfocado en el desarrollo, mantenimiento y evolución de sistemas backend junto a sus respectivas bases de datos.",
  "total_ms": 17000,
  "translated": "the roles that require technical leadership, focused on the development, maintenance and evolution of backend systems together with their respective databases.",
  "warnings": []
}
```

Las duraciones son orientativas.

**Opciones:**
- `--audio, -a`: Ruta del archivo WAV hablado (mutuamente excluyente con `--mic`; exactamente una de las dos es requerida)
- `--mic`: Graba desde el micrófono (mutuamente excluyente con `--audio`; exactamente una de las dos es requerida)
- `--duration N`: Duración fija de grabación en segundos, mayor que cero (el 0 sale con exit **2**, `usage_error`); solo válido con `--mic`
- `--source-language` (requerido): Idioma hablado en el audio (`es` o `en`)
- `--target-language`: Idioma/modelo de síntesis (`es` o `en`; default `es`; si difiere del origen, se traduce antes de sintetizar)
- `--temperature`: Override del muestreo (`0 < t <= 2.0`; sin el flag se usa la temperatura de producción)
- `--voice, -v`: Nombre de la voz (default: `default`)
- `--daemon` / `--no-daemon`: aplican a la transcripción y a la síntesis

`--duration` sin `--mic` sale con exit **2**, y `--mic` sin `--duration` en
una terminal no interactiva (no TTY) también sale con exit **2**. Un `--audio`
inexistente sale con exit **3**. Códigos de fallo de la cadena: exit **4**
(modelo de transcripción no provisionado; la línea `Solución:` indica
`ai-voice-interconnector setup`), **5** (daemon exigido pero inactivo o
inalcanzable), **9** (fallo de traducción con el modelo
cargado) y **10** (fallo de transcripción con el modelo cargado).

---

### El grupo `voice`

Tres sub-acciones sobre el registro de voces: `clone` registra una voz a partir
de audio de referencia (requiere el modelo Base), `list` muestra las voces de
fábrica y de usuario, y `remove` elimina una voz de usuario. La voz de fábrica
(`default`) no se puede eliminar.

#### `voice clone`

Clona una voz a partir de un audio de referencia (requiere modelo Base). Clona solo voces con permiso de su titular: lee el [aviso de uso ético y responsable](README.md#uso-ético-y-responsable).

```bash
ai-voice-interconnector voice clone --name mi_voz --speech-reference condicion.wav
# Si falta Base: ai-voice-interconnector setup
```

**Qué esperar:** el comando valida que el audio sea cargable, elimina su ruido de fondo, genera `reference.qvoice` vía
`avi_tts::clone_voice` con el modelo Base, y confirma por stderr (error `model_missing` → `setup`):

```
Clonación de la voz muestra · archivo clip8.wav · local

Entrada → Voz

Entrada
  [1/4] ✓ Audio leído           0,0 s
  [2/4] ✓ Ruido eliminado       2,1 s

Voz
  [3/4] ✓ Voz clonada           1,2 s
  [4/4] ✓ Voz guardada          0,0 s
──────────────────────────────────────────────────
✓ Voz muestra clonada en 3,3 s
  Entrada 2,1 s · Voz 1,2 s
```

Las duraciones son orientativas. Con archivo, las etapas son `reading` (`Audio leído`), `denoising` (`Ruido eliminado`), `cloning` (`Voz clonada`) y `saving` (`Voz guardada`) (con `--mic`, `capturing` en lugar de `reading`). Una referencia de menos de 5 s deja un `⚠` bajo la etapa `reading` (ver la muestra de [Salida en la terminal](#salida-en-la-terminal)). Con `--json`, el envelope lleva `status` `cloned`, `name`, `speech`, `precomputed`, `removed_speech` y las claves comunes.

La única referencia de habla produce un `reference.qvoice` (bajo
`data_dir()/voices/mi_voz/`); el audio de referencia no se persiste. AVI
decodifica la referencia para validarla (tope de 30 s y aviso de referencia
corta) y entrega al motor una copia sin ruido. Admite WAV de cualquier formato,
FLAC, MP3, Ogg Vorbis o M4A; un WAV truncado se acepta y se decodifica hasta
donde llega.

A partir de ese momento la voz aparece en `voice list` y puede usarse con
`speech say --voice mi_voz`.

El clonado **extrae la representación de la voz** con el modelo Base y la guarda
como `reference.qvoice`; toda síntesis posterior con `--voice mi_voz` la carga
desde disco, sin volver a procesar los audios de referencia. Por eso `voice clone`
requiere el modelo Base provisionado (`ai-voice-interconnector setup`).
Si hay un [daemon](#modo-daemon) activo, el clonado corre en él y además precalienta
la voz nueva en segundo plano (`"precomputed": true` con `--json`); en modo directo
`precomputed` es siempre `false`. El daemon reutiliza su motor residente solo
mientras la voz conserva el mismo contenido, así que una voz re-clonada con el
mismo nombre se recarga en la siguiente síntesis.

**Re-clonar una voz reemplaza también sus audios sintetizados.** Los audios guardados
con `speech synthesize` se grabaron con el contenido anterior de la voz, así que
`--force` los borra y el resultado los nombra (`removed_speech` con `--json`; en
texto, el cierre añade ` · se borraron N audios sintetizados anteriores`). Si
la voz tiene audios sintetizados, el comando muestra el plan y pide confirmación antes de
capturar o clonar; sin terminal exige `--yes`, y sin él sale con exit 2
(`confirmation_required`) sin cambiar nada.

Si la referencia no es un audio válido en un formato admitido (por ejemplo,
Opus, un contenedor con vídeo, un archivo vacío o corrupto, o audio a 0 Hz),
el comando termina con el código `invalid_audio` (exit 2) y no registra la
voz; si falla la lectura del archivo, con `io_error` (exit 1); si falla el
propio clonado, con `voice_clone_failed`.

**Opciones:**
- `--name, -n` (requerido): Nombre para la voz
- `--speech-reference, -s` (requerido): Audio de referencia de habla (al menos 5 s de habla continua; se recomiendan 10 s o más; máximo 30 s); es el único audio de referencia
- `--force, -f`: Sobrescribir la voz si ya existe (incluida una de fábrica homónima); borra también sus audios sintetizados guardados
- `--yes, -y`: No pedir confirmación al borrar los audios sintetizados de la voz sobrescrita
- `--daemon` / `--no-daemon`: igual que en las sub-acciones de `speech`;
  con `--daemon` el precómputo aprovecha el modelo caliente; sin flags se
  sondea el daemon y se usa solo si responde
- `--json`: Emitir el resultado como JSON (nombre y rutas registradas; ver la
  referencia de esquemas más arriba)

**Requisitos del audio:**
- Duración: al menos 5 s de habla continua (se recomiendan 10 s o más); por debajo de 5 s el comando avisa con `⚠` y clona igualmente. Máximo 30 s
- Idioma: Español
- Calidad: Sin ruido de fondo, habla clara
- Formato: WAV de cualquier frecuencia, canales y profundidad, FLAC, MP3, Ogg Vorbis o M4A; el formato se reconoce por el contenido, no por la extensión

---

#### `voice list`

Lista las voces disponibles, tanto las de fábrica como las registradas por ti.
Al abrirse el almacén se eliminan las voces de usuario cuyo perfil no es
compatible con el motor de síntesis instalado (por ejemplo, tras actualizar
AVI), junto con sus audios sintetizados: el comando avisa una vez por stderr
 —y en `warnings` con `--json`— con sus nombres, y hay que volver a clonarlas
con `voice clone`.

```bash
ai-voice-interconnector voice list
ai-voice-interconnector voice list --json
```

**Qué esperar:**

```
Voces:
  default (de fábrica)
  mi_voz
```

La voz `default` siempre está presente (viene de fábrica).

---

#### `voice remove`

Elimina una voz registrada por el usuario **junto con sus audios sintetizados guardados**.

```bash
ai-voice-interconnector voice remove --name mi_voz
ai-voice-interconnector voice remove --name mi_voz --yes
```

**Qué esperar:** abre con la cabecera `Borrado de la voz <nombre>`, muestra el plan, pregunta y cierra. Con `--yes`:

```
Borrado de la voz muestra-corta

Se borrará la voz muestra-corta:
  %LOCALAPPDATA%\ai-voice-interconnector\data\voices\muestra-corta (4,1 KB)
✓ Voz muestra-corta borrada en 0,0 s
```

El comando pregunta siempre, tenga o no audios sintetizados: muestra el plan y
pide confirmación `[s/N]` (por defecto, no). Con audios sintetizados, el cierre añade ` · y N audios sintetizados`. Sin terminal exige `--yes/-y`; sin él sale
con exit **2** (`confirmation_required`) y no borra nada. Si cancelas, tras el separador escribe `Cancelado; no se ha borrado nada.` y sale con exit
**0** (`status` `cancelled` con `--json`). Con `--json`, el envelope lleva `status` `removed`, `voice`, `removed_speech` y las claves comunes.

Las voces de fábrica (como `default`) son de solo lectura y no pueden
eliminarse; el comando lo indica y termina con error si lo intentas. Un nombre
ilegal —vacío, con caracteres fuera de `[A-Za-z0-9._-]`, `.` o `..`— sale con exit
**2** (`invalid_voice_name`) sin tocar ningún archivo: `voice remove --name .` no
borra el almacén.

---

### `translate`

Traduce texto `es↔en`, aislado de la síntesis: sin voz ni modelo TTS de por
medio. `--source-language` y `--target-language` son **opcionales con
defaults** (`es` y `en`) y **estrictos**: solo aceptan `es` o `en` (el parser
rechaza cualquier otro valor con exit 2 antes del handler).

```bash
ai-voice-interconnector translate --text "Hola, ¿cómo estás?" --source-language es --target-language en
ai-voice-interconnector translate --text "Hello there" --source-language en --target-language es --json
```

**Qué esperar:**

```
Traducción es → en · local

  │ "Hello, world."
✓ Traducción completada en 0,4 s
```

La traducción es la única etapa del comando y no deja su línea numerada: queda el resultado y el cierre. Fuera de la terminal, el resultado sale por stdout como `Traducción: <texto>`. Con el daemon en marcha la cabecera dice `· daemon` y el cierre es más breve (`✓ Traducción completada en 0,1 s`). Las duraciones son orientativas.

Con `--json`, emite `{"status": "translated", "translated", "source_language", "target_language"}` más las claves comunes (ver la referencia
de esquemas) y nada por stdout salvo ese objeto:

```json
{
  "context": {
    "route": "local",
    "source_language": "es",
    "target_language": "en"
  },
  "schema_version": "7",
  "source_language": "es",
  "stages": [
    { "end_ms": 300, "phase": null, "stage": "translating", "start_ms": 0 }
  ],
  "status": "translated",
  "target_language": "en",
  "total_ms": 300,
  "translated": "Hello, world.",
  "warnings": []
}
```

Si origen y destino coinciden, no hay cabecera ni etapas: solo el resultado (`│ "Hola, mundo."` en la terminal) y el envelope sin claves comunes.

**Opciones:**
- `--text`/`-t` (requerido): Texto a traducir, sin límite de longitud
- `--source-language` (opcional, default `es`): Idioma de origen del texto (`es` o `en`)
- `--target-language` (opcional, default `en`): Idioma destino de la traducción (`es` o `en`)
- `--json`: Emite `{"status", "translated", "source_language", "target_language"}` y las claves comunes

**Passthrough:** si origen y destino coinciden, devuelve el texto intacto sin
cargar ningún modelo. El modelo de traducción exigido es `opus-mt-tc-big-<par>`, con sus
cinco ficheros presentes y de más de 0 bytes. Si no está provisionado, falla
con exit **4** y una línea `Solución:` que indica `ai-voice-interconnector setup`; si la traducción falla con el
modelo ya cargado, sale con exit **9**.

---

### `cleanup`

Limpia los datos del proyecto de forma **granular** (fuente de verdad: `docs/CLI/CONTRACT.md §11`). Es la contraparte de `setup` y completa
el ciclo de vida instalación→desinstalación. **Sin flags → exit `2` `usage_error` sin borrar.**

```bash
ai-voice-interconnector cleanup --voices              # voces no-fábrica + arrastre speech/<voz> (excepto default)
ai-voice-interconnector cleanup --sessions            # las sesiones guardadas de la sesión en vivo (<datos>/sessions)
ai-voice-interconnector cleanup --synthetic-speech    # raíz speech/ entera (incluye default)
ai-voice-interconnector cleanup --model               # la raíz de modelos: entera si es exclusiva, o solo lo atribuible si es compartida
ai-voice-interconnector cleanup --all                 # las cuatro categorías + configuración, logs y estado del daemon (sin programa ni PATH)
ai-voice-interconnector cleanup --all --dry-run       # lista sin borrar (exit 0, --json con status planned, el plan en planned y removed vacío)
ai-voice-interconnector cleanup --voices --yes        # omite confirmación ( -y alias)
```

**Qué esperar:** según el flag, borra selectivamente `data_dir()/voices` (preservando `FACTORY_VOICES`), `data_dir()/sessions`, `data_dir()/speech`, o la raíz de modelos. En la raíz de modelos **exclusiva** el borrado es de directorio entero (snapshots, locks y `xet` cuelgan de ella); si el usuario eligió una caché HF compartida con `HF_HUB_CACHE`/`HF_HOME`, solo se borran los repos de `MODEL_REVISIONS` (los seis de la tabla de [Modelos](#modelos-setup)) y sus locks, y **`xet` y el `.locks` completo se conservan y se anuncian** (`doctor` dice si la raíz es compartida con `models.shared_root`). `--all` es la unión de las cuatro categorías **sin programa ni PATH** — solo `self uninstall` borra el programa y el `PATH`. El borrado es quirúrgico: nunca toca modelos de otros proyectos en una caché compartida. `--dry-run` lista el plan sin borrar **y sin tomar el bloqueo**, y cierra con `✓ Simulación completada · no se ha borrado nada`; `--yes/-y` omite la confirmación interactiva (`¿Borrar lo indicado? [s/N]`), y **sin terminal es obligatorio**: sin él sale con `confirmation_required` (2) y no borra nada.

**Salida.** Abre con la cabecera `Limpieza · <categorías>` (con `--dry-run`, `· simulación`), el plan de borrado y la pregunta. Si el daemon estaba en marcha, la primera etapa es `Deteniendo el daemon…` (`Daemon detenido` al terminar), con un `⚠` debajo que avisa de que se detuvo; la etapa `Borrando los datos…` (`Datos borrados`) borra. Con una sola etapa de trabajo no deja su línea numerada. Cierra con `✓ Limpieza completada en <total> · N rutas borradas`, o con `✓ No había nada que limpiar.` sin pedir confirmación. Con el daemon en marcha:

```
Limpieza · voces

Se borrarán 3 rutas, 12,3 KB en total:
  voces: %LOCALAPPDATA%\ai-voice-interconnector\data\voices\muestra (4,1 KB)
  voces: %LOCALAPPDATA%\ai-voice-interconnector\data\voices\muestra-daemon (4,1 KB)
  voces: %LOCALAPPDATA%\ai-voice-interconnector\data\voices\muestra-limpia (4,1 KB)
  [1/2] ✓ Daemon detenido        0,5 s
        ⚠ El daemon estaba en marcha y se detuvo; vuelve a iniciarlo con `ai-voice-interconnector daemon start`.
  [2/2] ✓ Datos borrados         0,0 s
──────────────────────────────────────────────────
✓ Limpieza completada en 0,5 s · 3 rutas borradas
```

Sin daemon, la misma orden deja solo el plan y el cierre (`✓ Limpieza completada en 0,0 s · 1 ruta borrada`). Si contestas que no a la pregunta, tras el separador solo aparece `Cancelado; no se ha borrado nada.` (exit 0, `status` `cancelled`). La simulación de `--all`:

```
Limpieza · todo · simulación

Se borrarán 3 rutas, 6,7 GB en total:
  modelos: %LOCALAPPDATA%\ai-voice-interconnector\cache\models (6,7 GB)
  temporales: %LOCALAPPDATA%\ai-voice-interconnector\cache\tmp (0 B)
  datos de usuario: %LOCALAPPDATA%\ai-voice-interconnector\data (106,6 KB)
  bloqueo: %LOCALAPPDATA%\ai-voice-interconnector\.ai-voice-interconnector.lock
  bloqueo: %LOCALAPPDATA%\ai-voice-interconnector\.ai-voice-interconnector.gate
✓ Simulación completada · no se ha borrado nada
```

Con `--json` emite `status` `cleanup_complete` al borrar de verdad y `planned` con `--dry-run`, con el plan en `planned` y **`removed` vacío en la simulación**; ambos llevan `preserved`, `failed`, `kept`, `unreadable` y las claves comunes (la simulación no lleva etapas). Si alguna ruta no se pudo borrar, la etapa `Borrando los datos…` queda `✗` con un `⚠` por ruta, el `Error:` lo dice y el comando sale con 23 (`cleanup_incomplete`): borró lo que pudo, y lo no borrado va en `failed`. Todo es recuperable: `setup` re-descarga los modelos y
`voice clone` vuelve a clonar voces.

---

## Ciclo de vida de la instalación (`self`)

**Canal nativo (los tres SO), en un comando**: `ai-voice-interconnector self uninstall`
borra el estado, revierte la integración de `PATH` y borra el programa, **en ese orden**.

```bash
ai-voice-interconnector self uninstall --dry-run      # muestra el plan con tamaños; no borra nada
ai-voice-interconnector self uninstall               # pide confirmación [s/N]
ai-voice-interconnector self uninstall --yes         # no interactivo (obligatorio sin terminal)
ai-voice-interconnector self uninstall --keep-data   # conserva modelos, voces, sesiones y audios sintetizados
```

**Qué esperar:** el plan lista, con tamaños, lo que se va a borrar y lo que **no** se tocará
—la integración de `PATH` se *retira* (`PATH: se quitará la entrada <ruta> del PATH de tu usuario.`), no se borra el archivo, y una caché HF compartida se
conserva—, con cada ruta etiquetada por su categoría (`modelos: <ruta> (3,7 GB)`). Pregunta
`¿Desinstalar el programa y borrar lo indicado? [s/N]`. Las etapas son `Deteniendo el daemon…` (si estaba en marcha), `Borrando los datos…`, `Quitando del PATH…`, `Borrando el programa…` y `Borrando los bloqueos…`, cada una con su participio al terminar, y cierra con `✓ Desinstalación completada en <total>` (o `✓ No había nada que desinstalar.`). Con `--dry-run`, la cabecera lleva `· simulación`, no hay etapas y cierra con `✓ Simulación completada · no se ha borrado nada`. Esta es la desinstalación real con `--yes` (en Windows, desde el ejecutable instalado):

```
Desinstalación de ai-voice-interconnector

Se desinstalará ai-voice-interconnector, incluido el estado de usuario.
4 rutas a tocar y 0 rutas conservadas:
  modelos: %LOCALAPPDATA%\ai-voice-interconnector\cache\models (6,7 GB)
  datos de usuario: %LOCALAPPDATA%\ai-voice-interconnector\data (0 B)
  carpeta vacía: %LOCALAPPDATA%\ai-voice-interconnector\cache
  programa: %LOCALAPPDATA%\Programs\ai-voice-interconnector (257,0 MB)
  no se tocará: los datos que el sistema operativo guarda por su cuenta (permisos, reglas del firewall, preferencias de audio); cómo borrarlos: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/blob/v0.47.0/docs/CLI/commands/SELF.md#datos-del-sistema-operativo
  [1/4] ✓ Datos borrados          0,5 s
  [2/4] ✓ Quitado del PATH        0,0 s
  [3/4] ✓ Programa borrado        1,5 s
        ⚠ El directorio se borrará al terminar este proceso: %LOCALAPPDATA%\Programs\ai-voice-interconnector.
  [4/4] ✓ Bloqueos borrados       0,0 s
──────────────────────────────────────────────────
✓ Desinstalación completada en 2,0 s
```

El `⚠` bajo `Programa borrado` indica el borrado diferido (`removal_scheduled`). Las duraciones son orientativas. Sin terminal, `--yes` es obligatorio: sin él sale con `confirmation_required`
(exit 2) y no borra nada. Cancelar la confirmación no es un error: tras el separador solo aparece `Cancelado; no se ha borrado nada.`, `status` `cancelled` y
exit 0. Con `--json` emite `status`, `reason`, `removed`, `planned`, `preserved`, `failed`, `path_reverted` y las claves comunes; con `--dry-run` el `status` es `planned`, `planned` lleva el plan y **`removed` va vacío** (sin etapas). Si quedan restos, sale con 22 (`program_dir_kept`, el directorio de programa no se pudo borrar ni programar) o con 24 (`uninstall_incomplete`, otras rutas en `failed`): el resto de la operación se completa.

**Sin `--keep-data` se borra la raíz de datos entera**, no el plan de `cleanup --all`, y la
diferencia es deliberada: `cleanup --all` protege las voces de fábrica porque van embebidas
en el binario y el programa sigue instalado, pero **al desinstalar desaparece el programa**, y
dejarlas sería residuo dentro de una raíz de propiedad exclusiva. Con `--keep-data` sí se
aplica el plan de `cleanup --all` filtrado (modelos, voces, sesiones y audios sintetizados fuera; dentro
configuración, logs y estado del daemon), y el programa se borra igual.

- **Linux/macOS**: retira el enlace `~/.local/bin/ai-voice-interconnector` (solo si apunta al
  directorio de programa) y los bloques delimitados de los perfiles, y borra
  `~/.local/opt/ai-voice-interconnector/`.
- **Windows**: borra `%LOCALAPPDATA%\Programs\ai-voice-interconnector` y quita su entrada del
  `PATH` de usuario (`HKCU\Environment`) conservando el **tipo** del valor y las entradas
  `%VAR%`, y difundiendo `WM_SETTINGCHANGE`. Si el ejecutable en uso está dentro del
  directorio, un proceso auxiliar lo borra al terminar el comando y el `status` es
  `removal_scheduled` (que es éxito). Si el borrado no se puede programar, el resto se completa y
  el comando termina con `reason` `program_dir_kept` y código 22: ocurre, por ejemplo, si el
  equipo no tiene Windows PowerShell o una directiva lo bloquea, y el mensaje nombra el
  directorio que hay que borrar a mano.
- **Idempotente**: repetirla en un sistema ya limpio termina con éxito y `status`
  `not_installed`.
- **Con Homebrew Cask** la vía idiomática es `brew uninstall --cask --zap
  ai-voice-interconnector`, y el comando responde `externally_managed` (12) con esa
  instrucción.

### Instalar y reparar: `self install`

```bash
ai-voice-interconnector self install                  # instala el bundle del que forma parte el ejecutable
ai-voice-interconnector self install --no-setup       # no provisiona modelos
ai-voice-interconnector self install --no-modify-path # no toca perfiles ni registro
ai-voice-interconnector self install --force          # resuelve un conflicto en la ruta del enlace
```

Ejecutado **desde dentro** del directorio de programa, `self install` **repara** en vez de
instalar: reaplica la integración de `PATH`, los permisos, la limpieza de cuarentena y el
recibo sin copiar archivos. Abre con la cabecera `Instalación de ai-voice-interconnector <versión>` (o `Reparación de …`, con ` · sin modificar el PATH` si se pasó `--no-modify-path`), muestra el plan (`Programa`, `Comando`, `PATH` y `Modelos`) y pregunta `¿Instalar el programa?` (o
`¿Reparar la instalación?`). Las etapas son `Copiando el programa…` (o `Reemplazando el programa…` si ya había una instalación), `Añadiendo al PATH…` (si se modifica), `Registrando la instalación…` y una fila por modelo que falte, con el nombre del modelo; en reparación no hay etapa de copia. El cierre es la última línea: `✓ ai-voice-interconnector <versión> instalado en <total>` (o `reparado en`), sin nada después. Una instalación nueva con `--no-modify-path`, con los modelos ya presentes:

```
Instalación de ai-voice-interconnector 0.47.0 · sin modificar el PATH

Se instalará ai-voice-interconnector 0.47.0 (x86_64-pc-windows-msvc)
  Programa:  %LOCALAPPDATA%\Programs\ai-voice-interconnector
  Comando:   %LOCALAPPDATA%\Programs\ai-voice-interconnector\ai-voice-interconnector.exe
  PATH:      no se modifica (--no-modify-path); invoca el comando por su ruta completa.
  Modelos:   ya están provisionados en %LOCALAPPDATA%\ai-voice-interconnector\cache\models
  [1/2] ✓ Programa copiado             0,1 s · %LOCALAPPDATA%\Programs\ai-voice-interconnector
  [2/2] ✓ Instalación registrada       0,0 s
──────────────────────────────────────────────────
✓ ai-voice-interconnector 0.47.0 instalado en 0,1 s
```

Y una reparación, que no copia archivos:

```
Reparación de ai-voice-interconnector 0.47.0 · sin modificar el PATH

Se reparará ai-voice-interconnector 0.47.0 (x86_64-pc-windows-msvc)
  Programa:  %LOCALAPPDATA%\Programs\ai-voice-interconnector   (reparación: no se copian archivos)
  Comando:   %LOCALAPPDATA%\Programs\ai-voice-interconnector\ai-voice-interconnector.exe
  PATH:      no se modifica (--no-modify-path); invoca el comando por su ruta completa.
  Modelos:   ya están provisionados en %LOCALAPPDATA%\ai-voice-interconnector\cache\models
✓ ai-voice-interconnector 0.47.0 reparado en 0,0 s
```

Con `--json`, `context` lleva `mode`, `modify_path` y `version`. Si el usuario cancela, tras el separador solo aparece `Cancelado.`. Las duraciones son orientativas. Un ejecutable **sin bundle alrededor** (por ejemplo
`target\debug`) responde `bundle_invalid` (15) indicando `cargo xtask install`: no es una
instalación rota, es que no hay nada alrededor que instalar.

Si la provisión de modelos falla al final, el programa **queda instalado**, el `status` es
`installed`, el `reason` es `setup_failed`, el código de salida es **11** y el motivo del
fallo viaja anidado en `models_cause`: `model_unavailable` si Hugging Face rechaza el
modelo fijado, `checksum_mismatch` si el hash no coincide, `io_error` si falló el disco
local, `network_error` si falló el transporte o el servidor, o `download_failed` si la
causa no encaja en ninguna. Es un **éxito parcial**: con `network_error` basta reintentar
con `setup`; con `model_unavailable` o `checksum_mismatch` reintentar no lo resuelve y
hace falta una versión que vuelva a fijar el modelo o revisar la caché. En el desenlace parcial la fila del último modelo queda `✗ <modelo>`, siguen el separador y el `Error:` con su línea `Solución:` (repetir la descarga con `ai-voice-interconnector setup`), y el comando sale con 11.

---

## Actualizar de versión

`self update` actualiza la instalación registrada a la última estable o a una concreta, con verificación de integridad y traspaso al binario nuevo. Los modelos y las voces en el directorio de datos de usuario no se ven afectados por el reemplazo del programa.

```bash
ai-voice-interconnector self update --check              # informa anterior → nueva sin modificar nada
ai-voice-interconnector self update                      # actualiza a la última estable
ai-voice-interconnector self update --version X.Y.Z       # fija la versión objetivo
ai-voice-interconnector self update --force               # reinstala la misma versión o degrada a una anterior
ai-voice-interconnector self update --no-setup --yes      # sin provisión y sin confirmación
```

**Qué esperar:** resolución de la versión objetivo (sin API, con respaldo), comparación semántica (iguales → `already_up_to_date` sin descargar, éxito con 0), resumen y confirmación, descarga con SHA-256 y arranque verificado en staging, parada del daemon con el binario actual, traspaso al binario nuevo con las preferencias del recibo y cierre `✓ Actualizado de <anterior> a <nueva> en <total>` por stderr. Abre con la cabecera `Actualización desde la versión <anterior>`; las etapas son `Descargando el programa…`, `Verificando la descarga…`, `Deteniendo el daemon…` y `Reemplazando el programa…`, y las descargas del `setup` hijo van anidadas dentro de `Reemplazando el programa…`, sin cabecera ni cierre propios. **`--check` no escribe cabecera ni etapas**: imprime por stdout `Versión instalada: A` y `Versión disponible: B`, y con `--json` emite `{current, latest, update_available, channel, reason}` sin `status`:

```
Versión instalada: 0.47.0
Versión disponible: 0.47.0
```

Con la versión ya al día, `self update` no descarga nada y termina con éxito:

```
Actualización desde la versión 0.47.0

✓ Ya tienes la última versión (0.47.0)
```

La actualización con reemplazo real (descarga, verificación, traspaso al binario nuevo) cierra con `✓ Actualizado de A a B en <total>`; no se muestra una muestra porque depende de que haya una versión nueva publicada. Sin reinicio automático del daemon: si estaba activo, un aviso indica cómo relanzarlo. Sin instalación → `not_installed` (3) con el one-liner; en canal `homebrew` → `externally_managed` (12) con el comando correcto. Un recibo de instalación ilegible hace fallar el comando (`self_update_failed`) con un mensaje que nombra el fichero. Si la provisión del binario nuevo falla, el programa **queda actualizado** con `reason` `setup_failed` y salida **11**: es un éxito parcial, y el consejo depende de la causa en `models_cause` (con `network_error` basta reintentar con `setup`; con `model_unavailable` o `checksum_mismatch` no). Una versión pedida que no existe en GitHub (404) sale con `release_unavailable` (1), y un fallo del disco local durante la descarga con `io_error` (1).

- **macOS (Homebrew)**: `brew upgrade --cask ai-voice-interconnector`.

Los modelos descargados (en la caché de la aplicación, `~/.cache/ai-voice-interconnector/models` en Linux) se reutilizan tal cual.
Cada versión del binario fija las revisiones exactas de los modelos que usa
(`MODEL_REVISIONS`): si tu caché contiene otra revisión, `setup` la detecta como
no provisionada y descarga la requerida (los archivos que no cambian entre revisiones no se duplican: `snapshots/` los enlaza al mismo blob, con symlinks en Unix y enlaces duros en Windows, salvo en FAT32/exFAT, donde se copian). Tras el reemplazo, el `setup` de la versión nueva poda las revisiones propias obsoletas.

---

## Modo daemon

El daemon mantiene el modelo cargado en memoria, evitando el tiempo de carga en
cada invocación (~15–30 s de overhead). Es el modo recomendado cuando vas a
sintetizar varias veces seguidas.

### Gestión del daemon

```bash
# Iniciar daemon (background; puerto 8765 en loopback por defecto, desviable por instancia con `AVI_DAEMON_PORT`, `0` = efímero)
ai-voice-interconnector daemon start

# Ver estado
ai-voice-interconnector daemon status
ai-voice-interconnector daemon status --json

# Reiniciar
ai-voice-interconnector daemon restart

# Detener
ai-voice-interconnector daemon stop

# Auto-reinicio configurable en caso de crash (supervisado)
ai-voice-interconnector daemon start --auto-restart --max-retries 3
ai-voice-interconnector daemon serve --auto-restart --max-retries 3
```

**Qué esperar:** `daemon start` verifica que los modelos estén provisionados, lanza el servidor en segundo plano
y espera hasta `30s` el resultado de su arranque: listo (el daemon publica su dirección real, que se confirma por `/health`), un fallo con su causa (puerto ocupado, voz inexistente) o la muerte del proceso. Si arranca, escribe el PID file `data_dir()/daemon.pid` (con `resident_pid` y la dirección real) y lo cuenta en dos etapas bajo la cabecera `Daemon · <dirección>`: `Iniciando el daemon…` (`Daemon iniciado`; dura lo que dura el arranque real) y `Calentando el motor…` (`Motor listo`; empieza después, con hasta 30 s de espera):

```
Daemon · 127.0.0.1:8765

  [1/2] ✓ Daemon iniciado       3,4 s
  [2/2] ✓ Motor listo           4,2 s
──────────────────────────────────────────────────
✓ Daemon listo en 7,6 s · pid 7320
```

Si el plazo del calentamiento vence o el calentamiento falla, el daemon sigue en marcha: la etapa queda `○ Calentando el motor… · <motivo>` con un `⚠` debajo (igual con y sin `--json`) y el cierre es `✓ Daemon en marcha en <total> · pid N`; `daemon status` dice cuándo está listo. Si había un daemon residual degradado (algo que no responde, algo que responde sin registro, un residente sin daemon o un `daemon.pid` ilegible), antes aparece la etapa `Deteniendo el daemon…` con su `⚠` y el motivo concreto. Con un daemon sano, `daemon start` no toca nada, no tiene etapas y `--json` devuelve `already_running`:

```
Daemon · 127.0.0.1:8765

✓ El daemon ya estaba en marcha · pid 7320
```

Las duraciones son orientativas. Con `--json`, stderr lleva lo mismo y stdout el envelope, con `context` (`addr`, `warm_voice`, `auto_restart`). Si falla, sale con un código que nombra la causa y no deja proceso ni PID file. Luego `daemon status` escribe por stdout una línea como `Daemon: en marcha (pid 1234, puerto 8765, motor listo).`, ``Daemon: detenido, con restos que retirará `daemon start`: <motivo>.`` o `Daemon: detenido.`; en `--json`, estado `running`/`stopped` + `warm` (`warming`/`warm`/`warm_failed`).

Supervisor: con `--auto-restart`, el daemon reintenta hasta `max_retries` (default `3`) tras un crash con backoff `500ms*2^(retries-1)` (0,5 s, 1 s, 2 s…) capado a `4s` y protección por watchdog de supervisión contra bucles de reinicio rápidos; un apagado graceful vía `daemon stop` (`POST /shutdown` + `shutdown_notify`) no reintenta. Tampoco se reintentan los fallos previos a que el daemon esté listo (puerto ocupado, voz inexistente): son de configuración y salen al instante con su código. Sin `--auto-restart`, el daemon es `fail-stop`.

Puerto ocupado: si otro proceso usa o reserva el puerto del daemon, `daemon start`, `daemon restart` y `daemon serve` salen al instante con exit 6 (`port_in_use`) y un mensaje que nombra el puerto. Libera el puerto o arranca el daemon en otro con `AVI_DAEMON_PORT=<puerto>` (`0` = puerto efímero).

Trazas y logs: `RUST_LOG` (sintaxis de `tracing`) fija el nivel de traza de la CLI y de `daemon serve` y manda sobre los valores por defecto; sin ella, la CLI muestra `warn` y superiores (trazas `info`, como la descarga de `setup`, se piden con `RUST_LOG=info`) y el daemon registra `info` de los crates propios. Cada `daemon start`/`restart` escribe `data/logs/daemon_<pid>_<ms>.log` (con el PID del daemon hijo) y, si el arranque falla, el error termina con `Log del daemon: <ruta>`. El motor de síntesis escribe en `data/logs/qwen3-tts_<pid>_<ms>.log`, y la salida de `voice clone` no se vuelca en la terminal. Se conservan los 10 logs más recientes de cada familia, y un log cuyo PID corresponde a un proceso vivo se conserva siempre.

Warmup: tras enlazar la dirección resuelta (default `127.0.0.1:8765`), el daemon precalienta la voz elegida por `--warm-voice` (default `default`) vía `spawn_blocking(warm_voice_engine)` — best-effort, no aborta el arranque si falla (degrada a `warm_failed` pero sigue sirviendo; la primera petición paga el cold-start). Una `--warm-voice` inexistente sí aborta el arranque con exit 3 (`voice_not_found`), antes de enlazar el puerto y de cargar los modelos. El residente TTS es de una sola voz y se reutiliza solo con una voz del mismo contenido: clonar por daemon recalienta la voz nueva (warm-on-clone), evicciónando la anterior, y re-clonar una voz con el mismo nombre la recarga.

`daemon stop` cierra con `✓ Daemon detenido en <total>` —o `✓ No había ningún daemon en marcha.` (`not_running`, sin etapas) si no había ninguno, porque decir que se detuvo algo que no corría sería mentir— (parada unificada de daemon y residente con verificación y borrado de `daemon.pid` y `daemon.ready`; si el residente registrado sigue vivo, la parada no se da por completa: la etapa queda `✗`, siguen el separador y el `Error:`, y sale por veredicto con `still_running` y exit 5, sin borrar la pista). Si hay una **sesión en vivo activa**, la parada es ordenada: la sesión se vacía y se finaliza antes de que el daemon se apague, con un tope de 30 s sin progreso tras el cual el daemon se apaga conservando lo guardado y la sesión queda recuperable al próximo arranque:

```
Daemon · 127.0.0.1:8765

✓ Daemon detenido en 0,5 s
```

### Interfaz gráfica (`app`)

```bash
ai-voice-interconnector app
```

`app` arranca el daemon si hace falta (o lo reutiliza si ya responde) y abre la interfaz en el navegador predeterminado, en `http://<dirección del daemon>/app/`. Requiere **Chrome o Edge 159 o superior** ya instalado: ese requisito es solo de la interfaz gráfica; la CLI no necesita ningún navegador. Si no se puede abrir el navegador, el comando sale con `browser_unavailable` (exit 1) y nombra la dirección para abrirla a mano; el daemon queda en marcha. Cerrar la pestaña no detiene el daemon.

En la interfaz preparas la voz y el idioma, hablas frente a la cámara escuchando la voz original o artificial mientras la sesión se guarda localmente, y al detenerla revisas la sesión completa, las tomas y los fragmentos para guardarlos como MP4 (original, en vivo, español artificial e inglés artificial) en la carpeta Vídeos del usuario, bajo `AI Voice-InterConnector/<id de sesión>/` (desviable con `AVI_VIDEOS_DIR`). Esos vídeos son tuyos: ni `cleanup` ni `self uninstall` los borran. Mientras una sesión está en vivo o se genera una versión, los motores están reservados y las demás operaciones que los usan se rechazan con `engines_reserved` (exit 6): espera a que termine la operación en curso. El material temporal de las sesiones se borra con `cleanup --sessions` (incluido en `--all`).

`daemon restart` comprueba antes que el modelo está provisionado, hace la misma parada unificada seguida del mismo lanzamiento que `daemon start`, con los mismos códigos de fallo, y cierra con el pid nuevo. Sin daemon en marcha, la parada queda omitida:

```
Daemon · 127.0.0.1:8765

Parada → Arranque

Parada
  [1/3] ○ Deteniendo el daemon…        · no había ningún daemon en marcha

Arranque
  [2/3] ✓ Daemon iniciado        3,4 s
  [3/3] ✓ Motor listo            4,8 s
──────────────────────────────────────────────────
✓ Daemon reiniciado en 8,1 s · pid 5236
  Parada 0,0 s · Arranque 8,1 s
```

### Uso con daemon

`speech say` despacha según tres ramas:

- **Sin flags**: sondea el daemon con un health check corto y lo usa si responde;
  si no, cae al modo directo sin error.
- **`--daemon`**: asume el daemon disponible y le envía la síntesis sin sondeo
  previo; si el daemon no responde, sale con 5 (`daemon_unreachable`), sin
  fallback silencioso (ver
  [el despacho al daemon](docs/CLI/CONTRACT.md#5-el-despacho-al-daemon)).
- **`--no-daemon`**: modo directo, sin ningún sondeo.

```bash
# El daemon se usa automáticamente si está disponible
ai-voice-interconnector speech say --text "Hola" --voice mi_voz

# Forzar modo daemon (falla si el daemon no responde)
ai-voice-interconnector speech say --text "Hola" --voice mi_voz --daemon

# Forzar modo directo (sin daemon)
ai-voice-interconnector speech say --text "Hola" --voice mi_voz --no-daemon
```

**Qué esperar** con el daemon activo: `speech say` omite la carga del modelo y
la síntesis empieza de inmediato. Mientras sintetiza, el daemon mantiene viva la
conexión con latidos NDJSON (ver [docs/CLI/CONTRACT.md](docs/CLI/CONTRACT.md#transporte-streaming-ndjson-y-presupuesto-de-inactividad));
el cliente muestra cada etapa con su tiempo (traduciendo, sintetizando) y, mientras la síntesis espera, lo dice en el detalle de la misma fila `Sintetizando…`, sin cerrarla como hecha: `· esperando turno`, `· calentando el motor` o `· cargando la voz` (cuando el motor arranca la voz, por ejemplo al cambiar de voz); y, en cuanto suena la primera muestra, la fila `Reproduciendo…`: el daemon envía el audio en eventos `audio` del mismo flujo, que el cliente reproduce según llegan. La salida es la del modo directo, con la ruta `daemon` en la cabecera, sin ruta de archivo y por stderr:

```
Lectura en voz alta es · voz default · daemon

  [1/2] ✓ Audio sintetizado  4,0 s · primer audio 1,1 s
  [2/2] ✓ Audio reproducido  4,8 s · en paralelo con la síntesis
──────────────────────────────────────────────────
✓ Reproducción completada en 6,1 s · latencia 1,1 s
```

Con `--json`, se emiten las dos cosas: stderr lleva las mismas líneas de arriba y stdout el envelope
`{"status":"reproduced","voice":…,"first_audio_ms":…,"latency_ms":…,"stalls":…}` con las claves comunes. Las duraciones son orientativas. Si el daemon responde con otra versión de protocolo, la CLI sale con `daemon_version_mismatch` (exit 5) y la solución `daemon restart`.

---

## Clonación de voz: recorrido completo

De principio a fin, desde grabar tu voz hasta escucharla sintetizada. Antes de clonar una voz, lee el [aviso de uso ético y responsable](README.md#uso-ético-y-responsable):

```bash
# 1. Graba un audio en español (WAV, FLAC, MP3, Ogg Vorbis o M4A, sin ruido de fondo):
#    habla.wav   - al menos 5 s de habla limpia y continua (se recomiendan 10 s o más; máximo 30 s)

# 2. Clona la voz
ai-voice-interconnector voice clone --name mi_voz --speech-reference habla.wav
# → ✓ Voz mi_voz clonada en 1,5 s   (tras las etapas Lectura, Clonación y Guardado)

# 2b. Con --json, el único artefacto que se guarda
ai-voice-interconnector voice clone --name mi_voz --speech-reference habla.wav --json
# → {"name":"mi_voz","speech":"…/voices/mi_voz/reference.qvoice","precomputed":false,"removed_speech":[],"status":"cloned", …claves comunes}

# 3. Verifica que aparece
ai-voice-interconnector voice list
# → Voces: default (de fábrica), mi_voz

# 4. Escúchala
ai-voice-interconnector speech say --text "Hola, esto es una prueba" --voice mi_voz
# → etapas de síntesis + reproducción por los altavoces

# 5. O genera un archivo
ai-voice-interconnector speech synthesize --text "Hola, esto es una prueba" --label prueba --voice mi_voz
# → resultado: <ruta del WAV persistido>; cierre por stderr: ✓ Síntesis completada en 5,2 s · 2,8 s de audio
```

Lo que queda en disco es **un único artefacto por voz**, `voices/<nombre>/reference.qvoice`:
se genera a partir de la referencia de habla y no se guarda ninguna copia del
audio de referencia. `voice clone` cierra con `✓ Voz <nombre> clonada en <total>` por stderr, o con
`--json` emite el envelope de arriba por stdout (con la misma salida por stderr), cuyo `speech` es esa ruta y cuyo `precomputed` es `false` en la
vía directa (el motor es efímero por proceso): solo la vía del daemon lo deja en `true`.

La voz queda guardada de forma permanente: en futuras sesiones basta con
`--voice mi_voz`, sin volver a clonar nada.

---

## Experiencia unificada entre sistemas operativos

Todos los casos de uso de esta guía se ejecutan **con los mismos comandos, la
misma salida y los mismos códigos de retorno** en Windows, Linux y macOS, tanto
desde el binario como desde el código fuente. En concreto:

- **Sintaxis idéntica**: no hay flags ni subcomandos exclusivos de una plataforma.
- **Contrato de salida estable**: los resultados van a stdout y el contexto, las
  etapas, el cierre, los avisos y los errores a stderr, siempre en UTF-8. Esto hace a `ai-voice-interconnector` consumible por
  scripts de forma idéntica en los tres SO.
- **Códigos de salida (contrato público congelado)**: un orquestador distingue la
  causa del fallo sin parsear texto en español. Los valores son estables entre SO
  y versiones, y la tabla completa con su significado está en
  [Códigos de salida](docs/CLI/README.md#códigos-de-salida). Para orientarse: `2` es
  una entrada inválida (`--text` vacío, nombre de voz ilegal, uso incorrecto); `3`,
  una voz o un audio que no existe (`--voice inexistente`); `4`, un modelo sin
  provisionar (`speech say` o `daemon start` antes de `setup`); `5`, un daemon
  inalcanzable (`speech say --daemon` sin daemon); `6`, un conflicto de estado
  (`voice clone` sobre una voz existente sin `--force`); `20`, un fallo de red en
  `setup` o `self update`; y `130`, una interrupción por Ctrl+C o por una señal de
  terminación (`SIGTERM` o `SIGHUP` en Unix), que el CLI normaliza a 130. Los códigos del `11`
  al `24` pertenecen al ciclo de vida, y el `11` hay que leerlo con cuidado: **no es un
  error**, es un éxito parcial con el programa ya instalado y la provisión de modelos
  reintentable con `setup` salvo que su causa sea `model_unavailable` o `checksum_mismatch`.
- **La voz `default` y el modelo** son los mismos en todas las plataformas: el
  audio generado para un mismo texto y voz es equivalente en cualquier SO.
- **El motor de audio** es nativo por SO (`cpal`: WASAPI/CoreAudio/ALSA); no
  requiere configuración ni selección de backend por el usuario.

Las diferencias por plataforma no cambian los comandos ni los códigos de
salida, pero algunas se ven en la salida, en el rendimiento o en lo que el
sistema debe aportar:

| Aspecto | Windows | Linux | macOS |
|---------|---------|-------|-------|
| Reproducción de audio | cpal (WASAPI) | cpal (ALSA) | cpal (CoreAudio) |
| Enumeración de dispositivos (`devices`) | cpal; el nombre es el descriptivo del sistema (`FriendlyName`) | cpal; sigue el criterio de `aplay -L` y puede listar más entradas | cpal; no abre el micrófono para enumerar |
| Paralelismo de la traducción (CTranslate2) | OpenMP (`vcomp140.dll`, incluida en el archivo) | OpenMP (enlazado en el binario) | Sin OpenMP: sin paralelismo dentro de cada operación, más lenta con el mismo resultado |
| Señales que paran `daemon serve` | Ctrl+C | Ctrl+C, `SIGTERM` y `SIGHUP` | Ctrl+C, `SIGTERM` y `SIGHUP` |
| Identidad de proceso del daemon | API del sistema | `/proc/<pid>/stat` | `proc_pidinfo` |
| Librerías que hay que instalar | Ninguna | Ninguna (glibc ≥ 2.28; sin ALSA solo falla el audio) | Ninguna (macOS 26 o posterior) |
Las rutas por SO de las voces de usuario y de la caché del modelo están en
[Ubicaciones en disco por SO](docs/BUILD.md#ubicaciones-en-disco-por-so) (con el efecto
de `HF_HUB_CACHE` y `HF_HOME`), y la del directorio del programa, en la
[tabla de rutas del ciclo de vida](docs/specs/LIFECYCLE.md).

---

## Formato de audio

- **Generación**: 24000 Hz, Mono
- **Exportación WAV**: 16-bit PCM, 24000 Hz, Mono

## Variables de entorno (`AVI_*`)

Estas variables ajustan el comportamiento de la CLI. Todas son opcionales.

| Variable | Efecto |
|---|---|
| `AVI_NO_PROGRESS` | Silencia las **etapas** por stderr: la línea activa, las líneas terminadas y los latidos. Cualquier valor no vacío la activa; el valor vacío no hace nada. **Solo afecta a las etapas**: la línea de contexto, los resultados, el cierre, el envelope `--json` y los códigos de salida no cambian. Útil en un pipeline o en un log donde el progreso estorba. |
| `NO_COLOR` | Con cualquier valor no vacío, desactiva el color de la salida. Sin ella, el color (verde, rojo, amarillo, atenuado) solo se emite cuando el flujo es una terminal que lo admite; redirigida a un archivo o a una tubería, la salida nunca lleva color. |
| `AVI_PUSH_TO_TALK_MAX_SECS` | Techo de seguridad de la grabación push-to-talk, en segundos (default 300). Al alcanzarlo, la grabación se detiene y se devuelve lo grabado con exit 0. |
| `AVI_DAEMON_PORT` | Puerto en el que escucha el daemon. `0` elige un puerto efímero. |
| `AVI_DATA_DIR` | Directorio de datos de la instancia, para aislar varios equipos en la misma máquina. Una variable de ruta, dirección o URL con bytes no UTF-8 sale con `usage_error` (2) y su nombre; no se ignora en silencio. |
| `AVI_VIDEOS_DIR` | Carpeta donde la interfaz gráfica guarda los videos exportados. Por defecto es `AI Voice-InterConnector` dentro de la carpeta Videos del usuario. |
| `AVI_INSTALL_DIR` | Directorio de programa: dónde se instala el ejecutable con sus recursos. La instalación registra el valor efectivo en el recibo, así que la actualización y la desinstalación operan sobre la misma ubicación aunque la variable ya no esté definida. |
| `AVI_BIN_DIR` | Directorio del enlace que pone el comando en el PATH (solo Unix). Se registra en el recibo igual que `AVI_INSTALL_DIR`. |
| `AVI_CACHE_DIR` | Contenedor de caché: los modelos van a `$AVI_CACHE_DIR/models` y los temporales a `$AVI_CACHE_DIR/tmp`. |
| `AVI_DOWNLOAD_BASE_URL` | Base de descarga de releases que usan `self install` y `self update`, para espejos y redes aisladas. |
| `RUST_LOG` | Filtro de trazas (`info`, `debug`, …). Sin ella, la CLI muestra `warn` y superiores. |

## Solución de problemas

### "El nombre de voz '…' no es válido" (exit 2)

Los nombres de voz y las etiquetas solo admiten letras ASCII, dígitos, `.`, `_` y
`-`, y no pueden estar vacíos ni ser `.` o `..`. Una voz ilegal sale con
`invalid_voice_name` y una etiqueta ilegal con `invalid_identifier`, sin tocar
ningún archivo. Usa un nombre como `mi_voz` o `saludo-1`.

### `speech synthesize` sale con exit 6 `label_exists`

La etiqueta ya está guardada para esa voz. Para sobrescribirla, añade `--force`;
para conservarla y que la orden sea idempotente —el caso de la pre-síntesis de
avisos—, añade `--skip-existing`, que sale con exit 0 y `status` `skipped`.

### "Falta el modelo de …" (exit 4)

Todos los errores salen como `Error: <qué pasó>.` y, cuando hay remedio, una línea
`Solución: <qué hacer>.` con la orden concreta; para un modelo ausente la solución es
`ai-voice-interconnector setup`. `speech say`, `speech synthesize`, `daemon` y
`translate` exigen los modelos pinneados provisionados, y nunca los descargan por
sí mismos. Provisiónalos con:

```bash
ai-voice-interconnector setup
```

### "GLIBC_2.28 not found" (o similar) al ejecutar el binario en Linux

El binario Linux requiere **glibc ≥ 2.28** (Debian 10+, Ubuntu 20.04+, RHEL,
Rocky y Alma 8+, Fedora 29+ o equivalente): se compila contra glibc 2.28 y
`crt-static` no enlaza glibc estáticamente. En una distro más antigua (p. ej.
CentOS 7, Debian 9) el binario no arranca — el bootstrap comprueba que el binario arranca
antes de delegar y aborta con `binary_incompatible` (lo instalado queda intacto).
Actualiza la distro. Compilar el programa en la actual no lo resuelve: el motor
de voz se distribuye ya compilado y exige la misma glibc.

Sin ALSA el binario arranca igual: solo `devices` y las órdenes que reproducen
o capturan audio fallan, con un error que nombra la librería de ALSA ausente,
el código `audio_backend_unavailable` y exit 3 (un recurso ausente del
sistema, no un fallo del programa).
Si necesitas audio en ese sistema, instala el paquete de runtime de ALSA con el
gestor de paquetes de la distribución.

### El binario no arranca en macOS (`binary_incompatible`)

El binario de macOS exige **macOS 26 (Tahoe)** o posterior: en una versión
anterior el sistema rechaza cargarlo, y el bootstrap aborta con
`binary_incompatible` nombrando la versión mínima (lo instalado queda intacto).
Actualiza macOS: macOS 26 corre en todos los Mac con Apple Silicon.

### "La voz 'x' no existe." (exit 3)

Verifica que la voz existe:

```bash
ai-voice-interconnector voice list
```

### "Los motores están ocupados" (`engines_reserved`, exit 6)

Una sesión en vivo de la interfaz o una generación de vídeos tiene los motores reservados en exclusiva. Mientras dura, la CLI rechaza con `engines_reserved` las operaciones que usan los motores (síntesis, traducción, doblaje, clonación) y la interfaz rechaza iniciar otra sesión o una nueva generación. Espera a que la operación en curso termine —en la interfaz, la cola de versiones se sigue viendo— y reintenta; las operaciones de solo lectura, como `daemon status` o `voice list`, siguen disponibles.

### `app` no pudo abrir el navegador (`browser_unavailable`, exit 1)

El daemon arrancó y sirve la interfaz, pero no se pudo lanzar el navegador predeterminado. El error nombra la dirección (`http://127.0.0.1:8765/app/`): ábrela a mano en Chrome o Edge 159 o superior. Sin la feature `app`, el comando sale con `app_unsupported` (exit 1): ese binario no lleva la interfaz incrustada.

### "La voz 'x' ya existe"

`voice clone` no sobrescribe voces por accidente. Si quieres reemplazarla:

```bash
ai-voice-interconnector voice clone --name mi_voz --speech-reference habla.wav --force
```

Si la voz tiene audios sintetizados guardados, `--force` los borra con ella y pide
confirmación; en un script, añade `--yes`.

### "El modelo Base de clonado TTS no está provisionado"

`voice clone` requiere el modelo Base, que `setup` provisiona siempre. Sin
él (instalación incompleta), el comando falla con `model_missing` antes de tocar el store:

```bash
ai-voice-interconnector setup
ai-voice-interconnector voice clone --name mi_voz --speech-reference condicion.wav --force
```

### "La voz 'x' no se puede eliminar." (exit 2)

La voz de fábrica (`default`) no puede eliminarse con
`voice remove`: el comando sale con exit 2 y el código `cannot_remove_default`.
Tampoco puede clonarse encima: `voice clone --name default` sale con exit 2 y el
código `cannot_clone_default`, porque su contenido es el de fábrica y AVI lo
restituye en cada uso. Para usar otro sonido, clona tu voz con otro nombre.

### Sin audio de salida

1. Verifica que `ai-voice-interconnector devices` detecta tu dispositivo y
   marca una salida con «predeterminada»
2. Comprueba que el volumen del sistema no está en mute
3. Verifica que el dispositivo de audio predeterminado es correcto
4. Sin salida predeterminada (p. ej. sesiones remotas o headless), la CLI
   termina con el código `no_output_device` y exit 3; si la reproducción falla
   por otra causa, termina con `playback_failed` y el mensaje del sistema de
   audio indica la causa

En un host sin audio puedes seguir usando la síntesis a archivo
(`ai-voice-interconnector speech synthesize --text T --label L`); ni `setup` ni
`doctor` dependen del audio.

### El sistema bloquea el primer arranque (binarios sin firmar)

Es esperable en el primer arranque de un binario descargado por navegador: los pasos para continuar están en [Primer arranque en el README](README.md#primer-arranque-smartscreen--gatekeeper), y el porqué, en [SECURITY.md](SECURITY.md#artefactos-sin-firmar).
