# `voice`

Gestor del registro de voces (fábrica + clonadas): listar, clonar desde audio
de referencia y eliminar. `voice clone` admite el
[despacho al daemon](../CONTRACT.md#5-el-despacho-al-daemon) (delegable vía
`POST /voices/clone`); `list` y `remove`
son siempre locales: no declaran `--daemon` ni `--no-daemon` y el parser los
rechaza como argumento desconocido (exit 2 `usage_error`), igual que
`speech list`/`speech play`/`speech remove`.

Implementación: `handle_voice` (`src/main.rs`), apoyado en `avi-store`
(`crates/avi-store/src/lib.rs`: `VoiceStore`, `FACTORY_VOICES`,
`is_factory_name`) y, en la ruta daemon, `clone_via_daemon` (`src/main.rs`)
contra `voices_clone_handler` (`crates/avi-daemon/src/lib.rs`).

---

## Superficie CLI

```
ai-voice-interconnector voice list
ai-voice-interconnector voice clone --name NAME (--speech-reference FILE | --mic [--duration SECONDS]) [--force [--yes]] [--daemon|--no-daemon]
ai-voice-interconnector voice remove --name NAME [--yes]
```

`enum VoiceCommands` (`src/main.rs`). `--json` es global de `Cli`
(`src/main.rs`), no propio de `voice`. `--daemon`/`--no-daemon` son propios de
`voice clone` (mutuamente excluyentes) y se escriben tras el subcomando.

**`voice clone`** (`src/main.rs`):

| Flag | Tipo | Requerido | Descripción |
|---|---|---|---|
| `--name, -n` | string | sí | Nombre de la voz; se valida al construir `VoiceName` (no vacío, solo `[A-Za-z0-9._-]`, ni `.` ni `..`: si no, exit 2 `invalid_voice_name`) y se normaliza a minúsculas |
| `--speech-reference, -s` | string (ruta) | una fuente | Audio de referencia en WAV, FLAC, MP3, Ogg Vorbis o M4A; AVI lo decodifica para validarlo, le quita el ruido y entrega al motor la muestra limpia |
| `--mic` | flag | una fuente | Captura PCM mono int16 desde el micrófono a 48 kHz |
| `--duration` | segundos | no | Solo con `--mic`; 1–30 segundos. Sin duración requiere TTY y usa push-to-talk con límite de 30 s si `AVI_PUSH_TO_TALK_MAX_SECS` no está definida; un valor explícito inválido produce `usage_error` y mayor de 30 produce `audio_too_long` |
| `--force, -f` | flag | no | Sobrescribe una voz existente con el mismo nombre y borra sus audios sintetizados guardados, grabados con el contenido anterior |
| `--yes, -y` | flag | no | Omite la confirmación cuando la voz sobrescrita tiene audios sintetizados guardados |
| `--daemon` / `--no-daemon` | flag | no | Despacho tri-modal; mutuamente excluyentes |

**`voice remove`** (`src/main.rs`):

| Flag | Tipo | Requerido | Descripción |
|---|---|---|---|
| `--name, -n` | string | sí | Nombre de la voz a eliminar |
| `--yes, -y` | flag | no | Omite la confirmación, que se pide siempre con terminal (tenga o no audios sintetizados guardados) |

**`voice list`** no tiene flags propios más allá del global `--json`.

No existe `--force-update`; no hay
subcomando `voice precompute` (el endpoint correspondiente fue purgado, ver
más abajo).

---

## Flujo de `voice clone`

