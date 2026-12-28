# `setup`

Provisiona el runtime: descarga los modelos pinneados desde HuggingFace Hub, incluidos los modelos de traducción, que ya vienen convertidos. Es **idempotente**: una segunda ejecución con todo presente no descarga nada.

**Implementación:** el motor es el módulo `setup` de `avi-lifecycle` (`crates/avi-lifecycle/src/setup.rs`), que aplica la semántica de provisión —selección de modelos, idempotencia por presencia del snapshot, re-descarga de `--force-update` sobre la selección y validación de cada modelo por presencia de sus ficheros—. En `src/main.rs` quedan solo `handle_setup` y el envelope `--json`, porque el parseo de la CLI y el emisor no viven en ese crate.

---

## Definición CLI (parser)

```
ai-voice-interconnector setup [--force-update] [--yes|-y] [--json]
```

| Flag | Default | Descripción |
|---|---|---|
| `--force-update` | `false` | Vuelve a descargar toda la **selección** sobre la copia existente, con el bloqueo exclusivo y el daemon detenido. Es una operación destructiva: su confirmación única lo advierte |
| `--yes`, `-y` | `false` | Omite la confirmación única (la destructiva de `--force-update` o la de tamaño) |
| `--json` | `false` | Global; emite el payload en stdout |

El conjunto provisionado es fijo: `parakeet-tdt-v3` y el modelo Base de clonado `qwen3-tts-0.6b-base` se provisionan siempre, con es+en offline completo desde el primer uso, así que la provisión es determinista para la instalación por defecto.

---

## Flujo de provisión

