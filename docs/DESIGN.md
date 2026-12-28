# Diseño del sistema AI Voice-InterConnector (Rust + Qwen3-TTS)

## Tabla de contenidos

- [Resumen ejecutivo](#resumen-ejecutivo)
- [Arquitectura](#arquitectura)
- [Estructura del proyecto](#estructura-del-proyecto)
- [Entry point `src/main.rs`](#entry-point-srcmainrs)
- [Motor Qwen3-TTS 0.6B (Rust)](#motor-qwen3-tts-06b-rust)
- [Traducción cross-lingual (OPUS-MT tc-big / CTranslate2)](#traducción-cross-lingual-opus-mt-tc-big--ctranslate2)
- [Transcripción STT (Parakeet TDT v3 int8 / ort)](#transcripción-stt-parakeet-tdt-v3-int8--ort)
- [Limpieza de ruido](#limpieza-de-ruido)
- [Flujo de síntesis](#flujo-de-síntesis)
- [UX de audio interactivo](#ux-de-audio-interactivo)
- [Salida en terminal](#salida-en-terminal)
- [Modelo de voces](#modelo-de-voces)
- [Comandos CLI](#comandos-cli)
- [Compilación Rust (cargo)](#compilación-rust-cargo)
- [Extensibilidad](#extensibilidad)
- [Referencias](#referencias)

## Resumen ejecutivo

AI Voice-InterConnector es un sistema de voz con IA **100% local** en español e inglés: transcripción con Parakeet TDT 0.6B v3, síntesis con clonación de voz sobre **Qwen3-TTS 0.6B** (las voces clonadas se sintetizan con el modelo Base), traducción con OPUS-MT tc-big y traducción de voz a voz con `speech dub`. El usuario puede clonar su propia voz a partir de ~10 segundos de audio y generar narración de alta calidad.

El [diseño de la interfaz gráfica y el doblaje continuo](specs/GRAPHICAL_USER_INTERFACE_DESIGN.md) describe el estado vigente de esa funcionalidad: la interfaz ya está implementada (pantallas de preparación, captura y revisión, canales WebSocket de sesión y vídeo, almacén de sesiones, comando `app` y exportador de versiones en cola). La arquitectura de este documento corresponde al sistema CLI/daemon, que la interfaz comparte.

- **Licencia**: MPL-2.0 (código del proyecto, copyleft a nivel de archivo); modelo y dependencias conservan sus licencias (MIT/BSD/Apache), salvo la traducción OPUS-MT tc-big (CC-BY-4.0) y el motor de síntesis (propietario, redistribuible sin modificar)
- **Idiomas**: español (`es`) e inglés (`en`)
- **Clonación**: referencia de voz vía archivo (`--speech-reference`) o micrófono en vivo (`--mic`; ~10 s recomendados, máximo 30 s)
- **Parámetros del modelo**: 0.6B (Qwen3-TTS)
- **Hardware**: CPU (matrices densas con Accelerate en macOS y con un núcleo propio del motor en Linux y Windows) — inferencia local sin APIs externas

---

## Arquitectura

```
┌──────────────────────────────────────────────────────────────┐
│  CLI: ai-voice-interconnector (binario Rust, clap)           │
└───────────────┬───────────────────────────────┬──────────────┘
                │ despacho directo              │ despacho vía daemon
                │ (--no-daemon, o Auto sin      │ (--daemon, o Auto si
                │  daemon que responda)         │  GET /health responde)
                │                               ▼
                │               ┌──────────────────────────────────────┐
                │               │  Daemon (Axum, 127.0.0.1:8765)       │
                │               │  mismo binario con `daemon serve`;   │
                │               │  mantiene los motores calientes      │
                │               └───────────────┬──────────────────────┘
                ▼                               ▼
┌──────────────────────────────────────────────────────────────┐
│  Motores (en el proceso que despacha: CLI o daemon)          │
│                                                              │
│  ┌────────────────────────────────────────────────────────┐  │
│  │ TTS: Qwen3-TTS residente (subproceso nativo            │  │
│  │ evolutivex-voice-engine, HTTP en loopback, puerto      │  │
│  │ efímero)                                               │  │
│  │  · toda voz    → qwen3-tts-0.6b-base (Base)            │  │
│  │    (--load-voice <qvoice>)                             │  │
│  └────────────────────────────────────────────────────────┘  │
│  ┌──────────────────────────┐  ┌──────────────────────────┐  │
│  │ STT: Parakeet TDT v3     │  │ Traducción: tc-big es↔en │  │
│  │ (ort load-dynamic,       │  │ (CTranslate2 vía ct2rs,  │  │
│  │  en proceso)             │  │  en proceso)             │  │
│  └──────────────────────────┘  └──────────────────────────┘  │
└──────────────────────────────┬───────────────────────────────┘
                               ▼
┌──────────────────────────────────────────────────────────────┐
│  Audio: cpal (WASAPI / CoreAudio / ALSA) en el lado del CLI  │
└──────────────────────────────────────────────────────────────┘
```

El binario expone el CLI (`src/main.rs` + crates) y gestiona el daemon HTTP en `127.0.0.1:8765` por defecto (`lifecycle::daemon_stop::default_addr()`, que aplica `AVI_DAEMON_PORT`, `0` = efímero; su reserva es `lifecycle::daemon_stop::DEFAULT_ADDR`, en `crates/avi-lifecycle/src/daemon_stop.rs`, la fuente única de la que también la toma el lanzador). Los modelos se provisionan vía `ai-voice-interconnector setup` en la **caché exclusiva de la aplicación** (`models_cache_dir()`: `%LOCALAPPDATA%\ai-voice-interconnector\cache\models` en Windows, `~/Library/Caches/ai-voice-interconnector/models` en macOS, `$XDG_CACHE_HOME/ai-voice-interconnector/models` en Linux) y `data_dir()` por SO (con override `AVI_DATA_DIR` por instancia; sin él, resolución idéntica). Solo si el usuario define `HF_HUB_CACHE` o `HF_HOME` esa raíz pasa a ser compartida.

## Estructura del proyecto

```
AI-Voice-InterConnector/
├── src/
│   └── main.rs                         # CLI (clap), dispatch daemon/directo, handle_*
├── crates/
│   ├── avi-core/                       # Tipos, exit codes, json emitter
│   ├── avi-audio/                      # AudioService (cpal, hound)
│   ├── avi-tts/                        # Qwen3TtsEngine, GenerationOptions, resident
│   ├── avi-shared/                     # Fuente única de rutas y canonicalización (la consumen los crates directamente)
│   ├── avi-term/                       # Núcleo de presentación en terminal: paleta, formatos, línea de etapa, catálogo de etapas, indicador de fases y ayuda de la CLI en español (`cli_spanish`, tras la feature `cli`)
│   ├── avi-process/                    # Flags de creación de procesos y borrado diferido (Windows); sondas de loopback; escritura atómica de registros
│   ├── avi-store/                      # VoiceStore, SpeechStore, ModelStore (hf-hub; progreso por observador, sin dibujo; cache_dir propio; los pines `MODEL_REVISIONS` viven en avi-shared)
│   │   └── assets/default/             # reference.qvoice de la voz de fábrica `default` (huella de timbre), embebido
│   ├── avi-daemon/                     # Servidor HTTP del daemon (axum), rutas gráficas /app y generación de versiones
│   ├── avi-session/                    # Sesión en vivo: segmentación, recorrido voz→voz (SegmentPipeline), reloj de reproducción, exportador y cola de generación
│   ├── avi-stt/                        # ParakeetEngine (ort, load-dynamic)
│   ├── avi-translation/                # Ct2TranslationEngine (CTranslate2/ct2rs)
│   ├── avi-lifecycle/                  # Motor del ciclo de vida: install, uninstall, cleanup, doctor, recibo, bloqueo, PATH; medición de la transferencia de cada modelo en la provisión
│   ├── denoise/                        # Limpieza de ruido DPDFNet de todo audio que entra y de archivos de audio y vídeo (native-denoise)
│   └── xtask/                          # tooling Rust: release, cask, licenses, gates de deriva, bootstrap, package, clean
├── web/                                # Interfaz gráfica (Preact + TypeScript + Vite): pantallas de preparación, captura y revisión; se compila con `cargo xtask ui` y se incrusta tras la feature `app`
│   └── src/                            # protocol/ (cliente del protocolo v1), audio/ (captura y reproducción), screens/, review/
├── packaging/
│   ├── bundle-manifest.json            # Lista canónica de archivos del bundle (la validan self install y cargo xtask package)
│   ├── pins.json                       # Versiones fijadas del toolchain y de las dependencias nativas (lo consume cargo xtask doctor)
│   └── bootstrap/                      # Los dos one-liners del release, únicos ejecutados antes de que exista el binario
│       ├── install.sh                  # Linux + macOS (POSIX sh)
│       └── install.ps1                 # Windows (PowerShell 5.1+ y 7+)
├── vendor/                             # Copias vendorizadas y parches [patch.crates-io]
│   ├── alsa-sys-0.4.0/                 # Parche dlopen para Linux sin ALSA estático
│   ├── cmake-0.1.58/                   # Soporte CMake para builds nativos
│   ├── ct2rs-0.10.0/                   # CTranslate2 con runtime C++/OpenMP enlazado
│   ├── hf-hub-1.0.0/                   # Descarga HF con hardlinks en Windows
│   └── onednn-src-0.1.15/              # oneDNN estático
├── tests/
│   ├── cli_golden.rs                   # Harness dorado del CLI
│   ├── contract_conformance.rs         # Conformidad del contrato que se lee de docs, fixtures y código
│   ├── self_install_contract.rs        # Contrato de self install (recibo, bloqueo, integracion de PATH)
│   ├── test_classes.rs                 # Regla de clases de pruebas: ninguna se omite en silencio
│   └── bootstrap/                      # bats (openssl s_server) + Pester (Serve.ps1) de los dos bootstrap
├── Cargo.toml                          # Workspace Rust (version = X.Y.Z, espejo de src/main.rs)
├── Cargo.lock
├── rust-toolchain.toml                 # Versión de Rust fijada para desarrollo y CI
├── .circleci/config.yml                # Pipeline Rust (cargo test/build + publish-release)
└── docs/                               # ver el índice en README.md#documentación
```

> Las voces de **fábrica** `default` están embebidas en el binario (`crates/avi-store/assets/default/`) y se materializan en `data_dir()/voices/default/` en `VoiceStore::ensure_initialized()`, que también las reinstala, con sus audios sintetizados borrados, cuando el binario trae otra versión. Las voces de **usuario** viven en `data_dir()/voices/<nombre>/` (user-data-dir por SO).

> Las **sesiones en vivo** viven en `data/sessions/<id>/` (`session.json`, `original.pcm`, `video.<ext>`, `live-output.pcm` y `events.jsonl`), sin audio sin limpiar una vez terminadas, y los MP4 exportados en la carpeta Vídeos del usuario (`AI Voice-InterConnector/<id de sesión>/`), fuera de la propiedad del programa: ni `cleanup` ni la desinstalación los tocan.

## Entry point `src/main.rs`

`src/main.rs` es el **punto de entrada único** del binario. Usa `clap` para parsear los subcomandos (`version`, `devices`, `translate`, `voice`, `speech`, `daemon`, `app`, `setup`, `cleanup`, `self`, `doctor`) y hace dispatch a los crates (`avi-tts`, `avi-store`, etc.) o al daemon vía HTTP. Es también la **fuente de verdad de la versión** (`const VERSION = "X.Y.Z"`, espejo de `Cargo.toml` y `tests/golden/cli_version.json`).

En desarrollo se invoca como `cargo run -- <args>` o `./target/release/ai-voice-interconnector <args>`.

## Motor Qwen3-TTS 0.6B (Rust)

| Aspecto | Detalle |
|---------|---------|
| **Modelo** | `qwen3-tts-0.6b-base` (síntesis y clonado) |
| **Licencia** | Propietaria, con permiso para redistribuirlo sin modificar (binario de `evolutivex-voice-engine`) / Apache-2.0 (pesos del modelo) |
| **Parámetros** | 0.6B |
| **Clonación de voz** | referencia de voz vía archivo (`--speech-reference`) o micrófono (`--mic`; ~10 s recomendados, máximo 30 s); se guardan solo la huella de timbre y el arranque de la voz (sin transcripción) |
| **Inferencia** | CPU (binario de `evolutivex-voice-engine` fijado en `packaging/pins.json` y aprovisionado en `engine-bundle/`) |
| **Opciones de generación** | `GenerationOptions::production()` temp 0.45 (la del motor) seed 4 (`PRODUCTION_SEED`, primera toma; las regeneraciones de `--play` lo sustituyen con `with_seed_override`) |

Ver `crates/avi-tts/src/lib.rs` para el contrato de invocación: el residente se lanza como `-d <modelo Base> --serve <puerto> --host 127.0.0.1 -j 4 --watch-stdin --load-voice <qvoice>` (siempre con la voz, `default` incluida), y el clonado por proceso local como `-d <modelo Base> --ref-audio <original> --save-voice <out> -j 4 --watch-stdin`, donde el motor recibe el archivo de referencia tal cual llegó (WAV, FLAC, MP3, Ogg Vorbis o M4A) o la salida del denoise si se pidió. El idioma del producto (`es`, `en`) viaja como token y `avi-tts` lo traduce al nombre que entiende el motor (`Spanish`, `English`); un token desconocido es error. El residente sirve una sola voz y atiende una petición a la vez —AVI las serializa—, y el idioma viaja en todas las peticiones, así que la síntesis no depende del idioma de la voz. El texto de un error del motor es informativo —el campo `error` llega al usuario en español— y no es contrato: el contrato de AVI es el `reason` de su salida `--json`.

**Entrega en streaming.** Toda síntesis usa `POST /v1/tts/stream` del residente, que entrega PCM s16le de 24 kHz mono por partes: el primer fragmento es de 2 fotogramas (160 ms de audio; un fotograma son 80 ms) y los siguientes de 4. `avi-tts` los entrega a quien llama (`synthesize_streaming`) o los acumula en un WAV (`synthesize_to_wav`); una respuesta que se corta sin su fragmento final de tamaño cero es `SynthesisTruncated`, nunca un audio corto válido. Cuatro fotogramas por fragmento dejan un hueco de ~0,12 s tras el primer fragmento, frente a ~0,58 s con 10, a cambio de un 4 % de factor de tiempo real. El reproductor incremental (`StreamPlayer`, en `avi-audio`) convierte cada fragmento a la tasa del dispositivo con el remuestreador antialias de la sesión en vivo, porque interpolar en línea recta apaga los agudos y añade otros falsos, y espera 300 ms de audio en cola antes de sonar, lo que cubre el hueco entre el primer y el segundo fragmento (medido en 0,12–0,19 s); si la cola se vacía con la entrega en curso, pausa y reanuda al recuperar el colchón, y cuenta un corte (`stalls`). `first_audio_ms` son los milisegundos desde que se abre la etapa de síntesis hasta la primera muestra entregada al dispositivo, e incluyen la espera de turno, el calentamiento del motor y la carga de la voz; `latency_ms` cuenta desde que el comando tiene toda su entrada hasta esa misma muestra. Por el daemon, el audio viaja en eventos `audio` del flujo NDJSON. La CLI abre el dispositivo de salida antes de pedir la síntesis y, si esta falla con la voz ya sonando, corta la reproducción y termina con error.

**Precisión del residente.** El motor tiene un único perfil de precisión, siempre activo; AVI no lo elige.

El hijo residente y el de clonado reciben `TMP`, `TEMP` y `TMPDIR` apuntando al scratch de AVI, y el número de hilos va solo en `-j` (4, la constante `ENGINE_THREADS`).

**Clonación solo con la huella de timbre.** El motor solo toma de la referencia su x-vector, de modo que toda voz clonada (la de fábrica y las del usuario) guarda en su `reference.qvoice` esa huella y el arranque que el motor calcula con ella (80 códigos de su ambiente, sin habla), sin transcripción, códigos de la grabación ni idioma: la clonación no depende del STT y es igual con o sin `native-stt`. El perfil vigente (versión 8, 4276 bytes) añade la compensación de ritmo que fija el motor al clonar; su `lang_id` es 0 en toda voz clonada. Al abrirse el almacén se eliminan las voces de usuario con perfil incompatible o ausente, junto con sus locuciones y con un único aviso con sus nombres, porque el motor las rechazaría al cargarlas y no se pueden convertir sin su audio original. La síntesis arranca el residente sobre el modelo Base con `--load-voice`, único modelo del motor; la falta del modelo Base es `model_missing` (exit 4). El idioma lo fija cada petición de síntesis. La voz de fábrica `default` es la voz `default` incorporada en el motor, clonada de `assets/audios/Speech Sampler.wav` (~10 s) sin limpiar la referencia, con el idioma sin declarar. El `--watch-stdin` es una divergencia propia del motor respecto al upstream y es lo que ata su vida a la de quien lo lanzó: el lanzador mantiene abierta la tubería de su entrada estándar y el motor termina solo al cerrarse.

**Resolución del binario y de los modelos.** `avi-tts` busca el binario del motor por capas y se queda con la primera que lo halla: la variable `QWEN3_TTS_BIN` (si está definida debe apuntar a un archivo existente), la raíz del bundle junto al ejecutable instalado (`evolutivex-voice-engine[.exe]`) y, en desarrollo, `engine-bundle/` bajo el directorio de trabajo. El directorio de pesos sigue un orden análogo: la variable `QWEN3_TTS_BASE_MODEL_DIR` (modelo `qwen3-tts-0.6b-base`) y el snapshot no vacío de la raíz de modelos de AVI. Ningún modelo vive junto al binario, ni en el bundle ni en `engine-bundle/`. Así `daemon start` calienta desde cualquier directorio de trabajo, sin `QWEN3_TTS_BIN`, cuando se usa el binario instalado. El orden vive en `resolve_binary` y `resolve_base_model_dir` (`crates/avi-tts/src/lib.rs`).

## Traducción cross-lingual (OPUS-MT tc-big / CTranslate2)

Subsistema `crates/avi-translation` que traduce `es<->en` antes de la síntesis (`--source-language`/`--target-language` en `speech say`/`synthesize`) o de forma aislada (`translate`). Usa los derivados int8 de OPUS-MT tc-big de Tatoeba-MT (CC-BY-4.0; equivalentes a `Helsinki-NLP/opus-mt-tc-big-cat_oci_spa-en` y a `Helsinki-NLP/opus-mt-tc-big-en-es`), convertidos a CT2 desde el checkpoint Marian y publicados en `CristianRojaas/opus-mt-tc-big-es-en-ct2-int8` y `CristianRojaas/opus-mt-tc-big-en-es-ct2-int8`; `setup` solo los descarga. Traduce con el haz fijado explícitamente a 1 y la marca de fin de frase la añade el tokenizador SentencePiece al codificar (sin texto añadido a la fuente): por oraciones en lotes para un texto completo y, en la sesión en vivo, por continuación con las dos unidades anteriores como contexto.

## Transcripción STT (Parakeet TDT v3 int8 / ort)

Subsistema `crates/avi-stt` que transcribe WAV vía `speech transcribe` (audio→texto). Usa `ParakeetEngine` vía `ort` `load-dynamic` (ONNX Runtime 1.28.0) con 4 artefactos acotados (`encoder-model.int8.onnx`, `decoder_joint-model.int8.onnx`, `nemo128.onnx`, `vocab.txt`), incluido por defecto (setup base).

El reconocedor recibe el idioma que se habla en todos sus usos: `speech transcribe`, `speech dub`, el daemon y la sesión en vivo. El modelo original de NVIDIA no lo admite y lo elige solo en las últimas capas del codificador; con ruido de sala o audios largos escribía en inglés grabaciones en español. El modelo que fija el programa tiene una entrada `language` que lo corrige solo en los tramos que se alejan del idioma indicado. La ficha del modelo explica cómo se midió.

El decodificador elige en cada cuadro la opción más probable y no revisa lo que decide. Eso pierde frases enteras por dos causas, y cada una tiene su corrección:

- **Arranque perdido por poco.** Si la primera sílaba pierde por muy poco frente al silencio, el decodificador calla hasta la frase siguiente. Tras 0,96 s sin texto vuelve al cuadro en que una pieza estuvo más cerca de escribirse, si su probabilidad llegó a 0,1, y sigue desde ella una sola vez. Conserva lo que sale si a esa pieza le siguen al menos 4 con una probabilidad media de 0,6. Con umbrales más bajos se inventaba texto en tramos con solo ruido.
- **Estado arrastrado tras una pausa.** Con el estado de antes de una pausa puede callar durante frases que el codificador sí entendió. Tras 2 s sin texto empieza de nuevo, como al principio de un audio.

Con `--word-timestamps`, el resultado conserva además `words: [{word, start_sec, end_sec}]`. El motor reconstruye las palabras a partir de los tokens SentencePiece (el separador `▁` marca el inicio de palabra) y de los frames del encoder TDT, expresando los tiempos en segundos desde el inicio del audio. El texto completo sigue siendo la salida principal; las marcas permiten alinear texto y audio para subtítulos, resaltados, búsqueda o análisis. Con texto, `words` nunca es vacía.

## Limpieza de ruido

**Todo audio que entra se limpia, siempre y con una sola configuración.** La transcripción, el doblaje, la clonación de voces, la sesión en vivo y `speech denoise` usan el mismo limpiador (`df::DpdfCleaner`, en el crate `denoise`): DPDFNet de dos bloques a 48 kHz, por tramas y en un hilo. Recibe el audio en bloques de cualquier tamaño y da el mismo resultado con un archivo entero que con un micrófono, con 100 ms de retraso como máximo y tantas muestras de salida como de entrada. No hay presets, ajustes ni opción para pedirlo: la configuración salió de medir, no de elegir. Entrega dos señales alineadas:

- **La voz limpia**, para oír, para guardar y para crear voces. El motor de voz toma lo que quede de ruido en la muestra por parte del timbre y lo repite en cada frase, así que la muestra no conserva nada del original.
- **La voz limpia con un 30 % de la original**, solo para el reconocedor. La limpia pura borra rasgos que el reconocedor necesita y lo empeora; con ese 30 % comete menos errores que con cualquiera de las dos por separado.

**Una muestra de voz apagada recupera su claridad antes de crear la voz.** El motor copia cómo suena la grabación, no solo el timbre: si al micrófono le falta la zona de 1,6 a 5 kHz, la voz creada sale velada y áspera en cada frase. Tras la limpieza, `clarity` compara el espectro de la muestra, por tercios de octava, con el del habla media (Byrne y otros, 1994, tabla II) y, si a esa zona le faltan de media más de 4 dB, la lleva hacia él desde 315 Hz; desde 7 dB, del todo. No corrige más de 20 dB ni las bandas vacías, y conserva el volumen.

- **Una voz clara no se toca.** De 24 personas con dos grabaciones cada una, a 22 no les faltan más de 3,1 dB en ninguna.
- **Con voces apagadas,** en 8 personas la zona de 1,6 a 4 kHz de la voz creada sube 7,4 dB. En otras 10, con la coloración de un micrófono apagado añadida a su voz, la huella queda a la mitad de distancia de la original (0,0121 → 0,0058). La aspereza no aumenta en ninguno de los dos grupos.
- **Con ruido a 5 dB** además de la coloración, las pausas de la voz creada siguen en silencio (−79 dB).

**La red se ejecuta con código propio, no con ONNX Runtime.** Un motor genérico la recorre como 476 operaciones por cada 10 ms de audio y gasta casi todo el tiempo en gestionarlas y mover datos; en la sesión en vivo, esa memoria y esa caché se las quitaba al sintetizador y lo retrasaba. `df::net` hace las mismas cuentas de una vez:

- **Seis tramas juntas (60 ms).** Cada capa pasa las seis antes de la siguiente, así que sus pesos se traen de memoria una vez y no seis. A cambio hay que esperar a juntarlas, que son hasta 50 de los 100 ms de retraso.
- **Pesos en 16 bits,** tal como se descargan, y compartidos por todos los limpiadores del mismo modelo. Se convierten a 32 al entrar en cada cuenta.
- **Dos formas de las mismas cuentas,** una por procesador: AVX2 (con FMA y F16C) en x64 y NEON en ARM64. La red se escribe una sola vez sobre un tipo de ocho números. Solo cambia el redondeo: frente al modelo original, la diferencia queda más de 70 dB por debajo de la señal en las dos. Las pruebas las comparan con una tercera, sin instrucciones especiales, que el programa no incluye.

Limpiar cuesta unos 0,06 s de un núcleo por segundo de audio en el equipo de referencia (AMD Ryzen 7 5825U). Si la limpieza no está disponible, la operación falla con su motivo y nunca sigue con el audio sin limpiar. `avi-core` declara el contrato (`DenoiseModel` y `NoiseCleaner`), de modo que `avi-session` no depende del modelo.

### Archivos de audio y vídeo por CLI

La única ruta pública de limpieza de archivos es `ai-voice-interconnector speech denoise`. El subcomando local usa el pipeline DPDFNet del crate `denoise` para archivos de audio y para extraer, limpiar y remuxar la pista de audio de vídeo; copia el primer stream de vídeo sin procesar la imagen. No crea un endpoint del daemon ni un binario raíz paralelo.

El feature `native-denoise` contiene esta capacidad y forma parte de `full`. El modelo DPDFNet se provisiona con `setup`; FFmpeg se localiza desde el paquete verificado de AVI, nunca mediante una búsqueda de `PATH`: el ejecutable integrado debe declarar versión 6 o superior, con o sin el prefijo de `git describe` de los builds de Linux. La salida conserva los canales de la entrada, cada uno limpiado por separado, y su volumen se ajusta hacia −16 LUFS, el nivel habitual de la voz en la web; el códec y el bitrate dependen solo de la extensión.

El `--json` global emite un único envelope con el resultado de cada archivo (`files`), el resumen del lote (`summary`) y las claves comunes del envelope, apto para scripting. La referencia de opciones, compatibilidad, errores y ejemplos está en [`docs/CLI/commands/SPEECH.md`](CLI/commands/SPEECH.md#speech-denoise) y el contrato normativo en [`docs/CLI/CONTRACT.md`](CLI/CONTRACT.md#speech-denoise-limpieza-local-de-archivos).

## Flujo de síntesis

```
1. Usuario: ai-voice-interconnector speech say --text "Hola" -v mi_voz
                     │
                     ▼
2. CLI parsea args y prepara la síntesis con prepare_synthesis, en el orden
   «invocación → almacén → recursos»: construye VoiceName (y Label en
   synthesize), comprueba que la voz exista y aplica la CollisionPolicy; solo
   después comprueba el modelo o el daemon. Resuelve la voz con
   VoiceStore::resolve → VoiceReference (ruta de reference.qvoice + huella
   sha256), o None si la voz no tiene reference.qvoice
                     │
                     ▼
3. Qwen3TtsEngine::synthesize_streaming(texto, VoiceProfile { name, reference }, GenerationOptions con idioma, cancelación, destino de los fragmentos) → resolve_voice_engine
   - default → VoiceReference (reference.qvoice embebido en el binario)
   - clonada → VoiceReference con reference.qvoice
   - sin reference.qvoice → VoiceNotFound
   El residente se reutiliza solo si la voz resuelta es igual a la que tiene
   cargada: la misma identidad de contenido. Si no, o si
   no hay residente o está degradado, el motor arranca uno (2 a 6 s) y lo
   avisa a quien llama con `SynthesisStep::LoadingVoice` justo antes y con
   `SynthesisStep::Synthesizing` cuando el residente está sano; el daemon lo
   anuncia por el wire como `progress{loading_voice}` y la CLI como el detalle
   `cargando la voz` de la fila de la etapa de síntesis
                     │
                     ▼
4. Residente HTTP en loopback (puerto efímero anotado en `daemon.pid`), único camino de síntesis:
   `POST /v1/tts/stream` con fragmentos de hasta 10 fotogramas, que el motor hace crecer desde 2 y 4 fotogramas según un calendario fijo (entrega en streaming)
                     │
                     ▼
5. Fragmentos PCM → StreamPlayer (cpal), que suena con 300 ms de colchón, y/o
   acumulados en un WAV (hound) que se guarda con avi_store::persist_locution,
   que comprueba la identidad de la voz y aplica la CollisionPolicy; el
   desenlace es un SynthesizeOutcome (success, skipped o discarded)
                     │
                     ▼
6. Usuario escucha habla en español con voz clonada
```

## UX de audio interactivo

Dos capacidades necesitan interacción con la persona en la terminal: la captura por voz sin duración fija (`speech transcribe --mic` y `speech dub --mic` sin `--duration`, **push-to-talk**: graba hasta que se pulsa Enter) y la revisión de la toma sintetizada (`speech synthesize --play`, un menú de cuatro opciones en lugar de reproducir y persistir de forma incondicional). El comportamiento observable (flags, matriz de `--mic`, bucle de `--play`, revalidación de colisión, errores y exit codes) lo fijan [CONTRACT §4](CLI/CONTRACT.md#4-síntesis-y-el-bucle-de---play) y [`speech`](CLI/commands/SPEECH.md); aquí quedan los principios y el diseño de implementación.

### Principios

- **P1 — Validación previa pura.** Toda guarda (TTY, exclusión de flags, incompatibilidad con `--json`) se evalúa antes de abrir dispositivos, sintetizar o transcribir: un caso rechazado nunca produce efectos secundarios.
- **P2 — Nunca panic por ruta alcanzable.** Una precondición violada es siempre un `CliError` con exit code de dominio.
- **P3 — Separación de canales.** Avisos, menús y prompts van a stderr; stdout queda para el payload de datos y para los mensajes finales de confirmación en modo humano (como el aviso de descarte al salir del bucle `--play`).
- **P4 — TTY como guarda de interactividad.** Push-to-talk y el bucle `--play` solo se habilitan con stdin en terminal; sin TTY el comportamiento es determinista o un error de uso explícito, nunca un cuelgue esperando entrada que no llegará.
- **P5 — Exit codes canónicos.** Sin códigos nuevos.
- **P6 — Captura siempre client-side.** El micrófono está en la máquina del cliente: incluso en modo daemon el CLI captura el PCM y lo envía. Push-to-talk no toca el daemon.
- **P7 — Salvaguardas audibles.** Cualquier salvaguarda que altere el flujo (techo de duración, aviso al grabar) se comunica por stderr al ocurrir; nunca deja a la persona sin señal ni contamina el payload.

### Captura push-to-talk (`crates/avi-audio`)

`capture_mono_pcm_until_enter(target_rate, max_secs, observer)` convive con `capture_mono_pcm(target_rate, duration_secs, observer)`. Ambas comparten el post-procesado (mono, remuestreo a `target_rate` Hz: 16, 24 o 48 kHz, i16) en el helper privado `finish(recorded, channels, sample_rate, target_rate)` y producen el mismo formato; difieren solo en el disparador de fin: dormir la duración fija frente a esperar una línea de stdin. El callback de `cpal` llena el buffer en su hilo de audio mientras otro hilo lee stdin y avisa por un canal; la espera aplica un deadline con `recv_timeout`, de modo que la lectura bloqueante no impide el techo.

La grabación con micrófono, de duración fija o con push-to-talk, mantiene viva la etapa de captura: con terminal muestra la fila `● Grabando…  <t> · máximo m:ss · <medidor>` (con el `●` en rojo, el tiempo en la columna común y el máximo y el medidor de nivel en el detalle) y, si se para con Enter, ` · Enter para detener`; sin terminal escribe una vez `● Grabando… · máximo m:ss`. La biblioteca de audio no escribe en la terminal: informa de su progreso a un observador (`CaptureObserver`) que la CLI traduce a la línea de la etapa.

El techo es el menor entre el que fija quien llama (`max_secs`) y `AVI_PUSH_TO_TALK_MAX_SECS`. Al alcanzarlo la captura se detiene sola, avisa por stderr y devuelve lo grabado: no es error. Un valor inválido de la variable se rechaza como `usage_error` antes de abrir el micrófono.

### Selector de captura (`src/main.rs`)

Las rutas de captura de `transcribe`, `dub` y `voice clone`, a 48 kHz, directas y vía daemon, convergen en `capture_mic_pcm(target_rate, duration, max_secs, observer)`: `Some(d)` captura de duración fija y `None` push-to-talk (ambas con la etapa de captura viva y su contador avanzando durante la grabación) (solo alcanzable en TTY por las guardas previas, sin `expect` en la rama mic). La captura corre dentro de `tokio::task::spawn_blocking` para no bloquear el reactor durante la espera de Enter. Ctrl-C durante la grabación lo atiende el manejador global de señales del CLI, sin tratamiento específico.

### Bucle de revisión (`src/main.rs`)

`synthesize_play_loop(...)` recibe la primera toma (WAV temporal, que ya sonó mientras se sintetizaba) más el contexto (voz, etiqueta, política de colisión, almacenes, referencia resuelta de la voz, texto final) y devuelve una decisión; su llamador, `play_menu_loop`, resuelve la opción 3 con una implementación del rasgo `PlayResynthesizer` (`LocalResynthesizer` o `DaemonResynthesizer`) que produce una toma nueva, reproducida en streaming mientras se sintetiza, sobre el mismo temporal. La ruta directa y la del daemon comparten el bucle, que vive en el cliente porque la reproducción y los prompts son client-side. La re-síntesis re-despacha la síntesis por la misma vía que el camino no interactivo, de modo que traducción y daemon se heredan sin lógica especial. La toma se conserva en el cliente para las opciones 1 y 2. Al aceptar, el audio sintetizado se guarda con `avi_store::persist_locution`, que recomprueba en el punto de guardar la identidad de la voz (`voice_changed`) y aplica la política de colisión (`label_exists` con `Fail`). Las precondiciones (`--play` con `--json`, `--play` sin TTY, `--play` con `--skip-existing`) se validan en la invocación, antes de sintetizar.

Invariantes de eficiencia: la opción 1 no re-sintetiza; la opción 3 sintetiza exactamente una vez; la toma suena mientras se sintetiza (la primera y cada regeneración), el menú no la repite al entrar, y la reproducción del archivo ocurre solo en cada `1`, nunca en `2` ni `4`.

### Verificación

Las guardas no interactivas (`--mic` sin `--duration` y sin TTY, `--duration` sin `--mic`, `--play` con `--json`, `--play` sin TTY) se cubren con golden tests en `tests/cli_golden.rs`, que corren sin TTY. Las rutas interactivas (push-to-talk activo, techo `AVI_PUSH_TO_TALK_MAX_SECS`, las opciones del bucle `--play`, la colisión al aceptar y los conteos de síntesis por secuencia) requieren terminal y persona, y se validan según [MANUAL-VALIDATION §9](MANUAL-VALIDATION.md#9-rutas-interactivas-de-audio-push-to-talk-y---play).

### No-objetivos

- No reintroducir el endpoint `/voices/precompute` ni otra superficie de daemon: la captura push-to-talk y el bucle `--play` son client-side (P6).
- No cambiar el formato de audio, el pipeline de traducción ni los exit codes canónicos.

## Salida en terminal

Convenciones del texto para personas. No alcanzan al envelope `--json`, que es contrato máquina y conserva sus literales. El núcleo de presentación es el crate `avi-term`: es el único sitio que da formato a duraciones, tamaños y plurales, emite color, gestiona la línea de etapa y dibuja las etapas, y todos los comandos lo usan.

- **Flujos.** stdout lleva solo resultados, en cuanto existen: los textos transcritos o traducidos, las listas, los planes de `--dry-run`, la ruta del archivo generado y, con `--json`, el envelope. Stderr lleva la cabecera, las etapas, el cierre, los planes que preceden a una confirmación, las preguntas, los avisos y los errores.
- **`--json` solo cambia stdout.** Stderr lleva lo mismo con y sin `--json`: la cabecera, las etapas `[n/N]`, los avisos, el separador y el cierre. Con stdout fuera de la terminal, los resultados `│` salen además por stderr con su etiqueta (por ejemplo `Transcripción:`), para que un log redirigido (`2> log`) los conserve.
- **Estructura.** Cada comando con etapas abre con una cabecera que dice qué hará y por qué ruta (`Doblaje es → en · voz default · archivo a.wav · daemon`), sigue con un mapa de fases si hay dos o más, agrupa las etapas bajo su fase, separada de lo anterior por una línea en blanco, con numeración `[n/N]` si hay dos o más, pinta toda etapa con una sola forma de fila (`[n/N] <símbolo> <texto>  <duración> · <detalle>`, con el gerundio en curso y el participio al terminar, la duración en una columna fija cuyo ancho reserva el registro al declarar el recorrido, y el nombre del elemento como texto en las listas de modelos y archivos; la única excepción es la etapa `downloading` de los modelos en una terminal ancha, que pinta un bloque de tabla repintado en el sitio en lugar de una fila por modelo, entre dos líneas en blanco y sin la regla de 50 `─` tras ella), escribe un separador de 50 `─` y cierra con `✓ <acción> en <duración total>`, con el desglose por fase debajo. Las etapas transitorias (validación, envío al daemon, espera de turno) no dejan línea. Cuando un comando solo tiene una etapa de trabajo, queda el cierre sin numeración. La cabecera se escribe tras validar la invocación y el almacén y antes del primer acceso a recursos, de modo que esos errores salen sin ella. Un fallo no deja línea `✓`. El respiro lo decide una sola función del registro (`line::blank_needed`): una línea en blanco separa dos bloques siempre que ya se haya escrito algo y lo último no sea otra línea en blanco ni el separador; la aplican la cabecera, el título de fase, el plan de una confirmación y el cierre. Los avisos, el `Error:` con su `Solución:` y las líneas de un plan se ajustan al ancho de la terminal, con la continuación alineada bajo el texto y sin partir rutas ni URLs; sin terminal van en una sola línea.
- **El indicador es el dueño de su línea.** `PhaseProgress` (`avi-term`) es el único escritor de secuencias de control de línea del workspace. Ninguna otra función imprime en esa línea: cuando el producto necesita escribir, **cede** la línea (`yield_line`) y la vuelve a tomar al continuar (`reclaim`). Por eso una etapa nunca queda pegada a lo que se escribe después. No hay línea en blanco inicial.
- **Símbolos.** `●` etapa en curso (con terminal se repinta con su duración; sin terminal se anuncia una vez y deja un latido cada 10 s), `✓` hecha, `○` omitida (con el hueco de la duración en blanco y el motivo en la columna del detalle), `✗` fallida, `│` resultado y `⚠` aviso. La grabación (`● Grabando…  <t> · máximo m:ss · <medidor>`) y la reproducción mantienen vivo su contador. El reloj de la etapa, el de la actividad del daemon y el del cierre salen del mismo indicador, de modo que las cifras cuadran entre sí, y avanzan también durante el trabajo bloqueante de las rutas directas.
- **Avisos.** Cada `⚠` cuelga de la etapa que lo causa. Solo si no hay ninguna etapa el aviso sale como `Aviso: …`.
- **Cancelación e interrupción.** Una cancelación no deja cuerpo tras el separador: solo `Cancelado; no se ha borrado nada.` (destructivas) o `Cancelado.` (las demás), escrito con `avi_term::line::special_closing`. Ctrl+C deja `✗ <texto>  <duración> · interrumpido` (con el nombre del modelo o del archivo si la etapa es de lista), el separador y `Interrumpido en <duración>`, y sale con el código 130.
- **Color.** Verde para `✓`, rojo para `Error:`, `✗` y el `●` de la grabación, amarillo para `⚠`, atenuado para `○`, duraciones y detalles y negrita para los resultados. Solo se emite si el flujo concreto es una terminal, `NO_COLOR` no está definida o está vacía y la consola acepta secuencias ANSI. `AVI_NO_PROGRESS` (cualquier valor no vacío) silencia solo las etapas.
- **Errores.** Todo error en texto sale como `Error: <mensaje>.` y, si su `reason` tiene remedio en la tabla única, `Solución: <orden>.`. El texto de las bibliotecas no aparece en la salida de texto: viaja en el campo `detail` del error, que sale en `--json` (` Detalle: …`) y en el registro de trazas.
- **Duraciones, tamaños y plurales.** Una sola función de duraciones: `0,7 s` y `12,4 s` por debajo de 60 s, `2 min 35 s` desde 60 s y `1 h 02 min` desde 1 h (`m:ss` solo para el contador de grabación). Los tamaños (escala decimal, un decimal con coma: `5,9 GB`) salen de `avi_term::fmt::bytes`, también en las barras. Los plurales concuerdan (`avi_term::fmt::count`: `1 ruta`, `2 rutas`) y nunca llevan paréntesis. En el vocabulario, «audio sintetizado» sustituye a cualquier otra denominación del audio que el producto genera.
- **Confirmación.** La pregunta termina con un espacio, para que la respuesta no quede pegada, y nombra lo que se borra o hace: `¿Borrar lo indicado? [s/N] ` (destructivas) y `¿Instalar el programa? [S/n] ` (no destructivas). La formula solo `confirm::ask`; el estado de la cancelación se dice una vez, en el cierre especial.
- **Simulación.** Toda simulación (`--dry-run`) escribe la cabecera, el plan por stdout (o, con `--json`, dentro del envelope `planned`) y cierra con `✓ Simulación completada · no se ha borrado nada`.
- **Planes.** El plan de `cleanup` y el de `self uninstall` salen de una única función de composición por operación (`plan_lines`), la misma para la simulación y para la confirmación. Cada ruta aparece una vez, con su categoría en español y su tamaño: `  modelos: C:\…\cache\models (3,7 GB)`.
- **Progreso de la provisión.** `avi-store` calcula los bytes completados y el total de cada modelo a partir de los eventos de `hf-hub` y los entrega a un observador, sin dibujar. La vista (`avi-lifecycle/src/progress.rs`) hace de cada modelo una etapa `downloading` con su nombre desde que se abre: con terminal, su fila viva muestra en el detalle el porcentaje de lo recibido por la red, el tamaño y la velocidad de los últimos 3 s (`  [3/5] ● parakeet-tdt-v3      10,1 s · descargando · 67 % · 453,7 MB/670,6 MB · 61,1 MB/s`), y al terminar queda `  [1/5] ✓ opus-mt-tc-big-es-en 5,6 s · 245,0 MB · 14,8 MB/s`; sin terminal, la etapa se anuncia una vez (`  [1/5] ● opus-mt-tc-big-es-en · descargando`) y deja un latido cada 10 s. El cierre con el total lo escribe el comando que provisiona. `avi-store` distingue el avance por archivo y por grupo xet y filtra las muestras sin bytes nuevos; la vista transmite ese avance al watchdog de `bootstrap` como máximo una vez cada 5 s por modelo. El watchdog no usa el tamaño de los blobs, porque pueden estar preextendidos.
- **Sin literales de contrato.** El texto nunca imprime un literal del contrato `--json` (`status`, `reason`, categorías): cada estado y cada categoría tiene su descripción en español (`describe`).

## Modelo de voces

Todas las voces viven en un único nivel, `data_dir()/voices/<nombre>/`, y se resuelven por nombre (`avi-store/src/lib.rs`).

**Nombres validados por tipo.** Los almacenes solo construyen rutas a partir de `VoiceName` y `Label`, que solo se construyen con `parse`: el único validador acepta ASCII alfanumérico, `.`, `_` y `-`, rechaza el nombre vacío, `.` y `..`, y normaliza a minúsculas. El compilador obliga a cada llamador —la CLI y el daemon— a construir el tipo antes de tocar el disco, así que salir de un almacén es imposible por construcción. Un nombre ilegal es `invalid_voice_name` para la voz e `invalid_identifier` para la etiqueta.

**Política de colisión.** `CollisionPolicy { Fail, Overwrite, Skip }` decide qué hacer con una etiqueta ocupada en un único punto que solo mira el WAV; `check_locution` la aplica antes de sintetizar y `persist_locution` al guardar, y devuelve `Persisted::{Saved, Skipped}`. `--skip-existing` es `Skip`, que hace idempotente la pre-síntesis.

Las voces son de dos clases:

- **Fábrica**: `default`, clonada, cuyo `reference.qvoice` va embebido en el binario (`include_bytes!`) y se materializa en `VoiceStore::ensure_initialized()`, que la reinstala si el `reference.qvoice` del almacén difiere del embebido: así una versión nueva la trae por cualquier canal de instalación o actualización. `is_factory_name` la protege de `voice remove` y de `voice clone`.
- **Usuario**: registradas con `voice clone`. `voice clone --force` sobre un nombre existente, de fábrica incluido, sustituye su referencia en el mismo directorio.

**Identidad de contenido.** `VoiceStore::resolve` devuelve la referencia de una voz clonada como `VoiceReference { path, fingerprint }`, con la huella sha256 del `reference.qvoice` completo. Todo lo derivado de una voz corresponde a su contenido actual: el residente TTS se reutiliza solo con la misma identidad; `avi_store::replace_voice` es la única forma de cambiar el contenido de una voz y borra sus audios sintetizados antes de publicar la referencia nueva; y `avi_store::persist_locution` es la única forma de escribir un audio sintetizado y comprueba que la voz conserve la identidad con la que se sintetizó.

Sin `--voice` la CLI usa `default`.

## Comandos CLI

La referencia de comandos y flags vive en [USAGE.md](../USAGE.md), el índice y los códigos de salida en [CLI/README.md](CLI/README.md) y la invocación desde otros lenguajes en el [README](../README.md#invocación-desde-cualquier-lenguaje).

## Compilación Rust (cargo)

La compilación, los requisitos de desarrollo y el pipeline están en [BUILD.md](BUILD.md); los tests, en [CONTRIBUTING.md](../CONTRIBUTING.md#tests).

## Extensibilidad

Para añadir un nuevo motor TTS:

1. Crear nuevo crate en `crates/` o módulo en `crates/avi-tts`
2. Ofrecer la misma interfaz de entrega en streaming que `Qwen3TtsEngine` (`synthesize_streaming` y `synthesize_to_wav`) y adaptar el dispatch en `src/main.rs`
3. Recompilar con `cargo build --release --features full` y validar con `cargo test --all`

## Referencias

- [Qwen3-TTS](https://github.com/QwenLM/Qwen3-TTS)
- [CTranslate2](https://github.com/OpenNMT/CTranslate2)
- [ONNX Runtime](https://onnxruntime.ai/)