```
handle_voice (Clone)
    │
    ▼
Validar nombre y la fuente según su origen
    │
    ├─ Archivo: decodificar la referencia (formato y límite) y que el archivo exista (audio_not_found),
    │           en las dos rutas y antes que la voz existente
    │
    └─ Micrófono: validar duración (0 → usage_error; >30 → audio_too_long),
                  TTY y AVI_PUSH_TO_TALK_MAX_SECS antes del dispositivo
    │
    ▼
Resolver destino una vez
    │
    ├─ !force (archivo o mic, local o daemon): VoiceStore::exists antes de capturar (voice_exists)
    │
    ├─ Línea de contexto «Clonación de la voz…»: tras voice_exists y antes de la confirmación
    │
    └─ force con audios sintetizados guardados (local o daemon): confirmación destructiva
                  antes de capturar (sin terminal y sin --yes → confirmation_required)
    │
    ▼
Capturar PCM (mic) a 48 kHz, recortar a 30 s y codificar WAV mono int16
    │
    ├─ Daemon ─► bytes de la referencia en memoria / archivo original → base64 → POST /voices/clone
    │               el daemon quita el ruido; sin fallback a local
    │               HTTP/NDJSON y errores conservan el contrato existente
    │               resultado {name, speech, precomputed:true, removed_speech}
    │
    └─ Local ──► mic: avi_process::scratch::temp_wav con guard RAII
                  archivo: ruta original
                  denoise::service::clean_voice_sample → muestra limpia y clara a 24 kHz
                  require_model_provisioned() → avi_tts::clone_voice
                  avi_store::replace_voice → reference.qvoice + borra speech/<voz>/
                  resultado {name, speech, precomputed:false, removed_speech}
```

**Las fases de `voice clone`.** Con archivo, el comando recorre `Entrada → Voz`: `reading` (`Audio leído`: valida y mide la referencia), `denoising` (`Ruido eliminado`), `cloning` (`Voz clonada`) y `saving` (`Voz guardada`). Con `--mic`, `reading` se sustituye por `capturing` (`Audio grabado`), cuya fila en curso es `● Grabando…  <t> · máximo m:ss · <medidor>` con el `●` en rojo y, si no hay duración fija, ` · Enter para detener`. Las etapas llevan el número `[n/N]` y son las mismas en la ruta local y en la del daemon; la ruta solo cambia en la línea de contexto (`· local` o `· daemon`). Si la referencia dura menos de 5 s, bajo la etapa `reading` (o `capturing`, que primero trunca a 30 s) sale `⚠ La referencia dura X s; se recomienda al menos 5 s de habla continua para una huella de voz fiable.`, y el mismo texto va en `warnings` del envelope; el clonado sigue adelante. El máximo de 30 s no cambia.

**La salida del motor no se vuelca en la terminal**, ni en la ruta directa ni en la del daemon: el motor de clonado escribe en `data/logs/qwen3-tts_<token>_<ms>.log` (`<token>` identifica al proceso que lo crea: la CLI en la ruta directa, el daemon en la otra), con retención de los 10 más recientes. Cuando el clonado falla, el error `voice_clone_failed` termina con `Log del motor: <ruta>`.

La duración `0` y `--mic` sin duración fuera de TTY producen exit 2 `usage_error`; más de 30 s produce exit 2 `audio_too_long`. Un archivo de referencia inexistente produce exit 3 `audio_not_found` en la invocación, en las dos rutas y también con `--force`, antes que la voz existente y sin línea de contexto. Sin `--force`, una colisión del `VoiceStore` se detecta con cualquier fuente antes de abrir el micrófono o leer la referencia, en las dos rutas, con exit 6 `voice_exists`, también sin línea de contexto; la línea se escribe después, antes de la confirmación de `--force` y de cualquier recurso. El daemon conserva su propia comprobación (`409`) como defensa.

**Re-clonar reemplaza la voz y sus audios sintetizados.** Los audios de `speech/<voz>/` se grabaron con el contenido anterior de la voz, así que `--force` los borra junto con él. Si la voz sobrescrita tiene audios sintetizados, la CLI aplica la misma confirmación que `voice remove` antes de capturar o clonar, en las dos rutas: imprime a stderr el plan (la voz y sus audios sintetizados, con rutas y tamaños) y, con terminal, pregunta `¿Sobrescribir la voz <nombre> y borrar sus N audios sintetizados? [s/N]`. Sin terminal exige `--yes`; sin él sale con exit 2 `confirmation_required` y no cambia nada. Responder que no sale con exit 0 y es un cierre especial: tras el separador, el propio comando escribe `Cancelado; no se ha borrado nada.` por stderr, sin cuerpo; con `--json` emite `{"status": "cancelled", "name": "<nombre>", "removed_speech": [], "stages": []}` más las claves comunes. El daemon no confirma nada: la confirmación es de la CLI. El reemplazo lo hace `avi_store::replace_voice` (`crates/avi-store/src/lib.rs`), con el orden preparar la referencia nueva → leer las etiquetas → borrar `speech/<voz>/` → publicar la referencia: si algo falla antes de publicar, queda la voz anterior sin audios sintetizados, y nunca la voz nueva con audios de la anterior. El envelope informa las etiquetas borradas en `removed_speech`.

