# Especificación funcional y de diseño: clonación de voz desde archivo y micrófono en vivo

> **Estado**: implementada · **Repositorio**: `AI-Voice-InterConnector`

Este documento especifica funcional y técnicamente la extensión del comando
`voice clone` en el motor **AI Voice-InterConnector** para admitir captura de audio
en vivo desde el micrófono (`--mic`), completando la simetría con los comandos
`speech transcribe` y `speech dub`. Define los requisitos, el análisis de
alternativas, la arquitectura de ejecución, el manejo de errores y los criterios
de aceptación de la funcionalidad.

## Tabla de contenidos

- [1. Propósito](#1-propósito)
- [2. Alcance](#2-alcance)
- [3. Contexto del diseño](#3-contexto-del-diseño)
- [4. Glosario](#4-glosario)
- [5. Requisitos](#5-requisitos)
- [6. Decisiones de diseño](#6-decisiones-de-diseño)
- [7. Arquitectura y diseño técnico](#7-arquitectura-y-diseño-técnico)
- [8. Invariantes y reglas transversales](#8-invariantes-y-reglas-transversales)
- [9. Manejo de errores y códigos de salida](#9-manejo-de-errores-y-códigos-de-salida)
- [10. Estrategia de pruebas](#10-estrategia-de-pruebas)
- [11. Criterios de aceptación](#11-criterios-de-aceptación)
- [12. Documentación y contratos afectados](#12-documentación-y-contratos-afectados)
- [13. Referencias](#13-referencias)

---

## 1. Propósito

Habilitar la **clonación de voz directamente desde el micrófono del usuario**
mediante la CLI de `ai-voice-interconnector`, eliminando la fricción de requerir
un archivo de audio pregrabado: se aceptan WAV de cualquier formato, FLAC,
MP3, Ogg Vorbis y M4A, validados decodificándolos con el mismo decodificador
de referencias que usa el motor. La clonación solo debe usarse con voces de
las que se tiene permiso: ver el [aviso de uso ético y responsable](../../README.md#uso-ético-y-responsable).

La solución debe:

- reutilizar la infraestructura existente de captura de audio multiplataforma
  (`avi-audio` con `cpal`);
- mantener la estricta simetría de flags ya establecida en `speech transcribe` y
  `speech dub`: `[--speech-reference <archivo> | --mic]`;
- preservar la arquitectura del daemon y el protocolo IPC sin cambios en
  `DAEMON_SCHEMA_VERSION`;
- garantizar el mismo comportamiento y códigos de salida tanto en la ruta directa
  local (`--no-daemon`) como en la ruta acelerada por daemon (`--daemon` o `Auto`).

---

## 2. Alcance

### Dentro del alcance

- Extender el parser CLI (`VoiceCommands::Clone`) para aceptar un grupo
  mutuamente excluyente y requerido: `--speech-reference <archivo>` o `--mic`.
- Soportar el flag `--duration <segs>` (1..30 s), exclusivo de `--mic`.
- Soportar captura *push-to-talk* (Enter para finalizar) en terminal interactiva
  (TTY) cuando no se pase `--duration`, acotada por `MAX_CLONE_REFERENCE_SECS`
  (30 s); un `AVI_PUSH_TO_TALK_MAX_SECS` superior a 30 se rechaza.
- Rechazar `--mic` sin `--duration` en entornos no interactivos (no-TTY) con
  código de salida `2` (`InvalidInput`, `usage_error`).
- Enviar el audio capturado por micrófono a la ruta daemon (`POST /voices/clone`)
  codificado en base64 (`audio_b64`), sin mutar el protocolo IPC del daemon.
- Procesar el audio capturado por micrófono en la ruta local (`--no-daemon`)
  mediante `avi_tts::clone_voice` sobre un archivo temporal en scratch.
- Limpiar siempre el ruido de la referencia, venga del micrófono o de un
  archivo, antes de extraer el timbre, sin opción para pedirlo ni para evitarlo.
- Mantener la invariante de almacenamiento: el motor solo persiste la huella de
  timbre `reference.qvoice` en `<data_dir>/voices/<nombre>/`; ningún audio de
  referencia se conserva en `VoiceStore`. La ruta local usa scratch efímero con
  limpieza RAII.
- Actualizar pruebas de CLI (`cli_golden.rs`), pruebas unitarias y documentación
  de contrato (`CONTRACT.md` y `VOICE.md`).

### Fuera del alcance

- Capturar micrófono dentro del proceso daemon. El daemon es un servicio de fondo
  que puede correr desacoplado o headless; la captura de audio pertenece siempre
  al proceso CLI que interactúa con el usuario.
- Modificar la duración máxima de la referencia de clonado
  (`MAX_CLONE_REFERENCE_SECS = 30`).
- Streaming continuo de clonación durante la captura de audio: el modelo Base
  requiere el x-vector completo tras finalizar la grabación.
- Edición, recorte o reproducción previa interactiva del audio grabado antes de
  clonar en la CLI básica (se delega a capas de integración/plugins).

---

## 3. Contexto del diseño

### 3.1 Simetría en la CLI

El motor implementa captura por micrófono de forma homogénea en sus tres comandos de entrada de audio:

| Subcomando | Flag de archivo | Flag de micrófono | Soporta `--duration` | Estado |
| --- | --- | --- | --- | --- |
| `speech transcribe` | `--audio <archivo>` | `--mic` | Sí (exclusivo `--mic`) | Vigente |
| `speech dub` | `--audio <archivo>` | `--mic` | Sí (exclusivo `--mic`) | Vigente |
| `voice clone` | `--speech-reference <archivo>` | `--mic` | Sí (exclusivo `--mic`) | Vigente |

La simetría permite que los consumidores externos y los usuarios finales utilicen la misma convención de flags tanto para transcribir y doblar como para crear una voz a partir de micrófono o de archivo.

### 3.2 Infraestructura existente reutilizable

El motor ya cuenta con los componentes necesarios:

1. **`avi-audio` (`AudioService`)**:
   - `capture_mono_pcm(target_rate, secs, observer)`: captura una cantidad exacta de segundos a `target_rate` Hz (16, 24 o 48 kHz) mono int16.
   - `capture_mono_pcm_until_enter(target_rate, max_secs, observer)`: captura interactiva
     push-to-talk hasta pulsar Enter, con tope failsafe en segundos. `capture_mic_pcm`
  aplica el mapeo de errores compartido con los demás comandos de captura.
2. **`capture_mic_pcm()` en `src/main.rs`**:
   - Unifica la captura de micrófono y traduce fallos de hardware/dispositivo a
     `ExitCode::TranscriptionFailed` (10) o `ExitCode::InvalidInput` (2). En
     clonado, la ruta de archivo conserva el audio original: AVI lo decodifica
     para validar su formato, medir su duración y quitarle el ruido, y entrega
     al motor la copia limpia.
3. **`POST /voices/clone` en `avi-daemon`**:
   - Recibe `{ "name": String, "audio_b64": String, "force": bool }`.
   - Ya opera sobre bytes codificados en base64; no depende de rutas locales del
     cliente.
   - Limpia siempre la referencia. Un DPDFNet ausente produce el evento final
     `error/model_missing`; los errores tipados de la limpieza conservan `invalid_audio`,
     `io_error` o `denoise_failed` sin clasificar por el texto del mensaje.

---

## 4. Glosario

| Término | Definición |
| --- | --- |
| **`voice clone`** | Subcomando del motor que extrae el x-vector de timbre de un locutor y lo guarda en `reference.qvoice` con el arranque de la voz, que calcula con él. |
| **`reference.qvoice`** | Huella de timbre derivada y persistida en `<data_dir>/voices/<nombre>/`; el WAV de entrada no se almacena en `VoiceStore`. |
| **`speech_reference`** | Archivo WAV de entrada, cuya ruta se conserva en CLI al clonar. |
| **Push-to-talk** | Modo de grabación interactiva donde el sistema graba desde el micrófono hasta que el usuario pulsa Enter en la terminal. |
| **`MAX_CLONE_REFERENCE_SECS`** | Límite superior estricto para el audio de referencia de clonación (constante: 30 segundos). |
| **`AVI_PUSH_TO_TALK_MAX_SECS`** | Techo configurable. Si falta, clonado usa 30 s; otras capturas conservan el default general de 300 s. En clonado, un valor explícito mayor de 30 produce `audio_too_long` antes de abrir el dispositivo. |
| **`warm-on-clone`** | Proceso en segundo plano del daemon que precarga el modelo TTS con la voz recién clonada para eliminar la latencia de la primera síntesis: sintetiza un texto de calentamiento por la entrega en streaming y descarta el audio. |
| **`cpal`** | Backend de audio multiplataforma en Rust usado por `avi-audio` para interactuar con CoreAudio, ALSA o WASAPI. |

---

## 5. Requisitos

### 5.1 Requisitos funcionales

| Requisito | Descripción |
| --- | --- |
| **Grupo de entrada** | `voice clone` debe aceptar el grupo mutuamente excluyente y requerido `input`: `--speech-reference <archivo>` (`-s`) o `--mic`. |
| **Entrada ausente o duplicada** | Omitir tanto `--speech-reference` como `--mic`, o suministrar ambos simultáneamente, debe fallar con `ExitCode::InvalidInput` (2, `usage_error`). |
| **Flag `--duration`** | El flag `--duration <segs>` debe ser opcional y aceptarse únicamente junto a `--mic` (`conflicts_with = "speech_reference"`). Usarlo con `--speech-reference` debe fallar con exit 2 (`usage_error`). |
| **Rango de `--duration`** | `--duration=0` falla con exit 2 (`usage_error`); valores `> 30` fallan con exit 2 (`audio_too_long`). La duración es un objetivo de captura, no una cantidad exacta de muestras. Una grabación del micrófono de más de 30 s, a 48 kHz, se recorta; una captura más corta no se rellena. |
| **Grabación push-to-talk** | En terminal interactiva (TTY), `--mic` sin `--duration` debe iniciar grabación push-to-talk (hasta pulsar Enter o el menor techo entre 30 s y `AVI_PUSH_TO_TALK_MAX_SECS`). El techo de entorno se valida antes de abrir el dispositivo. |
| **Micrófono sin terminal** | En entorno no interactivo (no-TTY), `--mic` sin `--duration` debe abortar antes de resolver destino o abrir el micrófono con exit 2 (`usage_error`). |
| **Etapa de captura** | Al iniciar la grabación de micrófono, se debe mostrar por `stderr` la etapa `capturing` (con terminal, `● Grabando…  <t> · máximo m:ss · <medidor>` con el `●` en rojo; sin ella, `● Grabando… · máximo m:ss`), nunca permanecer en espera silenciosa. Si la grabación no contiene voz (el tramo de 100 ms más fuerte no supera −43 dBFS), se avisa sin interrumpir el comando. |
| **Captura vacía** | Si la captura de micrófono entrega cero muestras, debe salir con exit 2 (`empty_audio`); no se detecta ni rechaza silencio. |
| **Dispositivo de entrada** | Si el sistema no tiene dispositivo de entrada predeterminado, debe salir con exit 3 (`no_input_device`); si no tiene backend de audio, con exit 3 (`audio_backend_unavailable`); si el dispositivo de entrada falla por otra causa (sin permisos, error de backend `cpal` al abrir o durante la captura), con exit 10 (`transcription_failed`). |
| **Ruta daemon** | En la ruta daemon, archivo envía sus bytes originales (WAV, FLAC, MP3, Ogg Vorbis o M4A) y mic envía un WAV mono/int16 a 48 kHz codificado una vez desde PCM; ambos usan `audio_b64` en el `POST /voices/clone` existente. |
| **Ruta local** | En la ruta local, mic se escribe una vez a un `avi_process::scratch::temp_wav("avi_clone_mic_")` con guard RAII retenido durante clonado; archivo conserva la ruta original. En los dos casos el motor recibe la muestra limpia, en un temporal propio. |
| **Limpieza de la referencia** | La referencia se limpia siempre, una sola vez y a 48 kHz: en la CLI con destino local y en el servidor con destino daemon. El timbre se extrae de la señal limpia, a 24 kHz y sin nada de la original, porque el motor toma el ruido de la muestra por parte del timbre y lo repite en cada frase. Si la grabación suena apagada, la señal limpia recupera antes la claridad del habla media, porque el motor también copia eso; una muestra clara no cambia. Sin el modelo de limpieza sale con exit 4 (`model_missing`) y sin la feature `native-denoise` con exit 1 (`denoise_unsupported`), sin clonar con la muestra sin limpiar. |
| **Colisión de nombre y `--force`** | Se valida el nombre antes de capturar. Sin `--force`, `VoiceStore::exists` detecta la colisión antes de capturar o leer la referencia, en las dos rutas, porque la CLI y el daemon comparten el directorio de datos; el daemon conserva su comprobación como defensa. Con `--force`, re-clonar reemplaza la voz y sus audios sintetizados: si la voz tiene audios sintetizados, la CLI pide la confirmación destructiva antes de capturar, en las dos rutas, y sin terminal exige `--yes` (si falta, exit 2 `confirmation_required` sin cambiar nada). El reemplazo lo hace `avi_store::replace_voice`, que borra `speech/<voz>/` antes de publicar la referencia nueva. Una voz de fábrica (`default`) no se clona, con o sin `--force`: la CLI la rechaza tras validar el nombre con exit 2 `cannot_clone_default`, antes de abrir el micrófono o leer la referencia, y el daemon con `400` `cannot_clone_default`, porque su contenido es el asset embebido que la inicialización del almacén restituye. |
| **Envelope `--json`** | La salida JSON global (`--json`) debe mantener el envelope CLI `{"status": "cloned", "name": "<nombre>", "speech": "<ruta_qvoice>", "precomputed": bool, "removed_speech": ["<etiqueta>", ...], "context": {...}, "total_ms": N, "stages": [...], "warnings": [...], "schema_version": "7"}`. `precomputed` es obligatorio; `speech` puede pertenecer al filesystem del proceso que clonó. Este envelope no es el JSON protocolario del endpoint daemon. |

### 5.2 Requisitos no funcionales

| Requisito | Descripción |
| --- | --- |
| **Cero dependencias externas adicionales** | Reutilizar `avi-audio` y `cpal` existentes sin añadir crates nuevos. |
| **Estabilidad del protocolo IPC** | El clonado no altera el protocolo IPC del daemon ni su versión de esquema. El endpoint `POST /voices/clone` recibe `audio_b64`, que es audio de **entrada**; `/synthesize` y `/dub` entregan el audio de **salida** en eventos `audio`. |
| **Limpieza del WAV scratch** | El WAV scratch local se limpia por RAII en salidas controladas. Una terminación forzosa o un fallo del filesystem puede dejar residuos para el barrido posterior; el WAV no se guarda en `VoiceStore`. |
| **Lugar de la captura** | La captura ocurre en CLI; en destino daemon, el WAV se transmite al daemon mediante `POST /voices/clone`. No se conserva el WAV en `VoiceStore`; `reference.qvoice` sí es un dato derivado persistente. |
| **Paridad multiplataforma** | La captura mantiene el mismo contrato CLI; la disponibilidad de dispositivos y E2E se verifica en las plataformas accesibles. |
| **Coste de la conversión a base64** | La conversión PCM → WAV → base64 puede medirse como observación informativa; 20 ms no es un umbral de aceptación ni de CI. |

---

## 6. Decisiones de diseño

### 6.1 Captura de micrófono en el cliente

La captura reside en el proceso CLI (`avi-audio` con `cpal`) para acceder a la TTY del usuario y al contexto del dispositivo, enviando el audio codificado al daemon cuando aplica. Esto permite que el daemon funcione de forma desacoplada o headless sin abrir dispositivos de captura directamente.

### 6.2 Formato de paso al daemon

El CLI codifica el PCM mono capturado a 48 kHz a WAV en memoria y lo transmite en base64 (`audio_b64`) al endpoint existente `POST /voices/clone`. Esto preserva intacto el protocolo IPC y el contrato del daemon.

### 6.3 Interacción push-to-talk y duración

En terminales interactivas (TTY), la omisión de `--duration` activa el modo push-to-talk acotado por `MAX_CLONE_REFERENCE_SECS` (30 s). En entornos no interactivos (no-TTY), se exige `--duration` explícito (1..30 s) para evitar bloqueos desatendidos.

### 6.4 Duración de la referencia

La voz clonada no guarda el audio de referencia: `reference.qvoice` contiene un x-vector de 1024 valores, una huella del locutor de tamaño fijo que el motor usa en cada síntesis, y el arranque de la voz, que el motor calcula con esa huella. Por eso la duración de la referencia afecta a la calidad de la huella y al coste de la clonación, pero no a la latencia de la síntesis. La documentación del modelo Qwen3-TTS no fija una duración mínima para el modo x-vector, así que el mínimo recomendado se midió con datos propios. La validación por decodificación mide esa duración en cualquier formato admitido (WAV, FLAC, MP3, Ogg Vorbis o M4A) antes de clonar.

**Método.** La fuente es una grabación continua de la voz del autor, la misma de la que procede la voz `default`, mono, a 48 kHz y clonada sin limpiar el ruido, como la voz de fábrica vigente. Se midieron dos series de fragmentos, la A desde el inicio del habla y la B 15 s más tarde. Cada serie tiene 39 duraciones: de 0,1 a 1 s en pasos de 0,1 s y de 1 a 30 s en pasos de 1 s. Cada fragmento se clonó y su x-vector se comparó, por similitud coseno, con el de la referencia de 30 s de su serie. Tres puntos repetidos (0,5, 3 y 30 s) dieron archivos `.qvoice` idénticos byte a byte, así que la clonación es determinista y cada punto es una medida única.

**Criterio, fijado antes de medir.** El mínimo recomendado es la duración más corta a partir de la cual las dos series quedan, en todos los puntos siguientes, con una similitud de al menos 0,995 frente a la referencia de 30 s.

![Similitud coseno del x-vector frente a la referencia de 30 s, según la duración de la referencia, en las dos series](img/clonacion-duracion-referencia.png)

| Duración | Serie A | Serie B |
| --- | --- | --- |
| 0,1 s | 0,8927 | 0,9135 |
| 0,5 s | 0,9471 | 0,9664 |
| 1 s | 0,9770 | 0,9868 |
| 2 s | 0,9848 | 0,9909 |
| 3 s | 0,9930 | 0,9949 |
| 4 s | 0,9941 | 0,9965 |
| 5 s | 0,9955 | 0,9974 |
| 10 s | 0,9986 | 0,9990 |
| 15 s | 0,9993 | 0,9996 |
| 20 s | 0,9997 | 0,9997 |
| 30 s | 1,0000 | 1,0000 |

**Resultado.** La huella cambia deprisa por debajo de 1 s y se aplana a partir de unos 3 s. La serie B cumple el criterio desde 4 s y la serie A desde 5 s, así que **la duración mínima recomendada de la referencia es de 5 s de habla continua**. Por encima de 10 s la huella es prácticamente la de 30 s (similitud de al menos 0,9986), de modo que una referencia más larga apenas la mejora. El motor clona incluso con 0,1 s, pero la huella resultante se aleja de la de una referencia larga. El resultado coincide con la indicación de Alibaba Cloud para su servicio de clonación de Qwen: al menos 5 s de lectura continua y clara, con 10-20 s como duración recomendada.

**Máximo.** `MAX_CLONE_REFERENCE_SECS` se mantiene en 30 s. Pasados los 10 s la huella ya no mejora de forma apreciable, y una referencia más larga solo encarece la clonación y aumenta el riesgo de incluir ruido, pausas o cambios de micrófono en el promedio.

**Alcance de la medición.** Una sola voz, la del autor, y una grabación limpia. Con referencias más ruidosas, o de otros locutores, la curva puede desplazarse. La similitud coseno mide la estabilidad de la huella, no la calidad percibida de la voz sintetizada.

---

## 7. Arquitectura y diseño técnico

### 7.1 Definición del Parser CLI (`clap`)

En `src/main.rs`, la estructura `VoiceCommands::Clone` se actualiza:

```rust
#[derive(Subcommand)]
enum VoiceCommands {
    /// Listar voces registradas
    List,
    /// Clonar una voz desde audio de referencia o micrófono
    #[command(group(
        clap::ArgGroup::new("clone_input")
            .required(true)
            .multiple(false)
            .args(["speech_reference", "mic"])
    ))]
    Clone {
        #[arg(short, long)]
        name: String,
        /// Audio de referencia de habla (WAV, FLAC, MP3, Ogg Vorbis o M4A; mutuamente excluyente con --mic)
        #[arg(short = 's', long, group = "clone_input")]
        speech_reference: Option<String>,
        /// Capturar audio de referencia directamente desde el micrófono
        #[arg(long, group = "clone_input")]
        mic: bool,
        /// Duración fija de grabación en segundos; solo válido con --mic (máx 30 s)
        #[arg(long, conflicts_with = "speech_reference")]
        duration: Option<u64>,
        /// Sobrescribir una voz existente con el mismo nombre (borra también sus audios sintetizados)
        #[arg(short, long)]
        force: bool,
        /// No pedir confirmación al borrar los audios sintetizados de la voz sobrescrita
        #[arg(long, short)]
        yes: bool,
        /// Limpiar ruido de fondo antes de clonar (solo con `native-denoise`)
        #[cfg(feature = "native-denoise")]
        #[arg(long)]
        denoise: bool,
        #[command(flatten)]
        routing: Routing,
    },
    /// Eliminar una voz clonada y sus audios sintetizados guardados
    Remove { ... },
}
```

### 7.2 Flujo de ejecución unificado

```text
voice clone --name <nombre> [--speech-reference <wav> | --mic [--duration <N>]]
  │
  ├─ 1. Construir el nombre de voz (VoiceName::parse, rechaza también . y ..) ── fallo → exit 2 (invalid_voice_name)
  ├─ 2. Archivo: conservar precedencia de validaciones actual. Mic: validar nombre, duration=0 / >30, techo PTT (>30 → audio_too_long) y no-TTY antes de abrir dispositivo.
  ├─ 3. No-TTY sin duration → usage_error antes del probe. Resolver destino una vez; en las dos rutas, colisión si !force (voice_exists) y, con force y audios sintetizados guardados, confirmación destructiva (confirmation_required sin terminal ni --yes)
  ├─ 4. Capturar mic a 48 kHz, recortar >30 s y codificar una vez; archivo intacto
  ├─ 5. Destino daemon: capturar antes de POST; el servidor conserva su comprobación de colisión como defensa y reemplaza con replace_voice; sin fallback a local
  ├─ 6. Clonado local: mic se escribe en avi_process::scratch::temp_wav; archivo usa su ruta original
  ├─ 7. Denoise único: CLI en ruta local; daemon con denoise:true para ejecución del servidor
  ├─ 8. avi_tts::clone_voice y avi_store::replace_voice (referencia nueva y borrado de los audios sintetizados anteriores); JSON CLI con status "cloned", name, speech, precomputed, removed_speech, las claves comunes (context, total_ms, stages, warnings) y schema_version
  │
  └─ 8. Cierre y Emisión:
        ├─ Salida humana: cierre "✓ Voz <nombre> clonada en N s" tras las etapas Lectura (o Grabación), Clonación y Guardado
        └─ Salida JSON global (--json, antes de `voice`): { "status": "cloned", "name": "...", "speech": "...", "precomputed": bool, "removed_speech": [...], "context": {...}, "total_ms": N, "stages": [...], "warnings": [...], "schema_version": "7" }
```

La tabla de errores de archivo valida en este orden: nombre, límite de referencia, routing/modelo y después comprobación de existencia/lectura según destino. Las guardas de micrófono no alteran ese orden.

### 7.3 Preparación de la fuente para clonación

La preparación de micrófono reutiliza `capture_mic_pcm` en `src/main.rs`; el audio de archivo se decodifica solo para validarlo (formato, duración y muestras) y el motor recibe el archivo original sin reempaquetar:

```rust
// Nombre validado antes de preparar la fuente.
// Para micrófono: validar duration y AVI_PUSH_TO_TALK_MAX_SECS; en no-TTY sin duration, usage_error precede al probe y a la captura.
let use_daemon = route_to_daemon(routing.mode(), &client).await?;

if !force {
    ensure_voice_does_not_exist(&name)?; // Colisión antes de capturar, en las dos rutas.
} else if has_speech(&name)? {
    confirm_voice_replacement(&name, yes)?; // Los audios sintetizados se van con el contenido anterior.
}

let (speech_path, daemon_audio, mic_scratch) = if mic {
    let capture_rate: u32 = if denoise { 48_000 } else { 24_000 };
    let mut pcm = capture_mic_pcm(capture_rate, duration, avi_core::MAX_CLONE_REFERENCE_SECS, observer).await?;
    truncate_clone_pcm(&mut pcm, capture_rate); // Máximo 30 s, sin rellenar capturas cortas.
    let wav = avi_audio::encode_pcm_mono_wav(&pcm, capture_rate)?;
    if use_daemon {
        (None, Some(wav), None) // El daemon recibe bytes desde memoria.
    } else {
        let guard = avi_process::scratch::temp_wav("avi_clone_mic_")?;
        std::fs::write(guard.path(), wav)?;
        (Some(guard.path().clone()), None, Some(guard)) // El guard vive hasta terminar el clonado.
    }
} else {
    let path = std::path::PathBuf::from(speech_reference.expect("clap garantiza una fuente"));
    (Some(path), None, None) // El archivo conserva ruta y bytes originales.
};
```

### 7.4 Codificación WAV y despacho al daemon

Para evitar escribir temporales innecesarios en disco cuando se usa la ruta daemon con `--mic`, el PCM capturado se codifica como WAV mono directamente en un buffer de memoria:

```rust
fn encode_pcm_mono_wav(pcm: &[i16], sample_rate: u32) -> Result<Vec<u8>, hound::Error> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut cursor = std::io::Cursor::new(Vec::new());
    let mut writer = hound::WavWriter::new(&mut cursor, spec)?;
    for &sample in pcm {
        writer.write_sample(sample)?;
    }
    writer.finalize()?;
    Ok(cursor.into_inner())
}
```

`clone_via_daemon` se actualiza para aceptar los bytes del audio (`audio_bytes: &[u8]`):

```rust
async fn clone_via_daemon(
    client: &reqwest::Client,
    name: &str,
    audio_bytes: &[u8],
    force: bool,
    progress: &mut PhaseProgress,
) -> Result<(String, String, bool), CliError> {
    progress.phase("cloning", CLONE_PHASES.cloning); // fila «Clonando la voz…» con el detalle «puede tardar varios minutos», la misma que la ruta directa
    let audio_b64 = base64::engine::general_purpose::STANDARD.encode(audio_bytes);
    let payload = serde_json::json!({
        "name": name,
        "audio_b64": audio_b64,
        "force": force,
    });
    let client_addr = lifecycle::daemon_stop::resolve_client_addr(&effective_data_dir()?);
    let fut = client
        .post(format!("http://{}/voices/clone", client_addr))
        .json(&payload)
        .send();
    let resp = tokio::time::timeout(std::time::Duration::from_millis(1500), fut)
        .await
        .map_err(|_| {
            CliError::new(
                ExitCode::DaemonUnreachable,
                "daemon_unreachable",
                format!("Daemon inalcanzable en {} (timeout 1500ms)", client_addr),
            )
        })?
        .map_err(|e| {
            CliError::new(
                ExitCode::DaemonUnreachable,
                "daemon_unreachable",
                format!("Daemon inalcanzable en {}: {}", client_addr, e),
            )
        })?;
    if !resp.status().is_success() {
        return Err(daemon_error_from_response(resp).await);
    }
    let val: Value = consume_ndjson_stream(resp, StreamResult::Clone, progress).await?;
    let cloned_name = val["name"].as_str().ok_or_else(|| {
        CliError::new(ExitCode::Error, "daemon_protocol_error", "Falta campo 'name'")
    })?;
    let cloned_speech = val["speech"].as_str().ok_or_else(|| {
        CliError::new(ExitCode::Error, "daemon_protocol_error", "Falta campo 'speech'")
    })?;
    let precomputed = val["precomputed"].as_bool().ok_or_else(|| CliError::new(ExitCode::Error, "daemon_error", "El daemon no devolvió 'precomputed' en la clonación."))?;
    let removed_speech = string_array(&val["removed_speech"]).ok_or_else(|| CliError::new(ExitCode::Error, "daemon_error", "El daemon no devolvió 'removed_speech' en la clonación."))?;
    Ok((cloned_name.to_string(), cloned_speech.to_string(), precomputed, removed_speech))
}
```

---

## 8. Invariantes y reglas transversales

1. **Mutua exclusión estricta**: `--speech-reference` y `--mic` nunca pueden coexistir en la misma invocación (garantizado por el grupo `clap::ArgGroup`).
2. **Límites del micrófono**: `--duration` > 30 falla con exit 2 (`audio_too_long`). Push-to-talk queda limitado por el menor entre 30 s y `AVI_PUSH_TO_TALK_MAX_SECS`; el PCM por encima de `30 * capture_rate` muestras (30 s) se recorta y las capturas cortas no se rellenan.
3. **No-TTY seguro**: Ejecutar `--mic` sin `--duration` en entornos desatendidos (CI, tuberías, cron) falla inmediatamente en fase de validación con exit 2 sin bloquear ni abrir el micrófono.
4. **Almacenamiento**: El audio de referencia no se almacena en `VoiceStore`; solo persiste `reference.qvoice`. En local, el WAV scratch del micrófono se elimina mediante RAII en salidas controladas. Una terminación forzosa o fallo del filesystem puede dejar residuos.
5. **Compatibilidad total del Daemon**: El endpoint `POST /voices/clone` sigue validando la duración máxima decodificando la referencia recibida y aplicando el tope de cuerpo por el peor caso sin comprimir de un formato admitido.
6. **Colisión y reemplazo**: la comprobación se rige por `VoiceStore::exists` y ocurre antes de capturar en las dos rutas. Con `--force`, la voz y sus audios sintetizados se reemplazan juntos (`replace_voice`), con la confirmación de `voice remove` si hay audios sintetizados. No existe una política especial de reserva de nombres factory para clone.

---

## 9. Manejo de errores y códigos de salida

| Condición | Origen | Código de salida | Reason JSON | Mensaje / Comportamiento |
| --- | --- | --- | --- | --- |
| Sin `--speech-reference` ni `--mic` | Parser clap | `2` | `usage_error` | Mensaje de ayuda clap. |
| Ambos `--speech-reference` y `--mic` | Parser clap | `2` | `usage_error` | Argumentos mutuamente excluyentes. |
| `--duration` con `--speech-reference` | Parser clap | `2` | `usage_error` | `--duration` solo es válido con `--mic`. |
| `--duration` > 30 s o techo PTT configurado > 30 s | Validación | `2` | `audio_too_long` | «La duración de grabación supera el límite máximo de clonado (30 s).» |
| `--mic` sin `--duration` en no-TTY | Validación | `2` | `usage_error` | «`--mic` necesita `--duration` cuando no hay una terminal.» |
| Nombre de voz ilegal | Validación | `2` | `invalid_voice_name` | «Nombre de voz inválido: ...» |
| Voz ya existe sin `--force` | `VoiceStore` | `6` | `voice_exists` | «La voz '...' ya existe (usa `--force` para sobrescribirla).» |
| Archivo `--speech-reference` ausente | Filesystem | `3` | `audio_not_found` | «El audio de referencia '...' no existe.» |
| Sin dispositivo de entrada predeterminado | `avi-audio` | `3` | `no_input_device` | «No hay dispositivo de entrada predeterminado» |
| Sin backend de audio (en Linux, falta ALSA) | `avi-audio` | `3` | `audio_backend_unavailable` | «No hay audio en este sistema: falta la librería ...» |
| Otro fallo de hardware / mic cerrado | `avi-audio` | `10` | `transcription_failed` | «Fallo de captura de audio: ...» |
| Captura vacía (0 muestras) | `avi-audio` | `2` | `empty_audio` | «No se capturaron muestras de audio; el micrófono no entregó datos» |
| Modelo Base no provisionado | `avi-tts` | `4` | `model_missing` | «El modelo Base de clonado TTS no está provisionado. Ejecuta 'setup'.» |
| Daemon inalcanzable (vía daemon) | IPC client | `5` | `daemon_unreachable` | «El daemon no responde.» |
| Error interno de clonado | `evolutivex-voice-engine` | `1` | `voice_clone_failed` | «Fallo al clonar la voz: ...» |

---

## 10. Estrategia de pruebas

### 10.1 Pruebas unitarias PCM y WAV

- `crates/avi-audio/src/lib.rs`: round-trip PCM→WAV verifica cabecera (16 kHz y 24 kHz)/mono/int16 y muestras; la guarda vacía se prueba sin dispositivo.
- `src/main.rs`: recorte a `30 * sample_rate` muestras (24 kHz y 48 kHz), exacto sin cambio y menor sin padding; round-trip PCM→WAV→base64 a 24 kHz y benchmark de 30 s informativo ignorado.

### 10.2 Pruebas de parser e integración (`tests/cli_golden.rs`)

- Mantener sin cambios las pruebas de regresión de archivo, incluido `voice clone -n test -s audio.wav`.
- Verificar `--mic --duration 10` mediante el parser y las guardas previas; la captura real queda para E2E con dispositivo.
- En ejecución no-TTY, verificar que `voice clone -n test --mic` sin duración falla antes de abrir el dispositivo.
- Verificar que `voice clone -n test` (sin -s ni --mic) es rechazado con error clap.
- Verificar que `voice clone -n test -s audio.wav --mic` es rechazado por exclusión mutua.
- Verificar que `voice clone -n test -s audio.wav --duration 10` es rechazado por conflicto.

### 10.3 Pruebas E2E por recursos disponibles

La matriz se ejecuta en cada host y plataforma accesibles con micrófono, modelos y binario provisionados. La latencia PCM→WAV→base64 es una observación, no una puerta CI. Registrar explícitamente las rutas y plataformas no ejecutadas.

- **Parser CLI**: cubrir fuente requerida/exclusiva y `--duration` con archivo, incluidas las cuatro claves del envelope versionado cuando se usa `--json`.
- **Guardas sin dispositivo**: no-TTY sin duración y duración 0 salen con `usage_error`; duración 31 sale con `audio_too_long`, bajo `--daemon` y `--no-daemon`, antes de probe/captura.
- **`voice clone --name invalido# --mic --duration 5`**: Verificar que sale con exit `2` (`invalid_voice_name`) antes de capturar audio.
- **Colisión**: sembrar una voz clonada y verificar exit `6` antes de captura, por las dos rutas; las voces factory no son una regla adicional de colisión.
- **Re-clonado con audios sintetizados**: sembrar una voz con un audio sintetizado y verificar que `--force` sin terminal ni `--yes` sale con exit `2` (`confirmation_required`) sin cambiar nada, por las dos rutas.
- La captura real y la clonación con modelos son E2E por plataforma y recurso; las pruebas deterministas inspeccionan parser, WAV codificado y el payload del daemon con los helpers ya existentes.

---

## 11. Criterios de aceptación

| Criterio | Dado | Cuando | Entonces |
| --- | --- | --- | --- |
| **Ayuda del grupo de entrada** | La CLI `ai-voice-interconnector` | Se ejecuta `voice clone --help` | La ayuda documenta el grupo `[--speech-reference <archivo> \| --mic]` y `--duration`. |
| **Micrófono sin terminal ni duración** | Un entorno no-TTY (CI / pipe) | Se ejecuta `voice clone --name v1 --mic` sin `--duration` | Sale con exit `2` (`usage_error`) antes de abrir el micrófono. |
| **Duración excesiva** | Una invocación con duración excesiva | Se ejecuta `voice clone --name v1 --mic --duration 31` | Sale con exit `2` (`audio_too_long`) sin capturar audio. |
| **Ambas fuentes** | Ambas fuentes suministradas | Se ejecuta `voice clone --name v1 -s ref.wav --mic` | Sale con exit `2` (`usage_error`) por exclusión mutua. |
| **`--duration` con archivo** | `--duration` con archivo | Se ejecuta `voice clone --name v1 -s ref.wav --duration 10` | Sale con exit `2` (`usage_error`) por incompatibilidad de flags. |
| **Grabación interactiva** | TTY y dispositivos/modelos disponibles | Se ejecuta `voice clone --name v1 --mic` | Anuncia `capturing`, termina con Enter o el menor límite efectivo y completa el clonado. La E2E se ejecuta solo en hosts con dispositivo. |
| **Captura de duración fija** | Una captura fija de 5 s | Se ejecuta `voice clone --name v1 --mic --duration 5` | La duración es objetivo; el PCM resultante se limita a 30 s (`30 * capture_rate` muestras), no se rellena y alimenta el flujo convergente de clonado. |
| **Voz existente sin `--force`** | Una voz existente en el store | Se clona con `--mic` sin `--force`, por cualquier ruta | Sale con exit `6` (`voice_exists`) antes de grabar. |
| **Re-clonado con audios sintetizados** | Una voz ya existente con audios sintetizados guardados | Se clona con `--mic --force --yes` por daemon | Sobrescribe la voz, borra sus audios sintetizados (`removed_speech` los nombra) e inicia warm-on-clone (exit 0); la siguiente síntesis de la voz recarga el residente. Sin terminal y sin `--yes` sale con exit `2` (`confirmation_required`) sin grabar ni cambiar nada. La ruta local no mantiene un residente que precalentar. |
| **Salida `--json`** | El flag global `--json` | Se ejecuta `ai-voice-interconnector --json voice clone --name v1 --mic --duration 5` | Stdout contiene únicamente el envelope CLI `{ status: "cloned", name, speech, precomputed, removed_speech, context, total_ms, stages, warnings, schema_version }`; `speech` puede apuntar al filesystem del proceso que clonó. |
| **Ruta local explícita** | La ruta local explícita | Se ejecuta `voice clone --name v1 --mic --duration 5 --no-daemon` | Genera `reference.qvoice`, elimina temporales de scratch y emite `precomputed: false`. |
| **Limpieza de la referencia** | El modelo de limpieza provisionado | Se clona desde un archivo o con `--mic` | La muestra se procesa con DPDFNet y, si suena apagada, recupera su claridad antes de la extracción de x-vector. |
| **Dispositivo de entrada ausente o inaccesible** | Un sistema sin dispositivo de entrada predeterminado, o con uno inaccesible | Se ejecuta `--mic` | Sin dispositivo sale con exit `3` (`no_input_device`); con uno inaccesible, con exit `10` (`transcription_failed`); en ambos casos con mensaje descriptivo. |
| **Scratch tras clonación local** | Una clonación local completada con `--mic` | Se inspecciona el scratch tras una salida controlada | Existe `<data_dir>/voices/v1/reference.qvoice` y se limpió el WAV scratch; terminación forzosa o fallo filesystem puede dejarlo para barrido posterior. |
| **Paridad entre archivo y captura** | Audio pregrabado (en cualquier formato admitido) y captura del mismo locutor, con modelos y dispositivo disponibles | Se clonan y sintetizan mediante ambas rutas | Mismo contrato y síntesis funcional; no se espera identidad de las tomas ni igualdad binaria de `.qvoice`. |

---

## 12. Documentación y contratos afectados

| Documento | Ubicación | Modificación |
| --- | --- | --- |
| **`CONTRACT.md`** | `docs/CLI/CONTRACT.md` | Actualizar la tabla de flags de `voice clone` para incluir `--mic` y `--duration`, y documentar las reglas de validación en §3 y §12. |
| **`VOICE.md`** | `docs/CLI/commands/VOICE.md` | Añadir ejemplos de uso de `voice clone --mic`, push-to-talk y `--duration`. |
| **`README.md`** | `README.md` | Mencionar la capacidad de clonar directamente desde el micrófono en la sección de características. |
| **`CHANGELOG.md`** | `CHANGELOG.md` | Registrar la adición de `--mic` en `voice clone`. |

---

## 13. Referencias

- `AI-Voice-InterConnector/docs/CLI/CONTRACT.md` §3 (Grupo speech y voice) y §12 (Contratos externos).
- `AI-Voice-InterConnector/docs/CLI/commands/VOICE.md` — Comando `voice clone`.
- `AI-Voice-InterConnector/docs/CLI/commands/SPEECH.md` — Implementación de `--mic` en `transcribe` y `dub`.
- `AI-Voice-InterConnector/crates/avi-audio/src/lib.rs` — Servicio de captura `AudioService`.
- `EvolutiveX-Agents/docs/specs/VOICE_CLONING.md` — Especificación contraparte desde la perspectiva del plugin.
- [Qwen3-TTS (QwenLM)](https://github.com/QwenLM/Qwen3-TTS) — Modo `x_vector_only_mode` y clonación «de 3 segundos».
- [Alibaba Cloud Model Studio: voice cloning](https://www.alibabacloud.com/help/en/model-studio/qwen-tts-voice-cloning) — Requisitos del audio de referencia: 10-20 s recomendados, máximo 60 s y al menos 5 s de lectura continua.