1. **Inicializar el registro de voces** (`VoiceStore::ensure_initialized`), que crea el directorio del registro con el directorio de la voz de fábrica (`default`) y escribe el `reference.qvoice` embebido si falta o si el instalado difiere de él, en cuyo caso borra antes los audios sintetizados de `default` (ver [el modelo de voces](../../DESIGN.md#modelo-de-voces)).
2. **Calcular lo pendiente** para el resumen previo: repos sin snapshot. Ese cálculo solo alimenta el resumen y la confirmación; no decide qué se ejecuta. Con `--force-update`, la selección completa es lo que se vuelve a descargar.
3. **Cabecera y una sola confirmación.** Lo primero que sale por stderr es la cabecera, sin número de modelos: `Setup · descarga de modelos` cuando falta algo, `Setup · descarga forzada` con `--force-update` y `Setup` cuando no falta nada. Una línea en blanco la separa de la explicación. La pregunta llega después y el tiempo que el usuario tarda en contestarla no cuenta en el reloj del cierre. Con `--force-update` la confirmación es destructiva: su resumen es un único párrafo de dos líneas, «Se volverán a descargar los 6 modelos y se detendrá el daemon si está en marcha;» y «en total suman unos 3,7 GB de espacio en disco.», y la pregunta es `¿Deseas continuar? [s/N]`. Sin él es no destructiva: su resumen es el párrafo de apertura, también de dos líneas, y, si falta solo una parte de la selección, la línea de lo que falta; la pregunta es `¿Deseas continuar con la descarga? [S/n]`. Se omite si no hay nada que descargar o con `--yes`; sin terminal procede. La confirmación destructiva sin terminal y sin `--yes` es un error (`confirmation_required`, exit 2), igual que en `cleanup`. Desde `self install` **no vuelve a preguntar**, porque esa operación ya mostró su propio resumen (ver [`setup` en el ciclo de vida](../../specs/LIFECYCLE.md#87-setup-en-el-ciclo-de-vida)). Si el usuario cancela, no se detiene el daemon ni se descarga nada: tras el separador de 50 `─` solo aparece «Cancelado.» (o «Cancelado; no se ha borrado nada.» con `--force-update`) y con `--json` el envelope es `cancelled`, con `models_provisioned` vacío, `context` y `stages: []`, y exit 0.
4. **Exclusividad y parada del daemon** (solo con `--force-update`). La re-descarga reescribe la caché que leen el daemon y los comandos de uso, así que `setup --force-update` es una operación de ciclo de vida: toma el bloqueo exclusivo antes de calcular el plan y, si un comando de uso o una operación lo retiene, termina con `lifecycle_locked` (17) sin tocar nada. Tras la confirmación detiene el daemon si está en marcha, en la etapa `stopping` (`Deteniendo el daemon…`), que solo aparece cuando había uno activo; si no se detiene, termina con `daemon_stop_failed` (16) sin descargar. No lo reinicia, y lo avisa: «El daemon estaba en marcha y se detuvo; vuelve a iniciarlo con `ai-voice-interconnector daemon start`». Sin `--force-update`, `setup` toma el bloqueo compartido de los comandos de uso y coexiste con el daemon.
5. **Descargar** repo a repo, en la revisión fijada, con una etapa `downloading` por modelo (ver «Progreso» más abajo): lo pendiente o, con `--force-update`, toda la selección, el modelo de clonado incluido. Con `--force-update` no se borra nada antes: cada fichero se vuelve a descargar sobre el existente, se escribe aparte y solo sustituye al anterior al terminar, de modo que un fallo de red o del disco a mitad deja los modelos previos utilizables. La excepción es un fichero que baja completo pero no coincide con el nombre de su blob en la caché (`checksum_mismatch`): esa comprobación ocurre después de sustituir la copia previa, y el modelo se descarta para que el siguiente intento lo descargue de nuevo.

   **Espacio libre.** Antes de transferir nada, la provisión comprueba que el volumen de la carpeta de modelos tenga espacio para lo pendiente: la suma de los tamaños fijados de los modelos que faltan y, con `--force-update`, además el mayor fichero presente de la selección. Es una cota inferior, sin margen: solo rechaza lo que fallaría de todos modos. Si no cabe, sale con `io_error` y un mensaje que nombra el volumen, el espacio necesario y el disponible y pide liberar espacio; con `--force-update` la comprobación ocurre tras la confirmación y la parada del daemon. No cubre el sobrecoste temporal de `xet`, que sigue saliendo como `io_error` a mitad de la descarga. Después se **podan** las revisiones propias obsoletas. En la carpeta de modelos **exclusiva** la poda retira además todo repo `models--*` que la versión ya no fija, con su carpeta de `.locks`.
6. **Cierre**: separador y cierre por stderr.
7. **Medir la [velocidad de la voz](#la-velocidad-de-la-voz)**, salvo si se canceló, y con `--json` escribir el envelope por stdout.

La traducción es **obligatoria**: `setup` siempre provisiona `opus-mt-tc-big-es-en` y `opus-mt-tc-big-en-es`, que son modelos CTranslate2 int8 ya convertidos y publicados, sin pasos locales de conversión. Cada uno se lee directo del snapshot de HuggingFace y se valida por presencia de sus cinco ficheros (`config.json`, `model.bin`, `shared_vocabulary.json`, `source.spm`, `target.spm`), todos con tamaño mayor que cero.

**La provisión no depende de nada que sobreviva a `cleanup --model`**, y por eso `setup` es el mecanismo de reintento: tras `cleanup --model` la aplicación queda operativa en cuanto `setup` vuelve a descargar.

---

## Modelos provisionados (`MODEL_REVISIONS`)

Cada modelo se fija por **commit hash** de HuggingFace, así que un push upstream no se propaga a los usuarios. Los seis repositorios son propios, también los de modelos ajenos que no se modifican: así, que un tercero borre el suyo no impide instalar el programa. Fuente: `crates/avi-shared/src/paths.rs`, donde cada entrada (`ModelPin`) lleva el nombre lógico, el repo, la revisión y el tamaño aproximado de su descarga.

| Nombre lógico | Repo HF | Rol |
|---|---|---|
| `opus-mt-tc-big-es-en` | `CristianRojaas/opus-mt-tc-big-es-en-ct2-int8` | Traducción es→en (CTranslate2 int8, derivado de OPUS-MT tc-big de Tatoeba-MT, CC-BY-4.0) |
| `opus-mt-tc-big-en-es` | `CristianRojaas/opus-mt-tc-big-en-es-ct2-int8` | Traducción en→es (CTranslate2 int8, derivado de OPUS-MT tc-big de Tatoeba-MT, CC-BY-4.0) |
| `parakeet-tdt-v3` | `CristianRojaas/parakeet-tdt-0.6b-v3-onnx-int8` | STT (4 artefactos int8, los ficheros del pin; derivado de NVIDIA Parakeet TDT 0.6B v3, CC-BY-4.0) |
| `dpdfnet2` | `CristianRojaas/dpdfnet2-48khz-hr-f16` | Limpieza de ruido de todo audio que entra: transcripción, doblaje, sesión en vivo, clonación y `speech denoise` (pesos de DPDFNet, de Ceva-IP, convertidos a 16 bits; Apache-2.0) |
| `qwen3-tts-0.6b-base` | `CristianRojaas/qwen3-tts-12hz-0.6b-base` | Modelo Base: clona voces y sintetiza todas, la de fábrica `default` incluida (copia sin cambios de Qwen3-TTS 0.6B Base, Apache-2.0) |
| `silero-vad-v6.3` | `CristianRojaas/silero-vad-v6.3-onnx` | Detector de actividad vocal; opcional para arrancar el daemon, necesario para la sesión en vivo (copia sin cambios de Silero VAD v6.3, MIT) |

Todos los modelos se provisionan siempre: no hay selección opcional.

**Tamaño.** El tamaño de cada descarga es el `approx_bytes` de su `ModelPin` en [`MODEL_REVISIONS`](../../../crates/avi-shared/src/paths.rs). El tamaño se escribe en escala decimal y con un decimal separado por coma. El párrafo de apertura anuncia el total de la selección completa, en dos líneas fijas que caben en cualquier terminal; la segunda es la misma frase del tamaño que cierra el párrafo de la re-descarga:

```
Esta aplicación necesita 6 modelos de IA que colaboran en distintas funciones;
en total suman unos X,Y GB de espacio en disco.
```

Solo cuando algo ya existe en disco, una línea más indica lo pendiente: `Falta 1 de ellos, unos X,Y GB.` o `Faltan 2 de ellos, unos X,Y GB.`. La pregunta de confirmación es `¿Deseas continuar con la descarga?` (o `¿Deseas continuar?` con `--force-update`, que muestra en su lugar el párrafo único de la re-descarga).

**Progreso.** Cada modelo pendiente es una etapa numerada `downloading` cuya fila lleva el nombre del modelo desde que se abre y hasta que termina, falla o se interrumpe (y con `--force-update` y el daemon en marcha la etapa `stopping` va antes, como `[1/N]`). Con una terminal suficientemente ancha, las etapas `downloading` se pintan como una tabla viva (ver «Tabla de descarga»); en el resto de modos, la fila de la etapa en curso (`●`) es `[n/N] ● <modelo>  <duración> · descargando · <porcentaje> % · <hecho>/<total> · <velocidad>/s`: el porcentaje y el tamaño siguen los bytes recibidos por la red y la velocidad es la de los últimos 3 s. Al terminar, la etapa pasa a `✓` con su duración y la nota `<tamaño> · <velocidad>/s`, con la velocidad media de toda la descarga. Si falla, la etapa queda en `✗ <modelo>`; si se interrumpe con Ctrl+C, en `✗ <modelo>  <duración> · interrumpido`. Sin terminal no hay fila viva: cada etapa se anuncia una vez como `[n/N] ● <modelo> · descargando` y, si dura más, deja un latido cada 10 s con el mismo detalle de la fila viva. Con `--json`, cada etapa lleva el nombre del modelo en `name`. Las muestras de la sección «Muestras de salida» recogen ambas formas.

El cierre es `✓ Setup completado en <duración> · N modelos, <tamaño> de espacio en disco`, donde `<tamaño>` es la suma de los tamaños fijados (`approx_bytes`) de los modelos descargados en esa ejecución —no los bytes de red ni la caché—, por lo que es determinista. Con todo ya descargado, `setup` escribe el párrafo de apertura y a continuación `✓ Los N modelos ya estaban descargados.`, sin tabla, sin pregunta y sin etapas de descarga. El cierre lo escribe el comando (`setup` o `self install`), no la provisión.

**Tabla de descarga.** En una terminal, las etapas `downloading` de los modelos se pintan como un único bloque que se repinta en el sitio, con marco redondeado (`╭╮╰╯│├┼┤┬┴`) y siete columnas: `N°`, `MODELO`, `ESTADO`, `PROGRESO`, `VELOCIDAD`, `TIEMPO` y `DESCARGA`. Los encabezados y las celdas del cuerpo van centrados salvo `MODELO`, que va a la izquierda en ambos. Una celda sin dato se muestra como `—`. `ESTADO` es `-` (pendiente), `…` (en curso), `✓` (terminado) o `✗` (fallido). `PROGRESO` es solo el porcentaje; `DESCARGA` es `<hecho> / <total>` mientras descarga y el tamaño final al terminar. No hay estimación del tiempo restante. `N°` es el número `n/N` que la etapa de ese modelo tiene en el recorrido, el mismo de sus líneas de etapa: de `1/6` a `6/6`, o de `2/7` a `7/7` cuando `--force-update` detiene antes el daemon, porque la parada ocupa el primer paso. Con el catálogo actual la tabla mide 99 columnas (79 más el nombre de modelo más largo, de 20) y se muestra cuando la terminal tiene al menos 100 columnas. Una línea en blanco la separa de la pregunta y otra del cierre, y su borde inferior hace de separador: tras la tabla el cierre no lleva la regla de 50 `─`.

Entre 66 y 99 columnas se muestra una forma compacta de una línea por modelo con `n/N <modelo> <estado> <porcentaje> <velocidad> <tiempo> <descarga>`, y el nombre se recorta con `…` cuando hace falta; esta forma no lleva líneas en blanco y el cierre conserva la regla de 50 `─`. Con una terminal más estrecha, con más de 20 modelos, sin terminal, con `AVI_NO_PROGRESS` o cuando la salida va anidada (el proceso hijo que lanza `self update`), cada modelo es una fila propia, tal como se describe arriba. La tabla no se produce en `speech denoise`. El ancho se lee de la terminal: en Unix con `TIOCGWINSZ`, con 80 columnas si no se puede consultar, y en Windows de la consola.

El watchdog interno de `cargo xtask bootstrap` recibe un latido separado (`AVI_SETUP_HEARTBEAT` con `AVI_SETUP_WATCHDOG`) cuando se observa avance de bytes, como máximo una vez cada cinco segundos por modelo; las muestras repetidas sin avance no renuevan el plazo. El latido sigue activo incluso si `AVI_NO_PROGRESS` silencia la salida visible.

El espacio en disco coincide con la descarga: `hf-hub` publica cada archivo de `snapshots/` como enlace simbólico en Unix y como enlace duro en Windows, así que el blob no se duplica. Si el sistema de archivos no admite enlaces duros (FAT32, exFAT o algunos recursos de red), `hf-hub` copia el blob y el espacio en disco se duplica.
**Descarga interrumpida.** `hf-hub` no reanuda por `Range`: una descarga interrumpida se repite completa desde el primer byte del archivo afectado.

**Dónde se descargan.** A la **caché exclusiva de la aplicación**, no a la caché HF del usuario: `models_cache_dir()` ([`paths.rs`](../../../crates/avi-shared/src/paths.rs)); la ruta por sistema operativo está en la [arquitectura](../../DESIGN.md#arquitectura). La razón es que el borrado pueda ser de directorio entero sin tocar nada ajeno. **Si el usuario define `HF_HUB_CACHE` o `HF_HOME`, esa raíz pasa a ser compartida** y se respeta su elección: entonces `cleanup --model` limita el alcance a lo atribuible a la aplicación (solo los repos fijados y sus bloqueos, nunca `xet` ni el `.locks` completo) y `doctor` lo dice con `models.shared_root`.

**Caché de Xet.** En una raíz exclusiva, `ModelStore::new()` fija `HF_XET_CACHE` al subdirectorio `xet` de esa raíz antes de construir el cliente. `AVI_CACHE_DIR` mantiene ese aislamiento aun con `HF_HOME` o `HF_HUB_CACHE` definidos. Si se usa una raíz compartida, la aplicación no cambia `HF_XET_CACHE`.

---

## La velocidad de la voz

Tener el procesador que exige el programa no garantiza que genere la voz en tiempo real: depende también de los núcleos y de lo que haga el equipo. Por eso, con los modelos listos, `setup` genera una frase fija con la voz `default` y cuenta cuántos segundos de cálculo cuesta cada segundo de voz, sin la carga del motor. Tarda unos segundos, en la etapa transitoria `measuring` (`Midiendo la velocidad…`).

Solo escribe algo si hay un problema, como aviso tras el cierre y en `warnings`:

| Medida | Aviso |
|---|---|
| Menos de 0,8 s | Ninguno |
| Desde 0,8 s | `Este equipo tarda 0,92 s en generar cada segundo de voz: el doblaje en vivo tendrá pausas cuando trabaje otro programa a la vez.` |
| Desde 1 s | El mismo, terminado en `el doblaje en vivo tendrá pausas siempre.` |
| No se pudo medir | ``No se pudo medir la velocidad de la voz; compruébala con `ai-voice-interconnector doctor`.`` |

- **No cambia el resultado:** `setup` termina igual y con el mismo código. El resto del programa funciona en un equipo lento.
- **Si la primera medida llega a 0,8 s se repite una vez** y cuenta la menor, porque otro programa pudo frenarla.
- **Durante una sesión en vivo no se mide**, para no frenarla.
- `self install` mide y avisa igual al terminar, si los modelos están completos. En el traspaso de `self update` no se mide.

Se puede repetir cuando se quiera con [`doctor`](DOCTOR.md#la-velocidad-de-la-voz), que además enseña la cifra.

---

## Integridad e idempotencia

- `is_provisioned(name)` valida no solo la existencia del snapshot sino también los ficheros del pin con `size > 0`, lo que evita una caché truncada que pasa `.exists()` y revienta al cargar. No lee el contenido: `setup` no hashea ningún modelo.
- `ModelStore::ensure_downloaded(name, force, observer)` valida y hace rollback de snapshot y blobs ante una descarga parcial; con `force` vuelve a descargar sobre la copia existente aunque el modelo ya esté. Tras descargar, `ModelStore::verify_integrity` compara cada fichero del modelo con el nombre de su blob: la caché de HuggingFace nombra cada blob con el sha256 del contenido (ficheros LFS) o con el sha1 de git (el resto). Un fichero que no coincide con ninguno descarta el repo y sale con `checksum_mismatch`. Acredita que el contenido es el que el Hub asignó a esa revisión; no protege ante un Hub comprometido que sirva contenido y nombre coherentes. `doctor` y `speech denoise` usan la misma verificación. El progreso lo entrega a `observer` sin dibujar nada.
- `Pending::is_empty()` es la condición de idempotencia: si no hay nada pendiente, no se descarga nada y no se pregunta el tamaño.

---

## `setup` al final de una instalación: `setup_failed`

`self install` aplica **la misma provisión que `setup`** (descarga de la selección según el estado real del almacén) en el mismo proceso (salvo `--no-setup`), sin repetir la confirmación, y su fallo **no es un fallo de la instalación**:

| | Valor |
|---|---|
| `status` | `installed` — el programa **queda instalado** |
| `reason` | `setup_failed` |
| Código de salida | **11** (`ExitCode::SetupFailed`) |
| Causa del fallo de provisión | Anidada en `models_cause.reason`: `model_unavailable` (Hugging Face rechaza el modelo fijado), `checksum_mismatch` (el hash no coincide), `io_error` (fallo del disco local), `network_error` (fallo de transporte o del servidor) o `download_failed` (residuo sin tipo) |
| Qué hacer | Con `network_error`, reintentar con `setup`; con `model_unavailable` o `checksum_mismatch`, reintentar no lo resuelve y hace falta una versión que vuelva a fijar el modelo o revisar la caché |

Es un **éxito parcial**, y por eso el envelope de `self install` sale por veredicto y no con el objeto `error` detrás. El detalle está en [`SELF.md`](SELF.md) y en el [contrato de `setup`](../CONTRACT.md#setup).

Cuando `setup` se invoca **directamente**, en cambio, sí es un error: un fallo de transporte sale con `network_error` y **20**, un rechazo del modelo fijado con `model_unavailable` y **1**, un hash que no coincide con `checksum_mismatch` y **21**, y un fallo del disco local con `io_error` y **1**.

---

## Descarga sin credenciales

`setup` no requiere cuenta de Hugging Face: los modelos fijados son repositorios públicos y se descargan de forma anónima. La descarga **ignora** `HF_TOKEN`, `HF_TOKEN_PATH` y el token guardado por `huggingface-cli login` (el archivo `token` de `HF_HOME`), de modo que un token caducado o ajeno no rompe la descarga ni esconde un modelo que haya dejado de ser público. `HF_ENDPOINT`, `HF_HUB_CACHE` y `HF_HOME` se siguen respetando.

---

## Poda de revisiones obsoletas

`setup` poda las revisiones propias obsoletas tras provisionar —lo que pide [`setup` en el ciclo de vida](../../specs/LIFECYCLE.md#87-setup-en-el-ciclo-de-vida)—, porque la necesita una actualización, no una instalación. Con cada revisión se va el contenido de `blobs/` que solo usaba ella.

La selección es siempre la tabla de pines completa: no hay modelos opcionales, así que no se persiste ninguna selección. Tras el reemplazo, el `setup` de la versión nueva provisiona los modelos cuyo pin cambió y poda las revisiones propias obsoletas, y en una raíz compartida poda solo los repos fijados y sus bloqueos. **En la carpeta de modelos exclusiva**, que es de la aplicación y solo contiene modelos fijados, la poda borra además todo directorio `models--*` que no corresponda a ningún pin de la tabla y su carpeta en `.locks`: un modelo que una versión deja de fijar se retira en el siguiente `setup`, que también encadenan `self install` y `self update`. No toca `xet`, el resto de `.locks` ni entradas que no empiecen por `models--`. **En una caché compartida** solo se podan las revisiones de los repos fijados y sus bloqueos. La poda no pregunta por su cuenta y la idempotencia se conserva.

---

## Contrato `--json`

| Clave | Tipo | Significado |
|---|---|---|
| `status` | string | `"completed"`; `"already_provisioned"` si los modelos ya estaban todos descargados; o `"cancelled"` si el usuario cancela la confirmación (exit 0, `models_provisioned` vacío, sin detener el daemon y sin descargar nada) |
| `models_provisioned` | array de strings | Los modelos de la selección disponibles tras la ejecución |
| `context` | objeto | `models` (número de modelos de la selección) y `force_update` |
| `total_ms`, `stages`, `warnings` | número, array, array | Las claves comunes del envelope. `stages` termina con `measuring`, que en `already_provisioned` es la única; falta si había una sesión en vivo. `cancelled` lleva `stages: []` |

No hay clave `language`. La cabecera, las etapas, los avisos y el cierre van a stderr, igual con y sin `--json`, reservando stdout para el JSON; `schema_version` lo inyecta el emisor ([las dos versiones de esquema](../CONTRACT.md#las-dos-versiones-de-esquema)).

---

## Errores

| Situación | `reason` | Código |
|---|---|---|
| Al procesador le faltan instrucciones exigidas; no se descarga nada | `unsupported_platform` | 18 |
| `--force-update` sin terminal y sin `--yes`: la re-descarga destructiva exige confirmación | `confirmation_required` | 2 |
| `--force-update` con un daemon que no se deja detener (no se descarga nada) | `daemon_stop_failed` | 16 |
| No se pudo inicializar el registro de voces | `voice_store_init_failed` | 1 |
| Fallo de transporte al descargar un snapshot: sin red, 5xx o límite de peticiones tras los reintentos (invocación directa; reintentar puede resolverlo) | `network_error` | 20 |
| Hugging Face rechaza el modelo fijado con 401, 403 o 404: el repositorio, la revisión o el archivo no existe o dejó de ser público (invocación directa; reintentar no lo resuelve) | `model_unavailable` | 1 |
| Fallo de descarga, invocado desde `self install` | `setup_failed` (11) con la causa en `models_cause` (`model_unavailable`, `checksum_mismatch`, `io_error`, `network_error` o `download_failed`) | 11 |
| El archivo descargado no coincide con el nombre de su blob en la caché (invocación directa; reintentar no lo resuelve) | `checksum_mismatch` | 21 |
| Fallo del disco local al descargar (invocación directa; no es un fallo de red) | `io_error` | 1 |
| Hay una operación de ciclo de vida en curso o, con `--force-update`, también un comando de uso (invocación directa; no llega a ejecutarse) | `lifecycle_locked` | 17 |

---

## Ejemplos

```bash
ai-voice-interconnector setup                          # descarga todos los modelos (idempotente)
ai-voice-interconnector setup --force-update           # re-descarga la selección sobre la copia existente (confirma en TTY)
ai-voice-interconnector setup --force-update --yes     # ídem, no interactivo
ai-voice-interconnector --json setup                   # payload legible por máquina
```

---

## Muestras de salida

Salidas reales del binario. Las duraciones, tamaños y velocidades son orientativas y cambian con la red y el equipo.

**Descarga sin terminal** (`ai-voice-interconnector setup --yes 2> setup.log`). Sin terminal cada etapa se anuncia una vez; el texto de abajo es el contenido de `setup.log`:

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

**Descarga en una terminal ancha** (`ai-voice-interconnector setup`, ejemplo). La tabla se repinta en el sitio con el porcentaje y la velocidad de los últimos 3 s; la captura es un instante de la descarga, con la tercera fila en curso y las dos últimas pendientes:

```
Setup · descarga de modelos

Esta aplicación necesita 6 modelos de IA que colaboran en distintas funciones;
en total suman unos 3,7 GB de espacio en disco.
¿Deseas continuar con la descarga? [S/n] 

╭─────┬──────────────────────┬────────┬──────────┬────────────┬─────────────┬─────────────────────╮
│ N°  │ MODELO               │ ESTADO │ PROGRESO │ VELOCIDAD  │   TIEMPO    │      DESCARGA       │
├─────┼──────────────────────┼────────┼──────────┼────────────┼─────────────┼─────────────────────┤
│ 1/6 │ opus-mt-tc-big-es-en │   ✓    │  100 %   │ 16,9 MB/s  │    4,9 s    │      245,0 MB       │
│ 2/6 │ opus-mt-tc-big-en-es │   ✓    │  100 %   │ 18,2 MB/s  │    4,5 s    │      245,4 MB       │
│ 3/6 │ parakeet-tdt-v3      │   …    │   67 %   │ 61,1 MB/s  │   10,1 s    │ 453,7 MB / 670,6 MB │
│ 4/6 │ dpdfnet2             │   -    │    —     │     —      │      —      │     — / 5,2 MB      │
│ 5/6 │ qwen3-tts-0.6b-base  │   -    │    —     │     —      │      —      │     — / 2,5 GB      │
│ 6/6 │ silero-vad-v6.3      │   -    │    —     │     —      │      —      │     — / 2,2 MB      │
╰─────┴──────────────────────┴────────┴──────────┴────────────┴─────────────┴─────────────────────╯
```

Al terminar todos los modelos, la tabla queda con todas las filas en `✓` y el cierre va tras una línea en blanco, sin la regla de 50 `─` (salida real):

```
╭─────┬──────────────────────┬────────┬──────────┬────────────┬─────────────┬─────────────────────╮
│ N°  │ MODELO               │ ESTADO │ PROGRESO │ VELOCIDAD  │   TIEMPO    │      DESCARGA       │
├─────┼──────────────────────┼────────┼──────────┼────────────┼─────────────┼─────────────────────┤
│ 1/6 │ opus-mt-tc-big-es-en │   ✓    │  100 %   │ 15,6 MB/s  │    5,3 s    │      245,0 MB       │
│ 2/6 │ opus-mt-tc-big-en-es │   ✓    │  100 %   │ 16,5 MB/s  │    5,0 s    │      245,4 MB       │
│ 3/6 │ parakeet-tdt-v3      │   ✓    │  100 %   │ 21,9 MB/s  │   30,6 s    │      670,6 MB       │
│ 4/6 │ dpdfnet2             │   ✓    │  100 %   │  3,1 MB/s  │    1,7 s    │       5,2 MB        │
│ 5/6 │ qwen3-tts-0.6b-base  │   ✓    │  100 %   │ 43,6 MB/s  │   57,7 s    │       2,5 GB        │
│ 6/6 │ silero-vad-v6.3      │   ✓    │  100 %   │  4,4 MB/s  │    0,5 s    │       2,2 MB        │
╰─────┴──────────────────────┴────────┴──────────┴────────────┴─────────────┴─────────────────────╯

✓ Setup completado en 1 min 44 s · 6 modelos, 3,7 GB de espacio en disco
```

**Descarga en una terminal de 80 columnas** (forma compacta, ejemplo con las mismas filas que la tabla del instante anterior):

```
1/6 opus-mt-tc-big-es-en ✓ 100 % 16,9 MB/s 4,9 s 245,0 MB
3/6 parakeet-tdt-v3 … 67 % 61,1 MB/s 10,1 s 453,7 MB / 670,6 MB
4/6 dpdfnet2 - — — — — / 5,2 MB
```

**Modelos ya descargados** (en la terminal):

```
Setup

Esta aplicación necesita 6 modelos de IA que colaboran en distintas funciones;
en total suman unos 3,7 GB de espacio en disco.

✓ Los 6 modelos ya estaban descargados.
```

**Con `--json`** (stdout; stderr lleva lo mismo que en el modo de texto):

```json
{
  "context": {
    "force_update": false,
    "models": 6
  },
  "models_provisioned": [
    "opus-mt-tc-big-es-en",
    "opus-mt-tc-big-en-es",
    "parakeet-tdt-v3",
    "dpdfnet2",
    "qwen3-tts-0.6b-base",
    "silero-vad-v6.3"
  ],
  "schema_version": "7",
  "status": "already_provisioned"
}
```

Tras una descarga, cada etapa `downloading` lleva en `name` el nombre del modelo:

```json
{
  "context": {
    "force_update": false,
    "models": 6
  },
  "models_provisioned": [
    "opus-mt-tc-big-es-en",
    "opus-mt-tc-big-en-es",
    "parakeet-tdt-v3",
    "dpdfnet2",
    "qwen3-tts-0.6b-base",
    "silero-vad-v6.3"
  ],
  "schema_version": "7",
  "stages": [
    {
      "end_ms": 5584,
      "name": "opus-mt-tc-big-es-en",
      "phase": "models",
      "stage": "downloading",
      "start_ms": 0
    },
    {
      "end_ms": 10123,
      "name": "opus-mt-tc-big-en-es",
      "phase": "models",
      "stage": "downloading",
      "start_ms": 5584
    },
    {
      "end_ms": 40260,
      "name": "parakeet-tdt-v3",
      "phase": "models",
      "stage": "downloading",
      "start_ms": 10123
    },
    {
      "end_ms": 45141,
      "name": "dpdfnet2",
      "phase": "models",
      "stage": "downloading",
      "start_ms": 40260
    },
    {
      "end_ms": 89423,
      "name": "qwen3-tts-0.6b-base",
      "phase": "models",
      "stage": "downloading",
      "start_ms": 45141
    },
    {
      "end_ms": 89923,
      "name": "silero-vad-v6.3",
      "phase": "models",
      "stage": "downloading",
      "start_ms": 89423
    }
  ],
  "status": "completed",
  "total_ms": 89925,
  "warnings": []
}
```

**`--force-update` con la descarga fallida** (`ai-voice-interconnector setup --force-update --yes 2> setup.log`, sin red y sin daemon en marcha; sale con 20). La primera `downloading` queda en `✗ <modelo>` y los modelos que ya había en disco siguen utilizables, porque no se borró nada antes; el `ERROR` intermedio es la traza de los reintentos del cliente de descarga:

```
Setup · descarga forzada

Se volverán a descargar los 6 modelos y se detendrá el daemon si está en marcha;
en total suman unos 3,7 GB de espacio en disco.
  [1/6] ● opus-mt-tc-big-es-en · descargando
  [1/6] ● opus-mt-tc-big-es-en 10,2 s · descargando · 0 B · 0 B/s
2026-12-05T06:08:16.045986Z ERROR hf_hub::retry: retry exhausted url=https://huggingface.co/api/models/CristianRojaas/opus-mt-tc-big-es-en-ct2-int8/tree/ef46e61af1021c16b0d6808935b8fe76ef477a03?recursive=true max_attempts=5
  [1/6] ✗ opus-mt-tc-big-es-en 15,7 s
──────────────────────────────────────────────────
Error: opus-mt-tc-big-es-en: HTTP request error: error sending request for url (https://huggingface.co/api/models/CristianRojaas/opus-mt-tc-big-es-en-ct2-int8/tree/ef46e61af1021c16b0d6808935b8fe76ef477a03?recursive=true) (https://huggingface.co/api/models/CristianRojaas/opus-mt-tc-big-es-en-ct2-int8/tree/ef46e61af1021c16b0d6808935b8fe76ef477a03?recursive=true).
Solución: Comprueba la conexión a Internet y repite la orden.
```