**La muestra siempre se limpia.** No hay opción para pedirlo ni para evitarlo: la huella vocal se extrae de la muestra limpia, a 24 kHz. La limpieza la hace una sola vez el proceso que clona (la CLI en la ruta local, el daemon en la otra), a 48 kHz y con el mismo modelo que el resto de comandos. Medido con 15 personas y 8 ruidos reales a 5 dB, la voz creada desde una muestra ruidosa calla del todo en las pausas y se parece más a la que saldría de la muestra sin ruido en los 15 casos; con muestras ya limpias, la diferencia es menor que la que hay entre dos grabaciones de la misma persona. Si la grabación suena apagada, recupera además la claridad del habla media para que la voz creada no salga velada; una muestra que ya suena clara no cambia. Si falta el modelo de limpieza, el comando sale con exit 4 `model_missing` y no clona con la muestra sin limpiar.

`route_to_daemon` (`src/main.rs`): `ForceDaemon` siempre delega (el POST
falla con `daemon_unreachable` si no hay daemon corriendo); `ForceDirect`
nunca delega; `Auto` delega solo si `GET /health` responde dentro del plazo de la sonda del daemon (`PROBE_TIMEOUT`, `crates/avi-lifecycle/src/daemon_stop.rs`).

**Precarga en caliente (warm-on-clone), solo en la ruta daemon.** El campo
`precomputed` del envelope depende de la ruta: la **ruta daemon** dispara, tras
clonar, el precalentamiento en segundo plano de la voz recién clonada (evicciona
la voz caliente previa; el residente TTS es de una sola voz). Como el residente
se reutiliza solo con la misma identidad de contenido (huella del
`reference.qvoice`), re-clonar una voz con el mismo nombre la recarga de verdad. Responde
`precomputed: true` con la semántica «precarga en caliente iniciada» —la
completitud real se refleja en `GET /health` (`warm`)—. No se anuncia como
etapa ni como línea `✓`, porque la precarga sigue en segundo plano tras el
`result`. La **ruta local** responde
siempre `precomputed: false`: su motor TTS es efímero por proceso, no hay
residente persistente que calentar. La precarga vive en el propio handler de
clonado: el daemon no expone ninguna ruta aparte para precargar voces.

---

## Ruta daemon: `POST /voices/clone`

`clone_via_daemon` (`src/main.rs`) codifica a base64 los bytes originales del archivo o los bytes WAV mono int16 a 48 kHz producidos en memoria desde el PCM capturado, y envía:

```json
{ "name": "...", "audio_b64": "...", "force": false }
```

Con `force: true` el daemon reemplaza la voz y sus audios sintetizados; la CLI ya resolvió la confirmación antes de enviar la petición. El daemon limpia siempre el ruido de la referencia antes de clonar.

La referencia dura como máximo `MAX_CLONE_REFERENCE_SECS` ([`limits.rs`](../../../crates/avi-core/src/limits.rs)). En ruta daemon la CLI conserva el archivo de referencia intacto y envía el WAV generado desde PCM de micrófono en memoria; el daemon decodifica la referencia para medir su duración y aplica el límite de cuerpo con `body_limit_for` ([`limits.rs`](../../../crates/avi-core/src/limits.rs)), dimensionado por el peor caso sin comprimir de un formato admitido, y un exceso de cuerpo recibe 413 aunque dure menos. La ruta de archivo conserva su orden de validaciones actual; la duración del micrófono se valida antes de resolver destino y capturar.

`voices_clone_handler` (`crates/avi-daemon/src/lib.rs`):

1. `VoiceName::parse(name)` → `400` `invalid_voice_name` si falla (también con `.` o `..`), antes de tocar ningún almacén; una voz de fábrica (`is_factory_name`) → `400` `cannot_clone_default`, también con `force`.
2. `!force && voice_store.exists(name)` → `409` `voice_exists`.
3. Falta `audio_b64` → `400` `usage_error`; no decodifica base64 → `400` `invalid_audio`; la referencia no es un audio válido en un formato admitido → `400` `invalid_audio`; la referencia supera `MAX_CLONE_REFERENCE_SECS` (medida decodificándola) → `400` `audio_too_long`.
4. `tts_engine.base_model_dir` ausente (Base de clonado no provisionado) → `404` `model_missing`.
5. Tras superar las validaciones baratas anteriores, el handler abre una respuesta streaming NDJSON (`application/x-ndjson`) emitiendo el evento inicial `{"event":"started", "name": "..."}`, sin `operation` ni `message`: el cliente es el dueño de los textos y anuncia «Enviando al daemon…» por su cuenta.
6. El daemon emite `{"event":"progress", "stage":"denoise"}` y limpia la referencia. El clonado pesado corre en `spawn_blocking(avi_tts::clone_voice)` envuelto en `with_heartbeats`: el daemon emite latidos periódicos (`{"event":"heartbeat", "stage":"clone"}`) con la cadencia de `STREAM_HEARTBEAT` (`crates/avi-daemon/src/lib.rs`). Si el cliente se desconecta, el daemon descarta el resultado; el clonado termina en segundo plano. Si falla el propio clonado o el guardado, emite `{"event":"error", "reason":"voice_clone_failed", "message": "..."}` (la referencia ya se validó decodificándola antes de clonar).
7. Al completar el clonado, `avi_store::replace_voice(voice_store, speech_store, name, tmp_qvoice)` persiste `reference.qvoice` (único archivo que el motor consulta; sin copia de los WAV de entrada) y borra los audios sintetizados del contenido anterior, si los había; antes de ello emite `{"event":"progress", "stage":"save"}`.
8. Lanza en segundo plano el warm-on-clone de la voz recién clonada (`warm_voice_engine`), sin emitir ningún evento de progreso porque la precarga no ha terminado, y emite el evento final `{"event":"result", "name": "...", "speech": "...", "precomputed": true, "removed_speech": ["<etiqueta>", ...]}` + `schema_version`. El calentamiento (acotado por el arranque del residente más el presupuesto del testigo) no bloquea el flujo: `precomputed: true` significa «precarga en caliente iniciada».

El cliente (`clone_via_daemon`) consume el stream mediante `consume_ndjson_stream` con un timeout de inactividad entre latidos (`STREAM_INACTIVITY_TIMEOUT`) y un deadline failsafe (`STREAM_TOTAL_DEADLINE`, el `REQUEST_FAILSAFE` de [`limits.rs`](../../../crates/avi-core/src/limits.rs)), mapeando `reason` a exit code con la tabla única
`ExitCode::from_reason`, tanto en las respuestas no 2xx como en los eventos
`error` del stream:

| `reason` del daemon | Exit code |
|---|---|
| `invalid_voice_name` | 2 (`InvalidInput`) |
| `voice_exists` | 6 (`StateConflict`) |
| `model_missing` | 4 (`ModelMissing`) |
| `usage_error` / `invalid_audio` | 2 (`InvalidInput`) |
| `audio_too_long` | 2 (`InvalidInput`) |
| `io_error` | 1 (`Error`) |
| `voice_clone_failed` | 1 (`Error`) |
| otro / desconocido | 1 (`Error`) |

---

## `voice list`

Siempre local: no declara `--daemon` ni `--no-daemon`. Delega en `VoiceStore::list()` (`crates/avi-store/src/lib.rs`):
escanea `<data_dir>/voices/`, marca `is_factory` con `is_factory_name` y
ordena fábrica primero (`default`), luego clonadas
alfabéticamente. `ensure_initialized()` materializa la voz de fábrica (y el
`reference.qvoice` embebido de `default`) antes de listar, por lo que
`default` siempre aparece.

Salida humana (stdout): la cabecera `Voces:` y una línea `  <nombre>` por voz,
con sufijo ` (de fábrica)` para la única voz de fábrica, `default`. Salida `--json`: `{ "voices": [...] }` (solo nombres, sin
metadatos de ruta).

---

## `voice remove`

Siempre local: no declara `--daemon` ni `--no-daemon`. Flujo
(`src/main.rs`):

1. `VoiceName::parse(name)` → exit 2 `invalid_voice_name`, sin tocar ningún archivo. El validador rechaza `.` y `..`, que unidos al almacén lo nombrarían entero: `voice remove --name .` no puede borrar `voices/` ni `speech/`.
2. `is_factory_name(name)` → exit 2 `cannot_remove_default` (nota: pese al
   nombre de la razón, protege toda voz de fábrica; la de fábrica es `default`).
3. La voz no existe en el registro → exit 3 `voice_not_found`, antes de
   preguntar nada.
4. **Los audios sintetizados se van con su voz, y borrar siempre pregunta.** Se leen las etiquetas del namespace de
   audios sintetizados de la voz (`SpeechStore::labels_of`, `<data_dir>/speech/<voz>/`; el WAV es
   el registro y no se lee ningún sidecar). El comando es destructivo, tenga o no
   audios, y aplica la misma confirmación que `cleanup`: imprime a stderr el
   plan (`Se borrará la voz <nombre>:` o `Se borrará la voz <nombre> y sus N audios
   sintetizados:`, con rutas y tamaños) bajo la cabecera `Borrado de la voz <nombre>` y, con terminal, pregunta
   `¿Borrar la voz <nombre>? [s/N]` (o `¿Borrar la voz <nombre> y sus N audios
   sintetizados? [s/N]`; por defecto, no). Sin terminal exige `--yes`; sin él sale con
   exit 2 `confirmation_required` y no borra nada. Responder que no sale con
   exit 0 y es un cierre especial: tras el separador, el propio comando escribe
   `Cancelado; no se ha borrado nada.` por stderr, sin cuerpo, y con `--json` emite
   `status: "cancelled"` con `stages: []`. Si confirma, la etapa única `removing` no deja
   su línea y el cierre es `✓ Voz <nombre> borrada en <total>`.
5. `avi_store::remove_voice` (`crates/avi-store/src/lib.rs`) borra primero el
   namespace de audios sintetizados de la voz y después su directorio del registro, de modo
   que una interrupción entre ambos pasos nunca deja audios sintetizados de una voz
   inexistente. Es el mismo criterio de propiedad que `cleanup --voices`, que
   ubica `speech/<voz>` con el mismo `SpeechStore`. El borrado es
   `remove_dir_all` incondicional (sin distinguir «archivo en uso»: en este
   árbol no hay una rama de manejo específico para `PermissionError` de
   Windows); un fallo de E/S sale con exit 1 `io_error`.
6. Salida `--json`: `{ "status": "removed", "voice": "<nombre>", "removed_speech": ["<etiqueta>", ...] }`.

---

## Contrato `--json`

| Subcomando | Payload (más `schema_version`) |
|---|---|
| `voice list` | `{ "voices": ["default", ...] }` |
| `voice clone` | `{ "status": "cloned", "name": "...", "speech": "<ruta a reference.qvoice>", "precomputed": <bool>, "removed_speech": ["<etiqueta>", ...] }` más las claves comunes (`context` con `voice`, `input` (`file` o `mic`), `file` o `max_secs` y `route`; `total_ms`, `stages`, `warnings`); `removed_speech` lista los audios sintetizados borrados al sobrescribir la voz y es `[]` si no había; el aviso de referencia corta va en `warnings`. Cancelada la confirmación: `{ "status": "cancelled", "name": "<nombre>", "removed_speech": [], "stages": [] }` |
| `voice remove` | `{ "status": "removed", "voice": "<nombre>", "removed_speech": ["<etiqueta>", ...] }` más las claves comunes (`context` con `voice`, una etapa `removing`); `removed_speech` es `[]` si la voz no tenía audios sintetizados. Cancelada la confirmación: `{ "status": "cancelled", "voice": "<nombre>", "removed_speech": [], "stages": [] }` |

`precomputed` depende de la ruta: `true` en la ruta daemon (warm-on-clone
iniciado; completitud en `GET /health`) y `false` en la ruta local (motor
efímero, sin residente que calentar). `schema_version` (cada contrato con su versión, ver
[las dos versiones de esquema](../CONTRACT.md#las-dos-versiones-de-esquema)) lo añade `emit_raw_json`
(`crates/avi-core/src/json_emitter.rs`) en el CLI, y `with_sv` en las respuestas
del daemon.

---

## Almacenamiento

`VoiceStore` (`crates/avi-store/src/lib.rs`) usa un único nivel físico en
`<data_dir>/voices/<nombre>/`, sin separación fábrica/usuario en disco: la
voz de fábrica (`FACTORY_VOICES = ["default"]`,
`crates/avi-store/src/lib.rs`) se materializa como directorio normal en
`ensure_initialized()`, y `is_factory_name` es lo único que la distingue de
una voz clonada al listar, al intentar eliminarlas o al clonar sobre ellas.
`ensure_initialized()` corre en cada resolución de voz y deja el
`reference.qvoice` de `default` igual al embebido: si difiere, el de una
versión anterior, borra antes `speech/default/` y publica el embebido con
temporal y renombrado.

**Estructura de una voz clonada:**

```
<nombre>/
└── reference.qvoice        ← perfil binario con solo la huella de timbre (speaker embedding, x-vector); único archivo persistido
```

El audio de entrada (`--speech-reference`) se consume
para producir el perfil y no se copia al almacén: `reference.qvoice` es lo
único que el motor de síntesis consulta
(`VoiceStore::resolve`, `crates/avi-store/src/lib.rs`, que lo devuelve como
`VoiceReference` con su huella sha256): sin él, `avi_tts::resolve_voice_engine`
no encuentra la voz (`voice_not_found`). Toda voz se sintetiza con el modelo
Base (`qwen3-tts-0.6b-base`), que aplica solo la huella de timbre y deja la
prosodia al modelo. Sin el modelo Base provisionado, sintetizar con cualquier
voz (`default` incluida) sale con `model_missing` (exit 4; en el daemon, como evento `error` del stream de
`/synthesize` y `/dub`). `default` es una voz de fábrica *clonada*
(trae su propio `reference.qvoice` embebido en el binario,
`FACTORY_DEFAULT_QVOICE`, también con solo la huella de timbre). Se generó con la
ruta de clonación del producto a partir de `assets/audios/Speech Sampler.wav`
(~10 s), copiando al asset el `reference.qvoice` que deja en el almacén
`ai-voice-interconnector voice clone --no-daemon --name fabrica --speech-reference "assets/audios/Speech Sampler.wav"`
(con otro nombre porque `default` no se puede clonar).
Toda voz habla `es` y `en`: el idioma viaja siempre en la petición.

`avi_store::replace_voice` (`crates/avi-store/src/lib.rs`) prepara la referencia
en un temporal y la publica con `rename` (sin dejar un `.qvoice` parcial ante
fallo a mitad de copia).

---

## El progreso por stderr

`voice clone` abre con la línea de contexto `Clonación de la voz <nombre> · archivo <nombre> · local|daemon` (o `micrófono (máximo m:ss)` con `--mic`) y pinta sus etapas por stderr, numeradas `[n/N]` y agrupadas en las fases `Entrada` y `Voz`: `reading` (`Leyendo el audio…` y, al terminar, `Audio leído`; `capturing` con `--mic`: `Grabando…` y `Audio grabado`), `denoising` (`Eliminando el ruido…` y `Ruido eliminado`), `cloning` (`Clonando la voz…` y `Voz clonada`) y `saving` (`Guardando…` y `Voz guardada`); `voice remove` tiene la etapa única `removing` (`Borrando…`). Una etapa deja `✓ <participio>  <duración>` al terminar y la etapa en curso (`●`) se repinta debajo con el mismo formato de fila, con el gerundio y el detalle tras la duración; con `--mic`, la grabación muestra `● Grabando…  <t> · máximo m:ss · <medidor>` (con ` · Enter para detener` si no hay duración fija) y avisa si no se detectó voz. La clonación lleva el detalle `puede tardar varios minutos`. Las cuatro etapas son las mismas en la ruta directa y en la del daemon, sin sufijo de ruta; por el daemon la limpieza y el guardado llegan como eventos `progress` del stream, y el tiempo de `cloning` avanza también durante el clonado de la ruta directa. Un `⚠` (la referencia corta de menos de 5 s) sale bajo la etapa que lo causa. Cuando el comando solo tiene una etapa, como `voice remove`, esa etapa no deja su línea y queda solo el cierre. `--json` solo cambia stdout: stderr es el mismo con y sin él. `voice clone` cierra con `✓ Voz <nombre> clonada en <total>` y, con dos fases, el desglose `Entrada <t> · Voz <t>`; `voice remove` con `✓ Voz <nombre> borrada en <total>`; ambos por stderr, una sola vez. stdout queda vacío en texto.

`AVI_NO_PROGRESS=1` silencia solo las etapas por stderr: el contexto, el cierre, el envelope `--json` y los códigos de salida no cambian.

## Errores

| Condición | Subcomando | Exit code | `reason` |
|---|---|---|---|
| Nombre inválido (regex/longitud/`..`/separadores) | clone, remove | 2 | `invalid_voice_name` |
| Audio de referencia inexistente | clone | 3 | `audio_not_found` |
| Voz ya existe sin `--force` | clone | 6 | `voice_exists` |
| `--force` sobre una voz con audios sintetizados, sin terminal y sin `--yes` (no se cambia nada) | clone | 2 | `confirmation_required` |
| Modelo Base de clonado o modelo de limpieza no provisionados | clone (ruta local) | 4 | `model_missing` |
| Binario compilado sin la feature `native-denoise` | clone | 1 | `denoise_unsupported` |
| Referencia que no es un audio válido en un formato admitido (incluidos Opus, un contenedor con vídeo, un archivo vacío o corrupto, o una frecuencia de muestreo nula) | clone | 2 | `invalid_audio` |
| Fallo de E/S al leer la referencia | clone | 1 | `io_error` |
| `--mic` sin dispositivo de entrada predeterminado en el sistema | clone | 3 | `no_input_device` |
| `--mic` en un sistema sin backend de audio (en Linux, falta ALSA, `libasound.so.2`, o no define alguna función que se usa) | clone | 3 | `audio_backend_unavailable` |
| `--mic` terminó la captura sin ninguna muestra | clone | 2 | `empty_audio` |
| Otro fallo de la captura de `--mic`, no atribuible al entorno | clone | 10 | `transcription_failed` |
| Falla el motor de `avi_tts::clone_voice` o `replace_voice` (el mensaje termina con `Log del motor: <ruta>` a `data/logs/qwen3-tts_*.log`) | clone | 1 | `voice_clone_failed` |
| Daemon inalcanzable (inactividad / conexión fallida) en ruta `--daemon`/`Auto`-daemon | clone | 5 | `daemon_unreachable` |
| Error mapeado desde el body del daemon (ver tabla de la ruta daemon) | clone | 2/4/6/1 | según `reason` recibida |
| Voz de fábrica (`default`), con o sin `--force`, antes de abrir el micrófono o leer la referencia | clone | 2 | `cannot_clone_default` |
| Voz de fábrica (`default`) | remove | 2 | `cannot_remove_default` |
| Voz no encontrada | remove | 3 | `voice_not_found` |
| No hay terminal y falta `--yes` (no se borra nada; se pregunta siempre, tenga la voz audios sintetizados o no) | remove | 2 | `confirmation_required` |
| Fallo de E/S al borrar la voz o sus audios sintetizados | remove | 1 | `io_error` |
| Hay una operación de ciclo de vida en curso (el comando no llega a ejecutarse) | list, clone, remove | 17 | `lifecycle_locked` |
| `--daemon` o `--no-daemon` en `list`/`remove` (argumento desconocido), o juntos en `clone` | list, remove, clone | 2 | `usage_error` |

---

## Ejemplos

```bash
ai-voice-interconnector voice list
ai-voice-interconnector --json voice list
ai-voice-interconnector voice clone --name locutor --speech-reference ref.wav
ai-voice-interconnector voice clone -n locutor -s ref.wav --force
ai-voice-interconnector voice clone -n locutor -s ref.wav --force --yes   # sin preguntar, también borra sus audios sintetizados
ai-voice-interconnector voice clone --daemon -n locutor -s ref.wav   # exige daemon vivo; exit 5 si no responde
ai-voice-interconnector voice clone -n locutor --mic --duration 10 --no-daemon
ai-voice-interconnector voice clone -n locutor --mic                 # push-to-talk en TTY
ai-voice-interconnector voice clone --no-daemon -n locutor -s ref.wav  # fuerza ruta local, sin sondear el daemon
ai-voice-interconnector voice remove --name locutor
ai-voice-interconnector voice remove --name locutor --yes   # sin preguntar, también los audios sintetizados de la voz
```

---

## Muestras de salida

La línea de contexto, las etapas y el cierre van por stderr; `voice list` escribe su lista por stdout.

Las duraciones son orientativas: dependen del equipo.

```text
# voice clone --name muestra --speech-reference clip8.wav --no-daemon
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

# voice clone con una referencia de menos de 5 s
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

# voice clone --force --yes sobre una voz con audios sintetizados
Clonación de la voz muestra · archivo clip8.wav · local

Entrada → Voz

Se sobrescribirá la voz 'muestra' y se borrarán sus 1 audio sintetizado, grabados con su contenido anterior: con-muestra (~142,3 KB).
  %LOCALAPPDATA%\ai-voice-interconnector\data\voices\muestra (4,1 KB)
  %LOCALAPPDATA%\ai-voice-interconnector\data\speech\muestra (142,3 KB)

Entrada
  [1/4] ✓ Audio leído           0,0 s
  [2/4] ✓ Ruido eliminado       2,1 s

Voz
  [3/4] ✓ Voz clonada           1,3 s
  [4/4] ✓ Voz guardada          0,0 s
──────────────────────────────────────────────────
✓ Voz muestra clonada en 3,4 s · se borraron 1 audio sintetizado anterior
  Entrada 2,1 s · Voz 1,3 s

# voice clone --daemon
Clonación de la voz muestra-daemon · archivo clip8.wav · daemon

Entrada → Voz

Entrada
  [1/4] ✓ Audio leído           0,0 s
  [2/4] ✓ Ruido eliminado       2,1 s

Voz
  [3/4] ✓ Voz clonada           1,1 s
  [4/4] ✓ Voz guardada          0,0 s
──────────────────────────────────────────────────
✓ Voz muestra-daemon clonada en 3,3 s
  Entrada 2,2 s · Voz 1,1 s

# voice remove --name muestra-corta --yes
Borrado de la voz muestra-corta

Se borrará la voz muestra-corta:
  %LOCALAPPDATA%\ai-voice-interconnector\data\voices\muestra-corta (4,1 KB)
✓ Voz muestra-corta borrada en 0,0 s

# voice list
Voces:
  default (de fábrica)
  muestra
  muestra-corta
  muestra-json
```

Con `--json`, stdout lleva **solo** el envelope y stderr es el mismo que sin `--json`. Por ejemplo, `--json voice remove --name muestra-json --yes`:

```json
{
  "context": { "voice": "muestra-json" },
  "removed_speech": [],
  "schema_version": "7",
  "stages": [
    { "end_ms": 0, "phase": null, "stage": "removing", "start_ms": 0 }
  ],
  "status": "removed",
  "total_ms": 0,
  "voice": "muestra-json",
  "warnings": []
}
```

y `--json voice clone --name muestra-json --speech-reference clip8.wav --no-daemon`:

```json
{
  "context": { "file": "clip8.wav", "input": "file", "route": "local", "voice": "muestra-json" },
  "name": "muestra-json",
  "precomputed": false,
  "removed_speech": [],
  "schema_version": "7",
  "speech": "%LOCALAPPDATA%\\ai-voice-interconnector\\data\\voices\\muestra-json\\reference.qvoice",
  "stages": [
    { "end_ms": 0, "phase": "input", "stage": "reading", "start_ms": 0 },
    { "end_ms": 2100, "phase": "input", "stage": "denoising", "start_ms": 0 },
    { "end_ms": 3300, "phase": "voice", "stage": "cloning", "start_ms": 2100 },
    { "end_ms": 3300, "phase": "voice", "stage": "saving", "start_ms": 3300 }
  ],
  "status": "cloned",
  "total_ms": 3300,
  "warnings": []
}
```

Cancelar la confirmación de `voice remove` o de `voice clone --force` es un cierre especial: tras el separador, el propio comando escribe `Cancelado; no se ha borrado nada.` **por stderr y una sola vez**, sin cuerpo, y sale con 0. Con `--json` emite `status: "cancelled"` con `stages: []`; `voice clone` también emite `cloned` al terminar con éxito.
