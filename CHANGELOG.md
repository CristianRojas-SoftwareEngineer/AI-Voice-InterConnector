# Changelog

Todos los cambios notables de AI Voice-InterConnector se documentan en este archivo.

El formato se basa en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/)
y el proyecto adhiere a [Versionado Semántico](https://semver.org/lang/es/), con la
[política de versionado](docs/RELEASING.md#política-de-versionado) que fija qué cambio es incompatible.

## Tabla de contenidos

- [0.54.0 — 2026-12-28](#0540--2026-12-28)
- [0.53.2 — 2026-12-24](#0532--2026-12-24)
- [0.53.1 — 2026-12-23](#0531--2026-12-23)
- [0.53.0 — 2026-12-23](#0530--2026-12-23)
- [0.52.0 — 2026-12-06](#0520--2026-12-06)
- [0.51.0 — 2026-12-02](#0510--2026-12-02)
- [0.50.0 — 2026-11-30](#0500--2026-11-30)
- [0.49.0 — 2026-11-30](#0490--2026-11-30)
- [0.48.0 — 2026-11-30](#0480--2026-11-30)
- [0.47.0 — 2026-11-26](#0470--2026-11-26)
- [0.46.1 — 2026-11-25](#0461--2026-11-25)
- [0.46.0 — 2026-11-24](#0460--2026-11-24)
- [0.45.2 — 2026-11-16](#0452--2026-11-16)
- [0.45.1 — 2026-11-15](#0451--2026-11-15)
- [0.45.0 — 2026-11-15](#0450--2026-11-15)
- [0.44.0 — 2026-11-04](#0440--2026-11-04)
- [0.43.0 — 2026-11-04](#0430--2026-11-04)
- [0.42.0 — 2026-11-02](#0420--2026-11-02)
- [0.41.4 — 2026-11-02](#0414--2026-11-02)
- [0.41.3 — 2026-11-02](#0413--2026-11-02)
- [0.41.2 — 2026-11-02](#0412--2026-11-02)
- [0.41.1 — 2026-11-02](#0411--2026-11-02)
- [0.41.0 — 2026-11-02](#0410--2026-11-02)
- [0.40.1 — 2026-11-01](#0401--2026-11-01)
- [0.40.0 — 2026-11-01](#0400--2026-11-01)
- [0.39.0 — 2026-11-01](#0390--2026-11-01)
- [0.38.1 — 2026-10-31](#0381--2026-10-31)
- [0.38.0 — 2026-10-31](#0380--2026-10-31)
- [0.37.4 — 2026-10-30](#0374--2026-10-30)
- [0.37.3 — 2026-10-30](#0373--2026-10-30)
- [0.37.2 — 2026-10-30](#0372--2026-10-30)
- [0.37.1 — 2026-10-29](#0371--2026-10-29)
- [0.37.0 — 2026-10-28](#0370--2026-10-28)
- [0.36.2 — 2026-10-22](#0362--2026-10-22)
- [0.36.1 — 2026-10-22](#0361--2026-10-22)
- [0.36.0 — 2026-10-21](#0360--2026-10-21)
- [0.35.0 — 2026-10-20](#0350--2026-10-20)
- [0.34.0 — 2026-10-19](#0340--2026-10-19)
- [0.33.1 — 2026-10-18](#0331--2026-10-18)
- [0.33.0 — 2026-10-18](#0330--2026-10-18)
- [0.32.0 — 2026-10-17](#0320--2026-10-17)
- [0.31.2 — 2026-10-16](#0312--2026-10-16)
- [0.31.1 — 2026-10-16](#0311--2026-10-16)
- [0.31.0 — 2026-10-16](#0310--2026-10-16)
- [0.30.1 — 2026-10-15](#0301--2026-10-15)
- [0.30.0 — 2026-10-14](#0300--2026-10-14)
- [0.29.5 — 2026-10-13](#0295--2026-10-13)
- [0.29.4 — 2026-10-13](#0294--2026-10-13)
- [0.29.3 — 2026-10-13](#0293--2026-10-13)
- [0.29.2 — 2026-10-12](#0292--2026-10-12)
- [0.29.1 — 2026-10-12](#0291--2026-10-12)
- [0.29.0 — 2026-10-12](#0290--2026-10-12)
- [0.28.0 — 2026-10-03](#0280--2026-10-03)
- [0.27.1 — 2026-10-02](#0271--2026-10-02)
- [0.27.0 — 2026-10-02](#0270--2026-10-02)
- [0.26.0 — 2026-10-01](#0260--2026-10-01)
- [0.25.0 — 2026-09-28](#0250--2026-09-28)
- [0.24.0 — 2026-09-27](#0240--2026-09-27)
- [0.23.1 — 2026-09-25](#0231--2026-09-25)
- [0.23.0 — 2026-09-25](#0230--2026-09-25)
- [0.22.0 — 2026-09-25](#0220--2026-09-25)
- [0.21.0 — 2026-09-23](#0210--2026-09-23)
- [0.20.12 — 2026-09-23](#02012--2026-09-23)
- [0.20.11 — 2026-09-23](#02011--2026-09-23)
- [0.20.10 — 2026-09-23](#02010--2026-09-23)
- [0.20.9 — 2026-09-23](#0209--2026-09-23)
- [0.20.8 — 2026-09-23](#0208--2026-09-23)
- [0.20.7 — 2026-09-22](#0207--2026-09-22)
- [0.20.6 — 2026-09-22](#0206--2026-09-22)
- [0.20.5 — 2026-09-22](#0205--2026-09-22)
- [0.20.4 — 2026-09-22](#0204--2026-09-22)
- [0.20.3 — 2026-09-22](#0203--2026-09-22)
- [0.20.2 — 2026-09-22](#0202--2026-09-22)
- [0.20.1 — 2026-09-21](#0201--2026-09-21)
- [0.20.0 — 2026-09-21](#0200--2026-09-21)
- [0.19.0 — 2026-09-21](#0190--2026-09-21)
- [0.18.26 — 2026-09-02](#01826--2026-09-02)
- [0.18.25 — 2026-09-01](#01825--2026-09-01)
- [0.18.24 — 2026-09-01](#01824--2026-09-01)
- [0.18.23 — 2026-09-01](#01823--2026-09-01)
- [0.18.22 — 2026-09-01](#01822--2026-09-01)
- [0.18.21 — 2026-08-31](#01821--2026-08-31)
- [0.18.20 — 2026-08-31](#01820--2026-08-31)
- [0.18.19 — 2026-08-31](#01819--2026-08-31)
- [0.18.18 — 2026-08-31](#01818--2026-08-31)
- [0.18.17 — 2026-08-31](#01817--2026-08-31)
- [0.18.16 — 2026-08-31](#01816--2026-08-31)
- [0.18.15 — 2026-08-31](#01815--2026-08-31)
- [0.18.14 — 2026-08-31](#01814--2026-08-31)
- [0.18.13 — 2026-08-31](#01813--2026-08-31)
- [0.18.12 — 2026-08-31](#01812--2026-08-31)
- [0.18.11 — 2026-08-31](#01811--2026-08-31)
- [0.18.10 — 2026-08-31](#01810--2026-08-31)
- [0.18.9 — 2026-08-31](#0189--2026-08-31)
- [0.18.8 — 2026-08-31](#0188--2026-08-31)
- [0.18.7 — 2026-08-31](#0187--2026-08-31)
- [0.18.6 — 2026-08-30](#0186--2026-08-30)
- [0.18.5 — 2026-08-30](#0185--2026-08-30)
- [0.18.4 — 2026-08-30](#0184--2026-08-30)
- [0.18.3 — 2026-08-30](#0183--2026-08-30)
- [0.18.2 — 2026-08-28](#0182--2026-08-28)
- [0.18.1 — 2026-08-28](#0181--2026-08-28)
- [0.18.0 — 2026-08-28](#0180--2026-08-28)
- [0.17.1 — 2026-08-28](#0171--2026-08-28)
- [0.17.0 — 2026-08-28](#0170--2026-08-28)
- [0.16.0 — 2026-08-27](#0160--2026-08-27)
- [0.15.2 — 2026-08-27](#0152--2026-08-27)
- [0.15.1 — 2026-08-27](#0151--2026-08-27)
- [0.15.0 — 2026-08-27](#0150--2026-08-27)
- [0.14.0 — 2026-08-27](#0140--2026-08-27)
- [0.13.0 — 2026-08-27](#0130--2026-08-27)
- [0.12.0 — 2026-08-27](#0120--2026-08-27)
- [0.11.3 — 2026-08-26](#0113--2026-08-26)
- [0.11.2 — 2026-08-26](#0112--2026-08-26)
- [0.11.1 — 2026-08-26](#0111--2026-08-26)
- [0.11.0 — 2026-08-26](#0110--2026-08-26)
- [0.10.7 — 2026-08-24](#0107--2026-08-24)
- [0.10.6 — 2026-08-24](#0106--2026-08-24)
- [0.10.5 — 2026-08-11](#0105--2026-08-11)
- [0.10.4 — 2026-08-10](#0104--2026-08-10)
- [0.10.3 — 2026-08-10](#0103--2026-08-10)
- [0.10.2 — 2026-08-10](#0102--2026-08-10)
- [0.10.1 — 2026-08-10](#0101--2026-08-10)
- [0.10.0 — 2026-08-09](#0100--2026-08-09)
- [0.9.1 — 2026-07-31](#091--2026-07-31)
- [0.9.0 — 2026-07-31](#090--2026-07-31)
- [0.8.0 — 2026-07-22](#080--2026-07-22)
- [0.7.8 — 2026-07-22](#078--2026-07-22)
- [0.7.7 — 2026-07-22](#077--2026-07-22)
- [0.7.6 — 2026-07-20](#076--2026-07-20)
- [0.7.5 — 2026-07-17](#075--2026-07-17)
- [0.7.4 — 2026-07-15](#074--2026-07-15)
- [0.7.3 — 2026-07-15](#073--2026-07-15)
- [0.7.2 — 2026-07-14](#072--2026-07-14)
- [0.7.0 — 2026-07-14](#070--2026-07-14)
- [0.6.0 — 2026-07-11](#060--2026-07-11)
- [0.5.0 — 2026-07-10](#050--2026-07-10)
- [0.4.0 — 2026-07-10](#040--2026-07-10)
- [0.3.0 — 2026-07-10](#030--2026-07-10)
- [0.2.1 — 2026-07-08](#021--2026-07-08)
- [0.2.0 — 2026-07-08](#020--2026-07-08)
- [0.1.1 — 2026-07-07](#011--2026-07-07)
- [0.1.0 — 2026-07-03](#010--2026-07-03)

## [0.54.0] — 2026-12-28

El ruido de fondo se elimina siempre y sin ajustes, también en el doblaje en vivo. Antes había que pedirlo con una opción en cada comando, y la sesión en vivo recibía y guardaba el ruido del micrófono.

La voz la genera un motor nuevo, EvolutiveX Voice Engine 1.0.0. Las frases ya no pierden la última sílaba y el doblaje en vivo va menos atrasado: de inglés a español, la mediana baja de unos 5 a 3,4 s. A cambio, esta versión se instala con el instalador, obliga a volver a crear las voces y exige un procesador compatible; los pasos están en las notas de release.

La CLI, el daemon y las herramientas de desarrollo comparten además la resolución de modelos, la escritura atómica de registros y la ayuda en español.

### Añadido

- La voz entona cada trozo del doblaje en vivo según cómo sigue la frase: uno a medias queda abierto y uno terminado cierra. Antes todos sonaban a frase acabada.
- La sesión en vivo elimina el ruido de lo que capta: el doblaje, la revisión y los vídeos exportados parten de la voz limpia. Una sesión terminada no conserva audio sin limpiar en ningún archivo, tampoco en el sonido del vídeo.
- La transcripción, el doblaje de archivos y la clonación de voces eliminan siempre el ruido antes de trabajar. Con ruido fuerte (0 dB), las palabras erróneas bajan de 15,4 % a 12,6 % en español y de 6,0 % a 4,1 % en inglés, medido con 24 personas y 8 ruidos reales; con audio ya limpio el resultado no cambia más de un punto. Una voz creada desde una muestra ruidosa se parece más a la original y no arrastra el ruido: sus pausas quedan en silencio.
- Una voz creada con un micrófono que suena apagado sale clara en lugar de velada y áspera. El programa lo detecta solo, y una muestra que ya suena clara no cambia. Las voces ya creadas no mejoran: hay que volver a grabar la muestra.
- La interfaz avisa mientras prepara la sesión recién grabada y abre la revisión sola. Mientras tanto se puede empezar otra sesión.
- `self install` y `setup` miden al terminar si el equipo genera la voz a tiempo para el doblaje en vivo, y avisan si habrá pausas. No bloquean: el resto funciona en un equipo lento. `doctor` repite la medida y enseña la cifra; con `--json` no mide.
- `doctor` comprueba el procesador (`cpu`).

### Corregido

- Las frases ya no pierden ni apagan la última sílaba («listo», «casa», «proyecto»), y el español suena siempre latinoamericano, sin la «z» peninsular que aparecía a veces.
- La voz empieza y termina con menos silencio, así que el primer audio llega antes.
- La voz sintetizada suena más clara y sin una estática leve al oírla en la sesión en vivo y con `speech say`, `speech dub` y `speech play`. Adaptarla a la tarjeta de sonido le quitaba agudos y añadía otros falsos. Los archivos guardados y los vídeos exportados no tenían ese defecto.
- La sesión en vivo ya no entrecorta la voz en cada trozo cuando otro programa ocupa el equipo: hace una pausa, reúne audio y sigue. Con el equipo libre suena sin cortes, como antes.
- La sesión en vivo ya no pierde una frase cuando el punto de la anterior se reconoce tarde. En su lugar sonaba un golpe corto, porque la voz pronunciaba el punto solo. Pasaba en 2 de 254 frases de sesiones reales.
- Un texto sin letras ni cifras, como «.», se rechaza con `empty_text` en lugar de sonar como un golpe, en `speech say`, `speech synthesize` y `speech dub`.
- El reconocedor ya no se salta una frase entera cuando su arranque suena casi como un silencio, con ruido o sin él.
- El vídeo de la revisión y el exportado se sincronizan mejor: se ignoraba que el sonido puede empezar después que la imagen, 30 ms en la sesión medida.
- Una sesión que empieza o termina con un silencio largo también se sincroniza.
- Una sesión interrumpida que no se puede reparar ya no impide recuperar las demás.
- En Linux y macOS, heredar `SUDO_USER` sin ejecutar como superusuario ya no impide instalar, desinstalar ni limpiar.
- `AVI_CACHE_DIR` aísla también la caché de Xet aunque el entorno defina `HF_HOME`.
- La recuperación recoge los temporales del recibo y del diario de instalación que deja un proceso terminando de forma inesperada.
- En Windows, la desinstalación conserva los separadores del `PATH` ajenos a la entrada del programa y no reescribe el valor si esa entrada no está.
- La grabación de una muestra para clonar una voz cierra el contexto de audio al terminar.
- En un equipo no compatible, los mensajes ya no aconsejan compilar el programa: el motor de voz solo existe compilado para las plataformas publicadas, así que no servía.

### Cambiado

- **Incompatible:** el motor de síntesis pasa a ser EvolutiveX Voice Engine 1.0.0, y su ejecutable, `evolutivex-voice-engine`. **`self update` no puede instalar esta versión desde la 0.53.2 o anteriores**, porque comprueban que el paquete traiga el nombre antiguo: hay que instalarla con el instalador.
- **Incompatible:** hay que volver a clonar las voces. El perfil de voz cambia de formato, y las voces anteriores se eliminan al abrir el programa, con un aviso que las nombra.
- **Incompatible:** el programa exige un procesador x86-64 con AVX2, FMA y F16C o ARM64 con `dotprod`, porque el motor no arranca sin ellos. En otro procesador, la instalación y la actualización se rechazan con `unsupported_platform` (18) y nombran lo que falta, sin alterar la versión que ya hubiera. Los comandos que usan los motores responden lo mismo; consultar, limpiar y desinstalar sigue funcionando.
- El motor es ahora un programa con licencia propietaria que se puede redistribuir sin modificar. `SOURCE-OFFER.md` deja de ofrecer su código fuente.
- **Incompatible:** `speech transcribe`, `speech dub` y `voice clone` ya no aceptan `--denoise`, y las peticiones al daemon ya no llevan el campo `denoise`: la limpieza se hace siempre. Si no está disponible, el comando falla y explica el motivo.
- **Incompatible:** `speech denoise` pierde `--preset`, `--dry-blend`, `--pause-gate-db`, `--highpass`, `--normalize`, `--target-lufs`, `--audio-bitrate` y `--stereo`. Conserva los canales del archivo, nivela su volumen hacia −16 LUFS y elige el formato por la extensión de la salida.
- **Incompatible:** el protocolo del daemon pasa a la versión 9. `/transcribe` y `/dub` reciben el audio a 48 kHz en lugar de 16 kHz, y desaparecen la etapa `denoise_queue` y el motivo `denoise_busy`. Tras actualizar, un daemon anterior en marcha se reinicia con `daemon restart`.
- Transcribir y doblar archivos tarda un poco más: la limpieza añade unos 0,06 s por segundo de audio, unos 4 s por cada minuto. En la sesión en vivo se limpia mientras se habla.
- El modelo de limpieza es otro, igual de eficaz y mucho más ligero, y lo ejecuta un motor propio en lugar de ONNX Runtime. Se descarga de nuevo, unos 5 MB, y el anterior se borra. `self update` lo hace solo; si instalas de otra forma, ejecuta `setup`. Ahora es obligatorio para arrancar el daemon.
- La muestra de voz que se graba en la interfaz se envía a 48 kHz y sin los procesos de sonido del navegador, que se sumaban a la limpieza del programa.
- Las versiones de una sesión interrumpida se generan después de recuperarla.
- La transcripción y el doblaje locales comprueban que estén todos los archivos exigidos por los modelos antes de cargarlos.
- La puerta de pruebas usa el FFmpeg fijado tanto en la suite ordinaria como en las pruebas con recursos y en el recorrido de navegador.

### Notas de release

- **Desde la 0.53.2 o anteriores:** usa el instalador, no `self update`; vuelve a crear tus voces, y comprueba que tu procesador es un Intel Haswell, un AMD Zen o posterior, o un Apple Silicon. El instalador lo verifica antes de tocar nada.
- Las fichas de sesión deben incluir todos los campos vigentes. Las fichas incompletas de compilaciones de desarrollo no se cargan ni se migran. El cambio no borra sus archivos ni los MP4 exportados.

## [0.53.2] — 2026-12-24

Actualizar el programa dejaba en el disco los modelos de la versión anterior, hasta 3,7 GB, aunque las notas de la 0.53.0 y la 0.53.1 decían que se borraban.

### Corregido

- `self update` y `self install` borran los modelos que la versión nueva ya no usa. Antes solo lo hacía `setup`.
- Al cambiar un modelo de revisión se borra también su contenido anterior, que quedaba en la carpeta `blobs` de la caché: unos 640 MB tras pasar de la 0.53.0 a la 0.53.1.

## [0.53.1] — 2026-12-23

La 0.53.0 podía escribir en inglés un audio hablado en español y saltarse frases enteras después de una pausa, sobre todo en archivos largos o con ruido de fondo. Esta versión corrige las dos cosas en la transcripción, el doblaje y la sesión en vivo.

### Corregido

- El reconocedor respeta el idioma indicado. Lo elegía solo, y con ruido de sala o audios largos podía escribir «And portals of columns, but after many years…» donde se leía «Y portales de columnas, pero hace muchos miles de años…». En 40 lecturas en español de 20 personas, con ruido de sala, el inglés aparecía en 10 y ahora en ninguna; las palabras erróneas bajan de 25,99 % a 4,87 %.
- El reconocedor ya no omite frases enteras tras una pausa. En una lectura en inglés de cuatro minutos fallaban 71 de 270 palabras; ahora fallan 10.

### Cambiado

- El modelo de reconocimiento se descarga de nuevo, unos 660 MB, y el anterior se borra. `self update` lo hace solo; si instalas de otra forma, ejecuta `setup`.
- El idioma indicado (`--source-language`, `source_language` y el de entrada de la sesión en vivo) llega ahora al reconocedor. Debe ser el que se habla: si es otro, el texto puede salir mezclado.
- Reconocer un audio tarda un 6,6 % más que en la 0.53.0: 8 s de audio pasan de 348 a 371 ms en el equipo de referencia.

## [0.53.0] — 2026-12-23

Doblar la propia voz solo era posible con comandos y sobre audio ya grabado, y una instalación nueva había dejado de poder descargar el modelo de reconocimiento. Esta versión añade una interfaz gráfica local que dobla la voz mientras te grabas con la cámara y exporta el video en español o en inglés, arregla las instalaciones nuevas y estrena modelos de reconocimiento y traducción y un motor de síntesis que gasta menos cómputo.

### Añadido

- Interfaz gráfica local, que abre el comando nuevo `app`: te grabas con la cámara y el micrófono hablando en español o en inglés y oyes la traducción mientras hablas, con la voz artificial `default` o con una tuya, que puedes crear ahí mismo. Durante la sesión se puede volver a la voz original y marcar tomas. Funciona en Chrome y en Edge, y todo se procesa en el equipo. Un binario compilado sin la feature `app` sale con `app_unsupported`.
- Al terminar, la revisión une el video con la onda del audio y exporta a MP4 la sesión, una toma o un fragmento en cuatro versiones: original, en vivo, español artificial e inglés artificial. Muestra el avance y el tiempo restante de cada video, y una toma o un fragmento sintetiza solo sus frases. Los archivos quedan en `AI Voice-InterConnector`, dentro de la carpeta de videos del usuario; `AVI_VIDEOS_DIR` la cambia, y ni la limpieza ni la desinstalación los borran.
- Una sesión interrumpida por un cierre inesperado se puede recuperar, y una exportación interrumpida se puede reintentar.
- `cleanup --sessions` borra las sesiones guardadas, que también entran en `cleanup --all`. `self uninstall --keep-data` las conserva.
- Mientras hay una sesión o una exportación en curso, las demás operaciones que usan los motores salen con `engines_reserved` (6), un `reason` nuevo. `daemon stop` espera a que la sesión termine de guardarse.
- `setup` descarga un sexto modelo, el detector de voz Silero VAD v6.3, que usan la sesión en vivo y la transcripción de archivos.
- Un control de ritmo por frase acelera la voz doblada hasta 1,40 veces cuando la traducción se retrasa respecto al habla original, sin cambiar el tono y sin ralentizarla nunca. Se aplica en la sesión en vivo, en `POST /dub` y en `speech dub`; `synthesize` y `say` siguen al ritmo natural.
- El clonado acepta WAV de cualquier frecuencia, canales y profundidad, FLAC, MP3, Ogg Vorbis y M4A (con AAC o ALAC) en la CLI, el daemon y la interfaz gráfica, reconociendo el formato por el contenido; la referencia se valida decodificándola antes de llamar al motor, también cuando se pide `--denoise`.
- Cada sesión guarda en `events.jsonl` la línea de tiempo de sus frases, etapa por etapa, para diagnosticar un retraso o una omisión sin herramientas externas.

### Corregido

- La traducción ya no se come oraciones. Con un texto de menos de 512 caracteres y varias oraciones, el modelo traducía una y descartaba el resto sin avisar: «Y eso es todo. Gracias por escucharme.» salía solo como «And that's it.». Ahora cada oración se traduce por separado. Aplica a `translate`, `synthesize`, `speech dub`, `POST /translate` y `POST /dub`.
- Toda síntesis lleva las cifras escritas en palabras del idioma de destino: horas, porcentajes, decimales, miles, años y cardinales, con concordancia de género y apócope en español. Antes, el motor leía las cifras inglesas como en español («7:15» sonaba «Sede Kifise») y confundía cantidades («2500» salía «two hundred and fifteen»). Aplica a `synthesize`, `say`, `speech dub`, `POST /dub` y la sesión en vivo.
- El silencio al principio de un archivo podía hacer que su transcripción o su doblaje salieran en otro idioma. Ahora se recorta antes de reconocer y las marcas por palabra se dan en el tiempo del archivo original. Un archivo que termina a mitad de una palabra todavía puede inventar cómo acaba.
- El traductor ya no añade a mano la marca de fin de frase a la fuente (el modelo recibía los caracteres sueltos además de la marca real que pone el tokenizador) y fija la búsqueda voraz con haz 1 en toda llamada; antes traducía con el haz por defecto de la biblioteca.
- `speech transcribe --word-timestamps` ya no pega una palabra a la anterior cuando el reconocedor emite el inicio de palabra como token suelto, lo que pasaba ante cifras y algunas vocales acentuadas («tiene12», «buenánimo»).
- En Windows, una síntesis podía fallar de vez en cuando con `synthesis_failed`, a veces con el error 997 y con la frase a medias. El programa leía la respuesta del motor con un plazo que, al vencer justo cuando llegaba el audio, perdía ese trozo. Ahora espera a que haya datos antes de leer.
- `setup` vuelve a poder descargar el modelo de reconocimiento en una instalación nueva: la revisión que fijaba el programa ya no existe en su repositorio de origen y daba error 404. Para que no se repita, ningún modelo se descarga ya de un repositorio ajeno.
- Transcribir o doblar un archivo corto que empieza en plena voz ya no termina tan a menudo en `empty_transcript`: si se detectó voz y no salió ninguna palabra, se reintenta una vez con un breve silencio delante, que recupera unas seis de cada diez.

### Cambios incompatibles

- Los seis modelos se descargan de nuevo, unos 3,7 GB, y los anteriores se borran. `self update` lo hace solo; si instalas de otra forma, ejecuta `setup`. Cambian el de reconocimiento y los de traducción, que además cambian de nombre (`opus-mt-tc-big-es-en` y `opus-mt-tc-big-en-es`); los de síntesis de voz y limpieza de ruido son los mismos, pero ahora vienen, como todos, de repositorios del proyecto en Hugging Face. Una versión anterior del programa que comparta esa carpeta de modelos deja de funcionar.
- Al actualizar, las voces guardadas con un perfil que el motor 2.1.2 no carga se eliminan junto con sus locuciones al abrirse el almacén de voces, con un único aviso que las nombra por stderr y en `warnings` del sobre `--json`: hay que volver a clonarlas. La voz de fábrica `default` cambia a un perfil vigente y sus locuciones anteriores se borran al reinstalarse.
- El clonado ya no rechaza un WAV truncado: se decodifica hasta donde llega, igual que hace el motor.

### Cambiado

- El reconocimiento de voz comete menos errores y es un 27 % más rápido: 2,96 % de palabras erróneas en español frente a 3,70 %, 5,42 % en inglés frente a 7,41 % y 15,05 % en inglés con acento hispano frente a 18,85 %. La compresión del modelo anterior perdía palabras.
- La traducción usa los modelos OPUS-MT tc-big en todos los recorridos.
- El motor `qwen-tts-engine` pasa a la 2.1.2: genera cada síntesis con un 19,4 % menos de cómputo por segundo de audio en el equipo de referencia (de 0,759 s a 0,605 s por segundo, medido en frases pareadas).
- El motor recibe el archivo de referencia original (o la salida del denoise si se pidió `--denoise`) en vez de una conversión previa de AVI a WAV mono de 24 kHz, así la huella de timbre coincide con la que produciría el propio motor.
- Con `speech transcribe --word-timestamps`, un audio con texto trae siempre sus palabras: `words` ya no puede salir vacío.
- El doblaje local (`speech dub --no-daemon`) sigue el mismo recorrido que `POST /dub`. Ambos dejan como mucho 0,10 s del silencio que el motor añade al principio y al final de cada frase.
- El reconocedor usa 4 hilos y sin espera activa, en vez de todos los núcleos físicos: deja más procesador a la síntesis simultánea. Su efecto sobre la transcripción de archivos largos no está medido.

### Interno

- Compilar el binario completo exige Node: `cargo xtask ui` compila la interfaz antes que el programa y `cargo xtask package` la incluye.
- La puerta de recursos prueba la interfaz en Chrome y en Edge, y una medición propia juzga la estabilidad del doblaje continuo: en cada repetición, un aumento del atraso de 3 s como máximo, una ocupación de 0,95 como máximo, un percentil 95 del atraso de 11 s como máximo y ninguna incidencia.

## [0.52.0] — 2026-12-06

La preparación de la beta reveló necesidades de integridad de modelos, diagnóstico de instalación y validación multiplataforma. Esta versión refuerza esos contratos y el proceso de publicación, y añade marcas temporales por palabra para facilitar la alineación de transcripciones.

### Añadido

- `speech transcribe --word-timestamps` añade `words: [{word, start_sec, end_sec}]` al payload `--json` y al evento `result` del daemon; el motor Parakeet reconstruye las palabras desde los tokens SentencePiece y los frames del encoder. Las marcas permiten alinear texto y audio para subtítulos, resaltados, búsqueda o análisis; los motores sin alineación devuelven una lista vacía.
- El workflow `build-all` incluye el job `test-macos`, que compila y prueba en macOS la suite del workspace sin features con `cargo nextest`, y `publish-release` lo exige: el código exclusivo de macOS deja de publicarse sin ninguna ejecución de pruebas.
- `cargo xtask release-assets --dir <DIR>` verifica el directorio de artefactos contra el contrato de los trece assets; `--dir` y `--check` son excluyentes y uno es obligatorio.
- `SOURCE-OFFER.md` declara, por plataforma, qué fuentes de FFmpeg se ofrecen: el tarball upstream, los scripts de build y la configuración de build donde el binario sale de BtbN (Linux), y solo el tarball y la configuración de build donde el proveedor no publica sus scripts (Windows y macOS), con las bibliotecas enlazadas disponibles mediante la solicitud descrita en el mismo documento. El alcance se deriva de la procedencia de cada binario.
- `daemon status --json` informa `"degraded": "invalid_pidfile"` cuando `daemon.pid` está ilegible o es de un esquema que no se entiende y nada vivo lo respalda; es un valor nuevo y aditivo de `degraded`.
- `cargo xtask cut` comprueba con una petición `HEAD`, como primera puerta, que siguen disponibles todas las descargas externas del empaquetado y de la oferta de fuentes (FFmpeg y sus fuentes, ONNX Runtime y el motor con su archivo de fuentes), y falla antes de escribir nada con la lista de las que no responden.
- `doctor` informa los modelos presentes cuyo contenido no coincide con el que el Hub asignó en `models.corrupt` y en la comprobación nueva `models_intact`, cuya indicación es `setup --force-update`; ya no se cuentan como ausentes.
- `setup` y `self install` comprueban, antes de transferir modelos, que el volumen tenga espacio para lo pendiente. Si no cabe, `setup` devuelve `io_error`; en `self install` la causa viaja en `models_cause` con resultado `setup_failed`.
- `self install`, `self update` y los bootstrap comprueban el espacio antes de escribir el bundle: `self install` comprueba la copia y `self update` el doble de la longitud anunciada; ambos rechazan con `io_error` si no cabe. Los bootstrap comprueban 512 MiB antes de descargar, salvo en Unix si `df` no responde. El umbral se deriva del pico medido de 479 MB; el doble de la longitud es una estimación que no garantiza que quepa el contenido extraído. Los fallos de extracción y los fallos de escritura reconocidos se clasifican como `io_error`.
- `doctor` incluye, en los binarios con `native-denoise`, la comprobación `ffmpeg` (etiqueta «FFmpeg»): localiza el FFmpeg empaquetado junto al ejecutable y exige la versión 6 o superior. Si pasa, el detalle es la línea de versión y la ruta; si falla, el motivo, con la indicación de reinstalar el paquete. Un FFmpeg ausente o antiguo deja de descubrirse solo al ejecutar `speech denoise`.

### Cambios incompatibles

- `self update` rechaza con `network_error` las respuestas del asset sin longitud declarada, porque no puede comprobar el espacio antes de escribir.
- Los códigos de salida de `speech denoise` salen de la tabla común a partir del `reason`, igual que en el resto de comandos: una ruta de entrada que no existe sale con `audio_not_found` (3) en vez de `invalid_audio` (2), y un lote en el que falta el modelo sale con 4 (`model_missing`) en vez de 1. Con archivos fallidos, el lote sale con el código del `reason` de su error representativo: el primer fallo que no sea de entrada (código 2) o, si todos lo son, el primero. Toda cancelación sale con 130.
- `speech denoise` deja de aceptar `--version` y `-V`, que escribía texto plano también con `--json`: sale con `usage_error` (2). La versión de FFmpeg la informa la comprobación `ffmpeg` de `doctor`.
- Un argumento que no es UTF-8 válido deja de terminar en pánico (exit 101) y sale con `usage_error` (2) y un único envelope; con `--json` el pre-análisis se hace con `args_os()` comparando bytes. Los tipos de `clap` `InvalidUtf8`, `TooFewValues` y `Io` entran en el contrato: el primero y el tercero con `usage_error`/`io_error` según su `ErrorKind`.
- Un fallo de escritura a stdout sale con `io_error` (1) y un aviso por stderr en los tres sistemas operativos, en vez de terminar en pánico o morir por señal en Unix: `voice list | head -1` ya no muere en silencio.
- Los fallos de descarga se clasifican de forma positiva: el rechazo del Hub sale como `model_unavailable`, un hash distinto como `checksum_mismatch` (21), un fallo de E/S como `io_error` (1), el transporte como `network_error` (20) y el residuo como `download_failed` (1), que es un `reason` nuevo. `network_error` cubre el transporte, el servidor y la ausencia de longitud declarada del asset de actualización.
- Una variable de entorno de ruta, dirección o URL de destino con bytes no UTF-8 deja de ignorarse y sale con `usage_error` (2), nombrando la variable.
- La extracción del bundle de `self update` informa un fallo de E/S como `io_error` (1); `bundle_invalid` (15) queda solo para un fallo de formato.
- La sonda del daemon exige la cabecera `x-schema-version` además de un 2xx, así que un servicio ajeno en el puerto ya no bloquea `daemon start`, `cleanup` ni `uninstall`, ni recibe el `POST /shutdown`. No se exige igualdad de versión, para seguir deteniendo un daemon anterior.
- `install.sh` aborta con `staging_not_executable` (1) antes de descargar el bundle cuando el staging no permite ejecutar ficheros, nombrando el directorio y `TMPDIR`.
- Un fallo al escribir un archivo de arranque del `PATH` en Unix sale con `io_error` (1) y nombra el archivo, en vez de `path_conflict` (14), cuyo consejo de `--force` no lo resolvía; `path_conflict` queda solo para el enlace del comando.
- El daemon responde `403` con el `reason` nuevo `request_origin_rejected` (exit 1) a toda petición sin cabecera `Host`, con un `Host` que no es `127.0.0.1`, `localhost` ni `[::1]`, o con cabecera `Origin`. Un cliente propio que arme la petición a mano debe enviar `Host`.
- `setup --force-update` deja de borrar los modelos antes de descargar: vuelve a descargar toda la selección sobre la copia existente, y desaparece la etapa `purging`. Pasa a ser una operación de ciclo de vida: toma el bloqueo exclusivo, así que con otra orden en curso sale con `lifecycle_locked` (17), y tras la confirmación detiene el daemon en la etapa `stopping`, sin reiniciarlo, o sale con `daemon_stop_failed` (16) si no se detiene. La confirmación sigue siendo destructiva y su párrafo anuncia la re-descarga y la parada del daemon. Ya no borra la caché `xet` ni `.locks`; eso queda para `cleanup --model`.
- Un fallo de arranque del daemon no clasificado, previo a estar listo (por ejemplo, un modelo presente que no carga), sale de `daemon start`, `daemon restart` y `daemon serve` con `startup_failed` (1) en vez de `daemon_error` (1): el código no cambia, pero un consumidor que comparaba el `reason` debe aceptar el nuevo. `daemon_error` queda para el fallo al lanzar el hijo, su muerte durante el arranque y los fallos del servidor ya en marcha.

### Seguridad

- Las descargas de herramientas de la CI se verifican antes de usarse contra `packaging/pins.json`: `sccache`, Ninja, PowerShell, `cargo-nextest` y `rustup-init` por su SHA-256 (por URL exacta), `bats` por el commit al que apunta su tag y la llave de `gh` por su huella. `rustup` ya no se instala con `curl | sh`, `sccache` se instala siempre en la versión fijada y las claves de caché incluyen los hashes, de modo que ninguna caché permite saltarse un cambio. `cargo xtask pins --check` exige un hash por cada descarga que derivan las versiones fijadas.
- Una página web ya no puede apagar el daemon con `POST /shutdown` ni, mediante DNS rebinding, alcanzar sus rutas: el filtro de `Host` y `Origin` delante de todas las rutas lo impide. `SECURITY.md` trata ahora las páginas web como parte del modelo de amenaza.

### Corregido

- En Unix, los errores al escribir en stdout, incluidos los descriptores de solo lectura y las tuberías cerradas, terminan con `io_error` y un aviso, sin pánico.
- El daemon registra las señales de terminación antes de anunciar readiness; las pruebas distinguen un arranque fallido de un servidor listo.
- Las pruebas de bootstrap ejecutan la construcción de rutas en Windows PowerShell 5.1 y evitan títulos que impiden su identificación en macOS.
- En macOS con zsh, y en bash con `~/.bash_profile`, una terminal nueva resuelve el comando tras `self install`: el bloque del `PATH` se escribe en el archivo del shell de `$SHELL` y en los archivos de arranque de otros shells que ya existen, el resumen previo los nombra todos, el recibo los registra y `self uninstall` los retira. Si falla la escritura en alguno, los ya escritos recuperan su contenido y la instalación aborta.
- El cierre de `self install` da la línea que activa el `PATH` en la terminal actual (`export PATH="…:$PATH"`) y, con fish, la línea `fish_add_path …`, que el instalador no escribe por sí mismo.
- La descarga de `self update` ya no tiene un plazo total de 30 s sobre un bundle de 150-320 MB: el cliente de descarga acota la conexión y el silencio entre lecturas, y solo la resolución de la versión conserva un plazo total.
- `save` de una locución deja siempre el par WAV y sidecar anterior o un WAV sin sidecar: todo lo fallible se prepara en temporales y se publica el WAV antes que el sidecar.
- `xtask` y la CI llevan `--locked` en todo `cargo` que resuelve dependencias, y una prueba lo impide en invocaciones nuevas.
- Un disco sin permiso de escritura, o lleno, durante la descarga de modelos por xet sale como `io_error` (1) y no como `download_failed`: el clasificador reconoce el `XetError` por su categoría, porque el error de disco de xet no es accesible por `source()`.
- `setup --force-update` sin red, o con un fallo del disco a mitad, ya no deja al usuario sin modelos ni al daemon inservible: cada fichero se reescribe aparte y solo sustituye al anterior al terminar. Un fichero completo que no coincide con su hash fijado sigue descartando ese modelo.
- `daemon start` retira un `daemon.pid` ilegible, o de un esquema que no se entiende, cuando nada vivo lo respalda, en vez de abortar hasta que se borrara a mano: lo trata como un resto más y lo reclama con la parada, que avisa del descarte, verifica que no queda nada en marcha y borra el fichero. `cleanup` y `setup --force-update` también lo ven.
- `setup --force-update` ya no reescribe la caché mientras el daemon o una orden de uso tienen los modelos abiertos; en Windows eso podía dejar un modelo apuntando al contenido anterior sin avisar.
- Una instalación hecha con `AVI_INSTALL_DIR` se reconoce al ejecutar sin la variable: `self update` y `self uninstall` buscan el recibo también junto al ejecutable, en vez de responder `not_installed` sobre una instalación que existe.
- El mensaje de error del directorio de usuario nombra el remedio que corresponde a la plataforma (`HOME` en Unix, el perfil del usuario en Windows) y no una variable que en Windows no consulta.
- Un modelo corrupto ya no pasa por instalado: tras cada descarga, y en `doctor` y `speech denoise`, cada fichero de cada modelo se compara con el nombre de su blob en la caché de HuggingFace (el hash que el Hub asignó al contenido), no solo el de DPDFNet; un fichero que no coincide sale con `checksum_mismatch`. La lista de ficheros de cada modelo es un campo obligatorio de su pin.
- El CLI ya no deja la consola de Windows en la página de códigos 65001 al salir: el arranque solo activa las secuencias ANSI, porque la consola se escribe y se lee en UTF-16 y las tildes salen bien sin cambiarla.
- `daemon status` sale con 0 cuando el cuerpo de `/health` no llega a tiempo o no es JSON, en vez de con `daemon_unreachable` (5) o `daemon_error` (1): lo trata como un `GET` fallido, así que un daemon propio registrado sale como `degraded: "unresponsive"`. Solo un error de entorno previo a la consulta lo hace salir con 1.
- `--duration 0` se rechaza en el parser con `usage_error` (2), antes de abrir el micrófono, en `speech transcribe` y `speech dub` igual que en `voice clone`; antes llegaba a la captura.
- Los mensajes de un FFmpeg integrado no admitido piden reinstalar el paquete, que trae el FFmpeg verificado, en vez de instalarlo con winget, brew o apt, que el producto no usa.
- La indicación de `startup_failed` ya no se limita a revisar el entorno con `doctor`: añade `setup --force-update` para reparar los modelos corruptos que `doctor` informe, que es lo que hace falta cuando el daemon no arranca por un modelo presente que no carga.

### Cambiado

- El CLI captura SIGTERM y SIGHUP en Unix además de Ctrl+C y sale con 130 y el envelope `interrupted`, con la misma limpieza y sin tocar al daemon ajeno; antes un `kill` o un orquestador que cancelara con SIGTERM obtenía 143 sin envelope. `daemon serve` queda fuera de ese handler: se apaga de forma ordenada y sale con 0 ante Ctrl+C, SIGTERM y SIGHUP (esta última es nueva en Unix), en vez de competir con el cierre del motor residente.
- El directorio del usuario se resuelve por una única función de `avi-shared`, en vez de leer `HOME` y `USERPROFILE` por separado en `self`, `self install` y `cleanup`.
- La línea de texto de `daemon status` ante restos del daemon dice ahora «Daemon: detenido, con restos que retirará `daemon start`: <motivo>.», igual que su JSON (`"daemon": "stopped"`), en vez de «en marcha, pero no responde»; y el aviso de `daemon start` nombra el motivo concreto: «Quedaban restos del daemon (<motivo>); se retiran y se arranca de nuevo.».
- La validación E2E del README declara qué está validado y qué depende de feedback de usuarios.
- La puerta de calidad de `cargo xtask cut` ejecuta `clippy` sin features y con `--features full`, y el corte informa al terminar del SO en el que ejecutó las pruebas.
- `--check` de `release-assets` pasa a ser opcional: `publish-release` verifica los trece assets de `artifacts/` antes de `gh release create` y los del Release publicado después; si falla alguna, `publish-metadata` no actualiza el Cask.

### Documentación

- `docs/CLI/CONTRACT.md`, `USAGE.md` y las páginas por comando describen el contrato corregido.
- `docs/CLI/CONTRACT.md` declara que `io_error` cubre el disco lleno y la falta de permisos, con la causa en el mensaje, y lista `request_origin_rejected` entre los `reason` del código 1.
- `docs/RELEASING.md` distingue las puertas de la pipeline de las del corte, y `SECURITY.md` declara la respuesta a un reporte como de mejor esfuerzo, sin plazo.
- La documentación de `speech transcribe` describe el flag `--word-timestamps`, el campo `words` y su validación manual.
- Ningún documento afirma ya que el Cask de Homebrew quita la cuarentena: no lo hace, y `SECURITY.md` y `docs/DISTRIBUTION.md` declaran los canales sin cubrir (descarga por navegador y Cask) mientras la firma siga diferida.
- `NOTICE` declara `assets/audios/Voice Sampler.wav` como grabación propia del autor y se retira el logo del borrador, obsoleto.
- `docs/CI.md`, `CONTRIBUTING.md` y `docs/RELEASING.md` asignan cada combinación de SO y features a un único entorno, declaran que las pruebas de Windows dependen de cortar en Windows y que las pruebas `unix` con `full` no las compila ningún entorno, y describen las dos verificaciones de assets como pasos de `publish-release`.
- `voice clone --help`, `USAGE.md` y `docs/specs/VOICE_CLONING.md` enlazan al aviso de uso ético y responsable del README.
- `docs/CLI/CONTRACT.md` declara que stdout se escribe en UTF-8 y da la receta para capturarlo desde PowerShell (`[Console]::OutputEncoding = [System.Text.Encoding]::UTF8`) y cmd (`chcp 65001`), sin la cual los acentos del JSON capturado llegan corrompidos.
- Se retira el informe de preparación para release, ya cerrado, y el método de esa revisión pasa a `docs/PRODUCTION-READINESS.md`; los informes que genere en adelante se escriben en `docs/reviews/`.
- `docs/CLI/CONTRACT.md` y `docs/CLI/commands/DAEMON.md` declaran `--json` global, aceptado también por `daemon serve`, que solo emite el envelope de error de un fallo previo a quedar en servicio; una prueba unitaria recorre el parser real y exige `--json` en cada subcomando hoja.
- `USAGE.md` lista `--denoise` en `speech transcribe` y `speech dub`, y `--word-timestamps` en `speech transcribe`, y su tabla de variables de entorno añade `AVI_INSTALL_DIR`, `AVI_BIN_DIR`, `AVI_CACHE_DIR` y `AVI_DOWNLOAD_BASE_URL`; una prueba de conformidad exige que toda variable `AVI_*` del código esté en esa tabla o en una lista explícita de variables internas.
- `docs/RELEASING.md` fija la política de versionado: en la serie 0.x, un cambio incompatible sube el menor, incluido el cambio del código de salida o del `reason` de una situación existente, y uno compatible sube el parche; `schema_version` solo sube cuando cambia la forma del JSON. `docs/CLI/CONTRACT.md` y la cabecera de este archivo remiten a ella.
- `docs/specs/LIFECYCLE.md`, `USAGE.md` y la documentación de `crates/avi-process` declaran que la ausencia de Windows PowerShell, o una directiva que lo bloquee, es una causa aceptada de `program_dir_kept` (22) en `self uninstall`, y por qué no hay alternativa sin él.
- `docs/CLI/commands/DAEMON.md` lista `startup_failed` entre los `reason` del arranque del daemon, con su remedio.

### Interno

- Las pruebas de la CLI comprueban los rechazos y el orden de acceso a recursos sin juzgarlos por el tiempo de arranque del ejecutable. La traza optativa permite medir por separado el tiempo dentro de la CLI y el tiempo total observado por quien la invoca.
- El humo de instalación de los cuatro builds ejecuta `doctor --json` sobre el binario instalado y exige las comprobaciones `onnx_runtime` y `ffmpeg`: un bundle de Windows o de macOS que no cargue ONNX Runtime falla en el pipeline y no en el primer comando del usuario. Antes solo la sala limpia de Linux lo comprobaba.
- La puerta de disponibilidad de `cargo xtask cut` descarga también el archivo de fuentes del motor y verifica su SHA-256 contra el fijado en `packaging/pins.json`, que es el que anuncia `SOURCE-OFFER.md`; antes solo comprobaba con `HEAD` que existía.
- `test-shared-process` falla si el porcentaje de líneas cubiertas baja del 75 % (`--fail-under-lines`), la última línea base medida menos un punto.
- `cargo xtask publish X.Y.Z --message-file <ruta>` hace la parte irreversible de la publicación en un orden fijo: commit de los seis archivos del corte, tag anotado, push de `main` y push del tag. Comprueba antes la rama `main`, el formato del mensaje y que los portadores y el CHANGELOG estén cortados, y cada paso se omite si git ya lo tiene hecho, así que se repite tras una interrupción o para reutilizar un tag fallido. Antes eran cinco comandos git que dirigía la skill `release`.
- `xtask release-assets` verifica los trece assets del Release por nombre.
- El gate de lenguaje cubre los scripts y `tiene_yes` se corrigió.
- Las pruebas E2E toleran el envelope de `uninstall` y confirman `speech remove`.

## [0.51.0] — 2026-12-02

El corte de una versión validaba después de escribir: un error de versión, de curación del CHANGELOG o de coherencia de los portadores dejaba el árbol a medias sin forma de deshacerlo, y las mismas puertas se ejecutaban hasta tres veces en la ruta local. La preparación pasa a ser un comando propio con frontera dura respecto de la publicación, que sigue siendo manual.

### Añadido

- `cargo xtask cut X.Y.Z` valida en memoria los cinco portadores de versión y la curación del CHANGELOG antes de escribir un byte, ejecuta cada puerta una sola vez y deja un registro que recupera un corte interrumpido sin sobrescribir cambios ajenos. No crea commits, tags ni pushes y no exige la rama `main`.
- La publicación sigue siendo manual y se documenta como tal: commit del corte, tag anotado, push de `main` y del tag, seguimiento del pipeline del tag por su identidad exacta —nunca el último pipeline del proyecto— y verificación de los trece assets del Release por nombre.
- El job de CI `validate-policy` sustituye a `validate-licenses`: ejecuta solo cabeceras, comentarios y CHANGELOG sobre el commit etiquetado, sin aprovisionar el motor ni descargar recursos, porque las licencias y la oferta de fuentes las valida el corte local.

### Cambiado

- La puerta local se ejecuta en dos fases: las pruebas ordinarias con `cargo nextest run --workspace --features full`, en paralelo, y solo las que requieren recursos con `cargo test --workspace --features full -- --ignored --test-threads 1`, en serie. Antes comprueba que el `cargo-nextest` instalado coincide con el pin de `packaging/pins.json`.
- La skill `release` deja de describir el clasificador de riesgo por diff y el smoke de fixtures: las puertas corren dentro de `cut` y la skill solo confirma, ejecuta y limpia tras el éxito.

### Corregido

- La caché `toolchain` incluye el pin de `cargo-llvm-cov`, lo que evita reutilizar un binario viejo.
- El arranque del daemon espera hasta 30 s a que publique su dirección (si vence, declara `daemon_unreachable`) y hasta 30 s al calentamiento del motor, por lo que una máquina lenta o saturada no produce un fallo falso de arranque.

## [0.50.0] — 2026-11-30

El sistema de validación se colapsa en un orquestador local y los builds dejan de ejecutar `cargo xtask bootstrap`; el release local pasa a ser proporcional al riesgo y `build-all` queda como único pipeline de tags.

### Cambiado

- Los cuatro builds dejan de ejecutar `cargo xtask bootstrap` antes de compilar; los `save_cache` de ort, ffmpeg y engine vuelven al final del job con `when: on_success`, lo que quita el `doctor` y los chequeos de sistema de cada build sin cambiar la caché de bundles.
- El sistema de validación se colapsa en un orquestador local: la skill `release` hace preflight automático y validación proporcional al riesgo (recursos > código > docs/config); se eliminan el pre-push, `main-gate`, `gate-ok`, `verify-gate`, la centinela, el job `lint` y la variante `test`; `build-all` queda como único pipeline de tags.

## [0.49.0] — 2026-11-30

El pipeline duplicaba tests entre `main-gate` y `build-all`, `main` no se validaba antes del tag, CI no ejecutaba `fmt` ni `clippy`, los jobs bootstrap descargaban sus herramientas en cada corrida y los bundles se guardaban al final del job. Ahora las puertas se distribuyen por fase, `main-gate` incluye `lint` y la centinela del SHA bloquea la publicación sin gate, y cada caché es canónica y reutilizable entre corridas.

### Cambiado

- La verificación de CI se reestructura en dos workflows sin solapamiento: `main-gate` corre `test-linux`, `test-windows` y `test-macos` en cada push a `main` y guarda una centinela del SHA; `build-all` no repite esos tests y exige la centinela con `verify-gate` antes de publicar. El job `coverage` pasa a llamarse `test-shared-process` (modo `cargo test` con instrumentación LLVM y lcov), su variante de caché es `shared` y su artifact `lcov`; `validate-licenses` reutiliza la caché del engine. El corte empuja `main`, espera el gate y luego empuja el tag; la skill de release y la documentación describen el flujo.
- Las puertas locales y de CI se alinean por fase: `pre-push` bloqueante con fmt, clippy y suite completa; job `lint` en `main-gate` exigido por `gate-ok`; cachés de bats y Pester en los jobs bootstrap; `cargo xtask bootstrap` y guardado de ffmpeg, engine y ort antes de compilar en los cuatro builds; pin de `cargo-llvm-cov` en `packaging/pins.json` y en la clave `shared`; comentarios canónicos sin la variante `cov`.

## [0.48.0] — 2026-11-30

Cada comando mostraba su propio bloque plano de líneas: no decía en qué paso iba ni dónde se iba el tiempo, `--json` cambiaba lo que se veía por stderr, el JSON sabía menos que el texto, la síntesis se daba por terminada con el primer audio aunque siguiera sintetizando y Ctrl+C detenía el daemon del usuario. Ahora todos los comandos muestran su recorrido por fases con una duración por etapa, el texto y el JSON salen de un mismo registro de ejecución, `--json` solo cambia stdout y Ctrl+C deja la salida honesta sin tocar un daemon ajeno. El contrato, las guías de comando y los documentos de uso y de diseño describen esta salida con muestras reales.

### Cambiado

- **Salida por fases de los comandos `speech`:** `say`, `synthesize`, `transcribe`, `dub`, `denoise`, `play`, `list` y `remove` abren con una cabecera y, cuando el recorrido tiene varias fases, un mapa de fases (`Texto → Voz → Guardado`). Cada fase lleva su título y cada etapa su número `[n/N]`, su duración y su dato; los resultados cuelgan bajo su etapa con `│`, las etapas omitidas se marcan `○` y las fallidas `✗`. Tras un separador, el cierre da el total y el desglose por fase.
- **El respiro de la salida es una sola regla:** una línea en blanco separa dos bloques siempre que ya se haya escrito algo y lo último no sea otra línea en blanco ni el separador. La cabecera deja una línea en blanco detrás (con `Daemon · …`, `Reparación de …`, `self update` y todos los comandos con recorrido), el título de cada fase la lleva delante, el plan de una confirmación se separa de su pregunta y el cierre se separa del cuerpo cuando no lo precede el separador; nunca salen dos blancos seguidos ni un blanco detrás del separador.
- **Ajuste a la anchura de la terminal:** con stderr en una terminal, los avisos, el `Error:` con su `Solución:` y las líneas de un plan se ajustan al ancho de esa terminal, con la continuación alineada bajo el texto; una ruta o una URL más ancha que la columna no se parte. Sin terminal van en una sola línea.
- **`--json` solo cambia stdout:** la cabecera, las etapas, los avisos y el cierre salen por stderr igual con y sin `--json`, y también el `Error:` y la `Solución:` de un error. Con stdout redirigido, `transcribe` y `synthesize` escriben su resultado etiquetado (`Transcripción: …`, `Audio: …`).
- **Avisos `⚠` bajo la etapa que los causa:** un aviso sale con `⚠` justo debajo de la etapa que lo originó y se registra en `warnings` del envelope; `Aviso:` queda solo para los comandos que no tienen ninguna etapa.
- **Confirmaciones fuera del reloj:** la cabecera sale antes de preguntar, la pregunta no cuenta en el tiempo y la cancelación sale tras el separador y sin cuerpo, en todos los comandos con confirmación: `Cancelado; no se ha borrado nada.` en los comandos que borran y `Cancelado.` en el resto. El envelope `cancelled` lleva las claves comunes y `stages` vacío.
- **Ctrl+C:** durante una etapa deja `✗ <texto>  <duración> · interrumpido`, el separador e `Interrumpido en <t>`; antes de cualquier etapa deja `Interrumpido; no se ha modificado nada.`. Sale con 130 y, con `--json`, emite el envelope de error con `reason` `interrupted`.
- **Envelope JSON común:** todo envelope añade `context`, `total_ms`, `stages` (identificador, fase, inicio y fin de cada etapa, y si falló, se interrumpió, se omitió o fue transitoria) y `warnings`, y sale exactamente uno por proceso. El envelope de error conserva `error` y `reason` y suma lo mismo, de modo que una etapa fallida queda registrada.
- **Etapa `synthesizing` con su duración real:** se cierra cuando la síntesis termina de verdad, no con el primer audio. `playing` se abre en paralelo en cuanto suena la primera muestra, anota los cortes en vivo y se cierra al terminar el audio.
- **`denoise --json` emite un único envelope** con `status`, `files` y `summary`, en lugar de una línea JSON por archivo y un resumen. Cada archivo es una etapa numerada `[i/N]`.
- **Salida por fases de `voice`, `translate` y `daemon`:** `voice clone` recorre `Entrada → Voz` (`reading` o `capturing`, `denoising` si hay `--denoise`, `cloning` y `saving`), `voice remove` y `translate` abren con su cabecera y contexto, y `daemon start`, `stop` y `restart` pintan `starting`, `warming` y `stopping` con el mismo stderr con y sin `--json`. `translate` sin traducción necesaria (mismo idioma) no pinta cabecera ni etapas.
- **Aviso de referencia corta en `voice clone`:** si la referencia dura menos de 5 s, el mínimo recomendado, el aviso sale como `⚠` bajo la etapa `reading` (o tras truncar la grabación) y se registra en `warnings` del envelope.
- **Cabeceras de `voice remove` y `speech remove`:** `voice remove` abre con `Borrado de la voz <nombre>` y `speech remove` con la de su audio sintetizado; los dos recorren una etapa `removing`.
- **Cabecera `x-schema-version` en toda respuesta del daemon:** antes solo la llevaban las respuestas en stream; ahora la lleva cada respuesta, y la CLI rechaza con `daemon_version_mismatch` un daemon de otra versión.
- **`/synthesize` del daemon emite el evento `translation`:** justo después de traducir y antes de sintetizar, solo si los idiomas difieren, con las mismas claves que en `/dub`.
- **Eventos `denoise` y `save` en `/voices/clone`:** el daemon anuncia la limpieza de la referencia y el guardado de la voz como etapas propias, igual que `/synthesize` y `/dub` anuncian las suyas. `/dub` emite `denoise_queue` con latidos mientras espera su turno de limpieza.
- **`/transcribe` es un stream NDJSON:** emite eventos de progreso y un evento final con el resultado, en lugar de una única respuesta JSON.
- **`daemon restart` comprueba el modelo antes de parar:** si falta el modelo de síntesis falla con `model_missing` sin tocar el daemon en marcha ni su pidfile.
- **Cierre de `daemon start` y `daemon restart`:** lleva solo `· pid N`, sin repetir el tiempo del calentamiento, que ya consta en su etapa.
- **`already_running` y `not_running` sin etapas:** `daemon start` con un daemon ya en marcha y `daemon stop` sin daemon no recorren ninguna etapa: tras la cabecera dan su cierre directo y su envelope no lleva etapas.
- **`daemon restart` sin daemon:** marca la parada como omitida, `○ Deteniendo el daemon… · no había ningún daemon en marcha`, y sigue con el arranque.
- **Salida por fases de `setup`, `cleanup`, `self install`, `self update`, `self uninstall` y `doctor --repair`:** abren con una cabecera, recorren una fase con etapas `[n/N]` y cierran con el cierre común, sin nada después. Los datos del resumen de `self install` (PATH, modelos) pasan a ser notas de sus etapas, y `--no-modify-path` se indica en la cabecera y en el `context`. `doctor --repair` tiene una etapa única `repairing`.
- **Descargas de modelos como una etapa por modelo:** `setup`, `self install` y el hijo de `self update` muestran una etapa `downloading` por modelo, con el nombre del modelo en la fila, y el porcentaje y la velocidad en su detalle, sin barras de progreso. Sin terminal, la etapa se anuncia una vez y deja un latido cada 10 s; `AVI_SETUP_HEARTBEAT` sigue saliendo con `AVI_SETUP_WATCHDOG`. `setup --force-update` añade la etapa `purging` antes de las descargas.
- **Forma única de fila:** toda etapa se lee `[n/N] <símbolo> <texto>  <duración> · <detalle>`, en curso, terminada, fallida, interrumpida, omitida, en el anuncio sin terminal y en el latido. El texto es el gerundio mientras la etapa está en curso, falla, se interrumpe o se omite, y el participio al terminar; la duración empieza siempre en la misma columna, cuyo ancho reserva el registro al declarar el recorrido; los subestados y el progreso van al detalle, tras la duración. Las listas de modelos (`setup`, `self install`) y de archivos (`speech denoise`) anclan la fila con el nombre del elemento desde que se abre, de modo que una descarga interrumpida deja `✗ <modelo>  <duración> · interrumpido`. Con terminal, una fila demasiado larga acorta primero el detalle y después el texto.
- **Textos de las etapas:** el catálogo da el gerundio y el participio de cada etapa (`Leyendo el audio…` / `Audio leído`, `Sintetizando…` / `Audio sintetizado`, `Iniciando el daemon…` / `Daemon iniciado`, `Borrando los modelos…` / `Modelos borrados`). El guardado dice `Audio guardado` en `speech synthesize` y `Voz guardada` en `voice clone`. Las esperas de la síntesis (`esperando turno`, `calentando el motor`, `cargando la voz`), `reproduciendo`, `reproduciendo el resto` y `N cortes`, y el aviso `puede tardar varios minutos` de la clonación son detalles de su fila. Una etapa omitida (`○`) deja en blanco el hueco de la duración y pone el motivo en la columna del detalle.
- **Grabación en la fila común:** `● Grabando…  <t> · máximo m:ss · <medidor>` lleva el tiempo en la columna común y el máximo, el medidor de nivel y la indicación de Enter en el detalle; el `●` sigue en rojo.
- **`Eliminación de ruido`:** `speech denoise` abre con `Eliminación de ruido · N archivos` y cierra con `✓ Eliminación de ruido completada`, también con `--dry-run`.
- **Porcentaje de descarga al ritmo de la red:** el porcentaje, el tamaño y el latido de las descargas de modelos siguen los bytes recibidos por la red, y la velocidad en curso es la de los últimos 3 s; la fila terminada conserva la velocidad media de toda la descarga.
- **Salida de `setup` con párrafo de apertura:** la cabecera ya no lleva el número de modelos (`Setup · descarga de modelos`, `Setup · descarga forzada` con `--force-update` y `Setup` cuando no falta nada) y una línea en blanco la separa de la explicación. Un párrafo de dos líneas dice cuántos modelos necesita la aplicación y cuánto espacio en disco suman, con una línea `Falta 1 de ellos` o `Faltan N de ellos` cuando algunos ya están descargados. La pregunta es `¿Deseas continuar con la descarga?`, o `¿Deseas continuar?` tras un único párrafo de borrado, de dos líneas y con la misma frase del tamaño, con `--force-update`. El cierre da la suma de los tamaños fijados de los modelos descargados, `N modelos, X GB de espacio en disco`, que es determinista.
- **Tabla de descarga en vivo:** en una terminal de al menos 99 columnas, `setup` pinta las descargas como una tabla con marco redondeado que se repinta en el sitio, con las columnas `N°`, `MODELO`, `ESTADO`, `PROGRESO`, `VELOCIDAD`, `TIEMPO` y `DESCARGA`, numeradas como las líneas de etapa del recorrido (de `2/6` a `6/6` con `--force-update`). Va entre dos líneas en blanco y su borde inferior hace de separador, así que el cierre no lleva tras ella la regla de 50 `─`. Entre 66 y 98 columnas muestran una forma compacta de una línea por modelo, que conserva la regla. Con una terminal más estrecha, con más de 20 modelos, sin terminal, con `AVI_NO_PROGRESS` o con salida anidada se mantiene una fila por modelo.
- **Fase de voz y respiro entre fases:** la fase de síntesis se llama `Voz` en el mapa, el título y el desglose (antes el título decía `Voz · streaming`), y cada fase del recorrido se separa de lo anterior con una línea en blanco.
- **Resultados largos ajustados al ancho:** en una terminal, el texto de un resultado `│` (la transcripción o la traducción de `dub`, por ejemplo) se parte en líneas del ancho de la terminal y cada continuación repite la sangría y la barra. Con la salida redirigida sigue siendo una línea por texto.
- **Latencia y primer audio:** `speech say` y `speech dub` informan dos medidas con definición única. `primer audio` (`first_audio_ms`) cuenta desde que se abre la síntesis y se muestra en su fila; `latencia` (`latency_ms`, clave nueva del JSON) cuenta desde que el comando tiene toda su entrada (en `dub`, el fin de la fase `Entrada`) hasta ese mismo primer audio, y es el dato que lleva el cierre en lugar de `primer audio`. El total del cierre sigue siendo el tiempo transcurrido.
- **Ancho real de la terminal en Unix:** el ancho se lee de la terminal (`TIOCGWINSZ`) y, si no se puede consultar, se asumen 80 columnas.
- **Simulaciones con cabecera, plan y cierre común:** `cleanup --dry-run`, `self uninstall --dry-run` y `speech denoise --dry-run` escriben la cabecera, el plan por stdout (o dentro del envelope `planned`, con `context` y sin `stages`) y `✓ Simulación completada · no se ha borrado nada`.
- **La etapa `stopping` solo con un daemon activo:** `cleanup`, `self install`, `self update` y `self uninstall` solo muestran la etapa si había un daemon en marcha; en `cleanup` deja de ser una etapa falsa.
- **Hijo de `self update` anidado:** el binario nuevo pinta sus etapas sin numerar y sangradas dentro de `replacing`, sin cabecera ni cierre. El padre solo lo corta si deja de emitir latidos, así que una descarga larga pero viva ya no se aborta.
- **Veredicto de `doctor` también con `--json`:** se escribe siempre por stderr.
- **Hasta 1000 caracteres por síntesis:** el máximo de texto pasa de 500 a 1000 caracteres. Medido con la voz de fábrica en español y en inglés, el motor actual sintetiza textos de hasta 1000 caracteres completos y sin degradación del habla.
- **Doblaje de hasta 30 s:** el audio de entrada de `speech dub` pasa de 40 a 30 s, igual que la referencia de `voice clone`. Treinta segundos de habla son unos 500 caracteres, así que el texto traducido queda con margen bajo el máximo de síntesis.
- **Temperatura de síntesis 0,45:** la de producción pasa de 0,35 a 0,45, la nueva temperatura por defecto del motor `qwen-tts-engine` 1.4.0. Es la que menos voz crujiente añade al cierre de las frases y la que suena más natural a la escucha. Cambia el audio de toda síntesis sin `--temperature`.
- **Motor `qwen-tts-engine` 1.4.0:** queda fijado como versión del motor, y `SOURCE-OFFER.md` apunta a su tag y a su archivo de fuentes.
- **Dependencias:** se retira `indicatif` de `avi-lifecycle`.
- **Cabecera de licencia en la configuración del pipeline y en los manifiestos:** `cargo xtask headers --check` pasa a exigirla también en los `.yml` y `.toml` propios. La llevan `.circleci/config.yml`, `Cargo.toml`, `rust-toolchain.toml` y los 14 `Cargo.toml` de los crates, que antes quedaban fuera del control.
- **`crates/denoise` pasa a la MPL-2.0:** su `Cargo.toml`, su `LICENSE` y sus 20 archivos `.rs` declaran la MPL-2.0 como el resto del repositorio, así que el control de cabeceras ya no excluye ningún crate. `THIRD-PARTY-LICENSES.md` se regenera sin su entrada MIT.
- **Pruebas sobre la documentación retiradas:** se eliminan las dos pruebas que leían las guías y el contrato para vigilar versiones y flags, y los envelopes de referencia de `translate --daemon` y de `daemon stop` con la parada sin concluir pasan a ser los reales y se comparan en toda su forma.

### Corregido

- **Descarga interrumpida o fallida sin nombre:** una descarga de `setup` o `self install` interrumpida o fallida perdía el nombre del modelo en su fila.
- **Porcentaje de descarga a saltos:** el porcentaje avanzaba a saltos porque medía lo escrito a disco y no lo recibido, y la velocidad era la media acumulada de ese contador retrasado.
- **Latido del watchdog callado con la red activa:** el latido de la descarga se callaba mientras la red seguía entregando datos.
- **Línea viva congelada con `--json`:** con `--json` y terminal, la línea `● Grabando` quedaba pegada en pantalla al pulsar Enter. Ahora se borra igual que sin `--json`.
- **Dos medidas del primer audio:** la etapa de síntesis medía un fragmento más que el `first_audio_ms` del JSON. Ahora es una sola medida, desde que abre `synthesizing` hasta la primera muestra en el dispositivo, igual en la terminal y en el JSON.
- **`Guardando…` pegado al JSON:** `speech synthesize --json` con terminal dejaba `Guardando… 0,0 s` en la misma línea que el envelope. Ahora la etapa `saving` (`Audio guardado`) se cierra antes de emitirlo.
- **Ctrl+C que mataba el daemon del usuario:** interrumpir un comando cliente terminaba el daemon registrado, aunque lo hubiera arrancado otro, y la salida quedaba entre el código 130 y el 5. Ahora solo se detiene el daemon que lanzó el propio proceso, y la salida es siempre 130.
- **Avisos de las consultas fuera del JSON:** los avisos de las consultas no llegaban a `warnings` del envelope.
- **`daemon stop` sin `✗` al fallar:** una parada que no concluía no marcaba la etapa como fallida. Ahora deja `✗ Deteniendo el daemon…`, el separador y el `Error:` en ambos modos.
- **Error de una parada fallida con `pid Some(N)`:** el mensaje mostraba el formato de depuración de la opción en lugar del número.
- **`daemon restart` dejaba sin daemon:** con el modelo ausente paraba el daemon y luego no podía arrancarlo. Ahora comprueba el modelo primero.
- **stderr distinto con `--json`:** `daemon start`, `cleanup`, `self uninstall`, `setup`, `self install`, `self update` y `doctor` escribían cosas distintas por stderr con y sin `--json`. Ahora es el mismo en ambos modos.
- **`doctor` sin `Solución:`:** con comprobaciones fallidas, el `Error:` no decía qué hacer. Ahora añade la línea `Solución:` con las órdenes que resuelven las comprobaciones fallidas (o, si ninguna trae orden, una indicación genérica), con y sin `--json`.
- **`cleanup` cerraba con `✓` con rutas sin borrar:** ahora marca la etapa incompleta, avisa por cada ruta y sale con error.
- **`self uninstall` salía con 0 con rutas sin borrar:** ahora sale con error y publica `failed`.
- **La pregunta de `self update` contaba en el total:** ahora queda fuera del reloj.
- **Avisos sueltos tras el cierre de `self install` y `self update`:** ahora cuelgan de su etapa.
- **`self update` abortaba a los 60 s una descarga de modelos en curso:** el traspaso solo se corta si el binario nuevo deja de dar señales de vida.
- **El error de `setup_failed` salía dos veces en `self update`:** ahora sale una vez.

### Notas de release

Cambios incompatibles de los envelopes y de la salida de todos los comandos.

- **`--json` ya no suprime la cabecera ni el cierre en stderr.**
- **`--json` con `2>&1` no está soportado:** el stderr de texto y el envelope se mezclarían en el mismo flujo.
- **PowerShell 5.1 trata las líneas de stderr como errores** cuando se redirigen o se capturan; use `--json` y lea solo stdout.
- **Cierre de simulación:** pasa a `Simulación completada · no se ha borrado nada`. Las operaciones que no borran cancelan con `Cancelado.`.
- **`CLI_SCHEMA_VERSION` pasa a `"7"`:** el envelope de la CLI gana las claves comunes y los `status` nuevos `cloned` (`voice clone`) y `translated` (`translate`). Un consumidor con vocabulario cerrado debe adoptarlos.
- **`reason` nuevo `interrupted`** (exit 130), emitido en el envelope de error cuando Ctrl+C interrumpe un comando.
- **`status` de `synthesize` y de `transcribe`:** `success` pasa a `synthesized`, y `transcribe` emite `transcribed`. El plugin EvolutiveX-Agents debe adoptar `synthesized`.
- **Etiqueta obligatoria en el stdout de `transcribe`, `synthesize` y `translate` sin `--json`:** la salida es `Transcripción: <texto>`, `Audio: <ruta>` y `Traducción: <texto>`, no el valor desnudo. Un pipe que lea el valor sin etiqueta deja de funcionar; la vía de máquina es `--json`.
- **`denoise --json` pasa de JSONL a un envelope único.**
- **`name` en las etapas de lista de `stages`:** las etapas `downloading` de `setup` y `self install` y las `denoising` de `speech denoise` llevan `name` con el nombre del modelo o del archivo. `CLI_SCHEMA_VERSION` no cambia porque la clave es aditiva.
- **`DAEMON_SCHEMA_VERSION` pasa a `"8"`:** `/transcribe` es un stream NDJSON, no una respuesta JSON única, y toda respuesta lleva la cabecera `x-schema-version`. Tras actualizar hay que ejecutar `daemon restart`.
- **`reason` nuevo `daemon_version_mismatch` (exit 5):** la CLI rechaza un daemon de otra versión, y su solución es `daemon restart`.
- **`setup` sin descargas responde `already_provisioned`:** con todos los modelos presentes ya no devuelve `completed`. Sus `status` son `completed`, `already_provisioned` y `cancelled`.
- **`self update --check` no lleva `status`:** es una consulta; muestra `Versión instalada:` y `Versión disponible:` sin cabecera. `self update` ya al día responde `already_up_to_date`.
- **`reason` nuevo `cleanup_incomplete` (exit 23):** `cleanup` con rutas sin borrar conserva `status: cleanup_complete` y el `reason` indica que el éxito es parcial. `cleanup --json` publica `failed` y `kept`.
- **`reason` nuevo `uninstall_incomplete` (exit 24):** `self uninstall` con rutas sin borrar; `program_dir_kept` tiene prioridad. `self uninstall --json` publica `failed`.
- **Las simulaciones dejan `removed` vacío:** `cleanup --dry-run --json` y `self uninstall --dry-run --json` llevan el plan solo en `planned`, y `removed` es `[]` porque no se borró nada. Un consumidor que leía el plan de `removed` debe leerlo de `planned`.
- **`doctor --repair --json` lleva `status: "repaired"`;** `doctor` a secas sigue sin `status`.
- **`self install --json` lleva `modify_path` en `context`.**

## [0.47.0] — 2026-11-26

La clonación desde el micrófono grababa a 16 kHz para un codificador que trabaja a 24 kHz, así que perdía la banda de 8 a 12 kHz, y la limpieza de la referencia atenuaba las pausas antes de que el motor las compactara. Ahora la captura conserva esa banda, la limpieza solo quita el ruido ambiental y la voz de fábrica se regenera con esa ruta. Además, una voz de fábrica nueva no llegaba a las instalaciones existentes, porque la `default` solo se escribía si faltaba: ahora se reinstala en el primer uso, se actualice por el canal que sea. La versión fija el motor `qwen-tts-engine` 1.3.0, que preprocesa la referencia de clonación y comparte con AVI la voz de fábrica nueva.

### Cambiado

- **Captura de la referencia de `voice clone` desde el micrófono:** graba a 48 kHz con `--denoise` (la tasa de DPDFNet) y a 24 kHz sin él, en lugar de a 16 kHz. La transcripción sigue grabando a 16 kHz.
- **Voz de fábrica `default`:** el asset `crates/avi-store/assets/default/reference.qvoice` se regenera desde `Speech Sampler.wav` con `voice clone --denoise`. La voz suena distinta a la de la 0.46.1.
- **Motor de síntesis `qwen-tts-engine` 1.3.0:** preprocesa la referencia de clonación (pasa-altos de 70 Hz, recorte de los silencios inicial y final, pausas de más de 260 ms compactadas a 100 ms y RMS normalizado a -20 dBFS), así que la misma referencia da otra huella de timbre que con la 1.2.1, y trae la voz `default` nueva, con el mismo x-vector que el asset de AVI. Cambia el audio para la misma petición.
- **`cargo xtask package` compila el binario que empaqueta:** ejecuta `cargo build --release --package ai-voice-interconnector --features full` desde el árbol actual y reenvía a la compilación lo que va tras `--`. Ya no hace falta compilar antes de `package` ni de `cargo xtask install`. Los cuatro jobs de build de la CI compilan, prueban y empaquetan con un único `cargo xtask package --expect-version X.Y.Z -- --verbose --timings`.
- **Humo único del binario:** el humo de `xtask package` es el único y sustituye a los de los jobs de build. Exige a `version --json` el nombre, la versión del `Cargo.toml` y la `schema_version` vigente, que toma de `avi-core`, así que `cargo xtask pins --check` deja de vigilar un literal en la CI. Corre con la raíz de datos y el contenedor de caché en un temporal propio.
- **`cargo xtask install --yes`:** reenvía `--yes` a `self install`, así que el build local se instala sin terminal.

### Corregido

- **Empaquetado de un binario viejo:** `cargo xtask package` tomaba el binario que hubiera en `target/release`, aunque fuera de otra versión o de otra revisión del código, y lo empaquetaba. Ahora lo compila desde el árbol actual y falla si la versión que informa no es la del `Cargo.toml`.
- **Humo del empaquetado sobre los datos del usuario:** el humo de `xtask package` ejecutaba `voice list` sobre la raíz de datos real, así que empaquetar en local podía reinstalar la voz de fábrica de esa instalación y borrar sus audios sintetizados. Ahora corre en un estado temporal.

### Notas de release

Cambios incompatibles de la voz de fábrica y de la actualización; las claves, las opciones y las versiones de esquema no cambian, y el `reason` nuevo se suma a los existentes.

- **`voice clone --name default` se rechaza**, con o sin `--force`: exit 2 `cannot_clone_default` en la CLI y `400` `cannot_clone_default` en el daemon. El contenido de `default` es el asset embebido, que AVI restituye en cada uso; para usar otra voz se clona con otro nombre.
- **`self install` deja de migrar voces de versiones anteriores a la 0.46.0:** ya no borra las voces clonadas en `.qvoice` v3 ni las carpetas `ryan/` y `vivian/`, y no imprime avisos de migración. Una instalación que venga de una versión anterior a la 0.46.0 debe borrar esas voces con `voice remove` o `cleanup --voices`.
- **El motor 1.3.0 cambia el audio para la misma petición**, y una voz clonada de nuevo da otra huella de timbre que con la 1.2.1, por el preprocesamiento de la referencia.

- **Limpieza de la referencia de clonación:** `--denoise` aplicaba una compuerta de pausas de -25 dB que atenuaba la referencia antes de que el motor compactara los silencios. Ahora solo quita el ruido ambiental, igual que en la transcripción.
- **Actualización de la voz de fábrica:** la inicialización del almacén solo escribía `default/reference.qvoice` si faltaba, así que una versión con otra voz de fábrica dejaba la anterior en las instalaciones existentes. Ahora la reinstala si difiere del asset embebido y borra antes sus audios sintetizados, que se hicieron con la voz anterior. Cubre `self install`, `self update`, Homebrew y los binarios sin recibo, porque ocurre en el primer uso de la voz.

## [0.46.1] — 2026-11-25

Los mecanismos oficiales de limpieza no dejaban residuos en una instalación sin recibo (descarga manual, binario de desarrollo o Cask de Homebrew), conservaban el modelo que la 0.46.0 dejó de fijar y las pruebas de AVI dejaban claves en el registro de Windows. Esta versión deja el estado en cero en esos casos y explica qué datos guarda el sistema operativo por su cuenta y cómo borrarlos.

### Añadido

- **Aviso de los datos del sistema operativo en `self uninstall`:** el plan avisa de lo que el sistema operativo guarda por su cuenta al usar AVI (permiso de micrófono, reglas del firewall y preferencias de audio por aplicación) y enlaza la documentación de cómo borrarlo en Windows, macOS y Linux (`docs/CLI/commands/SELF.md`, sección «Datos del sistema operativo»). AVI no los borra.

### Cambiado

- **Motor de síntesis `qwen-tts-engine` 1.2.1:** versión de parche sin cambios de comportamiento ni de audio; sus pruebas dejan de dejar temporales fuera de `target/`.
- **`cleanup --all` sin recibo de instalación:** deja el estado en cero (raíz de datos entera, modelos, temporales y ficheros de bloqueo), como `self uninstall`, y `cargo xtask clean --app` lo encadena cuando `self uninstall` responde `not_installed`. Con recibo no cambia.
- **Poda de modelos retirados:** `setup` retira de la carpeta de modelos exclusiva los modelos que la versión ya no fija (por ejemplo, el CustomVoice que dejaron las instalaciones anteriores a la 0.46.0). En una caché compartida no cambia.
- **Evidencia de la skill E2E:** pasa de `%TEMP%` a `target/e2e-evidence`, que retira `cargo xtask clean`.

### Corregido

- **Claves de registro de las pruebas:** las pruebas de ciclo de vida ya no dejan la clave `HKCU\Software\AI-Voice-InterConnector`, y `cargo xtask clean` borra las claves de prueba huérfanas.

## [0.46.0] — 2026-11-24

La CLI no mostraba qué etapa estaba trabajando ni cuánto tardaba, el contador se congelaba mientras sonaba el audio o se grababa con el micrófono, los errores mezclaban texto de bibliotecas en inglés y casi nunca decían qué hacer, y cada comando presentaba su salida a su manera. Ahora todos los comandos comparten un único núcleo de presentación: abren con una línea de contexto, muestran cada etapa con su duración, cierran con un resumen común y, ante un error, dicen qué pasó y qué hacer con la orden concreta. El usuario sabe en todo momento qué ocurre y qué debe hacer, sin funcionalidades nuevas y sin cambiar las claves ni los códigos de los contratos de máquina. Además, la terminal ya no marca como terminado lo que aún espera: explica las esperas de la síntesis y el cambio de voz mientras ocurren, mide el primer audio desde que el usuario empieza a esperar y no repite líneas en los comandos de una sola etapa.

Por otra parte, la síntesis deja el motor C que AVI vendorizaba y compilaba para consumir el binario publicado de **`qwen-tts-engine` 1.2.0**, un port a Rust del mismo motor: el programa ya no incluye ni compila código del motor, lo descarga verificado por hash y lo distribuye en la raíz de su bundle, así que compilar AVI ya no necesita gcc ni make. Con la misma voz, el audio cambia, y el motor nuevo es más rápido: medido con su versión 1.0.0, el primer audio mejora en las ocho celdas medidas y la memoria comprometida del residente baja de 1 503 a 1 346 MB. Además, la voz empieza sin el silencio inicial que dejaba el modelo y la última sílaba ya no se oye cortada. Las voces `.qvoice` v3 y las locuciones grabadas con el motor C dejan de servir y se borran al actualizar.

### Añadido

- **Línea `Solución:` en los errores:** todo error en texto sale como `Error: …` seguido, cuando hay remedio, de `Solución: …` con la orden concreta, a partir de una tabla única por `reason`. El texto técnico de las bibliotecas pasa al campo de detalle, que sale en `--json` tras ` Detalle:` y en las trazas.
- **Grabación con medidor:** con terminal, la grabación muestra `● Grabando m:ss / m:ss`, un medidor de nivel y `Enter para detener`; avisa al alcanzar el límite y avisa si no se detectó voz (el tramo más fuerte no supera −43 dBFS) sin cortar el comando.
- **Eventos `transcript` y `translation` en `/dub`:** el daemon envía la transcripción y la traducción en cuanto existen, y `speech dub` las muestra antes de que suene el audio. Son eventos nuevos sin cambio de `DAEMON_SCHEMA_VERSION`.
- **`speech remove --yes` y su confirmación:** `speech remove` pregunta `[s/N]` con terminal y sale con `confirmation_required` (2) sin terminal y sin `--yes`. `voice remove` pregunta siempre, tenga o no audios sintetizados.
- **Nuevos `reason`:** `speech_metadata_corrupt` (1), `output_exists` (2) y `empty_transcript` (2, la transcripción o el doblaje no reconocieron voz en el audio).
- **Color y `NO_COLOR`:** verde, rojo, amarillo y atenuado solo en una terminal; `NO_COLOR` lo desactiva.

### Cambiado

- **Etapas, contexto y cierre comunes:** cada etapa permanente deja `✓ <texto>  <duración>`, salvo que sea la única etapa de trabajo del comando (ver «Etapa única»), la etapa en curso se repinta debajo y el comando cierra con `✓ <acción> en <duración>`. `AVI_NO_PROGRESS` silencia solo las etapas.
- **Esperas de la síntesis como texto vivo:** `Esperando turno para sintetizar…` (otra síntesis tiene el turno) y `Calentando el motor…` son textos de la propia etapa de síntesis, con un solo reloj, y ya no cierran la síntesis como hecha. Sin terminal se escribe el anuncio inicial de la etapa y sus latidos de 10 s.
- **`Cargando la voz…`:** al arrancar el motor un residente (primer uso, cambio de voz o residente degradado), por el daemon o en local, la línea viva lo dice y vuelve a `Sintetizando…` cuando el residente está listo. El motor avisa ese paso con un tipo nuevo, `SynthesisStep`.
- **Etapa única:** `translate`, `speech play`, `voice remove`, `doctor --repair`, `cleanup`, `voice clone` con archivo y sin `--denoise`, y `speech synthesize` sin `--play` y sin traducción solo escriben el cierre, sin la línea `✓` de su etapa, que lo repetiría. Con `--json` no hay cierre y la línea de la etapa se conserva.
- **`voice clone --denoise` en local:** la limpieza de ruido de la referencia muestra su etapa `Limpiando el ruido…`, igual que por el daemon.
- **Cabecera de los errores:** la línea de contexto se escribe después de validar la invocación y el almacén y antes de cualquier recurso o trabajo, en todos los comandos. Un error de invocación o de almacén (`label_exists`, `voice_exists`, `audio_not_found` de la referencia de `voice clone`) sale sin cabecera; uno de recursos o de trabajo (`model_missing`, `no_input_device`, daemon inalcanzable) sale con ella.
- **Cierre de `daemon start` y `daemon restart`:** con el motor listo, `✓ Daemon listo en <total> · pid N`; si la espera del calentamiento vence o falla, `✓ Daemon en marcha en <total> · pid N · …` con la causa en la misma línea, sin aviso aparte (`daemon restart` conserva `Daemon reiniciado` como acción). `--json` no cambia.
- **Duraciones y plurales:** una sola forma (`0,7 s`, `2 min 35 s`, `1 h 02 min`) y plurales concordados, sin `(s)`.
- **Vocabulario:** «audio sintetizado» sustituye a «locución» y «habla sintética» en todo el texto humano, incluidos los motivos de `preserved[]`.
- **Flujos:** stdout lleva solo resultados (textos, listas, rutas, planes de `--dry-run`); contexto, etapas, cierres, preguntas, avisos y errores van por stderr.
- **Formatos nuevos** de `devices`, `speech list`, `voice list`, `daemon status` (`Daemon: en marcha (pid N, puerto P, motor listo).`), `doctor` (etiquetas en español e indicación por comprobación), planes de `cleanup` y `self uninstall`, y cierre de `self install`.
- **`speech denoise`:** usa los errores y el formato comunes, en español y con decimales con coma; escribe la ruta de cada archivo generado por stdout y conserva sus códigos de salida y su JSONL.
- **Barras de `setup`:** con porcentaje, repintado continuo y tiempo restante estable; desaparece la línea «Total:».
- **Dependencias:** se retiran `indicatif` 0.17, `console` 0.15 y `number_prefix`.
- **Resolución del motor y de los modelos:** el binario se busca en `QWEN3_TTS_BIN`, en la raíz del bundle y, en desarrollo, en `engine-bundle/`, donde lo deja `cargo xtask bootstrap`; desaparecen la búsqueda en el `PATH` y la variable `AVI_ALLOW_CWD_VENDOR`. Los modelos se resuelven solo por su variable (`QWEN3_TTS_BASE_MODEL_DIR`) y por el snapshot de la raíz de modelos de AVI: dejan de buscarse junto al binario y en `vendor/qwen3-tts/`.
- **Motor de síntesis:** AVI deja de vendorizar y compilar el motor y consume el binario publicado de `qwen-tts-engine` `1.2.0`, fijado por versión y SHA-256 por target en `packaging/pins.json` y aprovisionado con `cargo xtask bootstrap`; en el bundle va en su raíz, junto al ejecutable (`qwen_tts[.exe]`). No quedan en AVI fuentes del motor, ni `cargo xtask build-engine`, ni su compilación en la CI: **ya no hacen falta gcc ni make** para compilar AVI.
- **El audio cambia:** con la misma voz, texto y semilla, el audio del motor nuevo es otro y su duración puede variar. En el A/B intercalado por el daemon, hecho con la versión 1.0.0 del motor (mismos parámetros y voz, 5 repeticiones, mediana) el primer audio mejora en las ocho celdas —de 732 a 505 ms la que menos y de 1 344 a 665 la que más— y el RTF en seis de ocho; en las otras dos el motor C sale por delante solo porque deja unos 0,7 s de silencio final que alargan su audio, y en tiempo absoluto el motor nuevo sintetiza más rápido en cinco de ocho. La memoria comprometida del residente baja de 1 503 a 1 346 MB y el arranque del residente sube de 1,47 a 1,59 s porque el motor se autocalienta. La escucha del usuario fue aceptable, con poca diferencia audible entre motores y mejor calidad de clonación percibida en el nuevo.
- **Principio y final del audio:** el motor ya no entrega el silencio con que el modelo empieza cada síntesis y cada tramo de texto marcado, y retiene la última sílaba hasta que se apaga. En las mediciones del motor, la voz empieza a sonar a los 40 ms del audio en lugar de a los 480 (mediana), y en streaming se oye antes: de 806 a 569 ms y de 794 a 613 ms. A cambio, el primer bloque de audio llega unos 170 ms más tarde, porque ya trae voz, y el «primer audio» que muestra AVI sube en esa medida. Las pausas del texto marcado se oyen más cortas, porque cada tramo ya no suma su propio silencio.
- **Solo el modelo Base:** AVI deja de aprovisionar el checkpoint CustomVoice y retira los presets `ryan` y `vivian`; toda voz, la de fábrica incluida, se sintetiza con el modelo Base (`qwen3-tts-0.6b-base`).
- **Voz `default` en `.qvoice` v6:** el asset de fábrica pasa al formato v6 del motor (4112 bytes, mismo x-vector), el único que el motor nuevo lee y escribe.
- **Voces `.qvoice` v3 borradas al actualizar (irreversible):** las voces clonadas con el motor C —del usuario y del plugin— se borran al actualizar, con sus locuciones, junto con las carpetas `ryan/` y `vivian/`; hay que volver a clonarlas, y AVI no incluye un conversor. Volver a una versión anterior de AVI no las recupera.
- **Locuciones de la voz `default` borradas al actualizar:** se grabaron con el motor C; los anuncios del plugin se regeneran con su comando `presynth` (`node dist/narrate-ctl.js presynth --voice default`).
- **Variables retiradas:** desaparecen `AVI_TTS_PRECISION`, `AVI_ALLOW_CWD_VENDOR` y `QWEN3_TTS_MODEL_DIR`; el motor tiene un único perfil de precisión y un solo modelo.
- **Errores del motor en español:** el campo `error` que el motor devuelve —informativo, sin garantía de forma ni de idioma— llega al usuario en español; el contrato de AVI sigue siendo el `reason` de la salida `--json`.
- **ONNX Runtime desde NuGet:** Microsoft retiró de GitHub el repositorio de ONNX Runtime y sus descargas, y AVI toma la misma versión 1.28.0 del paquete oficial `Microsoft.ML.OnnxRuntime` de nuget.org, fijado por su SHA-256 en `packaging/pins.json`. Las bibliotecas son las que distribuía la 0.45.2: idénticas en Windows y Linux, y en macOS el mismo build con la firma de Microsoft.
- **FFmpeg de Linux, build de fin de mes:** BtbN borró el build de FFmpeg 9.0.2 que AVI fijaba para Linux, y AVI fija el de fin de octubre (`n9.0.2-39-g7adfbe40dc`). Solo se fijan builds del último día de un mes, que BtbN conserva dos años.

### Corregido

- **`self update` sin terminal:** sin `--yes`, la confirmación sale como `confirmation_required` con código 2 en lugar de `lifecycle_failed`.
- **Contador congelado:** el contador de `Reproduciendo…` y el de la grabación avanzan hasta el final, en local y por el daemon.
- **Tiempo restante de `setup`:** deja de mostrar valores absurdos.
- **`✓ Voz sintetizada` falso:** con otra síntesis en curso o el motor calentándose, `speech say` y `speech synthesize` por el daemon cerraban la síntesis como hecha en 0,5 s antes de sintetizar nada y el cierre decía «primer audio 0,5 s» cuando se había esperado 6,6 s. Ahora la espera es parte de la síntesis y «primer audio» la cuenta.
- **`✓ Daemon iniciado  0,0 s` falso:** `daemon start` y `daemon restart` abrían «Iniciando» y «Calentando» seguidos antes de arrancar nada. Cada etapa se abre ahora cuando ocurre su trabajo.
- **`✓ Voz precargada` falso:** `voice clone` por el daemon anunciaba como terminada una precarga que sigue en segundo plano.
- **Aviso contradictorio del arranque:** con el equipo cargado, «el motor sigue calentándose» iba seguido de un cierre `✓` que lo contradecía; ahora el cierre lo dice en una sola línea.

### Notas de release

Cambios incompatibles del texto humano, de los flujos y del motor de síntesis; las claves, las opciones y las versiones de esquema no cambian. `DAEMON_SCHEMA_VERSION` tampoco se mueve por los nuevos valores de `stage` del daemon, porque `stage` es un valor y el cliente ignora los que no conoce.

- `first_audio_ms` (y la etapa y el extra «primer audio») incluyen la espera de turno, el calentamiento del motor y la carga de la voz, y no solo la síntesis.
- El NDJSON del daemon emite un `progress` inmediato al entrar en la fase de síntesis (`queued`, `warming` o `synthesis`), `synthesis` solo con el lock tomado y la etapa nueva `loading_voice` cuando arranca un residente; `/voices/clone` ya no emite `warmup`.
- El cierre de `daemon start` pasa de `Daemon iniciado` a `Daemon listo` (motor listo) o `Daemon en marcha` (calentamiento sin terminar o fallido).
- Los comandos de una sola etapa ya no escriben la línea `✓` de su etapa, y los errores de invocación y de almacén ya no llevan línea de contexto.
- Los cierres pasan de stdout a stderr.
- Los planes de `--dry-run` pasan a stdout.
- `speech remove` y `voice remove` piden confirmación: los scripts sin terminal necesitan `--yes`.
- El `error` del JSON termina siempre en punto y puede llevar ` Detalle: …`.
- Un metadato corrupto ya no es `io_error`, sino `speech_metadata_corrupt`.
- Un archivo sin audio en la limpieza de ruido es `invalid_audio`, que en el daemon responde 400 en lugar de 500; un modelo ausente en `speech denoise` sale con código 4.
- `speech denoise` escribe en texto el formato común y la ruta de cada archivo generado por stdout.
- `speech dub` escribe `Transcripción:` y `Traducción:` en cuanto existen, y ya no imprime una línea final por stdout.
- `daemon status`, `devices`, `speech list`, `voice list` y `doctor` cambian su texto.
- Una transcripción vacía en `speech dub` (directo y daemon) pasa de `empty_text` a `empty_transcript`, con el mismo código 2.
- `speech transcribe` y `/transcribe` sobre un audio sin voz pasan de código 0 (HTTP 200) con texto vacío a código 2 (HTTP 400) `empty_transcript`.
- El mensaje de `transcription_failed` pasa a «No se pudo transcribir el audio.», o a «No se pudo cargar el modelo de transcripción.» si falla la carga; ya no lleva el texto de la biblioteca.
- La causa técnica de `transcription_failed` va al detalle del JSON o, en el daemon, a su registro.
- El motor de síntesis es el binario publicado de `qwen-tts-engine` `1.2.0`, en la raíz del bundle; compilar AVI ya no necesita gcc ni make.
- El audio cambia con la misma voz, texto y semilla, y su duración puede variar.
- La voz de fábrica `default` pasa a `.qvoice` v6 y sus locuciones se borran al actualizar; los anuncios del plugin se regeneran con su comando `presynth`.
- Las voces `.qvoice` v3 clonadas —del usuario y del plugin— y sus locuciones se borran al actualizar y hay que volver a clonarlas; el borrado es irreversible.
- Desaparecen `AVI_TTS_PRECISION`, `AVI_ALLOW_CWD_VENDOR` y `QWEN3_TTS_MODEL_DIR`, y los presets `ryan` y `vivian`; solo queda el modelo Base.
- Los errores del motor llegan en español y son informativos: el contrato de AVI es el `reason`.

## [0.45.2] — 2026-11-16

La voz empieza a sonar algo antes en cada locución, sobre todo en las frases cortas: el motor preparaba en serie los pesos del modelo antes de empezar a hablar y ahora reparte ese trabajo entre sus hilos. El audio que se genera no cambia. Además, la síntesis directa y el cambio de voz del daemon dejan de esperar unos 5 s al cerrar el motor anterior. Las locuciones largas se sintetizan algo más rápido, sobre todo con otras aplicaciones usando la memoria, con el mismo audio.

### Cambiado

- **Lectura de filas largas en el motor:** el motor TTS lee una fila por iteración en las matrices de 2048 columnas o más (int8 y q4_0) del producto matriz-vector en AVX2, en lugar de dos, porque dos flujos de lectura simultáneos por hilo rinden menos que uno en filas largas. El audio es idéntico bit a bit y la autoprueba del motor incluye ahora filas largas. Con la voz clonada y un texto largo en un Ryzen 7 5825U, el RTF mediano baja de 0,660 a 0,635 sin carga (−3,7 %, 6 de 6 pares) y de 1,064 a 0,998 con carga de memoria (−6,1 %, 6 de 6); con `ryan` y carga baja de 1,027 a 0,980 (−4,5 %, 4 de 4). El texto corto no cambia.

- **Prefill del Talker:** la conversión de los pesos de bf16 a f32 que se hace en cada petición se reparte entre los hilos del motor en lugar de hacerse en serie. El audio es idéntico bit a bit en los perfiles `mixed`, `int8` y `bf16`, con la voz clonada y con `ryan`. Con el perfil `mixed` y la voz clonada, el prefill de una frase corta baja de 372 a 334 ms sin carga (−10,2 %) y de 524 a 451 ms con la memoria cargada (−13,8 %), y el primer audio baja un 9,8 % y un 7,6 %; el RTF no empeora en ningún caso.

### Corregido

- **Cierre del motor residente:** al soltar un motor vivo (al cambiar de voz en el daemon y al terminar la síntesis directa con `--no-daemon`), la aplicación esperaba hasta 5 s a que terminara solo, algo que no podía ocurrir mientras ella retenía su tubería de entrada, y lo mataba al vencer el plazo. Ahora lo mata y lo recolecta en el acto. La síntesis directa de una frase corta baja de 8841 a 3833 ms (mediana, −5,0 s) y una petición del daemon que cambia de voz baja de 9336 a 4433 ms (mediana, −4,9 s); las peticiones sin cambio de voz no varían. El audio no cambia: el bloque de datos del WAV tiene el mismo md5.

## [0.45.1] — 2026-11-15

El instalador de Windows fallaba bajo Windows PowerShell 5.1 en equipos con PowerShell 7 instalado: dejaba la instalación sin hacer con `No se encuentra ninguna sobrecarga para "ExtractToDirectory" y el número de argumentos "3"`. El instalador deja de depender del módulo que resuelva `PSModulePath` para extraer el paquete, de modo que funciona igual en Windows PowerShell 5.1 y en PowerShell 7+.

### Corregido

- **`install.ps1` bajo Windows PowerShell 5.1 con PowerShell 7 instalado:** extrae el zip con `ZipFile.ExtractToDirectory` de dos argumentos, común a .NET Framework y a .NET, en lugar de `Expand-Archive`, que con un `PSModulePath` heredado de PowerShell 7 se resolvía al módulo de .NET Core y fallaba. La reparación de módulos estándar ya no se basa en que el cmdlet exista, sino en que provenga de los módulos del propio motor (`$PSHOME`). Nueva prueba de la suite del bootstrap con un módulo `Microsoft.PowerShell.Archive` señuelo delante en `PSModulePath`, independiente de la versión de `pwsh` instalada.

## [0.45.0] — 2026-11-15

Una locución larga tardaba 18 s en empezar a sonar porque la aplicación esperaba a que el motor terminara toda la síntesis, y el residente del motor retenía unos 3,35 GiB de memoria privada, que en un equipo de 8 GiB acabarían en el archivo de paginación y romperían esa promesa. La versión hace que `speech say`, `speech dub` y `speech synthesize --play` reproduzcan el audio mientras se sintetiza (la voz empieza en torno a 1,2 s por el daemon) y recorta el residente a ~1,43 GiB con el mismo audio byte a byte y un ~6 % más de velocidad, además de limpiar los avisos del motor en Linux.

### Añadido

- **Entrega en streaming:** `speech say`, `speech dub` y `speech synthesize --play` (también cada toma nueva del menú) reproducen el audio mientras se sintetiza, por la ruta directa y por el daemon, en lugar de esperar a que termine toda la síntesis: con una frase larga de 450 caracteres (26 s de audio) la voz pasa de empezar a los 18 s a empezar en torno a 1,2 s por el daemon (mediana de 1148 ms sin carga y de 1398 ms con un hilo de carga de memoria, sin cortes en las 10 ejecuciones medidas) y en torno a 3 s por la ruta directa, que además arranca su propio motor. Toda síntesis usa `POST /v1/tts/stream` del motor con fragmentos de hasta 10 fotogramas que el motor hace crecer desde 2 y 4 fotogramas según un calendario fijo, y el reproductor incremental espera 300 ms de audio en cola antes de sonar y, si la cola se vacía con la entrega en curso, pausa y reanuda. Si la síntesis falla o vence su plazo con la voz ya sonando, se corta la reproducción y el comando termina con `synthesis_failed` o `synthesis_timeout`.
- `speech say --json` y `speech dub --json` añaden las claves `first_audio_ms` (milisegundos desde el inicio de la fase de síntesis hasta la primera muestra entregada al dispositivo) y `stalls` (veces que la cola de reproducción se vació con la entrega en curso). Son claves nuevas: la versión del envelope de la CLI sigue en `"6"`.
- Los streams NDJSON de `/synthesize` y `/dub` del daemon emiten un evento `audio` por fragmento, `{"event":"audio","pcm_b64":…}`, con PCM de 16 bits, 24 kHz, mono, en base64.
- El log del residente del motor TTS añade, tras cada síntesis correcta por `/v1/tts` y `/v1/tts/stream`, una línea `[HTTP] Desglose` con el tiempo de prefill, Talker, Code Predictor, decodificador y drenaje, los fotogramas, los fragmentos y la cola máxima del decodificador.
- El motor TTS añade el objetivo `make test-serve-stream`, que comprueba la entrega por partes, las validaciones, la reproducibilidad y la cancelación.

### Cambiado

- **Memoria del residente del motor TTS:** la memoria privada del residente de producción baja de ~3,35 GiB a ~1,43 GiB tras la primera frase larga, con el mismo audio byte a byte en los tres perfiles (mixto, int8 y bf16). Casi dos tercios de esa memoria no los usaba el motor: la aplicación fija ahora `OMP_NUM_THREADS` con el mismo valor que `-j` (4) en todos los lanzamientos del motor, para que el OpenBLAS de Windows no reserve unos 128 MiB por hilo lógico del procesador (2 GiB con 16 hilos); la copia fusionada de `gate_up` en bf16 solo existe en el perfil bf16 (−394 MiB); y la caché KV del Talker nace con 1024 posiciones en lugar de 2048 (−111 MiB) y crece por duplicación.
- El motor TTS sintetiza un ~6 % más rápido por el mismo cambio de hilos: con la frase larga y un hilo de carga de memoria, la mediana del tiempo total baja entre un 6 % y un 7 % (el decodificador pasa de 24,5 a 20,6 s), y el RTF del motor por el daemon queda en 0,63–0,66 sin carga y 0,82–0,84 con carga.
- El clonado de voz lanza el motor con `-j 4`, igual que el residente, en lugar del número de núcleos hasta 4.
- La atención del Talker del motor TTS reparte las cabezas entre los hilos del motor en el paso de un fotograma (con el pool de pthreads en Windows y Linux y con GCD en macOS), con el mismo audio byte a byte: el Talker baja de 16,8 a 13,6 ms por fotograma sin carga y de 20,9 a 16,2 con un hilo de carga, y el RTF por la CLI del motor baja de 0,71 a 0,70 sin carga y de 0,92 a 0,88 con carga.
- En streaming, el motor TTS hace crecer los fragmentos según un calendario fijo que depende solo del número de fragmento (2 fotogramas el primero, después 4, 6, 8 y 10 durante 8 fragmentos cada escalón), y la aplicación pide como máximo 10 fotogramas en lugar de 4, con lo que el decodificador de voz trabaja menos sin retrasar el audio. En la frase larga de 25,5 s el RTF mediano baja por el daemon de 0,757 a 0,689 sin carga y de 0,937 a 0,855 con un hilo de carga de memoria (por el residente directo, de 0,772 a 0,691 y de 0,934 a 0,872), con el reproductor sin cortes (40 ejecuciones) y el primer audio sin empeorar (1218 → 1188 ms sin carga y 1578 → 1558 ms con carga). Con fragmentos de 4 el audio sigue siendo idéntico byte a byte al de antes; con 10 difiere solo en los últimos bits, como ya difieren la entrega completa y la de streaming (SNR de 98,9 dB frente a los fragmentos de 4, con el mismo número de muestras).
- El residente TTS selecciona por defecto cuantización mixta con cuatro hilos y admite `AVI_TTS_PRECISION=bf16` como alternativa al crear el motor. Los valores inválidos se rechazan y los ajustes del residente no modifican el entorno del clonado. La comparación auditiva y la validación integral de la adopción siguen pendientes; no se ha publicado ni desplegado el cambio.
- El motor TTS sintetiza por debajo de tiempo real con voz clonada en un Ryzen 7 5825U libre: el RTF mediano del texto de referencia de 18 s baja de 1,04 a 0,93 en CLI con 4 hilos y de 1,065 a 0,945 en el daemon (−11 %), medido de forma alternada. Con carga de fondo en el equipo, la mejora llega al 20–23 % (de 1,55 a 1,24 en CLI y de 1,60 a 1,235 en el daemon). Cuesta unos 100 MB más de memoria y no pierde calidad. El decodificador acústico reutiliza un espacio de trabajo persistente, hace la convolución transpuesta con un solo GEMM y la convolución causal sin im2col.
- En Windows el motor se restringe al arrancar a un hilo lógico por núcleo físico, con la máscara derivada de la topología, y lo registra en su log. Así desaparece el estado lento intermitente en que dos hilos pesados compartían núcleo SMT. Con varios grupos de procesadores no se fija ninguna máscara.
- Todas las multiplicaciones de pesos cuantizados del motor TTS (int8 del Code Predictor y q4_0 del Talker) usan producto escalar entero en AVX2, ARM64 (SDOT) y la referencia escalar, con un único cuantizador de activaciones. En un Ryzen 7 5825U con 4 hilos y el texto largo de referencia, el RTF mediano baja de 0,93 a 0,76 con el equipo libre y de 1,10 a 0,88 con cuatro procesos ocupando la CPU; con dos hilos saturando el ancho de banda de memoria baja de 1,70 a 1,47 y sigue por encima de 1. En el daemon las frases medias y largas quedan en 0,75–0,77. El WER (3,55 %) y la similitud de voz (0,978 de media, igual que entre dos semillas del motor anterior) no cambian, y la memoria máxima del daemon tampoco.
- Todas las plataformas cuantizan la activación igual y suman en enteros, y como la suma entera es exacta, una petición agrupada por el servidor produce el mismo audio que la misma petición individual (salvo el q4_0 con i8mm, que difiere ~1e-7 por el orden de acumulación). El Code Predictor cuantizado calcula siempre el prefill de dos posiciones juntas, y el kernel q4_0 de AVX2 anticipa los pesos para no empeorar con el bus de memoria saturado.
- En Windows el pool de hilos del motor espera activamente un presupuesto acotado antes de dormir, lo que reduce el coste de los unos 495 despachos por fotograma del Code Predictor.
- El perfil TTS por defecto (`mixed`, `--quant-mixed`) mantiene el Talker en q4_0 y pasa el Code Predictor a atención y cabezas de salida en INT8 con las FFN en Q4_0 (etiqueta de log `[INT8+Q4_0-FFN]`). Además, el prefill de dos posiciones se usa con cualquier Code Predictor cuantizado, los kernels INT8 de AVX2 y SDOT anticipan la lectura de pesos y el decodificador procesa por tramos sus etapas finales mientras se genera. En un Ryzen 7 5825U con el texto largo de referencia, el RTF mediano baja de 0,79 a 0,66 sin carga, de 1,06 a 0,84 con un hilo de carga de memoria y de 1,45 a 1,10 con dos (todos los pares a favor), y en el daemon mejora en todas las frases. El tiempo hasta el primer audio no cambia y la frase completa termina entre 3 y 8 s antes. La calidad (WER, similitud de voz, finales, entonación y duración) y la escucha no cambian; validado con el modelo 0.6B.

- El motor TTS hace siempre el prefill completo: desaparece la reutilización del prefill entre peticiones, que recalculaba el resto del prompt con los pesos q4_0 y daba audios distintos según la petición anterior. El audio de una petición que seguía a otra con texto distinto cambia, y el primer audio llega antes en el caso habitual (1,27–1,37 s frente a 0,98–1,03 s en las mediciones previas).
- Una respuesta de `/v1/tts/stream` solo se cierra con su fragmento final si la generación terminó bien: si falla, queda sin cierre y el cliente la reconoce como entrega truncada; la desconexión del cliente se comprueba en cada fotograma, como en la entrega completa.
- El menú de `speech synthesize --play` ya no repite la toma al entrar: la toma ya sonó mientras se sintetizaba, y «Reproducir otra vez» reproduce el WAV temporal completo.

### Corregido

- La misma síntesis con la misma semilla da el mismo audio, byte a byte, por la entrega en streaming y por la completa. El decodificador del motor, que corre en paralelo con la generación, decidía según la temporización entre los dos hilos cuántos fotogramas decodificaba de una vez, si usaba tramos y con cuántos hilos calculaba BLAS. Como el resultado difiere en sus últimos bits según esas tres cosas, la misma petición daba audios distintos: con la voz clonada por el daemon, 6 tomas daban 6 audios distintos. Ahora las tres se fijan por petición, las 6 tomas son idénticas también con carga de memoria, y el RTF no empeora (0,77–0,84 frente a 0,83–0,85 sin carga; 1,00–1,01 frente a 1,01–1,21 con un hilo de carga). Las pruebas del daemon que usan el motor real comparten un único residente y ahora se ejecutan de una en una, para que una no corte la entrega de otra.
- `POST /v1/tts` del motor TTS devuelve el mismo audio sea cual sea la petición anterior. Antes reutilizaba el tamaño de fragmento (`chunk_frames`) de la última petición por `/v1/tts/stream`, porque no se reiniciaba entre peticiones, y la misma frase daba audios distintos según lo que se hubiera pedido antes. Ahora decodifica siempre con fragmentos de 10 fotogramas.
- El motor TTS compila sin avisos con `gcc` en Linux: antes emitía 37 (`fread` y `write` sin comprobar, un `NULL` en `memcpy` y un tamaño de reserva sin acotar).
- Una voz `.qvoice` o un `safetensors` de CustomVoice truncados terminan con un error explícito (`la voz .qvoice de <ruta> está truncada`) en lugar de cargarse a medias en silencio; un audio de referencia demasiado corto para el codificador también falla con error, y las escrituras del servidor al socket reintentan las parciales.

### Eliminado

- **Incompatible (motor TTS):** desaparece la variable de entorno `QWEN_PREFILL_MATMAT` y la ruta de prefill por `matmat` que seleccionaba: el prefill del Talker usa siempre el `sgemm` de BLAS.
- **Incompatible (daemon):** el evento `result` de `/synthesize` y `/dub` ya no lleva `audio_b64`: el audio llega en los eventos `audio`. `DAEMON_SCHEMA_VERSION` pasa de `"6"` a `"7"`.
- **Incompatible (motor TTS):** el servidor responde 400, con la causa, a un texto en blanco, un idioma o un `speaker` desconocidos, una `temperature`, `top_k`, `top_p` o `rep_penalty` fuera de rango y un `rate` distinto de 1 en `/v1/tts/stream`, en el modo normal y en el modo por lotes; antes sustituía por los valores por defecto o recortaba sin avisar. La CLI del motor termina con error ante `-s` o `-l` desconocidos y ante `--rate` distinto de 1 con `--stream`, que antes solo avisaba.
- **Incompatible (motor TTS):** la aplicación lanza el residente sin la opción `--stream` y deja de llamar a `POST /v1/tts`.
- **Incompatible (API de los crates):** `avi-tts` elimina el trait `TtsEngine` y sus métodos `synthesize_cancellable` y `synthesize_with_options`, y los tipos `ProsodyOptions` y `EmotionOptions`; `Qwen3TtsEngine` expone `synthesize_streaming` y `synthesize_to_wav`. `avi-audio` añade `AudioService::stream_player` y `encode_pcm_mono_wav`.
- **Incompatible (motor TTS):** desaparecen las variables de entorno `QWEN_NO_SDOT`, `QWEN_NO_VNNI`, `QWEN_NO_VNNI_QKV`, `QWEN_INT8_SDOT_MM`, `QWEN_NO_SMMLA`, `QWEN_APPLE_MMLA`, `QWEN_CP_PREFILL2`, `QWEN_Q4_VNNI_V3` y `QWEN_Q4_VNNI_V4` junto con las rutas alternativas que seleccionaban: solo queda el producto escalar entero. Desaparece también `QWEN_NO_OVERLAP`, que decodificaba sin el hilo paralelo y solo servía para investigar la irreproducibilidad del audio.
- **Incompatible (motor TTS):** desaparecen los objetivos del `Makefile` del motor `emotion-demo`, `emotion-para-demo`, `emovoice`, `emo-06b-demo`, `para-demo`, `emo-suite`, `test-lora-it`, `emotion-seeds`, `batching-bench`, `bench-matrix`, `bench-matrix-full`, `bench-server`, `test-golden`, `golden-update`, `quant-ladder`, `test-serve-concurrent`, `test-serve-repro`, `test-serve-batch`, `test-serve-continuous` y `test-serve-stream-batch`; `demo-clone` exige `REF=`.
- **Incompatible (motor TTS):** el motor deja de compilar en Linux ARM64 sin la extensión `dotprod` (ahora `-march=armv8.2-a+dotprod`); quedan fuera las CPUs ARMv8.0 y ARMv8.1 como el Cortex-A72 de la Raspberry Pi 4.
- **Incompatible (motor TTS):** un modelo con matrices cuantizadas de más de 8192 columnas o con columnas no múltiplo de 32 falla al cargar.
- **Incompatible (motor TTS):** desaparecen los backends GPU experimentales CUDA y Metal del motor, con los targets `make cuda` y `make metal`, los flags `--gpu-selftest`, `--gpu-selftest-talker`, `--gpu-batch-bench` y `--backend` y los scripts de benchmark de Apple Silicon. El motor solo se compila con `make blas`.
- **Incompatible (motor TTS):** el motor deja de admitir compilaciones sin BLAS; desaparecen las convoluciones y multiplicaciones escalares alternativas y los defines `USE_BLAS` y `USE_OPENBLAS`.
- **Incompatible (motor TTS):** desaparece la variable de entorno `QWEN_SD_WINDOWED` y el streaming por ventanas del decodificador; solo queda el streaming exacto.
- **Incompatible (motor TTS):** `--quant-mixed` cuantiza ahora las FFN del Code Predictor en Q4_0 en lugar de INT8, y `QWEN_CP_PREC` admite el valor `mixed`.
- **Incompatible (motor TTS):** desaparecen las variables de entorno experimentales `QWEN_CP_LAYER_PREC`, `QWEN_CP_LMHEAD_PREC` y `QWEN_CP_Q2_FFN`, con sus rutas de precisión por capa, por cabeza de salida y de FFN en 2 bits; el residente deja de recibirlas.
- **Incompatible (motor TTS):** un valor desconocido de `QWEN_CP_PREC` (válidos: `bf16`, `int8`, `int4`, `mixed`) o de `QWEN_TALKER_PREC` (`bf16`, `int8`, `int4`) detiene la carga con un error en lugar de dejar esa parte en BF16.
- **Incompatible (motor TTS):** una sobrescritura de pesos (`--expr`, voz `.qvoice` con WDELTA o el `.expr` de `--emotion`) con pesos Q4_0 activos (`--int4`, `--quant-mixed`) detiene el motor con un error en lugar de ignorarse; tras una sobrescritura solo se rehacen las copias INT8 existentes. Un fallo al aplicar el `.expr` de `--emotion` y `--expr` con un modelo distinto del 1.7B también terminan con error.
- **Incompatible (motor TTS):** desaparece la variable de entorno `QWEN_Q4_NAIVE` y el cuantizador q4_0 por máximo absoluto que restauraba; una voz `.qvoice` cuya sección WDELTA no lleva el tamaño del modelo (formato anterior) falla al cargar con un error, y desaparecen los alias `test-en` y `test-it-ryan` del `Makefile` del motor.

## [0.44.0] — 2026-11-04

Un nombre de voz no se validaba igual en todos los comandos, y `.` o `..` hacían que el motor borrara o escribiera fuera de sus almacenes: `voice remove --name . --yes` borraba `voices/` y `speech/` enteros, voces de fábrica incluidas, con exit 0. Los almacenes construyen ahora sus rutas solo a partir de nombres de voz y etiquetas validados por un único validador, así que salir de un almacén es imposible por construcción. La versión corrige además la carpeta `.old-*` vacía que dejaba `self update`, fija un orden de validación común para la familia de síntesis y añade `--skip-existing`, que hace de la pre-síntesis idempotente un éxito explícito: el exit 6 de `speech synthesize` vuelve a ser siempre un fallo.

### Corregido

- `voice remove`, `voice clone`, `speech list`, `play`, `remove`, `synthesize`, `say` y `dub` rechazan los nombres de voz `.` y `..` y los que llevan separadores de ruta, con exit 2 y sin tocar ningún archivo, por la CLI y por el daemon. Antes, `voice remove --name . --yes` borraba los almacenes de voces y de locuciones completos, `speech remove --voice .. --label <etiqueta>` borraba un archivo fuera del almacén, y `synthesize`, `say`, `dub` y el `/synthesize` del daemon no validaban el nombre en absoluto.
- `self update` ya no deja una carpeta `.old-*` vacía en el directorio de programa, que `doctor` marcaba como pendiente: el aparcado que retiene el `self update` viejo se retira como unidad con un único borrado diferido, en vez de un limpiador por archivo, y el registro de un fallo queda junto al aparcado, donde la recuperación lo busca.
- `speech synthesize` sin `--force` sobre una etiqueta con la ficha `.json` corrupta sale con exit 6 `label_exists` en vez de exit 1 `io_error`: la colisión la decide solo el WAV.

### Cambiado

- Un nombre de voz ilegal sale con el `reason` `invalid_voice_name` en `speech list`, `speech play` y `speech remove`, como ya hacían `voice clone` y `voice remove`; `invalid_identifier` queda solo para la etiqueta. `daemon start` y `daemon serve` rechazan igual un `--warm-voice` ilegal.
- `speech synthesize`, `say` y `dub` validan en el mismo orden por las dos rutas: invocación (exit 2), almacén (voz inexistente, exit 3; etiqueta ocupada, exit 6) y recursos (modelo, exit 4; daemon, exit 5). Con dos fallos a la vez, `say` y `synthesize` informan ahora el primero de ese orden: por ejemplo, una voz inexistente con el modelo sin provisionar sale con 3 y no con 4, y una etiqueta ocupada con el daemon caído sale con 6 y no con 5.
- Por la ruta del daemon, `speech synthesize` y `speech say` comprueban en el cliente que la voz exista antes de contactar con el daemon, como ya hacía `speech dub`.

### Añadido

- `speech synthesize --skip-existing` conserva la locución existente con la misma etiqueta sin sintetizar y sale con exit 0, `{"status": "skipped", "audio_path", "voice"}` con `--json` y «Ya existe: \<ruta\> (omitido).» en texto, también con el daemon caído o el modelo sin provisionar. Es incompatible con `--force` y con `--play` (exit 2 `usage_error`).
- El `status` `skipped` de `speech synthesize`, que se suma a `success` y `discarded` en su vocabulario cerrado. Es un valor aditivo y no sube ninguna versión de esquema.

### Notas de release

- **Incompatible (API de los crates):** `avi_store` añade `VoiceName`, `Label`, `NameKind` e `InvalidName`, y toda la API de `VoiceStore`, `SpeechStore`, `remove_voice`, `replace_voice` y `persist_locution` que construye rutas recibe `&VoiceName` y `&Label` en vez de `&str`; `VoiceStore::list` y `SpeechStore::list*` devuelven los nombres tipados y omiten los directorios y WAV con nombres ilegales. `VoiceStore::validate_name` desaparece, y con él su tope de 64 caracteres.
- **Incompatible (API de los crates):** `persist_locution` recibe una `CollisionPolicy { Fail, Overwrite, Skip }` en vez de `force: bool` y devuelve `Persisted::{Saved, Skipped}`; `check_locution` aplica la misma decisión antes de sintetizar.
- **Incompatible (API de los crates):** el borrado del ciclo de vida tiene un solo rasgo de mecanismo, `avi_lifecycle::removal::PathRemover`, y la política `retire`; `uninstall::ProgramDirRemover` se reduce a `exe_lives_inside` sobre ese superrasgo. Desaparecen `update::PathRemover`, `update::StagingCleanup`, `update::schedule_leftovers` y `update::ScheduledLeftovers`, y `cleanup_staging` devuelve un `Retirement`.
- **Incompatible (API de los crates):** `install::install` recibe el removedor y `install::Env` gana `parked_holder`, el proceso que retiene el aparcado; `Env::from_current_exe` lo recibe como parámetro. `install::Outcome.parked` sustituye a `parked_leftovers` y `transaction::ReplaceOutcome.pending_parked` a `leftovers`.
- **Incompatible (CLI):** un consumidor que tratara el exit 6 `label_exists` de `speech synthesize` como «ya pre-sintetizado» debe pasar `--skip-existing` y tratar todo código distinto de 0 como fallo.

## [0.43.0] — 2026-11-04

Al re-clonar una voz con el mismo nombre, el daemon seguía sintetizando con el contenido anterior: reutilizaba su motor residente comparando la ruta del `reference.qvoice`, que no cambia al re-clonar, y las locuciones pre-sintetizadas de la voz nueva se grababan con el timbre viejo y quedaban guardadas sin aviso. El motor garantiza ahora que todo lo derivado de una voz corresponde a su contenido actual: cada voz resuelta lleva la identidad de su contenido (la huella sha256 de su `reference.qvoice`), re-clonar reemplaza la voz y sus locuciones en una sola operación, y toda locución se guarda comprobando que la voz no cambió mientras se sintetizaba.

### Corregido

- El daemon recarga su motor residente cuando la voz pedida se re-clonó con el mismo nombre, con `voice clone --force` o con `voice remove` seguido de `voice clone`, por cualquiera de las dos rutas. Sintetizar dos veces una voz sin cambios sigue reutilizando el residente. El precalentamiento que sigue a un clonado por el daemon carga ahora de verdad la voz nueva.
- `voice clone --force` ya no conserva las locuciones de la voz sobrescrita, que se habían grabado con su contenido anterior.
- Una locución sintetizada con una voz que se re-clonó o se eliminó durante la síntesis ya no se guarda.
- La ficha `.json` de cada locución se escribe con temporal y renombrado, como el WAV, así que una interrupción no deja una ficha a medias que haría fallar `speech list`.

### Cambiado

- `voice clone --force` reemplaza la voz y también sus locuciones guardadas. Si la voz tiene locuciones, pide la misma confirmación que `voice remove` antes de capturar o clonar, en las dos rutas; sin terminal exige `--yes` y, sin él, sale con exit 2 `confirmation_required` sin cambiar nada.
- `speech synthesize` sale con exit 6 y el `reason` nuevo `voice_changed` si la voz cambió mientras se sintetizaba. El exit 6 de `speech synthesize` ya no implica siempre `label_exists`: hay que mirar el `reason`.

### Añadido

- `voice clone` acepta `--yes/-y` para omitir la confirmación de borrar las locuciones de la voz sobrescrita.
- El envelope `--json` de `voice clone` y el evento `result` de `POST /voices/clone` incluyen `removed_speech`, con las etiquetas de las locuciones borradas (`[]` si no había). Es una clave aditiva y no sube ninguna versión de esquema.

### Notas de release

- **Incompatible (API de los crates):** `avi_tts::VoiceProfile` cambia `qvoice_path` por `reference: Option<avi_store::VoiceReference>`, y `avi_tts::VoiceEngine::Cloned` lleva un `avi_store::VoiceReference` en lugar de un `PathBuf`; `resolve_voice_engine` recibe la referencia ya resuelta.
- **Incompatible (API de los crates):** `VoiceStore::save_reference` desaparece, dividida en un paso de preparación y otro de publicación privados al crate; las voces se publican con `avi_store::replace_voice`. `VoiceStore::find_reference` pasa a ser privada y la referencia se obtiene con su identidad mediante `VoiceStore::resolve`. `SpeechStore::save` y `SpeechStore::save_metadata` pasan a ser privadas al crate: las locuciones se guardan con `avi_store::persist_locution`. `VoiceEntry` pierde `reference_path`, que nadie leía.
- **Incompatible (CLI):** un script que re-clone con `voice clone --force` una voz con locuciones sin terminal necesita añadir `--yes`.
- Calcular la huella lee el `reference.qvoice` completo en cada resolución de voz: 14 ms de media con un `.qvoice` de 16,8 MB en el build release.

## [0.42.0] — 2026-11-02

En Windows, cada `cargo xtask clean` imprimía un aviso con jerga del sistema («Job Object», «Acceso denegado») y luego «Limpieza completa.», aunque `target/` seguía borrándose en segundo plano: primero un error que el usuario no podía resolver y después un éxito que aún no era cierto. La biblioteca de borrado diferido ahora informa cómo quedó el limpiador (separado o dependiente del proceso anfitrión) en vez de escribir por su cuenta, y cada comando compone un mensaje veraz con la remedición adecuada.

### Cambiado

- `cargo xtask clean` cierra con «Limpieza completada: N ruta(s).» cuando todo se borró en el acto, o con «Limpieza programada» cuando `target/` sigue borrándose en segundo plano. La nota sobre una interrupción de cargo sale solo si el limpiador no pudo separarse. Ya no imprime una línea por ruta borrada ni el aviso con jerga.
- `self uninstall`, `self update` y `self install` informan el borrado programado y, si el limpiador depende del proceso que ejecuta el comando, indican qué hacer: borrar la ruta a mano tras `self uninstall`, o dejar que la recuperación de la siguiente operación recoja el resto tras `self update` y `self install`.
- **Cambio incompatible del protocolo del daemon:** `DAEMON_SCHEMA_VERSION` sube a `"6"`. El `result` de `/synthesize` ya no incluye `t3_time` ni `s3gen_time` (siempre `0.0`, heredadas de un motor anterior) e incluye `translated`, el texto realmente sintetizado; además acepta un `seed` opcional (entero entre 0 e `i32::MAX`, `usage_error` 400 si no cumple). Los eventos de los streams NDJSON (`/synthesize`, `/dub`, `/voices/clone`) dejan de llevar texto humano y claves inertes: `progress` pierde `message` y `percent`, y `started` pierde `operation`; la etapa viaja solo en `stage` y el cliente es el dueño de los textos. Un daemon de la versión anterior en ejecución debe reiniciarse tras actualizar.
- Cada comando con modelos muestra los mismos textos de fase en la ruta directa y en la del daemon, salidos de una única tabla del cliente; ninguna fase lleva ya el sufijo «(daemon)».
- En las rutas directas (`--no-daemon`), el tiempo de la fase avanza durante la síntesis, el clonado, la transcripción, la traducción y la limpieza de ruido, en lugar de quedarse congelado hasta que el trabajo termina.
- `setup` pide una sola confirmación antes de tocar el disco. Con `--force-update`, esa confirmación es destructiva y reúne la purga y el tamaño de la descarga. Al cancelar no imprime «Setup completado», y con `--json` emite `status:"cancelled"`.
- `translate --daemon` ya no tiene un tope total de 1500 ms que incluía la inferencia: usa el mismo criterio que `speech transcribe` (conexión de 500 ms y el plazo global del cliente).
- El menú de `speech synthesize --play` imprime las cuatro opciones del contrato («Reproducir otra vez», «Aceptar y guardar», «Rechazar y regenerar», «Rechazar y descartar»).

### Corregido

- Los mensajes de borrado programado ya no quedan pegados a la línea de fase en un terminal.
- «Rechazar y regenerar» en `speech synthesize --play` produce una toma distinta: la primera conserva el seed de producción y cada regeneración usa un seed nuevo, en la ruta directa y en la del daemon.
- La regeneración de `--play` muestra «Sintetizando otra toma…» en la ruta directa y en la del daemon, y deja la línea de progreso cerrada antes del menú.
- La misma entrada se traduce igual por la ruta directa y por la del daemon: el daemon traducía el texto completo como una sola oración, y ahora segmenta en oraciones y párrafos como la ruta directa, también en textos de varias oraciones y párrafos.
- `speech synthesize --daemon` guarda en el sidecar el texto traducido, igual que la ruta directa.
- `/synthesize` traduce fuera del runtime del daemon bajo la etapa `translate`, y anuncia la etapa de síntesis solo cuando la síntesis empieza. Cada etapa de trabajo pesado del daemon se anuncia con un `progress` al empezar, así que la fase se muestra aunque el trabajo termine antes del primer latido.
- `speech say` muestra «Sintetizando voz…» en lugar de «Sintetizando voz doblada…».
- Con `--mic --duration N`, la fase de captura sigue visible y su tiempo avanza durante la grabación; antes la línea se borraba y la terminal quedaba en silencio.
- `speech dub` muestra una fase de limpieza de ruido en las dos rutas, y `voice clone` muestra la espera de turno de la limpieza.
- `speech dub` informa `voice_not_found` y `voice clone --mic` informa `voice_exists` antes de capturar o leer el audio, en las dos rutas.
- `setup --force-update` ya no purga los modelos si se rechaza la confirmación.
- Los avisos de las bibliotecas ya no quedan pegados a la línea de fase en un terminal.
- Tres mensajes del daemon sobre la limpieza de ruido se mostraban con caracteres de reemplazo (U+FFFD) en lugar de tildes; `cargo xtask comments --check` rechaza ahora ese carácter en las fuentes y en la documentación Markdown.

## [0.41.4] — 2026-11-02

En la CI, los jobs de Windows (`build-windows-x64`, `test-windows` y `test-bootstrap-windows`) eran la ruta crítica del pipeline de release: el tag v0.41.3 tardó 29 min, de los que `build-windows-x64` ocupó 21,5 min en el executor `medium`. Los tres jobs pasan al tamaño `large` del executor `win/server-2022` para medir cuánto acorta el camino crítico un executor con más CPU.

### Cambiado

- Los jobs de Windows de la CI usan el executor `win/server-2022` de tamaño `large` en lugar de `medium`.

## [0.41.3] — 2026-11-02

En Windows, una conexión a un puerto local sin oyente tarda unos 2 s en rechazarse, porque el sistema reintenta el SYN tras el rechazo. El producto hace esas conexiones de forma rutinaria para saber si el daemon o el motor TTS residente responden, y cada sonda negativa agotaba su plazo completo: medio segundo de más en cada comando delegable sin daemon, 1,5 s o más en la parada del daemon de las operaciones de ciclo de vida y el doble del presupuesto real en el arranque del residente. Ahora las sondas desactivan ese reintento y fallan al instante, mientras las peticiones de trabajo conservan la conexión normal, así que en Windows esas esperas desaparecen sin cambiar cómo se entrega el trabajo.

### Corregido

- El modo Auto de `speech`, `translate` y `voice`, `daemon status` y la parada del daemon que hacen `daemon start`, `daemon stop`, `self install`, `self uninstall`, `self update` y `cleanup` ya no esperan ~2 s por rechazo en Windows cuando no hay daemon: la sonda del daemon es una sola (`daemon_stop::probe`), compartida por la CLI y el motor de ciclo de vida, y su rechazo es inmediato en todas las plataformas. `daemon status` sondea primero y solo pide el cuerpo de `/health` si el daemon responde.
- El arranque del motor TTS residente respeta su presupuesto real de 30 s en Windows, donde cada intento fallido de salud consumía el doble y el presupuesto se convertía en ~60 s, y un residente muerto se detecta y rearranca ~2 s antes.
- Solo las sondas fallan rápido. El `POST /shutdown` al daemon y la síntesis en el residente conservan los reintentos de conexión del sistema, que son los que dejan entrar en una cola de conexiones que se vacía.
- Las pruebas que simulan la falta de red de HuggingFace apuntan a un endpoint local que acepta y cierra la conexión, en lugar de a un puerto cerrado: el fallo de transporte es inmediato en las tres plataformas y la suite de Windows deja de pagar ~2 s por cada reintento de descarga.

## [0.41.2] — 2026-11-02

La primera corrida de 0.41.1 con las cachés calientes mostró que `build-linux-x64` seguía descargando FFmpeg y las dependencias de cargo aunque sus cachés acertaban. CircleCI restaura cada caché en la ruta absoluta desde la que se guardó, y ese build (manylinux como root, `/root/project`) compartía clave con `test-linux` (`cimg/rust` como `circleci`, `/home/circleci/project`): lo restaurado se extraía donde el build no lo busca. Las demás familias se libraban solo porque su clave llevaba el sistema operativo o la plataforma. Ahora toda clave de caché incluye las rutas del job, así que un acierto siempre llega donde se usa, también en familias futuras.

### Corregido

- Toda clave de caché del pipeline (familias `registry`, `target`, `toolchain`, `msys2`, `sccache`, `ffmpeg`, `pwsh`, `tts` y `ort-bundle`) lleva, justo tras su prefijo, el checksum de `.cache-root`, que registra `HOME` y el directorio de trabajo. Cada job con cachés lo escribe tras `checkout`, antes de su primera restauración. `build-linux-x64` deja de reutilizar entradas de `test-linux` que se extraían en `/home/circleci`, y que en la corrida anterior le costaron 124 s de empaquetado frente a 14 s en arm64. Una prueba de contrato recorre todas las claves y todos los jobs para que ninguna familia nueva repita el defecto.
- El cambio de clave invalida una vez todas las cachés: la primera corrida tras esta versión las vuelve a sembrar.
- Un comentario de las pruebas de `avi-lifecycle` citaba `quarantine::plataforma()`, que no existe; la función es `quarantine::platform()`. La limpieza de `target/` previa a guardar su caché retira también los temporales de `xtask-ffmpeg-`, `xtask-first-party-`, `xtask-headers-` y `xtask-ort-`, y `.gitignore` ignora los ficheros de clave que el pipeline escribe en la raíz (`.cache-root`, `.sccache-week`, `.vendor-patches.*`) y `cargo-timings/`.

## [0.41.1] — 2026-11-02

Tras reorganizar el pipeline en 0.41.0, varios documentos y comentarios seguían describiendo el grafo anterior (builds condicionados por las puertas, un `SHA256SUMS.txt` sobre 6 ficheros, 7 imágenes `cimg/rust`), y el config conservaba ramas para corridas sin tag y un parámetro `when` que ningún job cambiaba. Esta versión alinea la documentación con el pipeline vigente y retira esos restos, de modo que lo descrito y lo ejecutado coincidan.

### Cambiado

- `CONTRIBUTING.md`, `SECURITY.md` y `docs/` (`CI.md`, `BUILD.md`, `DISTRIBUTION.md`, `GOAL.md`, `RELEASING.md`, `DESIGN.md`) describen el pipeline vigente: las puertas condicionan la publicación y no los builds, `SHA256SUMS.txt` cubre los 12 ficheros publicados, `validate-licenses` incluye `changelog --check` y `comments --check`, `verify-portability` comprueba el artefacto antes de publicarlo y `language --check` solo corre en el hook `pre-commit`.
- Los smoke tests y el empaquetado de los cuatro builds exigen `CIRCLE_TAG` y fallan si falta, en lugar de tener una rama sin tag que ningún workflow ejecuta.
- `cargo_save_target` y `msys2_save_cache` fijan `when: on_success` en lugar de recibirlo como parámetro, y la prueba de contrato comprueba ese valor en ambos commands.
- `forward_stft` e `inverse_stft` de `denoise` solo se compilan en pruebas, donde sirven de oráculo de `process_streaming`.

### Corregido

- `build-windows-x64` podía fallar al retirar `target/cargo-timings` antes de guardar `target/`, porque la subida del artefacto aún mantenía abiertos los informes de `--timings` (`Device or resource busy`). Bastaba con que la caché semanal de `sccache` ya existiera, porque entonces no hay subida que se interponga entre el artefacto y la limpieza. Ahora los cuatro builds vacían esos informes antes de compilar y los mueven fuera de `target/` al terminar, así que se suben desde fuera y la caché no los guarda.

## [0.41.0] — 2026-11-02

El pipeline de release de 0.40.1 tardó casi 30 minutos, y buena parte de ese tiempo no aportaba nada: los cuatro builds esperaban a que terminaran todas las puertas aunque no consumen nada de ellas, `test-windows` compilaba dos veces la cadena de C de `cc` porque la suite y los pasos de `xtask` usaban entornos MSVC distintos, `sccache` subía 3 GiB por variante en cada corrida, cada job descargaba y descomprimía FFmpeg y PowerShell 7 de nuevo, `xtask` comprimía el paquete con un deflate sin optimizar y los jobs pequeños compilaban `xtask` desde cero. Ahora los builds corren en paralelo con las puertas, que siguen bloqueando la publicación, y cada job reutiliza lo que ya verificó, sin quitar ninguna validación.

### Cambiado

- Los cuatro builds del workflow `build-all` ya no esperan a las puertas: corren en paralelo con ellas, y `publish-release` es la única puerta de la publicación, que exige los ocho gates de prueba y validación, los cuatro builds y las cuatro verificaciones de portabilidad. Si un test falla, nada se publica, aunque los builds ya se hayan ejecutado.
- `test-windows` compila con un solo entorno en todos sus pasos: la suite ya no importa `vcvars64` ni fija `CC`/`CXX`, porque los build scripts de `aws-lc-sys` y `blake3` vigilan esas variables y recompilaban la cadena de `cc` entre los pasos de `xtask` y la suite.
- `ffmpeg-bundle/` se cachea por triple en los cuatro jobs de prueba y en los cuatro builds, con una clave que depende de `packaging/pins.json`. `xtask` solo reutiliza lo restaurado si su marcador `.ffmpeg-sha256` coincide con el SHA-256 fijado y el ejecutable pasa el humo; si no, lo descarga y verifica de nuevo.
- La caché de `sccache` se guarda con un cubo semanal (la semana ISO en la clave) y solo si el job tiene éxito: cada variante sube su caché como mucho una vez por semana, y la restauración sigue siendo por prefijo.
- `validate-licenses` absorbe la comprobación del CHANGELOG (`cargo xtask changelog --check`) y el job `validate-changelog` desaparece. `validate-licenses`, `publish-release` y `publish-metadata` usan una variante `xtask` de la caché de `target/`, que guarda `validate-licenses`, en lugar de compilar `xtask` desde cero, y no restauran `sccache`.
- `test-bootstrap-windows` cachea `C:\pwsh` por `pwsh_pin` y solo descarga PowerShell 7 si falta; la comprobación de la versión contra el pin se mantiene.
- El perfil `dev` compila `miniz_oxide` con `opt-level = 3`, así que `cargo xtask package` comprime el gzip y el zip del paquete unas cuatro veces más rápido sin optimizar el resto de `xtask`.
- La caché de `target/` ya no guarda los informes de `--timings`, que cada corrida volvía a publicar como artefacto junto con los de la corrida que creó la caché.

## [0.40.1] — 2026-11-01

La prueba de la espera con repintado fallaba de forma intermitente en la CI de Windows: comparaba un plazo real de 50 ms con el intervalo de repintado de 5 ms, y una pausa del hilo en una máquina cargada bastaba para que ambos vencieran a la vez y el repintado no ocurriera. Además, `cargo doc` informaba cuatro avisos de enlaces de documentación mal formados en el crate `denoise`. Ahora la prueba corre con el reloj de tokio detenido, de modo que su resultado no depende de la carga de la máquina y el recuento de repintados es exacto, y la documentación no produce avisos.

### Corregido

- Las pruebas de la espera con progreso (`await_with_progress_*`) usan `start_paused` con la característica `test-util` de `tokio` como dependencia de desarrollo: el tiempo avanza solo cuando el ejecutor queda ocioso. La prueba del futuro lento afirma el recuento exacto de repintados en lugar de «al menos uno».
- La documentación del crate `denoise` escapa los corchetes que rustdoc interpretaba como enlaces (`state_in`, `state_out`, la ventana de Vorbis) y deja de enlazar a la función privada `version_major`; `cargo doc --workspace` no informa avisos.

## [0.40.0] — 2026-11-01

En una máquina con un token de Hugging Face caducado, `setup` fallaba con un 401 y no se podían instalar los modelos, aunque todos los modelos fijados son públicos y se descargan sin credenciales: la librería de descarga buscaba por su cuenta un token en `HF_TOKEN`, `HF_TOKEN_PATH` o el archivo `token` guardado y lo enviaba en cada petición. El mismo comportamiento escondía en la máquina del desarrollador un modelo que dejara de ser público. Además, el diagnóstico de las descargas era engañoso: `setup`, `self update` y los instaladores informaban como `network_error` (exit 20) los rechazos del servidor y los fallos del disco local, y los mensajes de éxito parcial prometían que reintentar con `setup` lo resolvía. Ahora la descarga de modelos es anónima en cualquier estado del entorno y cada fallo se clasifica por su causa real, de modo que el mensaje dice si conviene reintentar o no.

El cumplimiento de licencias dependía de copias manuales que nada vigilaba: el paquete no reproducía los avisos que exigen las licencias de sus componentes (faltaban, entre otros, los de `qwen_tts`, ONNX Runtime, OpenBLAS y `libwinpthread`), la reducción de cada expresión SPDX a una «familia» perdía las obligaciones de las expresiones `AND`, el inventario incluía dependencias que no se distribuyen, doce archivos propios no llevaban la cabecera MPL-2.0 que NOTICE afirmaba que todos llevaban, y GitHub no reconocía `LICENSE` como MPL-2.0. Ahora cada dato legal sale de una sola fuente y una comprobación falla si una copia se desfasa.

### Añadido

- La regla `cargo xtask headers --check` exige la cabecera MPL-2.0 en todo archivo propio de código o de script, con el prefijo de comentario del lenguaje y justo después del shebang; excluye los crates con otra licencia (`crates/denoise`, MIT). Corre en `cargo test`, en el hook `pre-commit` y en el job `validate-licenses`. Las reglas `comments`, `language` y `headers` comparten una sola definición de archivo propio (`first_party`), que ahora cubre también `.claude/`, los hooks y los scripts de `tests/`.
- `THIRD-PARTY-LICENSES.md` reproduce los textos de licencia, con sus titulares de copyright, de todos los crates distribuidos y de los componentes que no vienen de Cargo (ONNX Runtime con su `ThirdPartyNotices`, `qwen_tts` con llama.cpp, LZ4 y OpenBLAS, el runtime de GCC con su excepción, `libquadmath` con la LGPL-2.1 y su instrucción de reenlace en Linux x64, `winpthreads`, CTranslate2, oneDNN y el código de terceros que CTranslate2 y SentencePiece compilan dentro del ejecutable: spdlog, BS::thread_pool, cpu_features, las funciones matemáticas AVX, AVX-512 y NEON, Abseil, Darts-clone, esaxx y protobuf-lite), y una tabla que atribuye cada archivo del paquete. `cargo xtask licenses` interpreta `AND`, `OR`, `WITH` y `/` en las expresiones SPDX, y falla si un crate distribuido no tiene texto o si un archivo del paquete queda sin componente. Los textos que el repositorio no contenía están versionados en `packaging/notices/`.
- El Release publica como assets las fuentes de FFmpeg verificadas contra los hashes de `packaging/pins.json` (el tarball upstream y los scripts de build de BtbN) y la configuración de build del FFmpeg de cada target (`ffmpeg-<versión>-buildconf-<triple>.txt`, que escribe `cargo xtask package`). Los descarga `cargo xtask ffmpeg --sources <DIR>`.
- `cargo xtask source-offer --notes <TAG>` imprime el pie de fuentes de las notas del release desde la misma fuente que `SOURCE-OFFER.md`.
- `cargo xtask package` falla si `LICENSE` o `ThirdPartyNotices.txt` del archivo fijado de ONNX Runtime difieren de las copias de `packaging/notices/onnxruntime-<versión>/`.
- Dos `reason` nuevos con exit 1, porque su remedio no es un comando de esta CLI: `model_unavailable`, cuando Hugging Face rechaza un modelo fijado con 401, 403 o 404 (en `setup`, y anidado en `models_cause` de `self install` y `self update`), y `release_unavailable`, cuando GitHub responde 404 a la versión o al asset pedido (en `self update` y en los instaladores `install.ps1` e `install.sh`). Reintentar no resuelve ninguno de los dos.
- La imagen de los tres jobs de Windows de la CI queda fijada por la clave `windows_image` de `packaging/pins.json` (`2026.10.1`) y su parámetro espejo `windows_image_pin`, en lugar de la imagen `current` del orb: el compilador MSVC y su redist ya no cambian sin un cambio del repositorio. `cargo xtask pins --check` falla si un executor `win/server-2022` no toma la versión de ese parámetro.

### Cambiado

- Las cinco DLL del runtime de VC++ del paquete de Windows salen del redist de la instalación de Visual Studio que compila (la que devuelve `vswhere` con la misma consulta que usa la CI), en lugar de `System32` de la máquina que construye, cuya versión no guardaba relación con la toolchain (0.39.0 empaquetaba 14.50 junto a binarios enlazados con MSVC 14.44). Se copian a `ort-bundle/` en cada ejecución, escribiendo solo las que difieren, así que una caché o un `ort-bundle/` antiguos ya no conservan DLL viejas; si falta una DLL o el redist es ambiguo, el empaquetado falla nombrando la ruta.
- La auditoría de dependencias de `cargo xtask package` y `cargo xtask deps --check` comprueba en Windows que cada DLL de VC++ empaquetada tenga recurso de versión y una versión mayor.menor igual o más nueva que la del enlazador de cada binario que la importa, la condición cuya violación causó el `ERROR 1114` de 0.16.0.

- La descarga de modelos ignora `HF_TOKEN`, `HF_TOKEN_PATH` y el token guardado por `huggingface-cli login`: nunca envía credenciales. `HF_ENDPOINT`, `HF_HUB_CACHE` y `HF_HOME` se siguen respetando. La copia vendorizada de `hf-hub` gana para ello un modo explícito sin token (`HFClientBuilder::without_token`).
- Cambio incompatible de enteros de salida: pasan de exit 20 (`network_error`) a exit 1 los rechazos de un modelo fijado por Hugging Face (`model_unavailable`), el 404 de GitHub en `self update` y en los instaladores (`release_unavailable`) y los fallos del disco local de `self update` al crear el staging o escribir y leer el archivo descargado (`io_error`). Quien distinguía estos casos por el exit 20 debe leer el exit 1 y el `reason`. `network_error` queda solo para los fallos de transporte o del servidor (sin red, 5xx, límite de peticiones), que sí pueden resolverse reintentando.
- La cabecera de `--help` y del campo `help` de `--json` pasa de «AI Voice Interconnector CLI» a «Voz con IA 100% local: transcripción, clonación de voz y traducción de voz a voz», y el `desc` del Cask de Homebrew adopta el mismo texto (antes «Motor de síntesis de voz (TTS) offline con clonación de voz en español latinoamericano», que superaba el límite de 80 caracteres de Homebrew). Ambos se toman de la descripción del paquete.
- Cambio incompatible del alcance de `THIRD-PARTY-LICENSES.md`: el inventario ya no sale de `Cargo.lock` sino del grafo de dependencias normales de `ai-voice-interconnector` con `--features full` para los cuatro targets del paquete, así que deja de listar `xtask` y las dependencias de desarrollo y de compilación, y la sección de «familias de licencias permisivas» se sustituye por la región de avisos.
- `LICENSE` queda solo con el texto de la MPL-2.0, sin el preámbulo en español que repetía NOTICE y que impedía a GitHub reconocer la licencia. NOTICE declara que la voz de fábrica `default` sale de una grabación propia del autor.
- La oferta de fuentes (`SOURCE-OFFER.md`) se genera desde `packaging/pins.json` y `package.rs`: ya no repite la versión ni el build de FFmpeg como literales, nombra los crates de terceros bajo MPL-2.0, cita las licencias exactas de los modelos y ofrece solo Issues como canal. `publish-release` pasa a la imagen con Rust para generar el pie de las notas y descargar las fuentes.
- Cambio incompatible de la toolchain de Windows: `cargo xtask build-engine` falla antes de compilar si gcc, OpenBLAS o make de MSYS2 difieren de sus pines de `packaging/pins.json`, con la misma regla que `cargo xtask doctor`; el paso de MSYS2 de la CI ya no se limita a avisar cuando gcc diverge.
- Los paquetes del proyecto declaran `publish = false`.

### Corregido

- El paquete reproduce ahora los avisos que faltaban (el aviso MIT de `qwen_tts`, ingot, llama.cpp, LZ4, ONNX Runtime, OpenBLAS, `libwinpthread` y los de crates sin archivo de licencia en su paquete), y los scripts de instalación `install.sh` e `install.ps1`, que se publican sueltos, llevan la cabecera MPL-2.0 como el resto de los archivos propios.
- `crates/denoise/LICENSE` atribuía el modelo a DeepFilterNet3 cuando el crate usa DPDFNet (Apache-2.0, Ceva-IP); `THIRD-PARTY-LICENSES.md` añade DPDFNet y las licencias exactas de cada modelo.
- La copia vendorizada de `hf-hub` marca con `// Patch:` todos sus cambios propios (los de `xet.rs` y `progress.rs` no tenían la marca).
- El script de la skill de validación E2E de Windows ya no exige un número exacto de assets en el Release publicado: comprueba que estén los assets que consume.
- `setup` ya no falla con un 401 cuando el entorno tiene un token de Hugging Face caducado o ajeno.
- Los mensajes de éxito parcial de `self install` y `self update` dan el consejo según la causa del fallo de provisión: recomiendan reintentar con `setup` ante un fallo de transporte y advierten que reintentar no lo resuelve cuando el modelo fijado ya no está disponible. El mensaje de `self update` incluye además la causa.
- Las instrucciones de descarga manual del README verifican de verdad el checksum: antes guardaban el archivo con otro nombre, de modo que la comprobación no encontraba nada que verificar, y ejecutaban `setup` antes de verificar. Ahora descargan el archivo de la versión indicada junto a `SHA256SUMS.txt`, lo verifican antes de ejecutar nada y lo instalan con `self install`.

## [0.39.0] — 2026-11-01

La CLI presentaba los fallos del entorno de audio como fallos del producto: sin micrófono la captura salía con `transcription_failed` (exit 10), también en `voice clone`; sin salida predeterminada la reproducción salía con `playback_failed` (exit 1); y sin ALSA en Linux el mismo error salía con un `reason` distinto según el comando. Además, nada permitía saber de antemano si había entrada o salida predeterminada. Ahora `devices` informa de ambas y los fallos de entorno se clasifican por su tipo, en un solo punto, con tres `reason` explícitos de recurso ausente. Se corrige también el aprovisionamiento del entorno de desarrollo: `cargo xtask bootstrap` deja listos todos los recursos fijados que exige la verificación, y el release vuelve a ejecutar la puerta de pruebas con recursos una sola vez. Por último, el bloqueo de ciclo de vida podía seguir tomado después de soltarlo: se soltaba solo cerrando el descriptor, y el cierre no libera el bloqueo mientras un proceso hijo recién lanzado conserve una copia del descriptor hasta su `exec`. Eso hacía fallar de forma intermitente las pruebas que se ejecutan como hilos de un mismo proceso; ahora el bloqueo se suelta de forma explícita.

### Añadido

- `devices --json` añade `default_input` y `default_output`: la entrada y la salida predeterminadas que usarían la captura y la reproducción, como `{ "name": … }` (`name` es `null` si el sistema no lo expone) o `null` si el sistema no tiene ese dispositivo. `devices[]` no cambia. En modo texto, `devices` añade las líneas «Entrada predeterminada: …» y «Salida predeterminada: …» (`ninguna` si falta, `desconocido` si no tiene nombre).
- Tres `reason` nuevos con exit 3 (recurso ausente), comunes a toda operación de audio: `no_input_device` (sin entrada predeterminada), `no_output_device` (sin salida predeterminada) y `audio_backend_unavailable` (sin backend de audio; en Linux, falta ALSA).
- El job de CI `verify-portability` comprueba en la imagen sin ALSA que `devices --json` sale con exit 3 y `audio_backend_unavailable`.

### Cambiado

- Cambio incompatible de enteros de salida: la captura sin micrófono pasa de 10 a 3 (`no_input_device`), la reproducción sin salida predeterminada pasa de 1 a 3 (`no_output_device`) y cualquier operación de audio sin backend pasa de 10 o 1 a 3 (`audio_backend_unavailable`). Quien distinguía estos casos por el exit 10 o 1 debe leer el exit 3 y el `reason`. Los demás fallos de captura, reproducción y enumeración conservan `transcription_failed` (10), `playback_failed` (1) y `audio_enumeration_failed` (1).
- La captura vacía sigue saliendo con `empty_audio` (exit 2), pero se reconoce por su tipo y no por el texto del mensaje, que ya no lleva el sufijo `(reason: empty_audio)`.

### Corregido

- `cargo xtask bootstrap` aseguraba ONNX Runtime pero no FFmpeg, así que tras un `cargo xtask clean --repo` terminaba con éxito y a continuación `cargo xtask verify-resources` daba `ffmpeg.ok: false`; solo la puerta de pruebas con recursos aprovisionaba FFmpeg, y el release acababa ejecutando la suite completa dos veces. Ahora el conjunto de recursos fijados (ONNX Runtime y FFmpeg) se declara una sola vez y lo comparten `bootstrap`, `doctor`, `verify-resources`, la puerta, `package` y `clean`: `bootstrap` asegura los dos, `doctor` informa de FFmpeg con su propia fila obligatoria y quien asegura y quien comprueba no pueden cubrir recursos distintos. La secuencia de release ya no ejecuta `cargo xtask resource-gate` antes del corte, que queda solo para reproducir un fallo de la puerta.
- El bloqueo de ciclo de vida se suelta desbloqueando de forma explícita y después cerrando, en todos sus caminos: al terminar la operación, en `release_main` antes del traspaso de `self update`, en el borrado final de `self uninstall`, al fallar la verificación de inodo y al quedar la toma a medias (compuerta tomada y principal fallido). Si el desbloqueo falla se avisa por stderr. Dos pruebas de regresión fijan que el bloqueo queda libre aunque siga viva una copia del descriptor. La guarda del bloqueo TTS de las pruebas avisa si no puede desbloquear, en lugar de descartar el error, y los comentarios del CI, `docs/CI.md`, `docs/RELEASING.md` y `CONTRIBUTING.md` describen que la triple puerta usa `cargo nextest run --all` y que `coverage` es la única ejecución en proceso compartido.

## [0.38.1] — 2026-10-31

La puerta de pruebas con recursos de `cargo xtask release` preparaba ONNX Runtime y el motor TTS, pero no FFmpeg: con un `target/` limpio la prueba de `speech denoise` no encontraba FFmpeg junto al binario de prueba, y las pruebas del crate `denoise` dependían del FFmpeg que tuviera instalado el sistema, distinto del fijado que usa la CI. Además, la puerta solo se alcanzaba dentro de un corte. Ahora la puerta prepara por sí misma el FFmpeg fijado y se puede ejecutar sin cortar versión, de modo que el corte funciona desde un `target/` limpio y local y CI prueban el mismo FFmpeg.

### Añadido

- `cargo xtask resource-gate` ejecuta la puerta de pruebas con recursos del release (la misma función, con el mismo entorno) sin comprobar árbol ni tag y sin cortar versión. El error de la puerta remite a este comando en lugar de a un entorno manual.

### Corregido

- La puerta de pruebas con recursos asegura el FFmpeg fijado en `packaging/pins.json`, lo copia junto al binario de prueba de `target/debug` y antepone su carpeta al `PATH` del proceso de pruebas, sin depender del FFmpeg del sistema. `cargo xtask ffmpeg` deja de ser un paso previo obligatorio del corte.

## [0.38.0] — 2026-10-31

`speech dub` ocultaba la transcripción: en modo texto solo informaba «Doblaje reproducido» y con `--json` devolvía únicamente el texto traducido bajo `text`, a diferencia de `speech transcribe`. Ahora las cuatro rutas (transcribe y dub, local y daemon) imprimen el STT, y dub imprime además la traducción que se sintetiza, desde un emisor único por comando.

### Cambiado

- `speech dub` en modo texto imprime siempre tres líneas por stdout: `Transcripción: …`, `Traducción: …` y `Doblaje reproducido (N s).`.
- `speech dub --json` emite `text` con la transcripción del audio de entrada y `translated` con el texto sintetizado. Antes `text` contenía el texto traducido: es un cambio incompatible. Quien leía `text` como texto traducido debe pasar a leer `translated`; `text` ahora es la transcripción y no se conserva el significado anterior.
- El envelope `--json` de la CLI sube a `schema_version` `"6"` por este cambio incompatible de `speech dub`. El protocolo del daemon sigue en `"5"`.

### Corregido

- `speech dub` vía daemon ya no descarta la transcripción: si el evento de resultado del daemon omite `text` o `translated`, falla con `daemon_error`. Antes lo toleraba en silencio.

## [0.37.4] — 2026-10-30

La captura interactiva para clonar una voz rechazaba el límite predeterminado
compartido antes de abrir el micrófono. El clonado usa ahora su propio límite
de 30 segundos cuando no se configura la variable, y la documentación refleja
también los seis modelos que se provisionan.

### Corregido

- `voice clone --mic` en TTY sin duración usa el límite de 30 s cuando `AVI_PUSH_TO_TALK_MAX_SECS` no está definida, en lugar de rechazar el default general de 300 s. Un valor explícito mayor de 30 s sigue siendo un error.
- La documentación de `setup` y `doctor` incluye los seis modelos provisionados, incluido `dpdfnet8`.

## [0.37.3] — 2026-10-30

La supervisión del aprovisionamiento debe distinguir el avance real de las
muestras repetidas y conservar el resultado del proceso hijo cuando termina. Se
refuerza el watchdog para que detecte el estancamiento sin declarar timeouts
falsos y gestione explícitamente los errores del canal y de la limpieza.

### Corregido

- Los latidos de bootstrap solo se renuevan por bytes nuevos, distinguiendo los
  archivos y grupos xet concurrentes; las muestras repetidas no prolongan el plazo.
- El watchdog vuelve a comprobar el proceso y los latidos al vencer el silencio,
  conserva el resultado del hijo y comunica los fallos de lectura o limpieza.

## [0.37.2] — 2026-10-30

### Añadido

- Los envelopes `--json` de `cleanup` y `self uninstall` exponen `preserved`,
  el array de objetos `{"path", "reason"}` con lo que el plan conserva a
  propósito: siempre presente y `[]` cuando nada queda conservado. Cambio
  aditivo: el esquema CLI sigue en `"5"`.

### Corregido

- El pipeline de release exige `validate-changelog` como puerta de los cuatro
  builds nativos: un CHANGELOG inválido ya no permite alcanzar los builds ni la
  publicación.

### Cambiado

- El executor de la prueba final de Windows presenta destinos y preservados por
  operación, revalida planes y tamaños antes de cada operación destructiva y
  admite el estado contractual `cleanup_complete`.

## [0.37.1] — 2026-10-29

Las últimas validaciones de integración detectaron que algunas opciones de voz no
llegaban al procesamiento esperado y que la actualización no conservaba la causa
original de un fallo parcial. Se corrigen esos contratos y se refuerza la prueba
final de Windows para hacer verificables ambos recorridos antes de publicar.

### Añadido

- Se documenta el recorrido de prueba final de Windows para validar el producto
  como usuario final.
- `self update --check` positivo y el procesamiento real de Denoise quedan
  cubiertos mediante pruebas de proceso aisladas.

### Corregido

- `speech dub --no-daemon --denoise` limpia el audio antes de enviarlo a STT.
- `self update` conserva en el resultado parcial la causa estructurada que informa
  el proceso hijo, en vez de atribuirla al estado `setup_failed`.

### Cambiado

- Se ajustan los contratos y la documentación de voz y actualización a los
  resultados observables, y se ignoran artefactos locales de la prueba final de
  Windows.

## [0.37.0] — 2026-10-28

La limpieza de ruido deja de ser una capacidad periférica y pasa a ser un comando
propio: `speech denoise` limpia archivos de audio y la pista de audio de vídeo, y
los flujos de transcripción, doblaje y clonado la aceptan como opción. El clonado
por micrófono completa la simetría con los comandos que ya lo admitían. El ciclo
cierra con el aprovisionamiento reproducible del FFmpeg que viaja en los
paquetes y con las correcciones que la validación en la CI nativa puso de
manifiesto.

### Añadido

- `voice clone` admite `--mic` con duración fija de 1 a 30 segundos o push-to-talk en TTY, con límite de 30 segundos y convergencia en las rutas local y daemon.
- Se incorpora `ai-voice-interconnector speech denoise` como ruta única local para limpiar archivos de audio y la pista de audio de vídeo, conservando la imagen. El comando usa `studio` por omisión, ofrece `--preset default` y JSONL, y requiere `native-denoise`, DPDFNet provisionado y FFmpeg integrado. Los flujos de transcripción, doblaje y clonado aceptan limpieza optativa; la verificación de esta rama no acredita preservación de identidad vocal para clonado.
- Se trasladan a los jobs permanentes los smokes nativos de distribución de `speech denoise` y FFmpeg instalado en cuatro targets; CircleCI #485 validó build, paquete e instalación en `7e006959`, sin ejecutar inferencia E2E. La CI de preintegración fue validada posteriormente por CircleCI #505 sobre `1a77a2f3`: los nueve gates y los cuatro builds terminaron en verde. Ninguno de esos smokes equivale a inferencia E2E del modelo.
- Se incorpora `cargo xtask ffmpeg`, que aprovisiona el FFmpeg fijado en `packaging/pins.json` para el target del host: verifica el SHA-256 del artefacto, extrae el ejecutable, le pasa el humo de versión y de los seis codificadores de la matriz de egresión e informa la ruta del binario resultante. Es lo que usan las pruebas locales y los cuatro jobs de prueba de la CI, por el mismo camino que `cargo xtask package`, de modo que ninguna versión, URL ni hash declarado en el pipeline puede divergir del manifiesto. La descarga del artefacto de Windows pasa al release que su autor publica en GitHub, que sirve el mismo fichero que su sitio de paquetes a velocidad de CDN, y `download_https` reintenta los errores transitorios y aborta la transferencia si el origen deja de enviar, en lugar de esperar indefinidamente.

### Corregido

- `voice clone --denoise` en la ruta local fallaba siempre con `voice_clone_failed`: el directorio temporal del audio limpio se liberaba antes de que el motor clonara. El temporal vive ahora hasta el final del clonado.
- `speech transcribe --daemon --denoise` omitía la limpieza en silencio porque el cuerpo enviado al daemon se reconstruía sin el campo `denoise`. La orden envía ahora el cuerpo que declara la limpieza.
- El contrato no nombraba los `reason` de la limpieza (`denoise_unsupported`, `denoise_busy`, `denoise_failed`) y la página de `speech denoise` describía códigos de salida que no coincidían con la paridad del motor de origen.
- El reconocimiento del FFmpeg integrado rechazaba el binario que el paquete distribuye en Linux: ese build declara su versión con el prefijo de `git describe` (`ffmpeg version n9.0.2-…`), que la comprobación no admitía, así que `speech denoise` abortaba antes de procesar y `speech denoise --version` informaba `ffmpeg missing` pese a que el ejecutable viajaba en el paquete. El reconocimiento acepta el número de release con o sin ese prefijo y mantiene el rechazo de las versiones anteriores a 6 nombrando la que encontró.
- La descarga de modelos podía quedarse esperando indefinidamente cuando la conexión se cortaba a mitad de la transferencia: se limitaba el establecimiento de la conexión, no la espera entre datos, y el proceso que orquesta la provisión aguardaba a su hijo sin plazo. La descarga falla ahora tras un minuto sin recibir datos, y `cargo xtask bootstrap` vigila el avance y aborta el `setup` si la raíz de modelos deja de crecer durante diez minutos.
- `voice clone --denoise` clasifica los errores del motor por variante tipada (`model_missing`, `invalid_audio`, `io_error` o `denoise_failed`), sin depender del texto localizado del mensaje.
- Los dos pines de Qwen3-TTS no declaraban ficheros críticos, así que un snapshot con solo los configs —el estado que deja una descarga interrumpida— contaba como provisionado: ni `setup` lo reparaba ni `doctor` lo veía, y la síntesis habría fallado con el modelo a medias. Ambos pines declaran ahora su contrato de ficheros, con los dos pesos entre ellos.
- Sin terminal, la provisión de modelos no daba ninguna señal entre una línea de modelo y la siguiente, así que una descarga colgada era indistinguible de una larga. Sin TTY se deja una línea de avance cada quince segundos, con los bytes completados, el total y el tiempo transcurrido.

### Cambiado

- El modelo de limpieza DPDFNet entra en los pines que provisiona `setup`. No bloquea el arranque del daemon: el servicio queda disponible sin él y solo fallan las operaciones de limpieza, que lo informan como `model_missing`.
- FFmpeg viaja dentro de los cuatro artefactos distribuidos y `packaging/bundle-manifest.json` lo declara por target, junto con las bibliotecas de sistema que Windows necesita. `speech denoise` lo resuelve desde la propia instalación en lugar de buscarlo en el `PATH`.
- La feature de workspace `native-denoise` compila el subsistema de limpieza y queda incluida en `full`. `native-stt` pasa a arrastrar `avi-shared/native-ort`, de modo que el chequeo `onnx_runtime` de `doctor` informa del runtime que comparten el reconocimiento de voz y la limpieza.

### Notas de release

- **Incompatible**: la limpieza deja de existir como ruta raíz `denoise` y se expone solo como `speech denoise`. La ruptura es interna al ciclo no publicado: `v0.36.2` no exponía ningún comando `denoise`, así que ninguna instalación publicada se ve afectada.

### Estado y límites verificados

- El cribado STT A/B/C del corpus adverso se conserva como diagnóstico; sus diferencias WER no atribuyen causalidad al Denoise ni bloquean beta. No se abrirá una investigación ni issue automatizada por clip. En seis clips tutoriales de una persona, la campaña CLI A/B × tres repeticiones fue reproducible; WER B superior al 10% genera un warning no bloqueante. La paridad `/transcribe` CLI/daemon se comprobó para esos clips. `/dub` daemon con Denoise se verificó con heartbeat, resultado y WAV decodificable. La captura de micrófono comparó CLI y daemon con los mismos bytes. La evaluación de identidad vocal para clonado sigue sin realizarse: faltan referencias consentidas y protocolo humano. CircleCI #505 validó los nueve gates y los cuatro builds en `1a77a2f3`; esta evidencia de CI no acredita por sí sola identidad vocal ni generalización acústica.

## [0.36.2] — 2026-10-22

### Eliminado

- Se retira el workflow de sonda `native-cache-probe` y el parámetro de pipeline
  `native_cache_probe`: la CI vuelve a un único workflow de release
  (`build-all`, solo en tags `v*`). Desaparecen con él el modo `probe` de los 4
  `build-*` (la variante de restauración de `target/`, el diagnóstico de CMake y
  el log de errores de `sccache` que solo usaba la sonda), el parámetro `target`
  de `cargo_restore_caches` y las pruebas de `xtask` que custodiaban esas
  invariantes.

## [0.36.1] — 2026-10-22

Ciclo de consolidación tras `v0.36.0`: la instrumentación que diagnosticaba la
latencia intermitente de `daemon start` en CI Windows queda formalizada en la
suite ordinaria para capturar la próxima aparición, los informes transitorios
vuelven a evacuarse del árbol con su estado abierto registrado fuera del
versionado, y la prosa se alinea con los canales de instalación, las páginas de
comandos y el comportamiento vigente de la CLI.

### Añadido

- La suite Rust recoge **trazas de arranque del daemon por fase**: las marcas que
  `avi_shared::diag_trace` escribe (`start.*`, `launch_daemon.*`, `child.*`) con
  `AVI_DIAG_TRACE_FILE`/`AVI_DIAG_TRACE_TAG` caen en `diag-traces/` durante
  `test-windows`, y un volcado `when: always` las imprime en el registro del job
  aunque el caso pase o falle, para tener la evidencia si la latencia intermitente
  de `daemon start` reaparece sin volver a instrumentar nada a mano.

### Cambiado

- La documentación aclara la **paridad de los canales de instalación** para que
  lo que exige el one-liner y lo que comparte con Homebrew/Cask se enuncie igual
  en `README.md`, `docs/DISTRIBUTION.md`, `docs/GOAL.md` y `docs/specs/LIFECYCLE.md`.
- El registro de defectos (`docs/issues/`) vuelve a quedar **sin informes en el
  árbol** y su README ya no declara el estado abierto: los pendientes (causa de
  la latencia sin determinar, comprobaciones visuales §12 del indicador) se
  siguen en continuaciones de sesión, fuera del árbol versionado.

### Corregido

- Las páginas de comandos y los mensajes reales coinciden: el recibo ilegible se
  informa en `DOCTOR.md` como fallo del chequeo `install_receipt` (no como
  `doctor_failed`), `SELF.md` describe `program_dir_kept` al desinstalar, el plan
  del dry-run de `cleanup` sale por stderr como declara `CLEANUP.md`, `DAEMON.md`
  describe el pidfile que escribe `serve` y `SPEECH.md` cita el nombre completo
  del ejecutable en el mensaje de reinicio; los mensajes de `cleanup` y el aviso
  de reinicio de `speech` se dejaron idénticos a lo que esas páginas declaran.
- El índice raíz y la tabla de documentos de `docs/specs/LIFECYCLE.md` ya no
  describen `docs/issues/README.md` como «registro de defectos abiertos», sino
  como registro transitorio de defectos en investigación.

## [0.36.0] — 2026-10-21

Este ciclo endurece las dos fronteras del producto: lo que el daemon exige para arrancar y lo que la máquina deja sucio al terminar una prueba. El daemon pasa a exigir los cinco modelos fijados en vez de arrancar con alguno en falta, y la poda de sandboxes distingue a los que tienen un dueño muerto de los que solo son viejos. De paso, la marca del proyecto queda normalizada en toda la prosa y el `daemon.pid` deja de perder la identidad de su daemon.

### Añadido

- `cargo xtask clean --prune` retira los **sandboxes de prueba huérfanos** que las corridas interrumpidas dejan en el temporal del sistema o en `target/`. Los reconoce por los prefijos del motor y de `xtask` declarados en `avi-shared`: la familia de ciclo de vida se borra si su PID ya murió, aunque sea reciente, y se respeta si sigue vivo; las familias sin PID se retiran cuando tienen más de un día. La raíz `golden-avi-daemon` se barre por PID. Antes de guardar la caché de `target/`, la CI retira también los residuos recientes de esas familias y los temporales `.tmp*`; `cargo xtask pins --check` impide que la lista de la CI quede desfasada.

### Cambiado

- El daemon exige al arrancar los cinco modelos fijados para síntesis, clonado, traducción y transcripción. Si falta alguno, no publica el estado listo y devuelve `model_missing` (salida 4) con una indicación de ejecutar `setup`; así CT2 ya no deja el servidor funcionando sin alguno de sus pares, igual que STT y TTS. Las peticiones de traducción usan exclusivamente los motores CT2 residentes: ya no cargan el modelo bajo demanda cuando falta el motor en el estado.

- La marca del proyecto es ahora **AI Voice-InterConnector** en toda la prosa, y la del proyecto hermano, **Agent Voice-InterConnector**. Antes convivían tres formas: «AI Voice InterConnector» sin guion en la prosa, «AI-Voice-InterConnector» con guion en ella, y la forma correcta. Las variantes en minúscula o con guion no se tocan: son la adaptación al formato que exige cada contexto —el slug del repositorio, el nombre del binario, la clave de registro en Windows y el identificador del plugin son identificadores técnicos, no marca—.

### Corregido

- `cargo xtask clean --prune` reconoce los directorios de prueba del motor y de `xtask` tanto en el temporal del sistema como en `target/`. Los sandboxes de ciclo de vida ahora llevan un nombre propio del motor: se borran si el PID ya murió, aunque sean recientes, y se conservan si sigue vivo, aunque sean viejos. Los demás se retiran por antigüedad; los temporales del menú tienen un prefijo explícito para evitar confundirlos con `.tmp` de otros proyectos.
- La documentación y los comentarios ya no nombran cosas que no existen. `self install` decía «doce pasos» y tenía once; `SELF.md` invertía los pasos 2 y 3 de `self uninstall` (el plan va antes que la simulación, como en el código y en la especificación); `CLEANUP.md` citaba una prueba que se renombró; `DOCTOR.md` nombraba `Salida::Veredicto` donde el enum real es `Outcome::Verdict`; dos comentarios de `acceptance.rs` nombraban `Hecho` donde el identificador es `Done`; `paths.rs` citaba `DEFAULT_PARAKEET_MODEL_DIR`, una constante retirada; y un comentario de `main.rs` hablaba de una «Divergencia 5» que solo tenía sentido para quien escribió el plan. Cada referencia dice ahora lo que el código hace.
- El vocabulario del análisis transitorio sale del árbol: `WER` (en su forma inglesa y su sigla), `fail-fast` y `diag` ya no aparecen en código, pruebas ni documentación. La tasa de error de palabras se nombra en español y sus identificadores (`word_error_rate_vs_text`, `word_error_rate_total`, …) van en inglés; las guardingas de arranque se describen como «guarda de arranque» o «falla de inmediato», que es lo que hacen.
- El mensaje final de `cleanup` ya lleva la duración de la operación. El indicador de `cleanup` lo cierra la librería —la confirmación ocurre dentro del motor, y por eso el indicador nace después de ella—, y la duración se descartaba en el cierre: el desenlace la devuelve ahora y el handler la añade a su mensaje, como hacen los demás comandos. Antes, `cleanup` era el único mensaje final sin reloj.
- `self uninstall` sobre un sistema sin instalación ya no imprime una **línea en blanco** por stdout. El desenlace `not_installed` salía con un mensaje vacío, y el handler —que es su dueño— lo imprimía tal cual: una línea vacía que no dice nada y parece un fallo de salida. Ahora dice «No había nada que desinstalar.», que es lo que pasó.
- Los mensajes finales tienen **una sola forma**: `texto (N s).` —la duración entre paréntesis y el punto al final—. Convivían tres convenciones según el comando: la de la CLI con el punto, la de `self install` y `self uninstall` sin él, y la de `doctor --repair` con el punto antes del paréntesis. Quien leía la salida tenía que saber de qué comando salía para saber dónde estaba la frase. La forma la decide ahora un solo sitio en cada capa.
- La fila de `self update` de la tabla del contrato ya no afirma un mensaje sin duración: el código emite «ai-voice-interconnector actualizado: A → B (N s).» desde que el indicador pasó a devolver el reloj del cierre.
- `daemon status` vuelve a reconocer el daemon como propio. Al separar la carga de motores del ensamblaje del estado, el registro que escribe `daemon.pid` quedó partido en dos instancias: la que anotaba al residente TTS guardaba su propia copia y escribía el fichero entero, de modo que pisaba la dirección y la identidad del daemon con nulos. El daemon arrancaba y respondía, pero su estado no lo reconocía y la parada no podía distinguirlo de un PID reasignado. Ahora hay un solo registro en memoria, y el estado de contrato ancla el suyo bajo su propio árbol para que una prueba nunca alcance el `daemon.pid` de la instalación del usuario.

## [0.35.0] — 2026-10-20

El indicador de progreso de fases decía el estado dos veces —una por stderr, con un cierre `[ok]`/`[error]`, y otra por stdout, con el mensaje del handler—, dejaba la fase pegada a cualquier línea que se escribiera después, abría una línea por cada latido del daemon en modo no-TTY y congelaba el reloj durante las esperas largas. Este cambio reorganiza ese protocolo sin alterar el contrato de la CLI: **el indicador no dice cómo terminó, lo dice el resultado, y solo una vez**.

### Cambiado

- **El indicador ya no imprime estado.** `PhaseProgress` expone `phase`, `tick`, `close_line`, `repaint` y `close(self) -> Duration`; el cierre `[ok]`/`[error]` desaparece. El mensaje final lo emite el handler —o el flujo de la librería en `self install` y `self uninstall`—, por stdout, **una sola vez** y con la duración de la operación. Quien leía el estado por stderr debe leer el resultado por stdout.
- **La línea tiene un dueño.** El indicador cede la línea antes de que el producto escriba (el aviso de captura del micrófono, el prompt de confirmación, el menú de `--play`) y la vuelve a tomar al continuar. Ninguna fase queda pegada a la línea siguiente.
- **Una fase, una línea.** En modo no-TTY, una fase nueva se anuncia y la actividad repetida dentro de ella no abre línea nueva; en TTY, la fase se repinta sobre la misma línea.
- **El tiempo visible avanza.** El indicador se repinta durante las esperas asíncronas reales —las respuestas de `/transcribe` y `/translate`, la descarga y la verificación de `self update`—, de modo que el tiempo de la fase ya no se queda congelado. La síntesis, el clonado local y la captura del micrófono son trabajo síncrono que bloquea el hilo: son una excepción declarada, y su tiempo total lo da el mensaje final.
- **Las dos vías de un comando nombran las mismas fases** cuando la entrada es equivalente. La paridad está acotada por lo que el daemon puede anunciar: su wire expone un conjunto de etapas, y las que la vía local nombra y el daemon no anuncia quedan como asimetría declarada.
- **`speech synthesize --daemon` muestra la actividad mientras ocurre.** El stream de `/synthesize` se consume por trozos, como los de `/voices/clone` y `/dub`, y los eventos usan el reloj del indicador en vez de uno propio.
- **`self update` nombra cada paso por separado** (`downloading`, `verifying`, `stopping`, `replacing`) en vez de rotular «Descargando» durante toda la operación.
- El aviso del binario del motor del directorio de trabajo sale **una sola vez por proceso**, en vez de una por cada resolución.

### Añadido

- El daemon nombra su trabajo en el evento `started` con la clave `operation` («síntesis», «clonación», «doblaje»), de modo que la CLI anuncia la operación concreta en vez de una genérica. La clave es aditiva: las demás claves del evento no cambian y una CLI anterior la ignora.
- `AVI_NO_PROGRESS` queda documentada en `USAGE.md` y en el contrato: silencia todo el progreso por stderr, y no cambia el envelope `--json` ni los códigos de salida.
- El contrato de la CLI incluye ahora una tabla del **contrato de salida por comando** —qué escribe cada uno por stdout, qué escribe por stderr, con qué código y con qué `reason`— y la sección de validación manual incluye las comprobaciones del protocolo del indicador.

### Corregido

- La fase ya no queda pegada a la línea siguiente: el indicador cede la línea antes de los avisos y los prompts del producto.
- El estado ya no se dice dos veces: el cierre del indicador y el mensaje del handler competían por el mismo hecho, con dos redacciones y dos relojes distintos.
- `Cancelado.` ya no aparece dos veces: lo escribe solo el motor de confirmación, por stderr.
- El modo no-TTY ya no acumula una línea por latido del daemon: la actividad repetida dentro de la misma fase no abre línea nueva.
- La parada del daemon ya no dice «Daemon detenido.» cuando no había ningún daemon en marcha.
- El mensaje de `doctor --repair` ya no sale por stderr: es el resultado del comando, y el resultado va por stdout, como el de cualquier otro comando. Quien leyera ese texto por stderr debe leerlo ahora por stdout.
- La muerte de un proceso en Windows ya no depende de un ejecutable externo que, bajo saturación, puede no encontrar un proceso que el sistema ve vivo: `taskkill` se sigue intentando primero —para alcanzar la descendencia— y la vía directa de la API es el último recurso.
- La documentación del corte ya no da la puerta de pruebas con recursos sin el entorno que la gate establece: `docs/RELEASING.md` § 1 dice ahora que esa puerta la comprueba `cargo xtask release` —no se repite a mano— y documenta las dos variables que exige (`AVI_ALLOW_CWD_VENDOR=1` y `ORT_DYLIB_PATH` con ruta absoluta), con la razón por la que la ruta tiene que ser absoluta: `cargo test` usa la raíz de cada paquete como directorio de trabajo, de modo que una ruta relativa existe en el crate raíz y no en un crate miembro. Sin esas variables, la puerta fallaba por motivos de entorno y no de producto, y el fallo se confundía con un defecto del código.
- La golden del stream de `/dub` ya no falla con un 404: montaba un estado de prueba sin motor ni voz, y el handler valida ambos antes de abrir el stream. Ahora monta un estado con rutas ficticias y la voz de fábrica, de modo que verifica la clave `operation` sin lanzar el motor real.

## [0.34.0] — 2026-10-19

`self install`, `self uninstall`, `daemon stop` y `speech play` carecían de indicador de progreso, y el tiempo transcurrido de `daemon start/restart` no se refrescaba durante la espera de readiness. Además, `PhaseProgress` vivía solo en `src/main.rs`, por lo que el motor no podía usarlo sin duplicar la implementación. Se migra `PhaseProgress` a `avi-lifecycle` como tipo `pub`, se instrumentan `install` y `uninstall` en el motor, se añade el tick periódico en `launch_daemon`/`await_daemon_ready` y se envuelven `daemon stop` y `speech play` con fases: cobertura de progreso de toda la CLI sin alterar stdout, el envelope JSON ni los códigos de salida.

### Añadido

- Indicadores de fase y tiempo transcurrido en `self install`, `self uninstall`, `daemon stop` y `speech play` por stderr, con cierre de progreso antes de `setup` y sin líneas huérfanas en cancelación o `--dry-run`.
- Tick periódico en `launch_daemon` y `await_daemon_ready` para que el tiempo transcurrido se actualice en cada iteración de sondeo durante el arranque y reinicio del daemon.
- `PhaseProgress` migrado a `crates/avi-lifecycle/src/progress.rs` como tipo `pub` con `impl Default`, importado por la CLI.

### Corregido

- El doblaje y la transcripción por micrófono rechazan el audio vacío (0 muestras PCM) con `reason: "empty_audio"` y código de salida `InvalidInput`, en vez de abortar con el error interno de ONNX Runtime `Pad node … Input shape:{1,0}` de Parakeet STT. La validación rige en la captura (`crates/avi-audio`), la CLI (`src/main.rs`) y el daemon (`crates/avi-daemon`, endpoints `/dub` y `/transcribe`).

## [0.33.1] — 2026-10-18

### Corregido

- El callback de error del stream ya no informa por stderr los fallos transitorios (`Xrun`, `RealtimeDenied`, `DeviceChanged`) que no abortan la operación; solo los errores fatales que invalidan el stream se registran en stderr y abortan, coherente con el flag de fallo.

## [0.33.0] — 2026-10-18

Al grabar el micrófono mientras OBS estaba grabando, una discontinuidad transitoria del audio podía interrumpir toda la captura. Esta versión mantiene la grabación y la reproducción ante esos fallos recuperables y da prioridad de tiempo real al hilo de audio en Windows para reducirlos bajo carga.

### Corregido

- Los fallos transitorios `Xrun`, `RealtimeDenied` y `DeviceChanged` del stream de captura y reproducción se registran y ya no abortan la operación; los errores fatales que invalidan el stream siguen abortándola.
- El hilo de audio de WASAPI pasa a prioridad de tiempo real para reducir los glitches bajo carga.

## [0.32.0] — 2026-10-17

La instalación interactiva mostraba barras sin etiqueta con totales falsos que hacían parecer lenta la descarga. Esta versión muestra el progreso exacto y etiquetado de cada modelo, separa los bloques y deja los mensajes para personas coherentes entre instalación, limpieza y desinstalación.

### Corregido

- Progreso por modelo con total real, velocidad y tiempos transcurrido/restante; cada descarga deja una línea permanente y la provisión cierra con tamaño y duración totales. El resumen final incluye esos datos y ya no queda pegado a la barra.
- Prompts con espacio final; un plan único con categorías en español y rutas no duplicadas para `cleanup` y `self uninstall`, y un solo aviso al final de cada simulación. Ningún literal interno de categoría o `status` sale en el texto.
- `Comando:` señala el ejecutable real, con `.exe` en Windows; el aviso de PATH distingue las terminales ya abiertas de la ventana del bootstrap.
- Los bootstraps muestran el nombre del archivo, su tamaño y el tiempo de descarga tras verificar el checksum, y separan su bloque del plan.

### Cambiado

- Los tamaños de todos los comandos usan coma decimal.

### Notas de release

- **Incompatible**: el recibo pasa a `schema_version` 2 sin `source`. Una instalación 0.31.x no se actualiza con `self update`: se desinstala con su propio binario y se instala de nuevo con el one-liner.

## [0.31.2] — 2026-10-16

Dos líneas de texto en español mostraban valores internos del contrato `--json`, en
inglés. Esta versión describe en español el estado de los modelos del resumen de
`self install` y el calentamiento de `daemon status`, y deja el contrato `--json` sin
cambios.

### Corregido

- El resumen final de `self install` imprimía `provisioned`, `skipped`,
  `already_provisioned` o `failed` en la línea `Modelos:`; ahora dice
  `se descargaron N modelo(s)`, `no se provisionaron (--no-setup)`,
  `ya estaban provisionados` o `falló la provisión`.
- `daemon status` imprimía `warm: warming`, `warm` o `warm_failed`; ahora dice
  `calentamiento: calentando`, `listo` o `falló el calentamiento`.

## [0.31.1] — 2026-10-16

El instalador de Windows ocultaba el resumen final de la instalación y,
ejecutado como archivo, terminaba con éxito aunque la instalación fallara. Esta
versión hace que el bootstrap delegue en `self install` sin interceptar su
salida, de modo que el usuario ve el resumen y el código de salida es el de la
instalación.

### Corregido

- `install.ps1` capturaba la salida de `self install` como parte de su valor de
  retorno: el resumen final de la instalación nunca se mostraba y, ejecutado
  como archivo, salía con 0 aunque `self install` fallara (por ejemplo, con 11
  en `setup_failed`). Ahora `self install` escribe directamente en la consola y
  el bootstrap termina con su código de salida. Con `irm | iex` el resultado ya
  quedaba en `$LASTEXITCODE`; lo nuevo es que el resumen se ve.

## [0.31.0] — 2026-10-16

`daemon status` y `daemon start` decidían por criterios distintos si el daemon
estaba en marcha, y quedaban mecanismos de retrocompatibilidad que leían datos
con valores supuestos. Esta versión unifica la observación del estado del daemon
y retira esas reservas, de modo que un dato incompleto se descarta con un aviso
en lugar de aceptarse en silencio.

### Cambiado

- `daemon.pid` exige todas sus claves. Un pidfile al que le falte alguna,
  como el que escribía un binario anterior sin `started_at`, se descarta con un
  aviso que nombra la clave, en lugar de leerse con valores supuestos.
- `self install` ya no avisa de instalaciones per-machine antiguas en el `PATH`
  del sistema. Sigue avisando de cualquier otra instalación que tenga precedencia
  en el `PATH`, que es el caso que importa.

### Corregido

- `daemon status` y `daemon start` decidían por criterios distintos si el daemon
  estaba en marcha. `status` solo preguntaba a `/health`: un daemon colgado o un
  residente huérfano salían como `stopped` sin más, indistinguibles de la vía
  libre, y cualquier proceso que respondiera en el puerto salía como `running`
  aunque no fuera el daemon. Ahora los dos usan la misma clasificación: `running`
  solo con un daemon propio registrado que responde, y entonces `status --json`
  incluye su `pid`. Si quedan restos, `status` añade `degraded` con su causa
  (`unresponsive`, `unregistered` u `orphan_resident`). Son las mismas causas por
  las que `start` reclama antes de arrancar.
- `daemon start` reclama un residual con la misma parada que `daemon stop` y
  `daemon restart`. Si el reclamo no concluye, falla con `daemon_stop_failed`
  (exit 16) sin lanzar otro daemon, en lugar de intentar el arranque igualmente.
- En Windows, un proceso terminado del que otro proceso (un antivirus, un agente)
  conservaba un handle se clasificaba como dueño no observable en lugar de
  muerto, porque la observación pedía el nombre de su imagen antes de mirar la
  hora de salida. Sus stagings, scratch y temporales se conservaban como
  pendientes en vez de barrerse. Ahora un proceso con hora de salida es un
  dueño muerto.
- El README daba ~40 MB para el programa instalado. En Windows ocupa ~124 MB:
  el binario, el motor TTS y ONNX Runtime.
- La documentación afirmaba que `voice clone` valida un mínimo de 10 s de
  referencia. No existe ese mínimo: se recomiendan unos 10 s y se rechaza lo que
  pasa de 30 s. También describía mal el valor por defecto de `--voice` en
  `speech list` (sin él recorre todas las voces) y el backoff del supervisor del
  daemon (empieza en 0,5 s).

### Notas de release

- **Incompatible**: `daemon.pid` exige sus 7 claves (`pid`, `addr`,
  `started_at`, `resident_pid`, `identity`, `resident_identity`,
  `resident_port`). Un pidfile escrito por una versión anterior que no las
  tenga todas se descarta con un aviso; basta con reiniciar el daemon.

## [0.30.1] — 2026-10-15

La prueba de extremo a extremo como usuario final en Windows con la 0.30.0
mostró que lo instalado no coincidía con lo que el recibo registra y que los
planes del ciclo de vida decían cosas falsas antes de pedir confirmación. Esta
versión hace que el directorio de programa contenga solo el bundle y que los
resúmenes y planes de `self install` y `self uninstall` describan lo que de
verdad ocurre.

### Corregido

- `self install` copiaba al directorio de programa todo lo que había junto al
  bundle, incluido el archivo comprimido descargado por el bootstrap (unos 48 MB)
  y `SHA256SUMS.txt`, que no figuran en el recibo. Ahora `self install` copia solo
  los archivos que lista el manifiesto, también cuando el bundle se extrajo a mano
  en una carpeta con otros archivos, y `self update` retira el archivo descargado
  del staging que entrega.
- El resumen previo de `self install --no-setup` anunciaba la descarga de unos
  5.9 GB de modelos aunque no se iba a provisionar nada.
- El plan de `self uninstall` anunciaba la integración del `PATH` como «no se
  tocará», con la ruta del directorio de programa en Windows, cuando en realidad
  se retira. Ahora la reversión del `PATH` es una línea propia del plan (`se
  revertirá el PATH: …`) y la lista de lo conservado solo contiene lo que de
  verdad se conserva. Cambio visible en el texto del plan; el `--json` no cambia.
- El plan de `self install` (degradación) y de `self uninstall` mostraba el
  directorio de programa con el tamaño de su entrada (4.1 KB) en lugar del total
  de su contenido.

## [0.30.0] — 2026-10-14

Para evitar que un PID reutilizado confundiera recursos ajenos con residuos
propios y que los temporales quedaran dispersos, el ciclo de vida ahora asigna
identidad exacta a cada propietario, concentra el scratch por proceso y conserva
los recursos cuya propiedad no puede verificar.

### Cambiado

- Licencia del proyecto: de `GPL-3.0-or-later` a `MPL-2.0` (copyleft a nivel de
  archivo). Quien modifique archivos cubiertos debe publicarlos bajo MPL-2.0;
  la obra mayor que los combina puede mantener su licencia propia. Ver
  `LICENSE`, `NOTICE` y `THIRD-PARTY-LICENSES.md`.
- La propiedad de los recursos del producto se decide por identidad exacta del
  proceso. Un token `<pid>-<inicio>` (en Linux, con el `boot_id` por delante) va
  en el nombre de los residuos que se barren por identidad (scratch, stagings,
  aparcados, temporales de destino, enlaces temporales y logs), y un único punto
  de decisión lo clasifica como vivo, muerto o no observable; lo no observable
  siempre se conserva y se informa. `doctor` y la recuperación comparten esa
  decisión. El diario de transacción y `<destino>.removal-failed.log` no llevan
  token.
- Cada proceso tiene su propio scratch en `<caché>/tmp/<token>/`, que el motor
  TTS hijo hereda como `TMP`, `TEMP` y `TMPDIR`. El producto ya no escribe en el
  directorio temporal del sistema, y una única salida del binario libera el
  scratch en toda terminación.
- Los stagings de instalación, los aparcados, los temporales de destino, los
  stagings de voz, los enlaces temporales y los logs llevan el token de su
  propietario en el nombre.
- El borrado diferido de Windows ya no copia el ejecutable: lo hace el Windows
  PowerShell del sistema, que espera por identidad y borra con reintentos. Un
  borrado correcto no deja registro; si falla deja `<destino>.removal-failed.log`
  junto al destino.
- `self uninstall` y `cleanup` borran las hojas y podan de abajo arriba los
  contenedores que quedan vacíos con `remove_dir`. Un contenedor con entradas
  ajenas se conserva y se informa, y la raíz de modelos compartida de
  HuggingFace nunca se poda. `cleanup --all` borra además el scratch (categoría
  `scratch`).
- Los instaladores de arranque (`install.sh`, `install.ps1`) descargan en su
  propio directorio temporal y avisan con la ruta si no pueden borrarlo.
  `self install` copia el bundle a un staging propio con token, ya con el
  bloqueo tomado, antes del reemplazo.
- Cargo confina `TMP`, `TEMP` y `TMPDIR` dentro de `target/`, y la CI retira
  `target/.tmp*` y `target/golden-avi-daemon` antes de guardar la caché.
- `cargo xtask clean` retira `target.removal-failed.log` cuando `target/` ya no
  existe, y gana la capa `--global` (nunca incluida en `--all`): borra las
  cachés regenerables de Cargo (`registry/{cache,src,index}` y
  `git/{db,checkouts}`) y, en Windows, el contenido del `CacheDir` de pacman.
  Nunca toca `CARGO_HOME/bin`, rustup, sccache ni MSYS2. Los temporales de
  `xtask` llevan el prefijo `xtask-`.
- `doctor`: `pending` pasa a exponer `scratch`, `failure_logs`,
  `unknown_owner` y `pending_failures`, y deja de emitir `temporaries_kept`.

### Corregido

- Un PID reutilizado por otro proceso se tomaba por el dueño de un temporal
  huérfano y lo conservaba para siempre; en Linux el instante de arranque se
  repetía tras reiniciar el sistema. El dueño se identifica ahora por PID e
  inicio.
- `self uninstall` y `cleanup --all` dejaban vacíos los contenedores de la
  aplicación (el contenedor de caché y, en Windows, el contenedor raíz).
- Las listas de lo conservado salían hasta tres veces, y se anunciaba como
  conservado un directorio de programa que no existía.
- El limpiador diferido de Windows recreaba `data\logs` al escribir su log
  después de que la desinstalación borrara los datos, y la copia del ejecutable
  que lanzaba nunca se borraba a sí misma.
- Un `cleanup` concurrente podía borrar el staging que un instalador de arranque
  estaba usando a mitad de la descarga, porque lo creaba junto al programa sin
  tomar el bloqueo.
- Con `target/` ausente, sccache abortaba en la primera invocación de cargo
  porque el temporal confinado a `target` aún no existía: cargo consulta el
  compilador a través del intermediario antes de crear `target/`. La CI crea
  `target/` al activar sccache. Los jobs de pruebas guardan la caché de
  `target/` solo si terminan bien, porque su clave es inmutable y un job fallido
  la dejaba ocupada con un archivo vacío. La clave pasa a `target-v6`.

### Notas de release

- **Incompatible**: `AVI_CACHE_DIR` pasa a designar el contenedor de caché y no
  la raíz de modelos. Los modelos se leen de `$AVI_CACHE_DIR/models` (y los
  temporales van a `$AVI_CACHE_DIR/tmp`). Quien tenía `AVI_CACHE_DIR` apuntando
  a una raíz de modelos debe mover su contenido a `models` dentro de esa ruta,
  o ejecutar `setup` de nuevo. El recibo registra `roots.cache_dir` como el
  contenedor.
- **Incompatible**: los logs se llaman `<familia>_<token>_<ms>.log`, con el token
  `<pid>-<inicio>` en lugar del PID. Los logs con el nombre antiguo
  (`<familia>_<pid>_<ms>.log`) ya no entran en la retención de 10 por familia;
  `cleanup --all` los borra.
- **Incompatible**: desaparece la familia de log `cleaner`. El borrado diferido
  no escribe log; solo deja `<destino>.removal-failed.log` si falla.
- **Incompatible**: el producto deja de escribir en el directorio temporal del
  sistema (`$TMPDIR` o `/tmp`, `%TEMP%`); usa el scratch por proceso. Los
  instaladores de arranque dejan de crear un staging junto al programa y usan su
  propio directorio temporal.
- **Incompatible**: los stagings de instalación y los aparcados llevan el token
  del propietario en el nombre, y `doctor --json` cambia las claves de
  `pending` (ver arriba).
- Los temporales con nombre antiguo que una versión anterior dejó en el
  directorio temporal del sistema no se barren, porque no llevan token. Eran
  entradas cuyo nombre empieza por `avi_` o `avi-` (por ejemplo `avi_say_*.wav`,
  `avi_tts_ref24k_*.wav`, `avi_daemon_clone_*` y, en Windows,
  `avi-cleaner-*.exe`). Para retirarlos a mano, con el daemon detenido
  (`ai-voice-interconnector daemon stop`), lista primero y borra solo después de
  revisar la lista.

  Windows (PowerShell):

  ```powershell
  # Lista lo que se borraría; no borra nada.
  Get-ChildItem -LiteralPath $env:TEMP -Force |
      Where-Object { $_.Name -match '^avi[-_]' } |
      Select-Object Name, Length, LastWriteTime

  # Tras revisar la lista, bórralo.
  Get-ChildItem -LiteralPath $env:TEMP -Force |
      Where-Object { $_.Name -match '^avi[-_]' } |
      Remove-Item -Recurse -Force
  ```

  Linux y macOS (`sh`):

  ```sh
  # Lista lo que se borraría; no borra nada.
  find "${TMPDIR:-/tmp}" -maxdepth 1 \( -name 'avi-*' -o -name 'avi_*' \) -print

  # Tras revisar la lista, bórralo.
  find "${TMPDIR:-/tmp}" -maxdepth 1 \( -name 'avi-*' -o -name 'avi_*' \) -exec rm -rf {} +
  ```

  Los stagings y aparcados sin token que quedaran junto al programa
  (`.ai-voice-interconnector-staging-*` en el directorio padre del programa y
  `.old-*` dentro de él) tampoco se barren; retíralos a mano si existen.

## [0.29.5] — 2026-10-13

La documentación repetía los mismos temas en varios documentos que divergían
entre sí, la portada mezclaba las tres plataformas en cada paso de instalación,
la ayuda bajo `--json` no salía como JSON y los tests TTS solo se serializaban
dentro de un proceso. Este ciclo da a cada tema un único documento dueño, con el
README como portada de instalación autosuficiente que se recorre por sistema
operativo; hace que la ayuda y la versión salgan como payload bajo `--json`; y
serializa los tests TTS entre procesos con un bloqueo de archivo del sistema
operativo.

### Cambiado

- El programa sin subcomando muestra la ayuda (exit 0) en vez de la versión. Bajo
  `--json`, la ayuda (`--help`, `-h` y la raíz sin subcomando) sale como
  `{"help"}` y `--version`/`-V` como el payload de `version`, de modo que stdout
  contiene siempre exactamente un objeto JSON. `schema_version` no cambia: no se
  altera ninguna clave existente.
- Cada documento principal tiene un papel único, fijado en la tabla «Papel de la
  documentación» de `docs/specs/LIFECYCLE.md` (antes `sdlc-lifecycle.md`): el README cubre requisitos,
  instalación, primer arranque, `setup`, primeros pasos, uso ético y licencia;
  `USAGE.md` es la guía con el programa ya instalado; `docs/DESIGN.md` es el dueño
  de la arquitectura y `docs/CLI/` el del contrato. Los demás documentos enlazan
  en vez de repetir.
- El README se lee completo sin conexión dentro del archivo de release: el flujo
  requisitos → instalar → `setup` → primera síntesis → actualizar/desinstalar no
  necesita seguir enlaces. Gana la sección «Actualizar y desinstalar» con los
  comandos esenciales de `self update`, `self uninstall` y `cleanup`, y pierde la
  lista de comandos, la compilación y los datos volátiles (conteo de assets,
  versiones de esquema, rango de códigos de salida, versión de Rust).
- La instalación del README sigue un único flujo con subsecciones por sistema
  operativo, en orden Windows → Linux → macOS, solo en los pasos que varían
  (requisitos, instalación de una línea, descarga manual y primer arranque). La
  tabla «Elige tu sistema» lleva a cada una, y las órdenes de Homebrew se agrupan
  en la instalación de macOS.
- El índice de documentación del README enlaza todos los documentos de `docs/`,
  separados para usuarios y para contribuidores.
- La documentación por comando de `docs/CLI/commands/` se presenta como tal, no
  como «investigación».
- La documentación secundaria sigue la misma regla de dueño único, con la tabla
  «Papel de la documentación» completa y sin artefactos del agente: el análisis de
  CI sale de `docs/BUILD.md` a `docs/CI.md`; el playbook de contexto pasa a
  `docs/dev/CONTEXT-OPTIMIZATION.md`; `docs/BRANCHING.md` se absorbe en
  `CONTRIBUTING.md`; la integración con el plugin de narración se funde en el
  contrato (`docs/CLI/CONTRACT.md`, «Contratos externos»); el modo daemon y la UX de
  audio interactivo pasan a `docs/DESIGN.md` y `docs/CLI/commands/DAEMON.md`; la
  tabla de códigos de salida tiene un solo dueño, `docs/CLI/README.md`; y las
  cifras y versiones volátiles se sustituyen por enlaces a su fuente. Se retiran
  `docs/BRANCHING.md`, `docs/CLAUDE-CODE-INTEGRATION.md`, `docs/DAEMON-MODE.md` y
  `docs/UX-AUDIO-INTERACTIVA.md`, y `docs/specs/sdlc-lifecycle.md` pasa a
  `docs/specs/LIFECYCLE.md`.
- Los esquemas `--json` se mantienen a propósito duplicados en `USAGE.md` y en cada
  documento de `docs/CLI/commands/`: es la única excepción a la regla de dueño
  único.
- Los tests TTS se ejecutan en serie también cuando cada test corre en su propio
  proceso (nextest): la exclusión mutua pasa a ser un bloqueo de archivo del
  sistema operativo en vez de un `Mutex` del proceso.

### Corregido

- Un grupo sin subcomando (`speech`, `voice`, `daemon`, `self`) con `--json` salía
  con 2 y dejaba stdout vacío; ahora emite el envelope `usage_error` con la ayuda
  del grupo.
- `USAGE.md` declara la regla del `reason` desconocido (se trata como ausente y se
  decide por el código de salida) que el contrato le atribuía.
- `USAGE.md` y `SECURITY.md` atribuían la falta de marca de agua a «PerthNet
  desactivado», resto de un motor anterior; el motor Qwen3-TTS no incorpora
  watermarker.
- `CONTRIBUTING.md` atribuía el empaquetado a un paso de CI que ya no existe (lo
  hace `cargo xtask package`) y pedía el código en español, cuando los
  identificadores van en inglés.
- La plantilla de pull request citaba un `CLAUDE.md` inexistente; ahora cita
  `AGENTS.md` y el README.
- El diagrama de arquitectura de `docs/DESIGN.md` metía el bootstrap dentro del
  binario y Parakeet dentro del motor TTS; ahora muestra la CLI, el despacho
  directo o vía daemon, el motor TTS residente con sus dos modelos, STT,
  traducción y audio.
- La documentación daba el protocolo del daemon en `"4"` cuando el daemon emite
  `"5"`; la versión se declara ahora solo en el contrato de la CLI («Las dos
  versiones de esquema») y los demás documentos enlazan a esa sección.
- `docs/CLAUDE-CODE-INTEGRATION.md` describía `doctor --json` con `status` e
  `issues[]` y `daemon status --json` con un booleano `running`; ahora describe
  las claves que emite el binario: `checks` y `failed`, y `daemon` con
  `"running"`/`"stopped"`.
- Los documentos por comando negaban el envelope `usage_error` de un rechazo del
  parser bajo `--json` (`translate`, `setup`), se atribuían en exclusiva el
  despacho al daemon (`voice`, `speech`), prometían claves `kept`/`failed` que el
  JSON de `cleanup` no emite y describían a medias las voces de fábrica que crea
  `setup`; ahora coinciden con el binario. `--daemon` documenta que sale con 5 si
  el daemon no responde.
- `docs/UX-AUDIO-INTERACTIVA.md` copiaba menús y mensajes que no coinciden con
  la interfaz y no recogía los topes de audio; ahora remite al contrato y a la
  documentación de `speech`.
- Se retiran recuentos desactualizados (los chequeos de `doctor`, los tests de
  `cli_golden`, las líneas de `SELF.md`, los códigos del ciclo de vida) y la
  versión fija de los ejemplos JSON, que usan `X.Y.Z`.
- Las citas a la especificación del ciclo de vida en el contrato y en los documentos
  por comando ahora enlazan al encabezado real; el contrato remitía por error a «§3»
  para el `--json` global de `speech dub` (es §2) y repetía el párrafo «Coste
  declarado» en §1.
- `docs/CLI/commands/SPEECH.md` omitía que la voz clonada exige además
  `qwen3-tts-0.6b-base` en `model_missing`.
- Los mínimos de sistema de `docs/GOAL.md` y de la especificación del ciclo de
  vida enlazan a los requisitos del README, que declara Windows 10 1903 o
  posterior; desaparece la mención a un `LSMinimumSystemVersion` que ya no existe.

## [0.29.4] — 2026-10-13

Este ciclo no toca el producto: corrige 3 drifts de la documentación operativa
contra la CI vigente. La publicación 0.29.4 mide en caliente el suelo del
pipeline con las cachés ya sembradas por 0.29.3.

### Corregido

- `docs/DESIGN.md` y `docs/RELEASING.md` citaban `cargo test --all` como comando
  de las puertas; la realidad es `cargo nextest run --all` en los tres SO.
- La fila de `publish-metadata` en `docs/BUILD.md` citaba un executor genérico;
  precisa `cimg/rust:1.96.0` pineado, como el resto de la tabla.

## [0.29.3] — 2026-10-13

Este ciclo acelera la suite y endurece las descargas: el test de `self install`
con fallo de provisión deja de colgar 7,6 min en macOS, las descargas de modelos
no cuelgan más allá de 30 s por apretón de manos, y las tres suites Rust corren
con `cargo-nextest` pineado. La publicación 0.29.3 mide el suelo del pipeline en
caliente.

### Cambiado

- Las puertas `test-linux`, `test-windows` y `test-macos` ejecutan la suite con
  `cargo nextest run --all` (binario 0.9.148 pineado e instalado desde el asset
  oficial, con pin espejo `nextest_pin`). Misma suite, sin cambiar qué se valida;
  en `test-linux` el binario dev se compila explícito porque `nextest` no lo
  compila y la comprobación de ALSA lo necesita enlazado.

### Corregido

- El sandbox del contrato de `self install` libera el puerto de `HF_ENDPOINT`
  tras reservarlo: en macOS, conectar contra un puerto retenido sin oyente
  colgaba hasta el timeout TCP (~76 s por intento; ~7,6 min con los reintentos
  de `hf-hub`), mientras que contra un puerto libre el sistema rechaza al
  instante.
- Las descargas de modelos (`avi-store`) usan un cliente HTTP propio con
  `connect_timeout` de 30 s: una red agujereada ya no cuelga cada intento hasta
  el timeout del sistema operativo. Solo acota el apretón de manos; los
  reintentos de `hf-hub` siguen intactos.

## [0.29.2] — 2026-10-12

Este ciclo no toca el producto: renombra el job de sala limpia a `verify-portability` con 4 instancias de nombre corto (`x64/arm64` × `alma8/debian`), sin matriz. La publicación 0.29.2 valida en caliente que las cachés del pipeline aciertan tras la refactorización.

### Cambiado

- El job `clean-room-linux` pasa a `verify-portability` con entradas explícitas por plataforma y distribución, en lugar de una matriz cuyo nombre interpolaba el digest completo de la imagen. La documentación acompaña el renombre.

## [0.29.1] — 2026-10-12

Este ciclo no toca el producto: deja el pipeline de CI sin duplicación ni drifts y con las cachés que le faltaban. La publicación 0.29.1 valida desde un entorno limpio que la refactorización del pipeline compila, empaqueta y publica igual que antes, con las mismas puertas y garantías.

### Corregido

- Se silencian 3 avisos de clippy (`mismatched_lifetime_syntaxes`) en la copia vendorizada de `ct2rs`, sin cambios de comportamiento.

### Cambiado

- El pipeline de CI extrae 8 commands compartidos (instalación de Rust en Windows/macOS, precarga de dependencias, gh CLI, bats, smokes Unix, caché del motor), unifica la lista de puertas de los 4 builds en un ancla única y refina los display names de los pasos.
- El motor TTS y el bundle de ONNX Runtime se cachean también en los 3 builds Unix (hasta ahora solo en Windows), con claves segmentadas por plataforma.
- Pester pasa a versión pineada por parámetro (`pester_pin`, 5.8.0), como el resto de herramientas, y la documentación registra el sistema de pines y cachés vigente.

## [0.29.0] — 2026-10-12

Este ciclo cierra la deuda pre-release acumulada hacia la beta pública: reescritura del ciclo de vida (bloqueos, parada verificada, identidades de proceso), sustitución de dependencias de runtime (ALSA dinámica → símbolos desde binario, oneDNN/OpenMP/C++ estáticos, ONNX Runtime vendorizado), endurecimiento del build hermético (auditoría de símbolos, claves de caché normalizadas, salas limpias) y contratos CLI/daemon sin retrocompatibilidad (flags, vocabularios, esquemas, códigos de salida). Todos los cambios son incompatibles y no dejan fallbacks; la versión 0.29.0 publica el estado final sin capas de transición.

### Cambios incompatibles

- `speech synthesize` deja de aceptar `--output` y `-o`: ambos fallan como argumentos desconocidos (exit 2; con `--json`, `usage_error`). El WAV queda en el almacén `(voz, etiqueta)`; para obtenerlo se usa la ruta que imprime la CLI o `audio_path` del envelope `--json`, sin copia adicional a un destino elegido por quien invoca.
- El envelope `--json` de la CLI sube a `schema_version` `"5"` (el protocolo del daemon sube a `"5"` por el renombrado incompatible del evento `start` → `started` en tres endpoints NDJSON). Cuatro cambios incompatibles acompañan al envelope CLI: los simulacros de `cleanup --dry-run` y `self uninstall --dry-run` informan `status` `planned` en vez de `cleanup_complete`/`uninstalled` y **retiran** la clave `dry_run`; `daemon stop` informa `status` `not_running` cuando no había daemon (antes afirmaba `shutdown_sent` sin haber enviado nada) y añade `was_running` y `daemon_fully_stopped`; su fallo sale por veredicto con `status` `still_running` y el veredicto completo en vez del objeto `error` con `daemon_unreachable`; y `speech say` y `speech dub` **retiran** la clave `audio_path` de su envelope, porque el WAV temporal que señalaba ya está borrado.
- Los fallos de parseo de la CLI con `--json` (flag desconocido, valor inválido, subcomando inexistente) salen ahora como envelope `usage_error` por stdout con exit 2, en vez de texto en español por stderr sin envelope. Sin `--json` el texto por stderr no cambia.
- Se retira `setup --with-stt` y la clave `with_stt` del JSON de `setup`: `parakeet-tdt-v3` ya se provisiona siempre. `setup --with-stt` falla ahora como argumento desconocido (exit 2, mensaje de texto de `clap` por stderr) y quien lea `with_stt` debe dejar de hacerlo.
- La CLI muestra por defecto solo `warn` y superiores por stderr: trazas `info`, como el progreso de descarga de `setup`, ya no salen salvo que se pidan con `RUST_LOG=info`.
- Se retira el Job Object de Windows (`KILL_ON_JOB_CLOSE`) con el que `daemon serve` cerraba el árbol de procesos, y la feature `Win32_System_JobObjects` de `windows-sys`: lo sustituye el vigía por tubería del motor, sin ninguna reserva de compatibilidad.
- El motor `qwen_tts` del repositorio acepta la opción `--watch-stdin` (diverge del upstream): el daemon y la CLI lo lanzan con ella, y un motor sin reconstruir la rechaza, de modo que el residente no arranca y el clonado falla. Tras actualizar hay que reconstruir el motor con `cargo xtask build-engine` (el alias de `cargo run -p xtask -- build-engine`, que es la forma que usan CI, `bootstrap` y `docs/BUILD.md`).
- `daemon stop` ya no da la parada por completa mientras el residente registrado en `daemon.pid` siga vivo: conserva el pidfile y sale por veredicto con `status` `still_running` y el veredicto completo (`daemon_fully_stopped: false`, `resident_alive`, `pid`, `remaining`), con exit 5 y sin objeto `error` (antes objeto `error` con `daemon_unreachable`). Los comandos de ciclo de vida que reutilizan la parada (`self install`, `self uninstall`, `self update` y `cleanup`) fallan en ese caso con `daemon_stop_failed` (exit 16) sin modificar nada.
- `daemon.pid` gana los campos `identity` y `resident_identity` (`start`, `image`) y el fichero `daemon.ready` de éxito gana las líneas `start=` e `image=`: registran la hora de creación y el nombre de imagen del proceso. Un PID registrado cuenta como vivo y propio solo si la identidad del proceso que lo tiene coincide con la registrada; si el PID existe pero la identidad no coincide (el sistema reasignó el número a otro programa) o no se puede observar, es un proceso ajeno: se trata como muerto y nunca se mata, de modo que no bloquea la parada. Las dos claves del pidfile son **obligatorias** del esquema: un `daemon.pid` sin ellas (escrito por un binario anterior) es **ilegible**, se descarta con aviso por stderr y se propaga como ausencia, sin degradar a «PID solo»; un `daemon.ready` sin `start=` e `image=` tampoco declara propio a su PID y se borra por obsoleto. Quien conserve un `daemon.pid` de una versión anterior debe borrarlo o dejar que un `daemon start` lo reescriba: mientras tanto, ese daemon cuenta como parado.
- El daemon escribe su propio `daemon.pid` y la CLI deja de escribirlo: lo registra completo y de forma atómica justo después de enlazar el puerto, con su PID, su identidad observada, la dirección real y `started_at`, antes de publicar `daemon.ready` y de cualquier warmup. Si no puede observar su propia identidad, o el pidfile ya registra a otro daemon vivo con identidad coincidente, el arranque falla con `startup_failed` publicado en `daemon.ready` y no sirve (antes la CLI avisaba y seguía con exit 0 sin pidfile). El pidfile gana la clave obligatoria `resident_port` (puerto de loopback del residente registrado, `null` sin residente): un `daemon.pid` sin ella es de un esquema anterior y se descarta con aviso.
- Desaparecen el puerto fijo 8766 y la variable de entorno `QWEN3_TTS_PORT`: cada arranque del residente reserva un puerto efímero de loopback propio y el daemon lo anota en `resident_port` de `daemon.pid`, de modo que la comprobación de salud de un residente ya no puede ser respondida por el de otro. `Qwen3TtsEngine::new` recibe ahora el registro del residente como segundo argumento opcional.
- Los comandos de uso (`translate`, `voice`, `speech`, `setup`, `daemon start`, `daemon restart` y `daemon serve`) toman el bloqueo de ciclo de vida compartido y lo retienen toda su vida (`daemon serve` lo suelta al quedar registrado en `daemon.pid`), de modo que mientras hay una operación de ciclo de vida en curso (`self install`, `self update`, `self uninstall`, `cleanup`, `doctor --repair`) terminan con `lifecycle_locked` (17) sin ejecutarse ni lanzar el daemon. Antes ningún comando de uso tomaba el bloqueo, así que una desinstalación o una limpieza podían borrar modelos y binarios en uso. No lo toman `daemon status`, `daemon stop`, `doctor` sin `--repair` ni los `--dry-run`.
- Los dos lanzamientos longevos que quedaban fuera del mecanismo de herencia restringida pasan a él: el traspaso de `self update` (handover al binario nuevo) y la comprobación `--version` del binario descargado ya no se lanzan con `Command` clásico, sino con la lista explícita de handles de `avi-process` (entrada por `StdinSpec::Inherit`; en el traspaso, stdout y stderr heredados cada uno por su extremo). No queda vía clásica para esos dos lanzamientos: código que dependiera de heredar de ellos cualquier otro handle (un socket, un pipe) debe migrar a `extra_allowed`, que solo existe en Windows: en Unix `spawn_with_allowlist` falla con `ErrorKind::Unsupported` si `extra_allowed` no está vacío (antes lo ignoraba y lanzaba a un hijo que no recibía lo pedido).
- La poda de `data/logs/` respeta la viveza: un log cuyo nombre lleva el PID de un proceso **vivo** se conserva siempre y no cuenta para la retención (antes solo ordenaba por antigüedad, de modo que con diez o más arranques podía borrar el log de un daemon en marcha, que es justo cuando más lo necesita). Los logs antiguos del propio proceso que poda sí se retiran, que es lo que la rotación necesita.
- Las claves de `cargo xtask doctor --json` pasan a inglés: `requisito`→`requirement`, `obligatorio`→`mandatory`, `estado`→`status`, `encontrada`→`found`, `esperada`→`expected`, `comando`→`command`, `pines`→`pins`, `requisitos`→`requirements`, `deriva`→`drift`, `motor`→`engine` y `modelos`→`models`. Quien consuma esa salida debe leer los nombres nuevos.
- El idioma tiene un único vocabulario, `es` o `en`, y una única clave por concepto en la CLI y el daemon: se retira `es-latam` de todo el producto, y `translate` pasa de `--from`/`--to` a `--source-language`/`--target-language`, como `speech dub`, `speech synthesize`, `speech say` y `speech transcribe`. `es-latam`, `--from` y `--to` fallan como valor o argumento inválido (exit 2). El daemon acepta solo `source_language` y `target_language` (`es` o `en`) en `/translate`, `/dub`, `/synthesize` y `/transcribe`, sin las claves alias `from`, `to`, `source` y `target`; `/translate` responde con las mismas claves `source_language` y `target_language` (antes `source` y `target`). `/synthesize` rechaza con `usage_error` un idioma que no sea `es` o `en`, y `/dub` ya no normaliza `es` a `es-latam`. El envelope `--json` de la CLI usa también `source_language` y `target_language` en `translate` (antes `source` y `target`) y `source_language` en `speech transcribe` (antes `source`). El motivo de error `unsupported_language_pair` desaparece de la tabla de motivos: con el vocabulario cerrado a `es`/`en` ningún comando lo emite. Quien enviara `es-latam` o las claves alias, o leyera `source`/`target` del envelope, debe pasar a los nombres nuevos. En `translate`, el valor por defecto de `--source-language` es `es` y el de `--target-language` es `en`; en `speech synthesize`, `speech say` y `speech dub`, `--target-language` vale `es` por defecto. Los valores por defecto viven solo en la CLI y se ven en `--help`.
- Los campos del daemon son obligatorios y están tipados: `source_language` y `target_language` en `/translate`, `/dub` y `/synthesize` (y `source_language` en `/transcribe`), y `voice` en `/dub` y `/synthesize`. Un campo ausente, o `voice`, `temperature` o `force` con un tipo inválido, responde `usage_error` (400) en lugar de sustituirlo por un valor por defecto (`es`, `en` o `default`). La CLI exige a su vez que las respuestas del daemon traigan `source_language` y `target_language` (`translate`) y `name` y `speech` (`voice clone`).
- Cambian firmas públicas de los crates: `VoiceStore::find_reference` y `VoiceStore::exists` devuelven `Result` (propagan los errores de E/S en vez de ocultarlos), `clone_voice` ya no recibe el idioma, los traits `SttEngine::transcribe` y `TranslationEngine::translate` tampoco lo reciben (la dirección la fija el modelo elegido desde el par validado en el borde), `GenerationOptions` ya no implementa `Default` (el idioma es obligatorio) y se elimina `Qwen3TtsEngine::synthesize_with_temperature`: la entrada es `synthesize_with_options`, que recibe la voz ya resuelta (`VoiceProfile`) y `GenerationOptions` con el idioma del llamador.
- Una voz sin referencia `.qvoice` solo se sintetiza si es un preset del motor (`ryan` o `vivian`): cualquier otra voz sale con `voice_not_found` (exit 3 en la CLI, el mismo `reason` en el daemon) en lugar de pedir al motor un speaker inexistente. Se retira la vía HTTP manual del motor (`server_url`): la síntesis pasa siempre por el residente que gestiona el producto.
- Las variables `QWEN3_TTS_BIN`, `QWEN3_TTS_MODEL_DIR` y `QWEN3_TTS_BASE_MODEL_DIR` definidas que apuntan a una ruta inexistente son un error que nombra la variable (en la CLI, `model_missing`; en el daemon, fallo de arranque), en vez de aceptarse y fallar después; un error de E/S al inspeccionar el directorio de un modelo también se propaga en lugar de tratarse como «sin modelo».
- Cambian firmas públicas de `avi-tts`: `Qwen3TtsEngine::new` ya no recibe `server_url` y devuelve `Result`, `resolve_base_model_dir` devuelve `Result<Option<PathBuf>>`, `resolve_voice_engine` devuelve `Result` con el error tipado `VoiceNotFound`, y desaparece el campo `Qwen3TtsEngine::server_url`.
- Las voces clonadas (la de fábrica `default` incluida) se sintetizan con el modelo Base y `--graft`, que aplica solo la huella de timbre y deja la prosodia al modelo, en lugar de con CustomVoice: el timbre se acerca más al del locutor real. El modelo Base (`qwen3-tts-0.6b-base`) pasa a formar parte siempre de la instalación: `setup` y `self install` lo descargan siempre, junto con los otros cuatro modelos, y la descarga total pasa de 3,33 GB a 5,85 GB (la confirmación de `setup` y el resumen de `self install` anuncian `5.9 GB`). Sintetizar con una voz clonada sin tenerlo provisionado (una instalación incompleta, por ejemplo tras `cleanup --model`) sale con `model_missing` (exit 4; en el daemon, evento `error` del stream de `/synthesize` y `/dub`), sin caer a CustomVoice; `setup` lo repone. Los presets (`ryan`, `vivian`) siguen con CustomVoice.
- Se retira `setup --with-voice-cloning` (cambio incompatible): `setup --with-voice-cloning` falla ahora como argumento desconocido (exit 2, mensaje de texto de `clap` por stderr), porque el modelo Base ya no es opcional. Con él desaparecen la selección persistida (`setup-selection.json`, que `setup` dejaba en la raíz de datos y que ya nadie lee: un fichero antiguo se ignora y queda inerte en la raíz de datos hasta que `self uninstall` la borre), las migraciones de esa selección y la clave `models.base` de `doctor --json` (`ready`/`missing_opt_in`): el estado del modelo Base es una entrada más de `models.provisioned` o `models.missing`, y su ausencia hace fallar el chequeo `models_provisioned`. Cambian firmas públicas de `avi-lifecycle`: `setup::Options` pierde `with_voice_cloning`, `install::Options` pierde `with_voice_cloning`, y `setup::selection`, `pending`, `purge` y `provision` ya no reciben las opciones de clonado; se eliminan `SetupSelection`, `read_selection`, `write_selection`, `migrate` y `selection_for`.
- `voice clone` guarda solo la huella de timbre de la referencia (el motor se lanza con `--xvector-only`): no guarda transcripción ni idioma, y funciona igual con o sin la feature `native-stt`.
- El asset de la voz de fábrica `default` (`crates/avi-store/assets/default/reference.qvoice`) se regenera con la ruta de clonación del producto desde `assets/audios/Speech Sampler.wav` (solo huella de timbre): la voz suena distinta a la de versiones anteriores.
- El motor TTS debe reconstruirse: en Windows incrusta un manifiesto de aplicación que lo hace recibir argumentos y rutas en UTF-8, y ese manifiesto exige Windows 10 1903 o posterior. El comando para reconstruirlo sigue siendo `cargo xtask build-engine` (el alias de `cargo run -p xtask -- build-engine`, la forma que usan CI, `bootstrap` y `docs/BUILD.md`), y el requisito de que el motor del repositorio acepte `--watch-stdin` sigue vigente.
- La tabla de códigos de salida declara todos los `reason` que emiten la CLI, el daemon y el ciclo de vida, y una prueba falla ante un `reason` emitido sin declarar o declarado sin emitir. El `reason` `synthesis_error` de la CLI pasa a `synthesis_failed` (exit 1) y `transcription_error` a `transcription_failed` (exit 10), los mismos que ya emitía el daemon: quien leyera los nombres antiguos debe usar los nuevos. Se retiran los códigos de salida 7 (`NotApplicable`) y 8 (`PreconditionFailed`), que ninguna ruta producía. Se declaran con su código `port_in_use` (6), `warm_voice_missing` (3), `io_error` y `voice_clone_failed` (1), entre otros; `daemon start`, `restart` y `serve` obtienen el código de `port_in_use` de la tabla y la interrupción con Ctrl+C sale con `ExitCode::Interrupted` (130).
- El arranque del daemon deja de continuar ante un registro dudoso y falla con `startup_failed` y la causa en el mensaje: un `daemon.pid` existente pero ilegible o de esquema inválido (antes se sobrescribía sin avisar, con el riesgo de dejar sin registro a un daemon vivo; hay que revisarlo o borrarlo), un fallo al escribir o renombrar `daemon.ready` (antes solo un aviso por stderr y el padre esperaba hasta agotar su plazo) y la imposibilidad de observar la identidad propia al publicar `daemon.ready` (antes se publicaba sin `start=` ni `image=`). Un `daemon.ready` de fallo con `error=port_in_use`, `error=warm_voice_missing` o `error=startup_failed` y su campo ausente o malformado se lee ahora como fallo de arranque con mensaje explícito, en vez de como «aún no listo».
- El recibo de instalación se lee de forma estricta y un recibo ilegible hace fallar los comandos en vez de tratarse como ausente: `self install`, `self update`, `self uninstall` y `doctor` terminan con su `reason` (`self_install_failed`, `self_update_failed`, `self_uninstall_failed`, `doctor_failed`) y los demás comandos de ciclo de vida y de uso con `lifecycle_failed`, con un mensaje que nombra `install-receipt.json`. El recibo rechaza campos desconocidos, exige todas las claves (`null` donde no aplica) y solo admite el `schema_version` vigente; el diario de transacción exige también `parked_dir`, `placed` y `source_dir`. `doctor --json` informa `install.receipt` como `invalid` cuando el recibo existe pero es ilegible.
- Se retiran la opción oculta `self install --channel` y el canal `dev`: `cargo xtask install` delega en `self install` sin canal y deja una instalación `script`, que `self update` actualiza como cualquier otra. Un recibo con `"channel": "dev"` deja de ser legible. Los canales son `script`, `homebrew` y `unmanaged`.
- El ciclo de vida deja de tragar errores: `self install` falla con `self_install_failed` si no puede determinar el directorio del usuario (ni `HOME` ni `USERPROFILE`; antes usaba `.`) y con `usage_error` si la versión instalada o la nueva tiene una componente que no es un número (antes la contaba como `0`); en Unix, un fallo al ajustar los permisos del bundle revierte la instalación con `rolled_back`; `self uninstall` informa en `failed` los restos de la integración del `PATH` que no pudo revertir (antes los ignoraba) y el motivo con que conserva un directorio de programa que la regla de borrado rechaza deja de llevar el prefijo «R2»; la parada del daemon avisa por stderr del pidfile descartado al leer el PID del residente o la dirección, y de un `daemon.pid` o `daemon.ready` que no pudo borrar. Cambian firmas públicas de `avi-lifecycle`: `StopOutcome` gana `ready_removed`, `uninstall::revert_path` devuelve `PathRevertReport { touched, failures }`, `install::compare_versions` devuelve `Result` y `quarantine::has` devuelve `io::Result<bool>`. El barrido de recuperación deja de ignorar los directorios que existen y no puede listar: los avisa por stderr, los deja en `kept` (la recuperación no queda limpia) y los publica en `unreadable` (`SweepPreview` y `RecoveryOutcome`; clave `unreadable` nueva en el envelope de `cleanup --json` y en `pending` de `doctor --json`, que además falla `pending_artifacts`; `doctor` y `cleanup --dry-run` los listan en texto, una línea por ruta); y la limpieza de cuarentena de macOS registra en `failed` un directorio o entrada que no puede leer en vez de saltarlo.
- Se retira el alias `--file` de `speech dub`: solo existe `--audio` (`--file` falla como argumento desconocido, exit 2). `daemon restart` ya no continúa cuando la parada no concluye: falla con `daemon_stop_failed` (exit 16) y la causa, sin arrancar otro daemon (antes ignoraba el desenlace de la parada y lanzaba uno nuevo con el anterior aún vivo). `self install` falla con `self_install_failed` si `AVI_HANDOVER_PARENT_PID` está definida con un valor que no es un PID (antes lo trataba como ausente y esperaba al propio proceso); `self uninstall` falla con `self_uninstall_failed` si no puede determinar el directorio del usuario (antes usaba `.`); `daemon start`, `restart` y `serve` fallan con `daemon_error` si no pueden retirar el `daemon.ready` previo o resolver su ruta absoluta (antes lo ignoraban o usaban la ruta relativa); y la CLI exige `precomputed` en la respuesta de clonado del daemon, y ante una respuesta de error del daemon que no es JSON incluye el inicio del cuerpo en el mensaje (antes lo descartaba). `ProgramDirRemover::exe_lives_inside` de `avi-lifecycle` devuelve `anyhow::Result<bool>`: si no puede resolverse la ruta del ejecutable o del directorio de programa, `self uninstall` conserva el directorio y sale con `program_dir_kept` y la causa (antes lo daba por «fuera» y lo borraba directamente); y el aborto de un arranque del daemon avisa por stderr si no puede retirar el `daemon.ready`.
- El almacén de locuciones se alinea con el contrato: el WAV es el registro y el sidecar `.json` son metadatos opcionales. `speech list` enumera los WAV (antes los `.json`): una locución sin sidecar aparece sin metadatos (`text`, `created_at` y `duration_secs` a `null` en `--json`; `(sin metadatos)` en texto), `speech play` y la comprobación de colisión de `speech synthesize` se deciden por el WAV, y `speech remove` borra el WAV y el sidecar sin interpretar este último. Un sidecar ilegible o corrupto hace fallar `speech list`, `speech play` y `speech synthesize` con `io_error` (exit 1), con un mensaje que nombra el fichero y remite a `speech remove` (antes la locución se omitía del listado sin aviso). Cambian firmas públicas de `avi-store`: `SpeechStore::find` devuelve `Result<Option<SpeechEntry>>`, `SpeechEntry` gana `voice` y `label` y su `metadata` pasa a `Option<SpeechMetadata>`, y se añade el error `SidecarError`. `ModelStore::ensure_downloaded` propaga los errores de E/S al validar o limpiar el snapshot (antes los trataba como «inválido»), y `ParakeetEngine::new` falla si `vocab.txt` deja índices sin definir (antes los rellenaba con cadenas vacías).
- `devices` deja de inventar datos: si el host de audio no puede enumerar los dispositivos sale con `audio_enumeration_failed` (exit 1; antes devolvía una lista vacía y la razón era inalcanzable), y un nombre o una latencia que el backend no expone salen como `null` en `--json` y como `desconocido` en texto (antes `"Dispositivo N"`, 512 muestras y 10 ms inventados). `AVI_PUSH_TO_TALK_MAX_SECS` definida pero inválida sale como `usage_error` (exit 2) que nombra la variable, en vez de usar 300 s en silencio. Un fallo de lectura de stdin o del stream de audio termina la grabación o la reproducción con error (antes un error de stdin equivalía a Enter y un fallo del stream colgaba la espera). El remuestreo FFT a 24 kHz de `voice clone` ya no degrada a interpolación lineal: su fallo es `invalid_audio`. Los WAV de 32 bits enteros ya no se decodifican con el signo invertido, y `play_wav` rechaza una frecuencia de muestreo 0 en lugar de entrar en pánico. Cambian firmas públicas de `avi-audio`: `push_to_talk_max_secs` devuelve `Result<u64>`, `AudioDevice::name` y `AudioDevice::latency_ms` son `Option`, y `list_output_devices` propaga el error del host.
- Cambian firmas públicas de `avi-core`: `json_emitter::with_schema_version` recibe un `Map<String, Value>` (antes un `Value` cuyo contenido no objeto se sustituía en silencio por un objeto vacío) y se añade `json_emitter::envelope_object`, que aborta si el envelope no es un objeto; `emit_raw_json` deja de ignorar los fallos de escritura de stdout y aborta con un mensaje explícito. El crate deja de depender de `serde`.
- Las rutas del producto dejan de caer al directorio de trabajo: si no se puede resolver el directorio del usuario, `%LOCALAPPDATA%` o la caché (sin `HOME`/`USERPROFILE`/`LOCALAPPDATA`/`XDG_CACHE_HOME` ni su variable de reubicación `AVI_DATA_DIR`, `AVI_CACHE_DIR`, `AVI_INSTALL_DIR` o `AVI_BIN_DIR`), el comando falla nombrando la variable que lo remedia: `io_error` en la CLI, `startup_failed` al arrancar el daemon y el `reason` propio de cada comando de ciclo de vida (`self_install_failed`, `self_update_failed`, `self_uninstall_failed`, `doctor_failed`). Antes usaba `.` (el estado caía en el directorio de trabajo). Cambian firmas públicas: en `avi-shared`, `paths::data_dir`, `logs_dir`, `install_dir`, `bin_dir`, `models_cache_dir` y `xet_cache_dir` devuelven `io::Result<PathBuf>` y `logs::rename_log_to_pid` devuelve `io::Result<PathBuf>` (un nombre de log fuera de patrón o un renombrado fallido son error, ya no se devuelve la ruta original); en `avi-store`, `VoiceStore::new`, `SpeechStore::new` y `ModelStore::new` devuelven `Result` y desaparecen sus `Default`, y se retiran las reexportaciones de `avi_shared::paths` y `avi_shared::logs` (`create_log`, `logs_dir`, `data_dir`, `MODEL_REVISIONS` y el resto: se importan de `avi_shared`); en `avi-lifecycle`, `setup::CLONING_MODEL` ya no se reexporta, `setup::prune_obsolete`, `channel::registered_install_dir`, `cleanup::Roots::from_receipt` y `doctor::Env::from_receipt` devuelven `Result` (`Roots` falla además sin `HOME` ni `USERPROFILE`, en vez de usar una ruta vacía), `doctor::Env` gana `bin_dir`, y se eliminan `receipt::effective_roots` y `daemon_stop::pid_path_default`, que no tenían llamadores; en `avi-daemon`, `DaemonState` gana `model_store`. `TempWav` ignora al soltarse solo que el fichero ya no exista y avisa por stderr de cualquier otro fallo de borrado.
- El limpiador de borrado diferido de Windows deja de suponer: `schedule_clean_removal` falla si no puede abrir un proceso que sigue vivo (antes lo daba por muerto y no lo esperaba), si no puede marcar su handle como heredable, y el aviso de que el Job Object impide separar el limpiador sale por stderr y queda en su registro (antes el reintento era silencioso). El limpiador termina con código 2 y deja el motivo en el registro (o en stderr si no hay ruta de registro) ante argumentos internos inválidos, en vez de borrar una ruta vacía, y añade su informe al registro en lugar de sobrescribirlo. Cambian firmas públicas de `avi-process`: `allowed_handle_list` deja de ser pública. Se retira el intento de borrar la copia limpiadora desde sí misma, que no podía funcionar en Windows: la recoge el barrido de temporales por su prefijo.
- El artefacto de macOS exige **macOS 26 (Tahoe)** o posterior, en cualquier Mac con Apple Silicon (antes se declaraba macOS 13, sin aplicarse: el binario y el motor tomaban el mínimo por defecto de cada herramienta y la librería de ONNX Runtime ya exigía macOS 14). El Cask de Homebrew pasa a `depends_on macos: ">= :tahoe"`. Quien siga en macOS 15 o anterior no puede instalar esta versión.
- El directorio de trabajo deja de aportar el motor TTS y sus modelos sin opt-in explícito: sin `AVI_ALLOW_CWD_VENDOR=1`, la capa `<cwd>/vendor/qwen3-tts/...` no participa en la resolución y, si habría resuelto, avisa por stderr qué ruta ignoró y cómo habilitarla (antes resolvía en silencio, de modo que un `vendor/` ajeno en el CWD suplantaba al motor). Para desarrollar desde la raíz del repo define `AVI_ALLOW_CWD_VENDOR=1` (docs/BUILD.md); el producto instalado y CI no la necesitan.
- El binario Linux exige **glibc ≥ 2.28** (antes 2.35): se compila contra la glibc de AlmaLinux 8, así que ahora corre también en RHEL, Rocky y Alma 8 y 9, SLES 15 SP4+, Debian 10+ y Ubuntu 20.04+. Una distribución con glibc anterior a 2.28 no puede ejecutarlo.
- En Linux y macOS cambia el formato de la identidad de proceso que registran `daemon.pid` y `daemon.ready`: en Linux es el `starttime` de `/proc/<pid>/stat` y en macOS la hora de creación con microsegundos de `proc_pidinfo` (antes el `lstart` de `/bin/ps`). Un `daemon.pid` o `daemon.ready` escrito por una versión anterior se lee como de un proceso ajeno: no se mata ni bloquea la parada; si su daemon sigue vivo, hay que pararlo a mano antes de actualizar.
- `--daemon` y `--no-daemon` dejan de ser flags globales y pasan a ser flags propios de los seis subcomandos con dos vías (`translate`, `speech synthesize`, `speech say`, `speech transcribe`, `speech dub` y `voice clone`), mutuamente excluyentes. Se escriben tras el subcomando (`speech say --daemon --text …`): la forma con el flag antes del subcomando (`ai-voice-interconnector --daemon speech say …`) deja de parsear. En cualquier otro comando (`version`, `devices`, `doctor`, `setup`, `cleanup`, `self`, `daemon`, `speech list|play|remove`, `voice list|remove`) los dos flags fallan como argumento desconocido: exit 2 y, con `--json`, envelope `usage_error`. Desaparece el `reason` `daemon_not_supported`: `--daemon` en `voice list`, `voice remove`, `speech list`, `speech play` y `speech remove` sale ahora con `usage_error` (exit 2), y en el resto de comandos, que lo ignoraban en silencio, deja de aceptarse.
- `speech transcribe` y `speech dub` exigen en el parser exactamente uno de `--audio` o `--mic`, y `--duration` solo se acepta junto a `--mic`. `speech transcribe --audio x.wav --duration 5` ya no ignora `--duration`: sale con exit 2 y, con `--json`, `usage_error`, igual que pasar `--audio` y `--mic` a la vez o ninguno de los dos; los mensajes manuales «Debe especificarse --audio o --mic.» y «--duration solo es válido con --mic.» desaparecen en favor del error de uso del parser.
- Se retira `voice clone --timbre-reference` (`-t`): Qwen3-TTS clona con un único audio de referencia, `--speech-reference`, y el flag solo comprobaba que el fichero existiera sin influir en la voz. Pasarlo falla como argumento desconocido: exit 2 y, con `--json`, envelope `usage_error`. Con él desaparece el `reason` `audio_not_found` por un audio de timbre inexistente.
- `voice clone --json` emite exactamente `name`, `speech` y `precomputed` (más `schema_version`) en las dos vías: la vía por daemon deja de emitir `timbre: null`, clave que la vía local ya no emitía.
- El stream NDJSON de `/synthesize` abre con el evento `started` (antes `start`), el mismo nombre que ya usaban `/voices/clone` y `/dub`: los tres endpoints comparten un único vocabulario para «petición aceptada, empieza el trabajo». Conserva sus campos `voice` y `text_length` y sigue saliendo antes de esperar el bloqueo de síntesis. Quien compare el evento inicial contra `start` debe pasar a `started`; no se acepta el nombre anterior. El protocolo del daemon sube a `schema_version` `"5"` por este renombrado incompatible de discriminante observable; el número se emite en cuerpo y cabecera `x-schema-version`.
- `voice remove` borra también las locuciones de la voz (`speech/<voz>/`), con el mismo criterio de propiedad que `cleanup --voices`: las locuciones se van con su voz y ya no queda ninguna de una voz inexistente. Como borra datos que no se nombraron, si la voz tiene locuciones el comando es destructivo y aplica la confirmación de `cleanup`: muestra la voz y sus locuciones y, con terminal, pregunta `[s/N]`; sin terminal exige la nueva bandera `--yes`/`-y` y, sin ella, sale con `confirmation_required` (exit 2) sin borrar nada; cancelar sale con exit 0. Una voz sin locuciones se borra sin preguntar, como antes. El envelope `--json` de `voice remove` gana la clave `removed_speech` (etiquetas borradas, `[]` si no había) y puede informar `status` `cancelled`. Quien invoque `voice remove` desde un script sobre voces con locuciones debe pasar `--yes`. Cambian las firmas públicas de `avi-store`: se añaden `remove_voice` (borra la voz y su namespace de habla, este primero) y `SpeechStore::labels_of`; `VoiceStore::remove` deja de ser pública, así que fuera del crate una voz solo se borra con `remove_voice`.
- `speech play` y `speech remove` validan la voz como `speech list --voice`, antes de buscar la etiqueta: un identificador ilegal sale con exit 2 (`invalid_identifier`) y una voz inexistente con exit 3 (`voice_not_found`). Antes una voz mal escrita salía como `speech_not_found`, que ahora solo significa etiqueta inexistente de una voz que existe.

### Cambiado

- El diagnóstico `binary_incompatible` de `install.sh` depende del SO: en Linux nombra la glibc (se requiere 2.28), musl y el userland de 32 bits; en macOS nombra la versión mínima (macOS 26) en lugar de la glibc.
- `cargo xtask package` audita, antes de comprimir, que ningún ejecutable ni librería del bundle importe nada fuera del sistema base del target declarado en `packaging/bundle-manifest.json` (claves nuevas `system_libs`, `symbol_ceilings` y `min_os`), ni exija símbolos por encima de `GLIBC_2.28` y `GLIBCXX_3.4.21` en Linux ni un `minos` mayor que 26.0 en macOS, y falla nombrando fichero y dependencia. `cargo xtask deps --check --dir <ruta>` aplica la misma auditoría a un árbol ya montado. Sustituye a las comprobaciones `ldd` y `minos` de la CI.
- `doctor` gana la comprobación `onnx_runtime` en los binarios con STT: carga la librería de ONNX Runtime del directorio real del programa (o la de `ORT_DYLIB_PATH`) y, si no carga, falla con la ruta buscada.
- Los artefactos Linux se compilan en la imagen `manylinux_2_28` y pasan, antes de publicarse, una sala limpia en `almalinux:8` y `debian:stable-slim` (`--version`, `voice list`, `self install`, ejecución por el symlink y `onnx_runtime`).
- En Linux, el motor TTS enlaza OpenBLAS y su runtime Fortran (`libgfortran` y, en x86_64, `libquadmath`) de forma estática: ya no hace falta instalar `libopenblas0` para sintetizar. Compilar el motor desde el código fuente exige ahora las variantes estáticas (`libopenblas-dev` y `libgfortran-<versión de gcc>-dev` en Debian/Ubuntu), y `cargo xtask doctor` las comprueba en lugar de la OpenBLAS dinámica.
- La descarga de ONNX Runtime de `cargo xtask package`, `cargo xtask bootstrap` y la gate de pruebas con recursos de `cargo xtask release` verifica el SHA-256 del asset oficial contra el fijado en `packaging/pins.json` (clave nueva `ort_sha256`, uno por target) y falla si no coincide o si el target no tiene hash. El pipeline de Windows deja de descargar ONNX Runtime por su cuenta: lo hace el mismo `cargo xtask package`.
- La reproducción y la captura de audio aceptan cualquier formato de muestra que elija el dispositivo, incluidos los de 24 y 32 bits y `f64` (antes solo `f32`, `i16` y `u16`); solo fallan con los formatos que `cpal` no sabe convertir. En `devices`, el nombre en Windows es ahora el nombre descriptivo del sistema (`FriendlyName`) y en Linux la enumeración sigue el criterio de `aplay -L`, por lo que puede listar más dispositivos que antes.
- Los simulacros de `cleanup --dry-run` y `self uninstall --dry-run` se leen como planes: los dos emiten `planned` con el recibo de lo que habría que borrar, y el mismo recibo sale del mismo cálculo que usa la ejecución real, así que ya no pueden divergir. `self uninstall --dry-run` también informa del `path_reverted` previsto en vez de `false` fijo.
- `daemon stop` compone su envelope con el veredicto del motor (`StopOutcome`) en vez de re-sondear por su cuenta, e informa `daemon_fully_stopped`: la parada completa del daemon y de su motor residente, no solo la del daemon. Si no concluye, el envelope es el veredicto de fallo (`still_running` con `resident_alive`, `pid` y `remaining`).
- `speech say` y `speech dub` sintetizan a un WAV temporal con dueño, que se borra al terminar la reproducción y también si la reproducción falla. Antes el temporal sobrevivía en la vía directa, en el doblaje por daemon y en el doblaje del daemon cuando fallaba la lectura del audio sintetizado, y el envelope informaba de una ruta que a veces ya no existía. Los dos comandos son humo de punta a punta, sin puerta de calidad sobre lo que sonó; la paridad de inteligibilidad la cubre `speech synthesize`.
- `self update` programa con el limpiador propio los restos del aparcado que el reemplazo no pudo borrar por estar en uso (antes se descartaban en silencio): abre el HANDLE del proceso que los retiene al programar, aguarda su muerte por el sistema y reintenta con retroceso, con el resultado en `data/logs/cleaner_<pid>_<ms>.log`; lo que siga bloqueado lo recoge la recuperación de la siguiente operación (y `doctor --repair`).
- El borrado diferido de Windows ya no genera un auxiliar PowerShell (`.ps1` con marca `.ready`): lo hace una copia del propio ejecutable en `%TEMP%` (`avi-cleaner-<pid>-<ms>.exe`), relanzada desacoplada y oculta, con el mismo mecanismo para el staging, el aparcado y `self uninstall` (también lo usa `cargo xtask clean` para `target/`).
- `doctor` gana el flag `--repair`: toma el bloqueo, ejecuta el barrido existente (solo lo que el barrido recoge: aparcados, stagings y temporales) y reevalúa el informe; sin el flag sigue sin modificar nada.
- La parada, el reclamo de `daemon start` y Ctrl+C reconocen un PID reasignado a otro programa tras un apagado abrupto: lo tratan como proceso ajeno, no lo matan y no bloquean `daemon stop` (antes salía con exit 5, y `self install`, `self uninstall`, `self update` y `cleanup` con exit 16, de forma permanente). El mensaje de lo que queda vivo ya solo nombra procesos que lo están.
- `daemon stop` y el reclamo del arranque ya no matan por imagen todo `qwen_tts` de la máquina cuando no hay `resident_pid` registrado: el residente se reclama solo por su PID registrado e identidad, y muere por su cuenta cuando muere su daemon. Un residente vivo sin registrar ya no se barre; no lo ve el veredicto de la parada, que solo cuenta al que registra `daemon.pid`.
- `daemon stop` y el reclamo de `daemon start` encuentran al daemon por `daemon.ready` cuando falta `daemon.pid` (con el pidfile borrado a mano y el daemon vivo, `stop` lo detiene y ya no responde «El daemon no estaba en ejecución»), y el reclamo en Unix deja de matar un PID vivo sin identidad registrada: solo se mata un proceso cuya identidad observada coincide con la registrada.
- El residente queda registrado en `daemon.pid` desde que nace, con su identidad y su puerto, antes de su comprobación de salud (antes se anotaba tras ella, hasta unos 30 s después, y desde cualquier proceso). Si no se puede observar su identidad o registrarlo, se mata lo lanzado y el arranque falla. El motor ya no escribe ficheros: lo registra el daemon, y la vía directa (`--no-daemon`) nunca toca `daemon.pid`, de modo que ya no pisa el registro de un daemon vivo. El cierre del motor mata al residente solo si su identidad observada coincide con la registrada (antes mataba un PID desnudo) y espera su muerte, y el daemon lo cierra al terminar de servir por cualquier salida, también antes de un reinicio en proceso de la supervisión.
- `RUST_LOG` manda sobre el nivel de traza por defecto, tanto en la CLI como en `daemon serve` (sintaxis de `tracing`, tolerante a directivas inválidas); sin ella, la CLI emite `warn` y `daemon serve` emite `info` de los crates propios y `warn` de las dependencias. stderr no lleva color ANSI cuando no es una terminal.
- Cada `daemon start`/`restart` escribe el stdout y el stderr del daemon en `data/logs/daemon_<pid>_<ms>.log` (el nombre lleva el PID del daemon hijo, no el del lanzador), y los fallos de arranque terminan con `Log del daemon: <ruta>` sin cambiar `reason` ni exit code. El motor Qwen3-TTS escribe en `data/logs/qwen3-tts_<pid>_<ms>.log`.
- Se conservan los 10 logs más recientes de cada familia (`daemon_*`, `qwen3-tts_*` y `cleaner_*`); la poda ocurre al crear un log nuevo y no toca otros ficheros, con la reserva de viveza de «Cambios incompatibles».
- `ORT_DYLIB_PATH` admite, además de la ruta de la librería de ONNX Runtime, el directorio que la contiene, al que se añade el nombre de la librería del sistema. El repositorio la fija en `.cargo/config.toml` al directorio `ort-bundle/`, de modo que las pruebas con recursos y `cargo run` con STT funcionan sin exportarla; una `ORT_DYLIB_PATH` exportada explícitamente sigue prevaleciendo, y el binario distribuido no lleva ese valor.
- En Linux, el binario pide `libgomp` y `libstdc++` como librerías estáticas en origen, detrás de cada crate que las necesita (crate `cc` y copias vendorizadas de `ct2rs` y `onednn-src`; esta última lo decide según el contrato `avi-link-runtimes.txt` que escribe su script de CMake al final de la configuración), de modo que el enlazador ya no puede resolverlas con las dinámicas; sin `libgomp.a` o `libstdc++.a` el enlace falla. La política está en un solo sitio, `CXXSTDLIB_<target>` y `GOMPLIB_<target>` de `.cargo/config.toml`, y la ausencia de la variable que un crate necesita hace fallar su compilación nombrándola. `cargo xtask doctor` comprueba ambas en la fila del compilador C/C++ del workspace y propone los paquetes que las aportan (`libgcc-<versión>-dev` y `libstdc++-<versión>-dev` en Debian/Ubuntu, `libstdc++-static` en Fedora).
- `cargo xtask alsa-symbols [--check] --binary <ruta>` genera o verifica la lista de funciones de ALSA que comprueba el arranque del audio, desde la tabla de símbolos de un binario Linux enlazado: cada envoltura de `alsa-sys` es un estático `avi_alsa_fn_<función>` que el enlazador conserva solo si el binario la alcanza, y se exige igualdad exacta. La comprobación corre en `test-linux` (binario de pruebas) y en la auditoría de `cargo xtask package` (binario que se publica), allí donde `alsa-sys` está en el grafo del target.
- `cargo xtask doctor` deja de exigir en Linux `pkg-config` y las cabeceras de ALSA (`libasound2-dev`), y en todos los sistemas `libclang`, que compilar ya no necesita (`Cargo.lock` no contiene `bindgen` ni `clang-sys`): las filas `alsa` y `libclang` desaparecen de la tabla y de `--json`.
- El CI deja de instalar `libclang-dev`, `clang-devel` y `pkg-config`, y `test-linux` y `coverage` dejan de instalar también `cmake`: ningún job los consume, y sus sondeos opcionales podrían enlazar librerías del sistema en lugar de compilar desde fuente.
- El CI toma los parches vendorizados de la clave de caché de `target/` del glob `vendor/*/Cargo.toml` en lugar de analizar `[patch.crates-io]`, y una prueba de `xtask` exige que ese conjunto coincida con los paquetes de ruta que resuelve `cargo metadata --all-features`. La normalización de `Cargo.lock` para las claves de caché se genera en un único paso que falla si no encuentra la versión del propio crate, en lugar de dejar una clave que cambia con cada release.
- El bloqueo de ciclo de vida gana dos modos y una compuerta de traspaso (`.ai-voice-interconnector.gate`, hermana del fichero de bloqueo): las operaciones lo toman exclusivo y los comandos de uso lo toman compartido, siempre sin espera y con `lifecycle_locked` (17) ante cualquier contención. Todas las operaciones, `cleanup` y `doctor --repair` incluidas, resuelven ahora la misma ruta, la del directorio de programa registrado (antes `cleanup` y `doctor` usaban la convención de rutas y `self uninstall` y `self update` el recibo, así que podían tomar ficheros distintos). `self update` ya no deja ventana en el traspaso: suelta solo el bloqueo principal y retiene la compuerta hasta que vuelve el `self install` hijo, que toma solo el principal; `self install` retiene el bloqueo hasta terminar su provisión de modelos; `self uninstall` borra el bloqueo y la compuerta como último paso con efectos. En Unix se verifica tras bloquear que el inodo bloqueado sigue siendo el de la ruta.

### Corregido

- En Windows, el binario ya no exige el *Visual C++ Redistributable*: importa `vcomp140.dll` (el runtime OpenMP que usa la traducción) y la ONNX Runtime oficial importa `msvcp140_1.dll`, que el archivo no traía y que no forman parte de Windows, así que en un sistema sin el Redistributable no arrancaba o no cargaba ONNX Runtime. El archivo las incluye ahora junto a las otras tres DLL del runtime de VC++.
- En Linux, la app ya no exige instalar `libasound2`, `libgomp1` ni `libstdc++6`: ALSA se carga en tiempo de ejecución (sin ella solo fallan las órdenes de audio, con un error que nombra la librería) y OpenMP y la librería de C++ van dentro del binario. El daemon ya no necesita `/bin/ps` (`procps`) en Linux ni en macOS: lee la identidad de proceso del núcleo.
- En macOS, la app invocada por su symlink de `~/.local/bin` encuentra el motor TTS y ONNX Runtime: se buscan en el directorio real del programa y no junto a la ruta del symlink. ONNX Runtime se carga por ruta (la del directorio real del programa o la de `ORT_DYLIB_PATH`), sin recurrir a la búsqueda de librerías del sistema, que en Windows podía cargar en silencio la `onnxruntime.dll` de System32, de otra versión; su falta es un error que nombra la ruta buscada, en lugar de un pánico.
- `self update --json` cancelado por el usuario emite ahora un envelope con `status: "cancelled"`, `reason` nulo, `current`, `latest` y `channel`, con salida 0, como `self install`, `self uninstall` y `cleanup`; antes imprimía el texto «Cancelado.» sin envelope, que un consumidor de JSON no podía interpretar. Sin `--json` el mensaje no cambia.
- En Linux, con una ALSA a la que le falta alguna de las funciones que usa la app, `devices` y las órdenes que reproducen o capturan audio fallan con un error que nombra la librería y la función ausente, en lugar de abortar en mitad de la orden: la disponibilidad de ALSA comprueba de antemano todas esas funciones.
- En Linux, el motor TTS se compila con `_GNU_SOURCE`: sin ella `strcasestr` quedaba sin declarar y el compilador asumía que devolvía `int`, de modo que en x86_64 el puntero que devuelve se truncaba a 32 bits en el servidor del motor.
- En macOS, el motor TTS se compila para la CPU de los M1 (`-mcpu=apple-m1`) en lugar de para la del equipo de build (`-march=native` en un M4 Pro), que podía emitir instrucciones que los Mac M1 y M2 no tienen y terminar con `SIGILL`.
- En macOS, `devices` ya no se bloquea ni abre la entrada de audio (micrófono) para enumerar dispositivos de salida: la actualización de `cpal` a 0.18.2 retira esa apertura innecesaria, que sin sesión de usuario dejaba la llamada esperando para siempre a `coreaudiod`.
- El remuestreo a 24 kHz de la referencia de `voice clone` añadía silencio al final (hasta un bloque de 1024 muestras de entrada) y dejaba el audio desplazado por el retardo del filtro; además, con una duración múltiplo exacta del bloque fallaba sin aviso y se ignoraba el remanente. Ahora la salida mide exactamente `round(muestras * 24000 / frecuencia)`, compensa el retardo y propaga cualquier fallo del remuestreador como `invalid_audio`.
- La gate de pruebas con recursos de `cargo xtask release` validaba el STT con la `onnxruntime.dll` que encontrara la búsqueda del sistema (en Windows, la de System32 antes que la del `PATH`, de otra versión) en lugar de con la versión fijada que se distribuye. Ahora asegura `ort-bundle/` en la versión fijada y lo impone con `ORT_DYLIB_PATH`.
- Los presets (`ryan`, `vivian`) se sintetizaban en inglés: el motor recibía el código del idioma en lugar de su nombre completo. Ahora el token del producto (`es`, `en`) se traduce al nombre del motor (`Spanish`, `English`) en la síntesis, y un token desconocido es un error.
- El idioma de destino (`--target-language`) no llegaba al motor: la CLI y el daemon lo envían ahora en cada síntesis.
- Las voces de fábrica (`default`, `ryan`, `vivian`) quedan garantizadas por el almacén en cada consulta, incluso sobre una raíz de datos recién creada: `speech synthesize --voice default` ya no responde que la voz no existe si antes no se ejecutó otra orden. Los errores de E/S al buscar una voz ya no se ocultan.
- `--warm-voice ryan` (o cualquier preset) ya no aborta el arranque del daemon con `voice_not_found`: la guarda exigía una referencia `.qvoice`, que los presets no tienen.
- En Windows, el motor recibía sus argumentos en la página de códigos ANSI: los argumentos con tildes llegaban corruptos y las rutas no ASCII fallaban. El motor incrusta ahora un manifiesto `activeCodePage` UTF-8.
- La voz `ryan` salía truncada y con duración variable: el residente del motor arrancaba con `--int4`, que en el modelo 0.6B cuantiza el code predictor y vuelve no determinista la salida. El residente arranca sin ese flag.
- `doctor` indica `doctor --repair` en stderr cuando falla por restos pendientes (antes fallaba con exit 1 sin decir cómo recogerlos).
- `voice clone` ya no vuelca la salida del motor en la terminal, ni por la vía directa ni por el daemon; el error `voice_clone_failed` termina con `Log del motor: <ruta>`.
- Los errores del daemon en segundo plano ya quedan registrados: antes su salida se descartaba y un arranque fallido no dejaba rastro.
- Los logs del motor ya no se acumulan sin límite en `data/logs/`.
- Tras un kill duro del daemon, el motor residente ya no queda huérfano: termina solo en pocos segundos (medido: 2-3 s) al cerrarse la tubería de su entrada estándar. Lo mismo vale para el motor de un clonado, tanto el lanzado por el daemon como el de la CLI. En macOS, si el daemon lanza dos procesos a la vez, uno podría heredar el extremo de escritura de la tubería del otro y retrasar su cierre como mucho lo que dura un clonado (riesgo teórico, sin verificar).
- `daemon stop` borra también `daemon.ready`, pero solo si el daemon quedó detenido y el PID que contiene ese fichero no está vivo; un `daemon.ready` ilegible o con el PID del propio proceso se borra por obsoleto. Antes quedaba en `data/` tras cada parada.
- El almacén de voces ya no deja un directorio de voz vacío si un proceso muere durante un clonado: la referencia de una voz nueva se prepara junto a `voices/` y se renombra de una vez.
- `install.ps1` bajo Windows PowerShell 5.1 con el `PSModulePath` de PowerShell 7 (por ejemplo, al abrir `powershell.exe` desde una sesión `pwsh`) abortaba la verificación del checksum con un error opaco por la ausencia de `Get-FileHash`, y omitía en silencio la restricción de permisos del staging por la ausencia de `Get-Acl` y `Set-Acl`. Ahora verifica al arrancar los cmdlets estándar que usa, importa por ruta desde el directorio de instalación del propio motor el módulo que falte, sin modificar `PSModulePath`, y, si no basta, falla antes de descargar con `unsupported_platform` y un mensaje que nombra los cmdlets ausentes. La suite Pester construye ese entorno a propósito y ya no sanea el `PSModulePath` del hijo.
- `speech transcribe` y `speech dub` en vía directa conservan el motor de transcripción hasta la salida del proceso en vez de crearlo y destruirlo por invocación: destruir sesiones de ONNX Runtime durante la salida abortaba el proceso de forma intermitente tras un resultado correcto. La verificación de inteligibilidad de la suite usa el mismo patrón.
- El daemon, el motor residente, el clonado y el limpiador heredan en Windows solo la lista explícita de handles de su lanzamiento (entrada, registro y, donde aplica, el HANDLE de espera): antes se limpiaban solo los 3 STD y cualquier otro handle heredable retenía el pipe del lanzador de forma intermitente. El testigo intermitente de esa retención se retira y lo sustituyen tres pruebas deterministas del lanzamiento restringido.
- La parada del daemon (y Ctrl+C) ya no puede quedar colgada esperando a `taskkill` en Windows ni a `ps` en Unix, ni usar un ejecutable con ese nombre puesto antes en el `PATH`: ambas herramientas se invocan por su ruta fija (`%SystemRoot%\System32\taskkill.exe` y `/bin/ps`) y con un plazo de 2 s, tras el cual se matan. Una herramienta ausente o vencida cuenta como fallo de la primitiva, que la parada ya informa con `daemon_stop_failed`.
- En Windows, el daemon, el motor Qwen3-TTS y el `self install` de `self update` se lanzan exactamente desde la ruta resuelta, sin recorrer el orden de búsqueda del sistema. Antes, con `NoDefaultCurrentDirectoryInExePath` definida, el motor resuelto en `vendor/` del directorio actual se buscaba en el `PATH` y podía ejecutarse el de otra instalación (de otra versión, que fallaba con `synthesis_failed`). En macOS, `xattr` se invoca por su ruta fija `/usr/bin/xattr`.
- `daemon stop` y `daemon restart` sin pidfile ni `daemon.ready` buscan al daemon en el puerto de `AVI_DAEMON_PORT`, el mismo en el que escucha, como ya hacían `self install`, `self uninstall`, `self update` y `cleanup`. Antes lo buscaban siempre en `127.0.0.1:8765`: con el puerto desviado, `stop` respondía que no había daemon con el daemon vivo y `restart` chocaba con el puerto ocupado.
- Las limpiezas de mejor esfuerzo (temporales del pidfile, del recibo y del diario de transacción, copia del limpiador, staging de voces y de `self update`, logs podados, enlaces temporales en Unix) ya no fallan en silencio: un error distinto de «no existe» se avisa por stderr con `Aviso:` y la ruta afectada, sin cambiar el desenlace de la operación.
- Un pánico durante una transcripción ya no deja inutilizado el STT del daemon: las sesiones de Parakeet recuperan su lock tras el pánico, en lugar de hacer fallar todas las transcripciones posteriores hasta reiniciar el daemon.
- `daemon start` y `daemon restart` ya no fallan con «El daemon no respondió a /health tras 0ns» cuando el daemon publica su dirección al final del plazo de arranque: la confirmación por `/health` dejó de heredar el resto de ese plazo, tiene su propio presupuesto de 5 s y hace siempre al menos una sonda, así que el resultado refleja si el daemon responde.

## [0.28.0] — 2026-10-03

Los instaladores aceptaban entradas ambiguas y sus suites de pruebas dejaban pasar fallos que no detectaban, además de depender de Python para servir los assets: ahora `install.sh` e `install.ps1` validan la versión `X.Y.Z`, `install.sh` exige `curl` y se protege de las descargas cortadas, y las suites sirven con `openssl s_server`, comprueban causas concretas y se pueden ejecutar en local.

### Cambios incompatibles

- `install.sh` exige `curl` y ya no usa `wget` como respaldo: solo `curl` permite limitar también las redirecciones a HTTPS (`--proto '=https'`). Quien solo tenga `wget` recibe `falta el comando requerido: curl`.
- `install.sh` e `install.ps1` aceptan únicamente versiones `X.Y.Z` con tres componentes numéricos; `1`, `1.2` o `1.2.3.4` fallan con `usage_error` antes de descargar nada.

### Cambiado

- Todo el flujo de `install.sh` vive en una función `main` que se invoca en la última línea, así que una descarga cortada con `curl | sh` antes de esa línea no ejecuta nada.
- El repositorio ya no contiene Python: la suite bats de los instaladores sirve los assets con `openssl s_server` en lugar de un servidor propio, así que quien ejecute `tests/bootstrap/install.bats` necesita `openssl` y `curl`; la CI lee el pin de `sccache` con `sed` y compara la salida de `--version` del binario release con el tag en los builds de Linux y macOS. `CONTRIBUTING.md` documenta cómo ejecutar las suites bats y Pester en local, incluido un contenedor Linux para Windows.
- Las aserciones de las suites de los instaladores exigen el código de salida, el mensaje con el valor concreto y la ausencia real de efectos, y se verificaron con mutaciones de los scripts; antes varias pasaban con cualquier fallo.
- Los fixtures de referencia de las pruebas de transcripción y traducción pasan de `*.oraculo.*` a `*.referencia.*`, y las pruebas que los usan cambian de nombre en consecuencia.

## [0.27.1] — 2026-10-02

El build de Windows de CI fallaba al enlazar porque reutilizaba objetos de una caché de `target/` contaminada: ahora ningún job compila antes de restaurar sus cachés, y cada release termina vaciando `target/` para que las copias obsoletas no se acumulen entre versiones.

### Cambiado

- El cierre de cada release vacía `target/` con `cargo clean` una vez verificado el Release publicado. El corte es un commit directo en `main` y no dispara el hook `post-merge`, y la poda fina conserva los artefactos de hashes obsoletos, así que hasta ahora ningún mecanismo limpiaba esas copias. `.gitignore` retira las reglas que ya no apuntan a nada (`node_modules/`, `voices/`, `*.spec` y el PNG suelto, heredados del empaquetado con PyInstaller) y las de `.claude/orchestration/` y `.claude/skills/`, que ya cubre `.claude/*`.

### Corregido

- La CI compilaba `xtask` en las puertas de pines y de features antes de restaurar la caché de `target/`, así que la restauración se extraía sobre un `target/` ya poblado y este quedaba con el estado de dos ejecuciones. En `build-windows-x64`, `cargo xtask package` reutilizó objetos de esa mezcla y el enlazado falló de forma determinista con `LNK1120`. Los 11 jobs que usan cargo cumplen ahora dos invariantes: ninguna compilación precede a la restauración de cachés (las puertas son la primera compilación del workspace, tras activar `sccache`) y las variables que cambian los artefactos (`CARGO_INCREMENTAL=0` en todos, `RUSTFLAGS` en `test-windows`) se declaran una sola vez en el `environment:` del job. La clave de la caché de `target/` pasa a `target-v5`, que descarta la caché contaminada. `validate-licenses` deja de repetir `pins --check`. Dos pruebas de contrato (`test_cargo_jobs_compile_only_after_cache_restore` y `test_cargo_jobs_disable_incremental_at_job_level`) vigilan ambas invariantes sobre todos los jobs.

## [0.27.0] — 2026-10-02

La traducción `es↔en` se instala sin Python: los modelos Marian ya vienen convertidos a CTranslate2 int8 desde repositorios propios de Hugging Face, y la descarga base baja de 4,7 GB a 3,3 GB.

### Cambios incompatibles

- Los modelos de traducción cambian de caché y de nombre: `marian-es-en`/`marian-en-es` pasan a `opus-mt-es-en`/`opus-mt-en-es` y se descargan de `CristianRojaas/opus-mt-es-en-ct2-int8` y `CristianRojaas/opus-mt-en-es-ct2-int8`. Hay que volver a ejecutar `setup`.
- `cleanup` y `self uninstall` ya no reconocen como propios los restos de la versión anterior (~1,5 GB). Para recuperar ese espacio, borra a mano `models--Helsinki-NLP--opus-mt-es-en`, `models--Helsinki-NLP--opus-mt-en-es` y `ct2` dentro de la caché de modelos (o de `$HF_HOME/hub` si la caché es compartida): `%LOCALAPPDATA%\ai-voice-interconnector\cache\models` en Windows, `~/Library/Caches/ai-voice-interconnector/models` en macOS y `$XDG_CACHE_HOME/ai-voice-interconnector/models` (por defecto `~/.cache/ai-voice-interconnector/models`) en Linux. `cleanup --model` no sirve para esto: en la caché por defecto borraría también Parakeet y Qwen.
- `doctor` deja de emitir el chequeo `models_ct2` y el campo `models.ct2_incomplete`; `self install` y `self update` dejan de emitir el reason anidado `ct2_conversion_failed`, y un fallo de provisión solo se informa como `network_error`.
- El mensaje de `model_missing` de traducción nombra el modelo y la ruta (`El modelo de traducción opus-mt-<par> no está provisionado en '<ruta>' — ejecuta setup.`) y ya no enumera los ficheros que faltan.

### Cambiado

- `setup` y `self install` ya no ejecutan Python ni descargan el modelo original (~1,5 GB en varios formatos): bajan los 5 ficheros del modelo convertido (~83 MB por par) y los leen directamente del snapshot, como el resto de los modelos. La descarga base es de 3,3 GB (5,85 GB con `--with-voice-cloning`).
- Desaparece el directorio derivado `ct2/`: el daemon, la CLI y `cargo xtask doctor` validan el snapshot del modelo con la misma regla que Parakeet y Qwen.

### Corregido

- Los logs de las dependencias (`xet_*`, `hf_hub`, `reqwest`, `ort`) dejan de llenar stderr con líneas `INFO` durante las descargas: el subscriber muestra `INFO` solo de los crates propios y `WARN` de lo demás.
- `setup` deja de exigir Python, `ctranslate2`, `transformers` y `torch`, en contradicción con la promesa de no instalar nada más de `docs/GOAL.md`.

## [0.26.0] — 2026-10-01

Recupera el canal de instalación de una línea en Windows, que abortaba con un error de análisis antes de ejecutar nada, y hace que la suite de Pester pruebe ese canal tal como lo usa el usuario. Además, una instalación correcta deja la traducción operativa y `doctor` en verde sin clonado de voz. La CLI y el daemon salían con códigos distintos de los del contrato y la vía daemon rechazaba o cortaba los audios largos: ahora cada `reason` tiene un único código de salida en las dos vías, y la transcripción, el dub y la referencia de clonado tienen topes de duración iguales en las dos vías, que se rechazan con `audio_too_long` antes de cargar modelos o contactar con el daemon.

### Seguridad

- El motor TTS residente escucha solo en loopback (`127.0.0.1`) y deja de aceptar conexiones desde la red local: el nuevo flag `--host` del motor usa loopback por defecto, rechaza direcciones inválidas y el lanzador lo fija explícitamente, también con `--no-daemon`.

### Cambiado

- El texto a sintetizar tiene un tope de 500 caracteres Unicode (`text_too_long`, exit 2) en `speech synthesize`, `speech say` y en el texto traducido de `speech dub`. Se valida en el cliente antes de despachar, con el mismo resultado por la vía directa y por la del daemon; el tope de 5000 que documentaba el contrato nunca estuvo implementado.
- `speech dub` acepta audio de hasta 40 s: un WAV más largo o un `--duration` superior sale con `audio_too_long` (exit 2), y el push-to-talk se corta a 40 s.
- `POST /synthesize` del daemon responde HTTP 400 con `{schema_version, error, reason, message}` ante un texto vacío o demasiado largo, en lugar de un 200 con cuerpo de error.
- El plazo de síntesis pasa a ser proporcional al texto (30 s + 0,30 s por carácter, 180 s para 500 caracteres) y el techo total de una petición del cliente sube de 120 s a 240 s, en lugar de los límites fijos anteriores.
- `warm` de `/health` refleja también el resultado de la última síntesis completada, y el warmup de arranque deja de tener un plazo propio de 40 s: lo acotan el arranque del motor y el presupuesto de síntesis del testigo.
- Una `--warm-voice` inexistente en `daemon start` o `daemon serve` sale al instante con `voice_not_found` (exit 3), antes de enlazar el puerto y de cargar los modelos.
- Si el daemon muere durante el arranque, `daemon start` y `daemon restart` lo detectan al momento y salen con `daemon_error` (exit 1), con el estado de salida del proceso en el mensaje, en lugar de agotar la espera de 10 s.
- `--auto-restart` ya no reintenta los fallos previos a que el daemon esté listo (puerto ocupado, voz inexistente, fallo al cargar el estado): son terminales y salen con su código. Solo se reintentan las caídas de un daemon que llegó a servir.
- Todo tamaño que se muestra al usuario usa escala decimal (`B`, `KB`, `MB`, `GB`, `TB`), y la simulación de `cleanup` y `uninstall` lo anuncia con esa unidad en lugar de en bytes.
- **Cambio incompatible:** `--daemon` en `voice list`, `voice remove`, `speech list`, `speech play` y `speech remove` sale con `daemon_not_supported` (exit 2) y un mensaje que dice que el comando se ejecuta siempre en local, en lugar de `daemon_unreachable` (exit 5).
- **Cambio incompatible:** el daemon deja de emitir `audio_missing` y `audio_decode_error` en `/transcribe`, `/voices/clone` y `/dub`: un audio ausente responde `usage_error` y un base64 inválido, `invalid_audio` (ambos exit 2).
- **Cambio incompatible:** `POST /transcribe` del daemon señala sus errores con el estado HTTP (400 ante una petición inválida, 500 ante un fallo de transcripción) en lugar de un 200 con cuerpo de error.
- **Cambio incompatible:** el protocolo del daemon pasa a `schema_version` `"4"` por los dos cambios anteriores. El sobre `--json` de la CLI sigue en `"4"`.
- **Cambio incompatible:** `speech transcribe` acepta audio de hasta 300 s y la referencia de `voice clone` de hasta 30 s, igual en la vía local y en la del daemon: un exceso sale con `audio_too_long` (exit 2) y un mensaje que nombra la operación. La CLI lo comprueba antes de cargar modelos, de `stt_unsupported` y de contactar con el daemon, y `speech transcribe --mic` rechaza antes de grabar un `--duration` o un `AVI_PUSH_TO_TALK_MAX_SECS` superiores a 300. El daemon repite el tope en `/transcribe` y `/voices/clone` (HTTP 400 `audio_too_long`) y limita el cuerpo de cada petición.
- **Cambio incompatible:** `speech dub` ya no degrada a una composición (`/transcribe` + traducción + `/synthesize`) cuando `/dub` responde 404: todo error de una ruta del daemon se traduce por su `reason` con la tabla única (404 `voice_not_found` sale con exit 3, 404 `model_missing` con exit 4), y un 404 sin `reason` ni `error` sale con `daemon_error` (exit 1) y un mensaje que indica reiniciar el daemon con `avi daemon restart` o usar un build que incluya la función. Ya no existe un exit 5 para esa situación.
- El clonado por el daemon deja de enviar el timbre en la petición, aunque la CLI sigue exigiendo que el archivo de timbre exista. El protocolo del daemon sigue en `schema_version` `"4"`: la forma del cuerpo de las peticiones no cambia, porque el daemon nunca leyó ese campo.
- **Cambio incompatible:** un fallo de `daemon serve` con el servidor ya en marcha sale con `daemon_error` (exit 1), como cualquier otro `daemon_error`.

### Corregido

- `daemon start`, `daemon restart` y `daemon serve` con el puerto del daemon ocupado fallan al instante con `port_in_use` (exit 6) y un mensaje que nombra el puerto y `AVI_DAEMON_PORT`, en lugar de esperar 10 s y salir con `daemon_unreachable` y un error sobre un fichero interno. Con `--auto-restart`, un arranque fallido ya no deja un daemon vivo sin pidfile.
- `speech transcribe` y `speech dub` con un `--audio` inexistente salen con `audio_not_found` (exit 3), un WAV corrupto con `invalid_audio` (exit 2) y un fallo de E/S con `io_error` (exit 1); el exit 10 queda para fallos del pipeline de transcripción o del micrófono.
- La vía daemon sale con el código del contrato para cada `reason`: la traducción vive en una sola tabla (`ExitCode::from_reason`) que usan todos los clientes, las respuestas no 2xx y los eventos `error` del stream. Antes, `model_missing` en el stream de síntesis salía con 1 en lugar de 4 y un fallo de `/transcribe` salía con 1 en lugar de 10, entre otras discrepancias según la vía.
- Un WAV con frecuencia de muestreo 0 ya no provoca un pánico (exit 101) en `voice clone` ni en `speech transcribe`: se rechaza como WAV inválido (`invalid_audio`, exit 2), en la vía local y en la del daemon. `voice clone` lo rechaza antes de contactar con el daemon o de comprobar el modelo.
- `speech dub --audio` de más de 40 s sale con `audio_too_long` antes de contactar con el daemon o de comprobar los modelos, en lugar de después de decodificar el audio.
- El mensaje de `--temperature` fuera de rango ya no repite el prefijo `Error:`.
- Las transcripciones por el daemon de más de unos 49 s ya no se rechazan con HTTP 413: el cuerpo admitido se dimensiona para el tope de 300 s.
- Las referencias de `voice clone` por el daemon de más de unos 1,5 MB ya no se rechazan con HTTP 413: el cuerpo admitido se dimensiona para una referencia de 30 s a 96 kHz, estéreo y 32 bits.
- El dub por composición ya no corta la transcripción a 1500 ms, porque se eliminó esa vía.
- Un 404 de `/dub` con `reason` propio (`voice_not_found`, `model_missing`) se traduce ahora por su código en lugar de degradar a la composición.
- Un 404 sin `reason` ni `error` ya no sale con un «HTTP 404» sin indicar qué hacer: el mensaje explica cómo recuperarse y el exit es 1, no el 5 que prometía el contrato.
- `text_length` del evento `start` de `/synthesize` cuenta caracteres en lugar de bytes.
- `/synthesize` del daemon valida la temperatura antes de comprobar el modelo: una temperatura fuera de rango responde `usage_error` (exit 2) aunque el modelo de síntesis no esté provisionado, en lugar de `model_missing` (exit 4).
- Un WAV truncado se rechaza con `invalid_audio` (exit 2) en `speech transcribe`, `speech dub`, la reproducción de `speech play` (`playback_failed`, exit 1) y `voice clone`, en lugar de procesar solo la parte legible sin aviso. **Cambio incompatible:** `voice clone`, por la vía local y por la del daemon, deja de emitir `voice_clone_failed` ante una referencia inválida o ilegible y pasa a `invalid_audio` (exit 2) o `io_error` (exit 1); `voice_clone_failed` queda para los fallos del propio clonado o del guardado.
- La síntesis de textos largos ya no expira con `synthesis_timeout` antes de tiempo: el plazo se calcula con la longitud del texto realmente sintetizado (el traducido, en `dub`).
- Una petición de síntesis que espera el lock o el calentamiento del motor emite latidos `queued` o `warming` en lugar de quedar muda, por lo que ya no agota el timeout de inactividad del cliente.
- Al vencer el presupuesto o desconectarse el cliente, la síntesis se cancela en el propio motor TTS, que queda caliente y libre para la siguiente petición en lugar de seguir trabajando para nadie o tener que relanzarse en frío. El presupuesto es ahora un plazo total de la petición al motor, no un plazo por lectura.
- La instalación de una línea en Windows (`irm … | iex`) funciona en PowerShell 5.1 y 7: `install.ps1` se publica en ASCII puro y sin BOM, y sus mensajes conservan las tildes cualquiera que sea la decodificación de `irm`.
- `self install` sobre una caché vacía deja convertidos los derivados CT2 de traducción: install y `setup` comparten la provisión, que decide la conversión después de las descargas.
- `doctor` pasa en una instalación sin clonado de voz: `models_provisioned` evalúa la selección guardada y el modelo Base opt-in no seleccionado ya no cuenta como faltante.
- Los tamaños de los modelos que se publican coinciden con la realidad: la descarga es de 4,7 GB para la selección base y de 7,3 GB con `--with-voice-cloning`, y el disco ocupa lo mismo. La confirmación de `setup` y el resumen de `self install` anuncian la misma cifra, en escala decimal (`B`, `KB`, `MB`, `GB`, `TB`), calculada con el tamaño medido de cada repo fijado en lugar de una estimación fija por repo.
- En Windows los archivos de `snapshots/` dejan de duplicar el blob: `hf-hub` (vendorizado y fijado a `=1.0.0`) los publica como enlaces duros, y como enlaces simbólicos en Unix. Si el sistema de archivos no admite enlaces duros (FAT32, exFAT o algunos recursos de red), se copia el blob y el disco se duplica.
- `self install`, `self uninstall`, `self update` y `cleanup` detienen el daemon en el puerto de `AVI_DAEMON_PORT` (el mismo en el que escucha) en lugar de hacerlo siempre en `127.0.0.1:8765`. Sin pidfile, `daemon stop`, `daemon status` y el resto de comandos que contactan con el daemon también lo buscan en ese puerto.
- `cleanup` y `doctor` cuentan una sola vez los archivos con varios enlaces al medir el tamaño de la caché de modelos.
- Si el motor TTS residente muere durante el último intervalo del healthcheck, el error informa de que terminó inesperadamente, con su código de salida y el log, en lugar de decir que no respondió.
- En Linux y macOS, un pidfile con un PID mayor que el máximo de `pid_t` ya no hace que el CLI envíe `kill -9` a otro proceso: `kill` truncaba ese número a un PID o grupo ajeno. Un PID así se trata como muerto.
- La conversión de los modelos de traducción a CTranslate2 ya no muestra en la terminal el `RuntimeWarning` de `runpy` que emitía Python al invocar el conversor.
- La documentación declara que `hf-hub` no reanuda las descargas por `Range`: una descarga interrumpida se repite completa.
- El resumen previo de `self install` refleja el estado real del `PATH`: si la entrada del registro (Windows) o el enlace del comando (Unix) ya están en su sitio, dice «ya está en el PATH; no se modifica» en lugar de anunciar un cambio que no ocurre. Un registro ilegible al planificar sale con `path_conflict` (exit 14), como al aplicar.

### Interno

- `cargo xtask doctor` y `bootstrap --models` ya no tratan el modelo de clonado como deriva, y la constante del modelo opt-in (`CLONING_MODEL`) vive en `avi-shared`.
- La suite Pester ejecuta `irm | iex` real contra el servidor local con los dos motores (`powershell.exe` y `pwsh`), y una guarda rechaza BOM y bytes no ASCII en los `.ps1`.
- Todos los `.ps1` del repositorio pasan a ASCII puro y sin BOM: se retira la política anterior del BOM.
- El job `test-bootstrap-windows` instala PowerShell 7 pineado (parámetro `pwsh_pin`) para que la suite no omita ese motor.
- `MODEL_REVISIONS` pasa de tuplas a `&[ModelPin]` (`name`, `repo`, `revision`, `approx_bytes`) en `avi-shared`, y `MODEL_DOWNLOAD_ESTIMATE` desaparece: el tamaño de cada repo viaja junto a su revisión.
- El formateador de tamaños (`human_bytes`) vive en `avi-shared` y lo comparten el producto y `cargo xtask clean`, que deja de etiquetar como `MB`/`GB` cifras divididas por 1024.
- `cargo xtask clean --prune` poda solo lo regenerable barato de `target/` (`incremental/`, cachés efímeras, targets cruzados ajenos al host y `.pdb` de más de 7 días) y conserva la compilación vigente; el defecto sin flag no cambia. El hook `post-merge` de `.githooks/` (opt-in con `git config core.hooksPath .githooks`) lo ejecuta tras integrar en `main` cuando el merge invalida cachés y `target/` supera 10 GB decimales (10 000 000 000 bytes, medidos con `du -sk`, portable entre Linux, macOS y Git Bash), `cargo xtask doctor` avisa con la fila opcional `target-hygiene`, y `docs/BRANCHING.md` fija la estrategia de ramas (`main` + transitorias con `merge --no-ff`) para mantenedores y agentes.
- La clave de caché `target-v3` de CI incluye la identidad de los dos parches vendorizados.
- El ajuste de consola a UTF-8 deja de vivir solo en el producto: es el helper compartido `avi_shared::force_utf8_console` (`avi-shared`, dependencia del sistema solo en Windows), llamado al arrancar por el producto y por `cargo xtask`, así que `doctor` y demás subcomandos muestran las tildes bien en la PowerShell tal como viene configurada.
- Las pruebas se dividen en dos clases: las de contrato corren siempre con `cargo test --all`, en sandbox y sin recursos (no leen ni escriben la instalación real ni contactan `127.0.0.1:8765`), y las que requieren recursos locales llevan `#[ignore = "requiere …"]` y, con `--include-ignored`, fallan con un `expect` que nombra el archivo que falta y el comando que lo aprovisiona (`ai-voice-interconnector setup`, `setup --with-voice-cloning` o `cargo xtask build-engine`). La prueba-meta `tests/test_classes.rs::no_skip_sites_remain` impide reintroducir avisos `skip:` que dejan una prueba en verde sin ejecutarse. `VoiceStore::at` y `SpeechStore::at` (`avi-store`) y `DaemonState::with_stores` (`avi-daemon`) construyen el estado sobre una ruta temporal, y las validaciones de `/transcribe` y `/translate` son funciones puras probadas sin features. `cargo xtask release` ejecuta `cargo test --workspace --features full -- --include-ignored` tras las validaciones de solo lectura y antes del bump, y aborta sin modificar nada si falla.

### Documentación

- `SECURITY.md` declara el modelo de confianza del motor residente (solo loopback y sin autenticación), y `vendor/qwen3-tts/DIVERGENCIAS.md` registra la procedencia y las divergencias del snapshot respecto al original.
- La especificación del ciclo de vida deja de declarar el lint con `shellcheck` y PSScriptAnalyzer para los bootstrap: ningún job de CI lo ejecutaba, así que el contrato describe ahora lo que realmente se verifica.

## [0.25.0] — 2026-09-28

La E2E del ciclo de vida destapó que `self uninstall` podía dar por borrado un directorio de programa que seguía en disco, que el daemon abría ventanas de consola en Windows y que los builds de distribución no servían `/translate`. Esta versión corrige esos fallos, hace que el desinstalador falle de forma honesta y unifica en un solo crate el manejo de procesos de Windows.

### Añadido

- `self uninstall` emite `reason: "program_dir_kept"` con código de salida 22 cuando el resto de la desinstalación se completó pero el directorio de programa no se pudo borrar ni programar su borrado, en las tres plataformas. Antes ese fallo se reportaba como `uninstalled` con salida 0.

### Corregido

- `self uninstall` en Windows borra de verdad el directorio de programa cuando el ejecutable en uso está dentro: el auxiliar de borrado se lanza con consola oculta y confirma con una marca que su script se ejecuta; si muere sin arrancar, el comando lo reporta en vez de dar el borrado por programado.
- El daemon ya no abre ventanas de consola al arrancar ni al lanzar sus procesos auxiliares, y `force_utf8` deja de crear un proceso hijo por invocación.
- `cargo xtask clean` borra `target/` en Windows: usaba la misma copia defectuosa del borrado diferido.
- El recibo de `self install` y la cabecera de `doctor` declaran la versión del producto que informa `version --json`: el constructor del entorno y el reporte la reciben del binario en vez de estampar la del crate `avi-lifecycle`.
- El modo automático de `translate` con el daemon en marcha entrega la traducción: la feature `native-translation` del paquete raíz propaga ya al daemon, de modo que los builds de distribución registran la ruta `/translate` en vez de responder 404.

### Interno

- Nuevo crate `avi-process` como única definición de las flags de creación de procesos de Windows (los nombres oficiales de `windows-sys`, sin hexadecimales escritos a mano) y del borrado diferido, que comparten el producto y `xtask`. Se retiran la copia de `xtask`, el delegado del daemon y los literales.
- `ProgramDirRemover::schedule` y `PathRemover::schedule` devuelven `Result<()>`: desaparece la ruta del borrado parcial con el ejecutable en uso.
- Se retira `docs/PARITY.md`: casi todo su contenido duplicaba la especificación del ciclo de vida. Lo propio (firma de código, cobertura de arquitecturas y provisión de modelos en el Cask) pasa a la sección «Brechas conocidas» de `docs/specs/sdlc-lifecycle.md`, y `README.md`, `docs/DESIGN.md`, `docs/DISTRIBUTION.md` y `docs/GOAL.md` remiten ahora a ella.
- Se corrigen enlaces del índice de `docs/CLI/CONTRACT.md` y `SECURITY.md`, la lista de crates de `CONTRIBUTING.md` y el árbol de `xtask` de `docs/DESIGN.md`, que habían quedado desfasados.

## [0.24.0] — 2026-09-27

**Cambio incompatible**: el ciclo de vida de la aplicación pasa a ser un binario que se
gestiona a sí mismo. `uninstall` desaparece como comando de nivel superior y, con él, su
`--force`; en su lugar está el grupo `self`, con `self install` (que también repara una
instalación existente) y `self uninstall`, más `cleanup` para la limpieza granular del
estado. El cambio es **pre-1.0 y sin transición**: no hay alias, no hay flags deprecados y
no hay nota de migración. **No hay procedimiento de migración** porque **no hay
instalaciones previas**: el proyecto no está distribuido, así que la primera versión
publicada de este ciclo de vida es la primera instalación para todo el mundo.

El mismo corte mueve la caché de modelos a una raíz **exclusiva de la aplicación** y los
datos de usuario a `%LOCALAPPDATA%\ai-voice-interconnector\data` en Windows, con las
variables `AVI_INSTALL_DIR`, `AVI_BIN_DIR`, `AVI_DATA_DIR` y `AVI_CACHE_DIR` como
reubicación. Y sube el envelope `--json` de la CLI a `schema_version` `"4"`: el protocolo del
daemon sigue en `"3"`, porque es un contrato independiente.

### Añadido

- `self install`: instala el bundle del que forma parte el ejecutable y, ejecutado desde
  dentro del directorio de programa, **repara** la instalación sin copiar archivos. Escribe
  un recibo atómico (`install-receipt.json`) con la versión, el target, el canal, los archivos
  colocados, la integración de `PATH` y las raíces efectivas, de modo que actualizar y
  desinstalar operen sobre las mismas rutas aunque la variable de reubicación ya no esté
  definida. Toma un bloqueo exclusivo de SO, completa la recuperación de una operación
  interrumpida antes de componer el plan, para en macOS la cuarentena de todo el directorio
  de programa, y conserva el tipo del valor `Path` de `HKCU\Environment` y sus entradas
  `%VAR%` al integrar el `PATH` en Windows. Un ejecutable **sin bundle alrededor** (por
  ejemplo `target\debug`) responde `bundle_invalid` (15) indicando `cargo xtask install`.
- `self uninstall`: borra el estado, revierte la integración de `PATH` **exactamente según el
  recibo** —el enlace solo si apunta al directorio de programa, los bloques delimitados de
  los perfiles, y la entrada del registro con comparación canónica— y borra el directorio de
  programa aplicando la regla de propiedad R2. Es idempotente (`not_installed` y salida 0 en
  un sistema ya limpio) y, en Windows, programa el borrado del directorio si el ejecutable en
  uso está dentro (`removal_scheduled`).
- `self uninstall` **sin** `--keep-data` borra la **raíz de datos entera**, no el plan de
  `cleanup --all`: al desinstalar desaparece el programa y con él las voces de fábrica, así
  que dejar nada dentro de una raíz de propiedad exclusiva es lo que corresponde. Con
  `--keep-data` sí se aplica el plan de `cleanup --all` filtrado (modelos, voces y habla se
  conservan; dentro quedan configuración, logs y estado del daemon).
- Sección de ciclo de vida de `doctor`: `version`, `target`, `channel`, `install`, `path`,
  `pending` y `models` se suman al veredicto en `checks` y `failed`. La recuperación se
  calcula **en modo informe** —se dice lo que se recogería sin recoger nada— y el reporte se
  emite como **un único objeto en `stdout`, también cuando falla**: el veredicto va dentro
  y no se adjunta un objeto `error` detrás.
- Motor del ciclo de vida en el crate nuevo `avi-lifecycle`, con el planificador único de
  borrado, el protocolo de parada del daemon, el bloqueo, la transacción, la integración de
  `PATH` por SO y las reglas de confirmación de §8.1 en un solo sitio por regla.
- Siete enteros nuevos en la tabla de códigos de salida, **uno por `reason`**: `11`
  `setup_failed`, `12` `externally_managed`, `13` `rolled_back`, `14` `path_conflict`, `15`
  `bundle_invalid`, `16` `daemon_stop_failed` y `17` `lifecycle_locked`
  (`crates/avi-core/src/exit_codes.rs`).
- xtask: subcomando `clean [--dry-run] [--yes]`. Lista con tamaños y borra la capa del proyecto (`target/`, `ort-bundle/`, `build/`, `dist*/`, cobertura, binario, objetos y pesos locales del motor en `vendor/qwen3-tts`) y la de la app (instalación, `data_dir()`, raíz de modelos, derivados CT2 y temporales del producto), delegando en `self uninstall --yes`. No toca cachés globales compartidas (`~/.cargo/registry`, `~/.cargo/git`, `sccache`).
- `self update`: actualiza la instalación registrada a la última estable (o a `--version X.Y.Z`) en once pasos (§8.4): recuperación y bloqueo, recibo y canal, resolución sin API con respaldo, comparación semántica, `--check` sin cambios, resumen y confirmación, descarga HTTPS con SHA-256 y arranque verificado, parada con el binario actual, traspaso al binario nuevo (`self install --yes` con `--no-modify-path` del recibo, `--no-setup` si se pidió y `--force`/`-f` propagado), borrado del staging con diferido en Windows y resultado `anterior → nueva` sin reinicio automático del daemon. `already_up_to_date` es éxito con 0; `not_installed` es error con 3; `homebrew`/`dev` responden `externally_managed` (12). Cuatro enteros nuevos, uno por `reason`: `18` `unsupported_platform`, `19` `binary_incompatible`, `20` `network_error` y `21` `checksum_mismatch` (`crates/avi-core/src/exit_codes.rs`).
- `setup` con selección persistida (`setup-selection.json`, esquema 1, lectura tolerante y escritura atómica bajo la raíz de datos) y poda de revisiones obsoletas: el `setup` del traspaso lee la selección guardada y provisiona el pin nuevo podando lo propio obsoleto con R3 en raíz compartida.
- `cargo xtask package` (`crates/xtask/src/package.rs`): monta el bundle del target del host desde `packaging/bundle-manifest.json` (la misma lista que valida `self install`), con `--out`, `--no-compress` y `--expect-version` (puerta fail-fast tag-versión).
- Bootstrap de primera instalación como assets versionados del release (`packaging/bootstrap/install.sh` POSIX para Linux y macOS, `install.ps1` para Windows): detección de target, resolución de versión (opción/`AVI_VERSION`/estampada/`latest`), verificación exacta contra `SHA256SUMS.txt`, comprobación de arranque con diagnóstico (`unsupported_platform`/`binary_incompatible`, glibc ≥ 2.35 en Linux) y delegación en `self install`. Sin `--check`: con el binario instalado se usa `self update --check`.
- Suites de bootstrap en `tests/bootstrap/` (`install.bats`, `install.tests.ps1`) contra servidor HTTP local.
- `rust-toolchain.toml` lo genera `cargo xtask pins --sync` desde la clave `rust` de
  `packaging/pins.json`, de modo que `rustup` aplica el canal **1.96.0** solo sin instalar
  nada a mano, y `.cargo/config.toml` declara el alias
  `cargo xtask` como forma corta de las tareas de desarrollo en todo el repositorio, la CI y
  la documentación. La versión es la misma que el parámetro `rust_pin` de la CI.
- **Fuente única de los pines.** `packaging/pins.json` (Rust, ONNX Runtime, `sccache`, los
  cuatro pines de MSYS2, `ninja` y `bats`) es el único archivo que los declara, y el crate puro
  `crates/avi-shared` los lee junto con los tipos del manifiesto y las rutas canónicas, sin
  red ni TLS. `avi-store`, `avi-lifecycle` y `xtask` dependen de él, así que las réplicas de
  `ORT_VERSION`, `PINNED_REPOS`, `TEMP_PREFIXES` y de las rutas canónicas desaparecen del
  código. La CI invoca `cargo xtask pins --check` y falla antes de compilar si divergen, y
  cada parámetro pineado del pipeline se llama igual que su clave.
- `cargo xtask doctor`: comprueba la tabla única de requisitos por target leyendo los pines,
  con la sonda exacta de cada gestor del SO (apt, dnf, pacman y zypper en Linux; `brew` y
  `xcode-select` en macOS; winget y el `pacman` de MSYS2 en Windows), informa la deriva del
  entorno (motor desactualizado, ONNX distinto del fijado, modelos sin provisionar) y sale con
  código 1 si hay un obligatorio desfasado. Es de solo lectura: no modifica nada.
- `cargo xtask bootstrap`: pone el entorno al día en seis pasos convergentes (componentes de
  Rust, ONNX Runtime asegurado por el mismo descargador verificado que `package`, motor TTS,
  modelos con `--models` y gestores del sistema con `--system`). Repetirlo sin cambios no
  hace trabajo, y `--system` es la única vía con `sudo` o UAC, por lo que solo corre cuando se
  pide de forma explícita.
- `cargo xtask install`: instala el build local **por el camino del release** —empaqueta
  `package --no-compress --flat` en un staging y delega en
  `<staging>/ai-voice-interconnector self install --channel dev`—, de modo que cada
  instalación de desarrollo ejercita el instalador real y queda con el canal `dev` en el
  recibo en vez de registrada como `unmanaged`. El staging se borra siempre y su código se
  propaga.
- `clean` por capas: `--repo` (capa del repositorio, **la de por defecto**), `--app` (capa de
  la aplicación, delegada en `self uninstall --yes` del binario del repositorio) y `--all`
  (aplicación y después repositorio), con `--dry-run` por capa. `~/.cargo`, la caché de
  `sccache`, los paquetes del sistema y MSYS2 nunca se tocan: se informan, no se borran.

### Cambiado

- **Cambio incompatible, pre-1.0 y sin transición**: `ai-voice-interconnector uninstall`
  deja de existir, y con él su `--force`. No hay alias, ni flag deprecado, ni periodo de
  transición, ni nota de migración. Lo que hace ese papel es `self uninstall`; y `--force`
  sigue existiendo **con otro significado** en `self install` y `self update`, para resolver
  un conflicto en la ruta del enlace del `PATH`.
- **No hay procedimiento de migración.** El proyecto no está distribuido: no hay
  instalaciones del ciclo de vida anterior en máquinas de usuarios, así que no hay nadie a
  quien haya que acompañar. Cualquier instalación creada con los scripts anteriores desde
  `main` se trata como no instalada: `self install` no la reconoce, no la adopta y no la
  actualiza, y sus datos en las rutas antiguas no se borran ni se migran.
- `self install` cuyo `setup` final falla es ahora un **éxito parcial**: `status`
  `installed`, `reason` `setup_failed` y **código de salida 11**, con el programa instalado y
  reintentable con `setup`. Antes salía con `reason` nulo y código 0. El motivo del fallo de
  descarga o de conversión viaja anidado en `models_cause` con su propio `reason`
  (`network_error` o `ct2_conversion_failed`).
- El sobre `--json` de la CLI sube a `schema_version` **`"4"`**: `doctor` retira las claves
  de primer nivel `data_dir`, `hf_cache`, `base_status` e `issues` —su información vive
  ahora dentro de `install`, `path` y `models`, y el veredicto en `checks`/`failed`—, lo que
  es un cambio incompatible y por eso exige versión. **El protocolo del daemon sigue en
  `"3"`**: son contratos independientes y este ciclo no lo toca.
- La caché de modelos pasa a ser **exclusiva de la aplicación** (`%LOCALAPPDATA%\ai-voice-interconnector\cache\models`,
  `~/Library/Caches/ai-voice-interconnector/models`, `$XDG_CACHE_HOME/ai-voice-interconnector/models`),
  con `HF_HUB_CACHE`/`HF_HOME` como opción de quien quiera compartir. En la raíz compartida,
  `cleanup --model` limita el alcance a lo atribuible a la aplicación: nunca borra `xet` ni el
  `.locks` completo, y lo conserva se anuncia en el plan. En Windows, los datos de usuario
  pasan a `%LOCALAPPDATA%\ai-voice-interconnector\data`.
- `cleanup` delega su lista de destinos en un **planificador único** que usan la
  confirmación, el `--dry-run` y la ejecución, con las reglas de propiedad R1–R3. Antes el
  plan de `--dry-run` y la ejecución eran dos listas, y `cleanup --model --dry-run` podía
  anunciar un borrado que no ocurría. `--all` añade configuración, logs y el estado del
  daemon. Sin terminal y sin `--yes`, `cleanup` termina con `confirmation_required` (2) y no
  borra nada, en vez de proceder sin preguntar. `--dry-run` ya no toma el bloqueo.
- `setup` se traslada al motor conservando su semántica (selección por banderas, idempotencia
  por presencia del snapshot, purga de `--force-update` sobre la misma selección, conversión
  CT2 atómica y verificada con el mismo gate que la acepta). La **selección persistida en
   configuración** y la **poda de revisiones obsoletas** llegan con `self update`.
- Los cuatro builds empaquetan con `cargo xtask package --expect-version "${CIRCLE_TAG#v}"`
  más el humo de `self install` en sandbox, en lugar de los cuatro stagings duplicados con
  expresiones de versión propias.
- `publish-release` estampa la versión del tag en ambos bootstrap y publica 7 assets (4 archivos,
  `install.sh`, `install.ps1` y `SHA256SUMS.txt` sobre los 6 ficheros).
- Los jobs `test-installer-*` pasan a ser `test-bootstrap-*`; se retiran los cinco scripts de
  ciclo de vida de la raíz y su suite de pruebas, sustituidos por los dos bootstrap de
  `tests/bootstrap/`.
- `clean` ya no borra las dos capas en una sola operación: la de aplicación se pide de forma
  explícita (`--app` o `--all`) y la de repositorio es la de por defecto (`--repo`).
- La puesta en marcha del entorno de desarrollo pasa de un flujo manual que divergía tras
  cada `git pull` a `cargo xtask bootstrap`, y la comprobación de requisitos de las guías a
  `cargo xtask doctor`: la lista ya no está en prosa, vive en el código. Toda invocación de
  `xtask` en la CI, el código, las guías y las skills usa el alias en lugar de la forma larga.

### Corregido

- `self install` **borraba su propio bundle**: el barrido de huecos de la recuperación se
  llevaba el staging hermano y la instalación se eliminaba a sí misma entre los pasos 1 y 2.
  Cerrado declarando el bundle en uso en la recuperación.
- `canonical_path_key` no normalizaba el prefijo de rutas verbatim que devuelve la API de
  Windows, y hacía que en Unix una ruta absoluta comparara igual que una relativa del mismo
  nombre. El arreglo permanente está en `avi-store`, no en el consumidor.
- El resumen de `self install` **duplicaba la línea del `PATH`** en toda la operación: el
  resumen final lleva una sola línea, y es la del estado, no la del plan.
- `uninstall` borraba también el derivado CT2 (`ct2`) y los locks de descarga; ahora lo hace
  el motor con las reglas de propiedad correctas.
- `cleanup --model` borra los locks y su `removed` informa rutas reales (`models--*`) y solo
  lo efectivamente borrado.
- `setup --force-update` limpia además los locks y `xet`.
- `voice clone` (local y vía daemon) ya no filtra el `.qvoice` temporal: usa el prefijo `avi_`
  que barren `cleanup` y `self uninstall`, y lo borra al terminar.
- El `zap` del Cask incluye el derivado CT2 y los locks.
- tests: las pruebas del ciclo de vida ya no podían purgar la caché real del desarrollador (el
  sandbox no terminaba en `hub`), ni colisionar con los temporales del producto: los sandboxes
  usan prefijos que no empiezan por `avi-`/`avi_`, que es el criterio de los barridos.

### Documentación

- **Fuente única de los pines, sin duplicación no verificada.** La versión de cada
  pin vive en un solo sitio que se compara, no en varios que se espejan a mano: el
  validador único `cargo xtask pins --check` funde el test con la tabla escrita a mano
  y el bloque de Python embebido en la CI, y la CI lo invoca en vez de ejecutar Python.
  Los ocho parámetros pineados del pipeline se llaman igual que sus claves por
  convención de sufijo, `rust-toolchain.toml` lo genera `cargo xtask pins --sync`, los
  dos instaladores de `sccache` leen el fichero en vez de fijar literales y el doctor
  compara la versión instalada contra el pin. Noveno pin: `bats` entra al fichero como
  clave, porque un parámetro con sufijo sin clave haría fallar al validador.
- **Comentario autocontenido, y una puerta que lo vigila.** La política de comentarios pasa a
  ser norma y no costumbre: un comentario explica la regla en lugar de remitir a una sección
  numerada de la especificación o a otro fichero, y se enuncia en la fila por capa de
  `AGENTS.md` y como principio `P12` de la especificación. El enunciado sin puerta es un
  enunciado que se degrada en silencio, así que el ciclo añade `cargo xtask comments --check`,
  que rechaza la cita de sección y el localizador de línea en comentarios y en diagnósticos de
  aserción, recorre las cuatro familias de ficheros de primera parte y se ejecuta en el gancho
  de `pre-commit` junto a la puerta de idioma. Su lista blanca son cuatro líneas de la sección 6
  de la GNU GPL, que es contrato de licencia y no de la especificación, y una de sus pruebas
  falla si una entrada deja de ser necesaria, de modo que la lista no se puede dejar poda.
  Reescritura de **945 líneas en 70 ficheros**: 687 citas de sección, 230 comentarios que
  nombraban otro fichero y 21 localizadores de línea, de los cuales nueve apuntaban ya a
  ficheros borrados. Los recuentos antes y después quedan en el registro del ciclo.
- **Aislamiento del estado de inyección de fallos de las pruebas.** El estado de armado de
  puntos de fallo era por proceso, y cinco binarios de prueba son cinco procesos con copias
  independientes: el cruce real era entre hilos del mismo binario, porque el ejecutor de pruebas
  lanza un hilo por caso. Armar un punto pasa a ser tomar una guardia que se suelta al caer, con
  un cerrojo que aísla por hilo. Lo que se corrige no se ve hasta que una prueba falla sin motivo.
- **Consolidación documental del ciclo**: la especificación `docs/specs/sdlc-lifecycle.md`
  pasa a su forma normativa final. Se retiran el diagnóstico y la planificación de fases que
  describían en presente un estado ya implementado, queda en estado «implementada», y las
  quince secciones se renumeran de forma contigua. La tabla de consolidación, que hasta ahora
  era un subapartado del bloque retirado, asciende a **§13 «Papel de la documentación»** como
  sección normativa de pleno derecho, y declara el papel de los documentos que ninguna otra
  sección nombraba.
- `docs/SELF-HOSTED-INSTALL.md` se retira. Su contenido vigente —publicación autónoma, tap y
  contexto de Homebrew, comportamiento ante antivirus y enlace al runbook de `SECURITY.md`—
  queda absorbido en `docs/DISTRIBUTION.md`, y sus cinco enlaces entrantes se re-apuntan. Las
  afirmaciones que el documento hacía y que la especificación ya había retirado (que el
  artefacto no es un bundle empaquetado, y las rutas de la caché compartida) no se trasladan.
- Nueve documentos de la documentación de primera parte alinean sus citas a la especificación
  con la renumeración, de modo que ninguna cita en prosa queda apuntando a una sección que ya
  no existe, y la entrada de este `CHANGELOG.md` en `[No publicado]` deja de enumerar los
  nombres concretos de los ficheros retirados sin dejar de narrar el hecho.
- La skill de E2E (`test-windows-e2e-as-final-user`) se reescribe sobre el flujo vigente: el
  one-liner del release con el bootstrap de cada plataforma y `self install` como paso
  delegado, `self update`, `cleanup` por categoría y `self uninstall` con su confirmación. Deja
  de instalar con scripts borrados, de pedir un flag que la suite rechaza y de describir rutas
  de datos que D3 y D4 retiraron.
- **Cierre del barrido del mapa legacy.** La ausencia de lo retirado deja de ser una
  afirmación y pasa a ser un resultado comprobable: cero coincidencias de los términos
  retirados en el repositorio versionado, con la única excepción de las secciones ya
  publicadas de este `CHANGELOG.md`, que la norma de no retrocompatibilidad congela. Los 120
  enlaces relativos de los 20 documentos de primera parte que los contienen resuelven, anclas
  incluidas, y el criterio 28 queda demostrado por sus dos partes: cero scripts de ciclo de
  vida en la raíz, y una sola definición de rutas.

## [0.23.1] — 2026-09-25

Los jobs `test-linux` y `test-macos` eran los únicos jobs pesados del pipeline
sin publicar las estadísticas de `sccache`, así que su hit-rate no se podía
vigilar corrida a corrida como en el resto de jobs. Ahora ambos imprimen
`sccache --show-stats` en el paso dedicado `Estadísticas de sccache
(hit-rate)`, entre la suite y el guardado de la caché, igual que `coverage`
y los builds Unix.

### Cambiado

- ci: `test-linux` y `test-macos` publican `sccache --show-stats` en un paso
  dedicado, entre `cargo test --all` y `sccache_save_cache`. Los jobs Windows
  lo conservan inline porque PowerShell no tiene `$BASH_ENV`.

## [0.23.0] — 2026-09-25

La caché `sccache-v1` de CI crecía sin límite efectivo (en Windows pasó de
602 MiB en v0.20.9 a 1,4 GiB en v0.22.0), porque cada cambio de `Cargo.lock` deja
objetos que ya nadie usa y alargan su guardado y restauración. Además,
`sccache` reporta fallos deterministas en cada build que arranca sin `target/`,
y su causa no se podía identificar porque cargo oculta la salida de los build
scripts. Ahora la caché tiene un tamaño acotado que desaloja lo que no se usa, y
la sonda `native-cache-probe` publica el log de errores de `sccache` para
diagnosticar esos fallos sin cortar una release. Por otro lado, los runners de
los smoke tests de instaladores no eran reproducibles (bats sin pin y distinto
por SO, imagen `cimg/base:current` flotante), la puerta de Windows terminaba en
verde sin ejecutar ningún test porque Pester 5.8.0 no llegaba a instalarse, y
los smoke tests de los wrappers de upgrade nunca corrían en CI. Ahora los
runners están pineados, la puerta de Windows ejecuta sus tests y falla ante
cualquier error, y los tests de upgrade forman parte de las puertas.

### Cambiado

- ci: el parámetro de pipeline `sccache_cache_size` (3 GiB) fija
  `SCCACHE_CACHE_SIZE` en todos los jobs que activan `sccache`. Al superarlo,
  `sccache` desaloja por LRU los objetos sin uso; se comprobó con `sccache`
  0.8.2 que un acierto refresca el orden de una entrada restaurada desde el tar
  de la caché, así que no se desalojan objetos vigentes.
- ci: en modo sonda, los 4 `build-*` arrancan `sccache` con `SCCACHE_ERROR_LOG`
  y `SCCACHE_LOG=debug` y publican el log como artefacto `sccache-error-log`.
  Los builds de release no cambian.
- ci: `test-installer-linux` y `test-installer-macos` instalan bats-core 1.14.0
  (parámetro `bats_version`) desde el tag de git y verifican la versión, en
  lugar de `apt-get` y `brew`; `cimg/base` queda pineada por digest en
  `test-installer-linux` y `publish-release`.
- ci: `test-installer-linux` ejecuta también `tests/installer/upgrade-linux.bats`.
- cli: la ayuda (`--help`) y los errores de parseo de la CLI del producto y de
  `xtask` se muestran en español (`Uso:`, `Opciones:`, `Argumentos:`,
  `Comandos:`, anotaciones `[por defecto: …]`/`[valores posibles: …]`
  derivadas de los valores reales). Los errores comunes (`argumento
  inesperado`, `valor inválido`, `subcomando no reconocido`…) salen como
  `Error: …` + `Uso: …` + sugerencia cuando la hay, conservando el exit code 2.

### Eliminado

- **BREAKING** cli: el subcomando automático `help` (`help <subcomando>`)
  queda deshabilitado en la CLI del producto y en `xtask`; se reemplaza por
  `<subcomando> --help`, que muestra la misma ayuda localizada.

### Interno

- cli: identificadores de código renombrados al inglés en `src/main.rs`,
  `tests/cli_golden.rs` y los crates `avi-core`, `avi-audio`, `avi-store`,
  `avi-stt`, `avi-translation`, `avi-tts`, `avi-daemon` y `xtask` (sin cambio
  de comportamiento ni de superficie pública); el target de test
  `benchmark_latencia` pasa a `benchmark_latency`.
- docs: `AGENTS.md` §0 define la responsabilidad de cada idioma por capa
  (identificadores en inglés; comentarios, documentación, mensajes y ayudas
  en español), y la documentación vigente cita los nombres nuevos.

### Corregido

- ci: `test-installer-windows` instala Pester 5.8.0 con `-Repository PSGallery`
  (el módulo también aparecía en un repositorio Nuget y la instalación fallaba)
  y corre con `$ErrorActionPreference = "Stop"`, así que un error de cmdlet ya
  no deja el paso en verde. Ahora ejecuta también
  `tests/installer/upgrade-windows.tests.ps1`.
- test: los smoke tests Pester definen un stub de `ai-voice-interconnector`,
  porque Pester 5 solo mockea comandos existentes y el binario no está
  instalado en el runner.

## [0.22.0] — 2026-09-25

`docs/BUILD.md` no dejaba claro si un cambio en el código fuente llega al
binario publicado cuando las cachés de CI aciertan, y mezclaba el estado vigente
con mediciones de versiones pasadas. La sección de caché ahora explica qué
restaura CircleCI y qué recompila cargo, y documenta solo el estado vigente.

Además, el inventario de `THIRD-PARTY-LICENSES.md`, que viaja en cada
artefacto, se transcribía a mano y la puerta solo comparaba nombres, así que la
atribución publicada tenía versiones, licencias y totales incorrectos sin que
nada lo señalara. Ahora `xtask` genera el inventario desde `Cargo.lock` y el
metadato de cada crate, y la puerta verifica su contenido completo.

Por último, `CONTRIBUTING.md` exigía que `cargo fmt` y `cargo clippy` pasaran
sin diff ni avisos, pero nada lo verificaba y se había acumulado deuda de
formato. Ahora la pre-validación de `xtask release` ejecuta ambas herramientas
y aborta el corte antes de modificar archivos si alguna falla.

### Cambiado

- docs: la sección de caché de `docs/BUILD.md` distingue los dos mecanismos:
  la clave de CircleCI decide qué se restaura y no depende del código fuente;
  el fingerprint de cargo decide qué se recompila, y los crates del workspace
  se recompilan en cada corrida. Una tabla reúne las siete familias de caché
  con su contenido, sus jobs y su clave, y la tabla de escenarios incluye el
  cambio de código fuente, que no invalida ninguna caché. Se quitaron las
  mediciones históricas y se corrigió este drift: MSYS2 y el motor TTS se
  cachean solo en `build-windows-x64`, no también en `test-windows`;
  `toolchain-v1` también conserva `cargo-llvm-cov` en `coverage`, y la tabla
  de jobs vuelve a describir el reporte de cobertura. El comentario de
  cabecera de `.circleci/config.yml` ya no afirma que `target` se invalida con
  el código ni que la clave la genera `xtask cache-key` (la genera `perl`).
- docs: se eliminaron las líneas en blanco sobrantes entre el índice y la
  primera sección de este CHANGELOG.
- docs: `THIRD-PARTY-LICENSES.md`, `docs/RELEASING.md` y `CONTRIBUTING.md`
  indican regenerar el inventario con `cargo run -p xtask -- licenses` cada vez
  que cambia `Cargo.lock`, y que la puerta compara el inventario completo. Se
  retiró la propuesta de `docs/reviews/`, ya implementada.
- docs: `docs/DESIGN.md` describe el hardware real del motor distribuido (CPU
  con BLAS: Accelerate en macOS, OpenBLAS en Linux y Windows), en lugar de
  CUDA/MPS «vía ONNX/CTranslate2», y los 10 idiomas de Qwen3-TTS, en lugar de
  «23+». `AGENTS.md` cuenta 5 archivos con versión que bumpea `xtask release`,
  no 6. La cabecera de `.circleci/config.yml` ya no cita
  `docs/proposals/progress.md`, que no existe, y los comentarios de la CI y
  `docs/BUILD.md` describen la compilación del motor sin narrar el estado
  anterior.

### Corregido

- fix(xtask): `cargo run -p xtask -- release` regenera el inventario de
  `THIRD-PARTY-LICENSES.md` después del bump y lo verifica en la
  post-comprobación. El inventario incluye la versión de
  `ai-voice-interconnector`, así que sin este paso el tag fallaba en el job
  `validate-licenses`.
- fix: la atribución de `THIRD-PARTY-LICENSES.md` coincide con `Cargo.lock` y
  el metadato de cada crate. Se añadieron 49 filas de crates con más de una
  versión resuelta (496 paquetes de 447 crates); se corrigieron 20 licencias
  registradas como `MIT OR Apache-2.0` que el crate declara de otra forma (p.
  ej., `tokenizers` y `prost` son `Apache-2.0`, `foldhash` es `Zlib`) y la
  versión de `ai-voice-interconnector` (0.18.26 → 0.21.0). Los 9 manifiestos
  del workspace declaran `license = "GPL-3.0-or-later"`, incluido `xtask`, que
  figuraba como `MIT OR Apache-2.0`. El conteo y el resumen por familia se
  recalculan desde las filas.

### Añadido

- feat(xtask): `cargo run -p xtask -- licenses` genera el inventario de
  `THIRD-PARTY-LICENSES.md` entre marcadores, con una fila por versión resuelta
  de `Cargo.lock`, la licencia de `cargo metadata --all-features` y el conteo y
  el resumen por familia calculados. Falla ante una expresión de licencia sin
  familia asignada o un paquete sin licencia. `licenses --check` (usado por
  `xtask release` y el job `validate-licenses`) compara la región completa y
  muestra el diff, en lugar de comparar solo los nombres.
- feat(xtask): la pre-validación de `cargo run -p xtask -- release` ejecuta
  `cargo fmt --all --check` y `cargo clippy --all-targets -- -D warnings`
  antes de modificar archivos, muestra la salida de la herramienta y aborta con
  un mensaje que indica cómo corregirlo. El workspace se formateó con
  `cargo fmt --all` para saldar la deuda existente.

## [0.21.0] — 2026-09-23

El pipeline de release corre solo en tags, así que un inventario de licencias
desalineado, una oferta de fuente desactualizada o un índice del CHANGELOG con
enlaces rotos se descubrían con el tag ya publicado; además, ningún enlace del
índice llevaba a su sección. Esta versión hace que `xtask release` ejecute las
mismas comprobaciones que las puertas de CI antes de crear el tag, corrige las
anclas del índice y valida que no vuelvan a romperse. También deja documentado
el proceso de release vigente y la estrategia para generar el inventario de
licencias. El binario distribuido no cambia.

### Cambiado

- build(xtask): `xtask release` ejecuta las mismas comprobaciones que las
  puertas de CI antes de que exista el tag. Antes de modificar archivos
  verifica `THIRD-PARTY-LICENSES.md` contra `Cargo.lock`; después del bump y
  la promoción verifica `SOURCE-OFFER.md` y la validación completa del
  CHANGELOG. La pipeline de release corre solo en tags, así que antes una
  falla aparecía con el tag ya publicado.
- build(xtask): `changelog --check` exige que cada entrada del índice del
  CHANGELOG apunte al ancla que GitHub asigna a su cabecera, y que cada
  cabecera de versión tenga su entrada. Un enlace roto del índice hace fallar
  la puerta en lugar de publicarse en silencio.
- docs: `docs/RELEASING.md` y la skill `release` se reescribieron para
  documentar solo el proceso vigente, sin narración histórica. Cubren las
  pre-validaciones y comprobaciones de `xtask release` (incluido el árbol
  limpio con la curación commiteada), las 9 puertas de `build-all`, los
  contexts de CircleCI por job y la recuperación ante fallas. También se
  corrigió este drift:
  - el Cask se genera sobre el `tar.gz` de macOS;
  - `publish-metadata` crea el Cask en el tap, así que no hace falta
    prepararlo a mano la primera vez (también en `SELF-HOSTED-INSTALL.md`);
  - `cargo xtask` no tiene alias y ahora figura como `cargo run -p xtask --`
    (también en `BUILD.md`, `DISTRIBUTION.md` y `PARITY.md`);
  - `BUILD.md` indica la imagen real del job `publish-metadata`;
  - el comentario del job `validate-licenses` indica que corre solo en tags.
- docs: `docs/reviews/generacion-inventario-licencias-terceros.md` documenta
  por qué el inventario de licencias de terceros se desalinea de `Cargo.lock`
  sin que la puerta lo detecte, y la estrategia para generarlo desde
  `cargo metadata` con `xtask`.
- docs: revisión de estructura, índices y drift de `docs/` y `USAGE.md`.
  Jerarquía de encabezados coherente en CONTRACT, GOAL y BUILD; índices
  regenerados con h2/h3 anidados; citas archivo:línea sustituidas por símbolo
  y archivo; documentación alineada con el código vigente (los diez comandos,
  progreso real del daemon, chequeos de `doctor`, clonado de voz y mensajes de
  error actuales).

### Corregido

- fix(xtask): `xtask release` genera el ancla del índice del CHANGELOG con la
  regla de GitHub. El ancla de `## [0.20.12] — 2026-09-23` es
  `#02012--2026-09-23` (se descartan corchetes, puntos y la raya; se conservan
  los guiones de la fecha y cada espacio pasa a `-`), pero el comando
  generaba `#02012-20260923`, así que ningún enlace del índice llevaba a su
  sección. Se corrigieron también las 48 entradas ya publicadas.

## [0.20.12] — 2026-09-23

Versión de mantenimiento sin cambios en el binario distribuido.

### Cambiado

- chore(vendor): `.gitignore` excluye `vendor/qwen3-tts/compile_commands.json`,
  que se genera localmente con `compiledb` para dar soporte a clangd sobre las
  fuentes C del motor TTS. Contiene rutas absolutas del entorno MSYS2 de cada
  máquina, así que no se versiona ni interviene en el build ni en CI.

## [0.20.11] — 2026-09-23

Cada cambio real de dependencias en `Cargo.lock` cambia la clave exacta de
`target/` en CI y obliga a recompilar en frío la cadena C++ de CTranslate2,
oneDNN y SentencePiece, aunque ninguna dependencia nativa haya cambiado: unos
43 minutos en `build-windows-x64`, 25 en `build-linux-arm64` y 14 en
`build-linux-x64`. La causa es que esos proyectos se compilan con CMake, que no
pasaba por `sccache`. Esta versión los hace pasar por `sccache` en los cuatro
`build-*`, de modo que su caché queda direccionada por contenido e
independiente de la clave de `target/`.

### Cambiado

- perf(ci): `sccache` como launcher C/C++ de CMake en los cuatro `build-*`
  (`CMAKE_C_COMPILER_LAUNCHER`/`CMAKE_CXX_COMPILER_LAUNCHER`). En Windows el
  generador Visual Studio ignora los launchers, así que `build-windows-x64`
  compila los proyectos CMake con Ninja (release oficial fijada, descargada en
  cada corrida), importa el entorno de MSVC con `vcvars64` y fija `CC`/`CXX` a
  la ruta absoluta de `cl.exe`, condición para que el crate `cc` use también
  `sccache` en MSVC. El parche local `vendor/cmake-0.1.58` fija ahora los flags
  de Release de MSVC (runtime estático `/MT` y `/O2 /Ob2 /DNDEBUG`) también con
  Ninja: sin ello, oneDNN heredaba `/MD` del valor por defecto de CMake y el
  enlace fallaba por mezcla de runtimes. La caché de `target/` pasa a la
  familia `target-v3`, porque CMake rechaza reutilizar un directorio de build
  creado con otro generador; esta versión parte por eso con `target/` vacío en
  todas las variantes. Medido en una compilación local del binario de Windows
  (`--features full`, 4 hilos): 16 minutos con `target/` y `sccache` fríos
  frente a 4 minutos 45 segundos con `target/` frío y `sccache` caliente, con
  un 98 % de aciertos C/C++.

### Añadido

- ci: workflow de sonda `native-cache-probe`, activable solo por API con el
  parámetro de pipeline `native_cache_probe: true`. Ejecuta los cuatro
  `build-*` en modo sonda —sin puertas, sin `publish-*`, sin restaurar ni
  guardar `target-*` y sin empaquetado— con un diagnóstico de cada proyecto
  CMake (generador, compilador, launcher, runtime de MSVC y flags efectivos).
  `build-all` queda excluido mientras el parámetro está activo.
- ci: los cuatro `build-*` compilan con `cargo build --timings` y publican el
  desglose por crate como artefacto `cargo-timings`.

## [0.20.10] — 2026-09-23

El smoke test de `build-*` (v0.20.9) reveló una condición de carrera: pipear
el binario en ejecución directo a `grep -q`/`head` puede cerrar el pipe antes
de que termine de escribir, y Rust ignora `SIGPIPE` por defecto, así que la
escritura devuelve `EPIPE` y `println!` hace panic en vez de terminar en
silencio. Se corrige en dos frentes — el CI ya no arma esas tuberías directas
sobre el binario en ejecución, y el propio binario recupera el comportamiento
estándar de un CLI Unix ante un lector que se va — más un ajuste de caché
independiente: `target-v2` en `build-*` ya no persiste un `target/` a medio
compilar bajo su clave inmutable si el build falla.

### Corregido

- fix(ci): elimina la tubería directa `binario en ejecución | grep -q`/`| head`
  en los smoke tests y en la extracción de `ORT_LIB` de los 4 jobs `build-*`
  (linux-x64, linux-arm64, darwin-arm64 para el smoke test; los tres más
  windows-x64 para `ORT_LIB`, donde aplica). La salida se captura primero en
  una variable (`$(...)`) y solo entonces se filtra con `printf '%s\n' "$var" |
  grep -q ...`/`| head -n1`, que es seguro porque el `write()` de una captura
  ya materializada y pequeña es atómico frente al tamaño del buffer del pipe,
  a diferencia de un binario que aún puede tener líneas pendientes por
  escribir.
- fix(cli): restaura `SIGPIPE` a `SIG_DFL` en Unix al arrancar los modos CLI en
  primer plano (no en `daemon serve`, que es el servidor de larga vida del
  mismo binario relanzado vía `current_exe()`: un cliente que cierra su
  socket no debe matarlo). Antes, un pipe cerrado a medio escribir causaba
  panic (`failed printing to stdout: Broken pipe`, exit 101) en vez de la
  terminación silenciosa por señal esperable de un CLI Unix (compárese con
  `cat`/`ls`). Los sockets TCP del cliente hacia el daemon ya eran seguros sin
  este cambio (`std`/`mio` fijan `MSG_NOSIGNAL` en Linux y `SO_NOSIGPIPE` en
  macOS a nivel de socket), y los procesos hijos del CLI siempre reciben
  `Stdio::null()` en su stdin, así que el alcance quedó acotado a stdout/stderr
  del propio proceso en primer plano.
- fix(ci): `target-v2` en los 4 `build-*` (`variant: full`) guarda con `when:
  on_success` en vez de `when: always`. La clave de `target-v2` es inmutable
  (`save_cache` solo escribe si la clave aún no existe), así que un
  `cargo build --release` que falla a medio camino podía persistir para
  siempre un `target/` incompleto bajo esa clave (ya ocurrido con linux-x64 en
  v0.20.9). Los jobs de test/`coverage` conservan `when: always`: ahí un fallo
  suele ser un test que falló, no una compilación incompleta.

### Añadido

- test: nuevo test de topología en `crates/xtask` que falla si
  `.circleci/config.yml` vuelve a contener una tubería directa `binario en
  ejecución | grep -q`/`find ... | head`, y otro que exige `when: on_success`
  en las 4 invocaciones de `cargo_save_target` con `variant: full`.
- test: regresión `#[cfg(unix)]` en `tests/cli_golden.rs` que lanza `voice
  list` con el extremo de lectura de un pipe manual cerrado antes del spawn
  (determinista, sin ventana de carrera) y verifica que el proceso no hace
  panic: o muere en silencio por la señal `SIGPIPE`, o termina limpio si
  alcanzó a escribir antes del cierre.

## [0.20.9] — 2026-09-23

El sello de contenido de `vendor/cmake-0.1.58` publicado en 0.20.8 nunca llegó
a activarse, y en Windows además estaba roto. Se reemplaza por un mecanismo más
simple: la identidad del parche viaja en la propia clave exacta de la caché de
`target/`, sin fallback, y el mtime del parche se fija tras cada acierto.

### Corregido

- fix(ci): **identidad de `vendor/cmake-0.1.58` en la clave exacta de
  `target-v2`, sin fallback por prefijo.** El sello de 0.20.8 fallaba por dos
  causas: la clave de `target-v2` solo dependía del `Cargo.lock` normalizado,
  inmutable entre tags, así que `save_cache` omitía el guardado («cache already
  exists») y el sello escrito en `target/` nunca se persistía; y en Windows
  `sort -z` resolvía al `sort.exe` de System32, que fallaba sin `pipefail` y
  dejaba un hash constante (el de la entrada vacía). Ahora
  `cargo_restore_caches` calcula el tree hash git del parche (`git rev-parse
  HEAD:vendor/cmake-0.1.58`, validado como hash hexadecimal de 40 caracteres
  con `set -euo pipefail`) y lo incorpora a la clave exacta de `target-v2`, que
  `cargo_save_target` usa idéntica. Sin fallback, un acierto garantiza que lo
  compilado corresponde al contenido actual del parche, y el mtime se fija
  incondicionalmente; desaparecen el archivo de sello, el paso que lo
  registraba y la comparación. El test de topología de `crates/xtask` exige la
  clave única con el hash del parche, la igualdad entre restauración y
  guardado y el orden de los pasos, y `docs/BUILD.md` §4 describe el mecanismo
  vigente. Impacto: la primera corrida con la clave nueva (y cada futura
  transición de dependencias o del parche) parte con `target/` frío, mitigado
  por `sccache`; desde la segunda, la cadena nativa (`aws-lc-sys`,
  `onednn-src`, `sentencepiece-sys`, `ct2rs`…) queda `Fresh` y solo recompilan
  los crates del workspace.

## [0.20.8] — 2026-09-23

El paso «Limpiar crate versionado para determinismo (`cargo clean -p
ai-voice-interconnector`)» de los 4 jobs `build-*` era un no-op: sin
`--release`/`--profile`, `cargo clean -p` solo limpia el perfil `dev`
(`target/debug`), nunca `target/release`. El binario igual se recompilaba con
la versión correcta en cada tag, pero por otro motivo: el bump de `VERSION`
en el crate raíz invalida su propio fingerprint de cargo (mtime del checkout
+ `-C metadata` derivado de la versión del paquete), y `sccache` nunca cachea
crates `--crate-type bin`, así que un binario stale servido por un hit de
sccache es imposible por construcción. Se retira el paso íntegro y se
corrigen los comentarios y la documentación que describían el mecanismo
inexistente.

Además se recortan dos costes del pipeline de release: la guarda de provisión
TTS de la suite dorada deja de descargar ~8.8 GiB de modelos en cada corrida
de CI (solo consulta `doctor`), y un sello de contenido del parche local
`vendor/cmake-0.1.58` evita que el mtime del checkout re-ejecute en falso la
cadena de compilación nativa. Ahorro estimado: ~2 min en el camino crítico.

### Corregido

- fix(ci): **retira el paso no-op `cargo clean -p ai-voice-interconnector`**
  de los 4 jobs `build-*` (`build-windows-x64`, `build-linux-x64`,
  `build-linux-arm64`, `build-darwin-arm64`) en `.circleci/config.yml`; sin
  `--release` limpiaba `target/debug`, no `target/release`, y por tanto no
  aportaba nada al determinismo del bump de `VERSION` que ya garantiza el
  fingerprint de cargo. Se reescribe el comentario de `cargo_save_target` y el
  bloque de determinismo de `docs/BUILD.md` §4 para describir el mecanismo
  real (fingerprint por mtime/`-C metadata` + `sccache` no cachea binarios),
  se corrige el comentario del smoke-test de Windows que citaba ese escenario
  imposible, y el test de topología de `crates/xtask` pasa de exigir el paso a
  asertar su ausencia.

### Cambiado

- test(cli_golden): **la guarda de provisión TTS ya no invoca `setup`**.
  `tts_modelo_registrado()` recurría a `setup` cuando `doctor` fallaba, lo que
  en un runner sin modelos descargaba ~8.8 GiB de HuggingFace (~2 min de
  `test-windows`) para terminar igualmente en `skip`, porque el runner no
  tiene el binario del motor ni los pesos locales; en local disparaba la misma
  descarga sin aviso. Ahora solo consulta `doctor`: sin modelos, las pruebas
  pesadas se omiten, y para ejecutarlas hay que correr antes
  `ai-voice-interconnector setup`. Se documenta como invariante en
  `docs/BUILD.md` §4.
- ci: **sello de contenido de `vendor/cmake-0.1.58` en `target/`**.
  `cargo_restore_caches` compara el SHA-256 del contenido del parche con
  `target/.vendor-cmake.sha256` (restaurado con la caché `target-v2`): cuando
  coincide fija un mtime antiguo y cargo ve `cmake` `Fresh`, evitando la
  re-ejecución en falso de la cadena nativa (`aws-lc-sys`, `onednn-src`,
  `sentencepiece-sys`, `ct2rs`…); cuando difiere no toca nada y cargo
  recompila. `cargo_save_target` escribe el sello solo en éxito. Sin cambios
  de claves de caché; un test de topología de `crates/xtask` protege ambos
  pasos.

## [0.20.7] — 2026-09-22

Remediación de drift exclusivamente documental en `docs/`: citas `file:line`
desplazadas por la evolución del código, símbolos renombrados o eliminados que
los documentos aún nombraban, y cifras de arquitectura superadas. Cero cambios
de código fuente: este release mide el pipeline con la caché tibia intacta.

### Cambiado

- docs: **reanclean citas `file:line` en los comandos CLI** (`DOCTOR`,
  `DEVICES`, `TRANSLATE`, `VOICE`, `VERSION`) a las líneas vigentes y corrigen
  el fichero cuando la cita apuntaba al módulo equivocado
  (`get_devices_json` vive en `avi-audio`, no en `main`).
- docs: **actualizan nombres que ya no existen** (`MarianTranslator` →
  `Ct2TranslationEngine`, `EXIT_*` → `ExitCode::*`,
  `synthetic-speech/` → `speech/`, `data_root()` → `data_dir()`,
  `setup --with-stt` como opt-in → redundante documentado, versiones
  `0.18.26` → `0.20.6` en `VERSION.md`) y corrigen contradicciones
  (`--language` en `setup`/`doctor`, índice inexistente en `setup`,
  toolchain para todos los jobs, layout sin `ort-bundle`/`qwen_tts`).
- docs: **actualizan cifras a evidencia medida** (tests `≈70`, quinto pin
  `qwen3-tts-0.6b-base`, wall `v0.20.6 ~23m` con hits donde había 0 %).

## [0.20.6] — 2026-09-22

Remediación de drift documental y código muerto: el repositorio acumulaba
referencias a Python que ya no describen el estado vigente, un crate huérfano
sin consumidores y funciones públicas sin llamadas. Se retira lo verificado
como muerto sin cambiar comportamiento de producto; lo funcional o
compatibilidad deliberada se conserva y documenta como intencional.

### Cambiado

- refactor: **retira código muerto verificado sin llamadas** (sin cambio de
  comportamiento). Crate `avi-config` entero (ningún manifiesto depende de
  él); constructores `CliError::invalid_input/not_found`; `JsonEnvelope`/
  `emit_json` (el punto único de emisión real es `emit_raw_json`, se
  actualiza `docs/CLI/CONTRACT.md`); `DummySttEngine`/
  `DummyTranslationEngine` (existen implementaciones reales); método
  `TtsEngine::synthesize` (toda la producción usa `synthesize_with_options`);
  `ModelStore::list`/`ensure_initialized`/`ModelEntry`/`ModelStatus` (solo
  se usaban entre sí). `parado_con_residente_es_degradado` pasa a `#[cfg(test)]`
  (solo lo usan tests) — `crates/avi-core`, `crates/avi-store`,
  `crates/avi-tts`, `src/main.rs`, `crates/avi-daemon`.
- docs: **sanea referencias a Python que no describen el estado vigente**.
  `THIRD-PARTY-LICENSES.md` ordenaba regenerar con un script Python
  inexistente (ahora apunta a `xtask licenses --check` + `cargo-license`);
  `.circleci/config.yml` planificaba un script `.py` inexistente;
  `docs/GOAL.md` listaba el canal PyPI (retirado en Fase 7) como mitigación
  vigente; `.gitignore` conservaba artefactos `pytest`/`uv`. El puente
  funcional `python -m ctranslate2` de `setup` se conserva a propósito
  (es comportamiento, no drift) — `THIRD-PARTY-LICENSES.md`,
  `.circleci/config.yml`, `docs/GOAL.md`, `.gitignore`, `src/main.rs`.
- docs: **limpia identificadores transitorios de auditorías**. Etiquetas
  `(R1)`/`(R3)` en `.circleci/config.yml` (lenguaje plano);
  `protocol.py` fantasma en comentarios del daemon (contrato vigente);
  `hallazgo` en `install-windows.ps1`; promesa abierta de gate de coverage
  (alcance estable sin gate de %); medición `v0.18.23` superada en
  `docs/BUILD.md` (evidencia `v0.20.5`: wall `~25m`).

## [0.20.5] — 2026-09-22

Unifica la arquitectura de caché de compilación del pipeline de release con
`sccache` autoconsistente segmentado por variante. La evidencia del release
v0.20.4 mostró que la retirada previa de `sccache` se basó en un diagnóstico
erróneo (los jobs restauraban un blob de perfil ajeno sin guardar jamás el
propio) y que `target-v2` solo no basta donde el `mtime` lo anula
(`test-windows` 11m57s pese a hit exacto de 895 MiB). Cada job Rust pesado
guarda y consume ahora su propio blob, generalizando el caso sano del 96 %
sin alinear `RUSTFLAGS`.

### Cambiado

- perf(ci): **unifica `sccache` autoconsistente segmentado por variante en
  todos los jobs Rust pesados** en `.circleci/config.yml`. La clave de
  `sccache` lleva ahora `variant` (espejo de `target-v2`), así que cada perfil
  (`test`/`cov`/`full`) solo restaura su propia familia; `test-windows` y
  `coverage` pasan de restore-only a guardar su blob, y `test-linux`/
  `test-macos` reintroducen `sccache` (la retirada previa queda supersedida
  por evidencia nueva). `target-v2` queda para el `OUT_DIR` C++ que `sccache`
  no envuelve. Se amplía el test de topología de cachés de `xtask` para
  proteger la simetría y se corrige el error factual de `docs/BUILD.md` §4 —
  `.circleci/config.yml`, `crates/xtask/src/main.rs`, `docs/BUILD.md`.

## [0.20.4] — 2026-09-22

Redefine el corte de release de generación a **promoción** de la sección curada
del CHANGELOG. Hasta ahora `xtask release` generaba una sección nueva desde
`git log` que colisionaba con la sección `## [No publicado]` curada a mano,
produciendo un CHANGELOG duplicado; se adopta el Modelo B (Keep a Changelog
curado) como canónico y se ataca la raíz automatizando solo el paso mecánico.

### Cambiado

- build(xtask): **redefine el subcomando `release` de generación a promoción del
  CHANGELOG.** `scaffold_changelog` (y sus helpers `extract_resumen_cambios`/
  `parse_commit_header`) se retira a favor de `promote_changelog`, que renombra
  `## [No publicado]` → `## [X.Y.Z] — fecha`, actualiza su entrada de tabla de
  contenidos y añade su definición de enlace de comparación, conservando el bump
  atómico y la pre-validación. Falla ruidosamente si no hay `## [No publicado]`,
  si conserva marcadores `TODO: curar` o si `## [X.Y.Z]` ya existe. La lógica
  vive en las funciones puras `promote_changelog_text`/`validate_changelog_text`
  con tests inline — `crates/xtask/src/main.rs`.
- build(xtask): **refuerza la puerta `changelog --check`** para exigir una
  promoción completa (cabecera de versión, entrada de ToC, definición de enlace,
  ausencia de `TODO: curar` y de una sección `[No publicado]` residual), cubriendo
  el fallo silencioso de `publish-release` en el pipeline tags-only. Se actualiza
  la documentación de release (`docs/RELEASING.md`, skill `/release`, `AGENTS.md`)
  para describir promoción, no generación.

## [0.20.3] — 2026-09-22

Remedia las causas raíz de la latencia del triple gate de test en el pipeline de
release: retira `sccache` (0–3 % de acierto) de `test-linux`/`test-macos` a favor
de la caché `target-v2`, desacopla el readiness del daemon del warmup TTS en los
tests de ciclo de vida y fija los guardarraíles durables de la suite. Reconcilia
además los residuos de drift que dejó la remediación: el test de topología de
cachés de `xtask` y las citas `file:line` volátiles de la documentación.

### Cambiado

- perf(ci): **retira `sccache` de `test-linux`/`test-macos` y extiende la caché
  `target-v2` (variant `test`)** a ambos jobs en `.circleci/config.yml`. Las tasas
  reales de acierto de `sccache` eran inefectivas (Windows 0.00 %, Linux 3.21 %,
  macOS 3.04 %): puro overhead sin beneficio, porque los jobs de test restauraban
  la caché pero nunca la poblaban. Ahora restauran/guardan registry + `target-v2`
  vía `cargo_restore_caches`/`cargo_save_target`; `test-windows` queda intacto
  (mantiene `-C linker=rust-lld`). La validación de tiempos se difiere al próximo
  release, con criterio de rollback documentado — `.circleci/config.yml`,
  `docs/BUILD.md`.
- test(perf): **desacopla el readiness del daemon del warmup TTS** en los tests de
  ciclo de vida (start/restart/status) de `tests/cli_golden.rs`. Se añaden los
  helpers `esperar_running_sin_warm`/`start_instancia_solo_running` y 8 tests
  conmutan al camino «solo running», evitando ~18–20 s de síntesis TTS real por
  arranque (el warmup es una optimización, no un requisito de correctitud). Cambio
  **solo de tests**, sin efecto en producción — `tests/cli_golden.rs`.
- docs: **fija los guardarraíles durables de la suite** en `docs/BUILD.md`: nunca
  eliminar `TTS_LOCK`/`lock_tts()` (serialización deliberada por el techo de RAM,
  ~2.7 GB por residente) y el warning de libtest ">60 seconds" no es un cuelgue
  sino espera de mutex esperada. Se reconcilia la estrategia de cachés (cifras
  reales de `sccache`, tabla `target-v2`) y se **retira**
  `docs/reviews/LATENCIA-CI-TESTS.md`, la auditoría transitoria que motivó el
  trabajo, ya propagada de forma autocontenida a `docs/BUILD.md §4` — mismo patrón
  que el cierre de `cobertura-de-plataforma-en-ci`: no conservar narrativa
  histórica una vez propagada la capacidad durable — `docs/BUILD.md`.
- docs: **desancla las citas `file:line` volátiles** que el desplazamiento de
  líneas de la remediación dejó obsoletas: `docs/BUILD.md §4` (referencias a
  `cargo_restore_caches`, al paso «Generar Cargo.lock.cachekey» y a un comentario
  de `config.yml`) y `docs/CLI/commands/VERSION.md` (la fila de
  `version_coincide_con_fixture`). Se sustituyen por referencias por nombre de
  comando/símbolo, autocontenidas y estables ante futuras ediciones —
  `docs/BUILD.md`, `docs/CLI/commands/VERSION.md`.

### Corregido

- test: **reconcilia `test_pipeline_heterogeneo_y_sccache_incondicional` con la
  topología de cachés vigente** en `crates/xtask/src/main.rs`. El test aseveraba
  el modelo previo a la remediación (`test-linux`/`test-macos` con
  `cargo_restore_registry` + `sccache`); tras retirar `sccache` de esos jobs a
  favor de `cargo_restore_caches` + `target-v2` quedó rojo bajo `cargo test --all`.
  Se actualizan las aserciones (incluidas las negativas con el comando exacto
  `sccache_restore_cache`) al modelo actual — `crates/xtask/src/main.rs`.
- test: **reancla `d03_reaper_sin_pid_vivo_no_falla` a su invariante propio** en
  `tests/cli_golden.rs`, eliminando una carrera de muestreo global preexistente.
  El test aseveraba quiescencia de máquina (`!puerto_abierto(8765) &&
  !residente_presente_por_imagen()`), sensible a cualquier daemon test concurrente
  en otro hilo de libtest; ahora asevera solo lo que d03 controla (el reaper
  retorna sin panic y no borra el pidfile de su sandbox) — `tests/cli_golden.rs`.

## [0.20.2] — 2026-09-22

Paraleliza la suite de pruebas de integración eliminando locks globales y acotando
tiempos de sondeo en CI, optimiza el enlace con `rust-lld` en el gate de Windows y
elimina residuos de código, advertencias de Clippy y drifts documentales.

### Cambiado

- test(perf): **paraleliza la suite de tests y reduce tiempos pasivos de sondeo** en
  `tests/cli_golden.rs`. Se retira el mutex global `STATE_LOCK` (`bloquear_estado()`),
  se aísla el estado por hilo con `thread_local!` (`SANDBOX_ACTUAL_DIR`) y se asignan
  puertos efímeros automáticos tanto para el daemon (`AVI_DAEMON_PORT=0`) como para el
  motor residente TTS (`QWEN3_TTS_PORT`), permitiendo a Cargo despachar las pruebas en
  paralelo sin colisiones de red. Se reducen los intervalos de polling de 50–200 ms a
  15 ms y se acotan las pausas en pruebas de latidos y simulación de inactividad —
  `tests/cli_golden.rs`, `src/main.rs`, `crates/avi-daemon/src/lib.rs`.
- ci(perf): **configura el enlazador `rust-lld` en el gate de Windows** en
  `.circleci/config.yml`. El job `test-windows` inyecta `$env:RUSTFLAGS = "-C linker=rust-lld"`
  para acelerar la fase de enlace de ejecutables de prueba, manteniendo `build-windows-x64`
  con su enlazador MSVC nativo para máxima fidelidad de distribución — `.circleci/config.yml`.

### Corregido

- refactor(clippy): **corrige advertencias del linter y elimina residuos de código y referencias obsoletas** en
  `crates/avi-translation`, `crates/avi-daemon`, `tests/cli_golden.rs` y `.circleci/config.yml`.
  Se eliminan préstamos redundantes en llamadas a `ct2_model_dir`, retornos sobrantes en streams
  asíncronos, docstrings desalineados y menciones residuales de la rama `development` en los
  comentarios de configuración de CircleCI — `crates/avi-translation/src/lib.rs`,
  `crates/avi-daemon/src/lib.rs`, `tests/cli_golden.rs`, `.circleci/config.yml`.

## [0.20.1] — 2026-09-21

Patch de procedimiento sin cambios funcionales respecto a v0.20.0: ejercita el
corte end-to-end (bump atómico, tag y pipeline `build-all` en vivo) tras el
colapso a un pipeline de release único y la adopción del modelo trunk-based
sobre `main`.

### Cambiado

- ci: **colapsa el modelo de dos pipelines a un pipeline de release único** en
  `.circleci/config.yml`. La triple puerta por plataforma
  (`test-linux`/`test-windows`/`test-macos`) vuelve a ser `requires:` de los 4
  `build-*` **dentro de `build-all`** (de 7 gates a 9), de modo que la
  publicación queda **mecánicamente** condicionada al resultado completo de la
  suite sobre el commit taggeado — CircleCI no encadena pipelines distintas, así
  que la única garantía real es tener los tests en el grafo de dependencias del
  release. Se **retira** el workflow de rama `validate`: como el corte empuja
  commit+tag juntos, disparaba una segunda pipeline que re-ejecutaba la misma
  triple suite sobre el mismo commit en paralelo (duplicación sin cobertura
  única, y sin bloquear la publicación). Reemplaza la disciplina "taggear con
  `validate` verde" por una dependencia efectiva; docs reconciliadas en
  `docs/BUILD.md §4` y `docs/RELEASING.md` — `.circleci/config.yml`, `docs/BUILD.md`,
  `docs/RELEASING.md`.
- docs: adopta el modelo **trunk-based sobre `main`** y retira la rama de
  integración `development`: el trabajo diario y el corte ocurren en `main` y el
  tag `v*` es el único disparador de CI. Se descarta `development` por ser
  ceremonia ad hoc sin CI de rama que la justificara; docs reconciliadas en
  `docs/BUILD.md` y `docs/RELEASING.md` — `docs/BUILD.md`, `docs/RELEASING.md`.

## [0.20.0] — 2026-09-21

Cierre de la migración T7 (paralelismo y aislamiento de tests) y retiro de la
deuda legacy que la remediación había dejado inerte. La suite E2E completa corre
de verdad en entorno provisionado (CPU): **59/59 en verde, cero huérfanos**.

### Eliminado

- **BREAKING** refactor(store): retira el índice `manifest.json` y
  `register_provisioned` — la provisión de modelos se decide **solo** por
  presencia del snapshot HF pinneado (todos los modelos tienen pin en
  `MODEL_REVISIONS`). `is_provisioned` ya no cae a `manifest.json`; `list` deja
  de escanear índices legacy. Los `manifest.json` de versiones previas quedan
  inertes y los barre `cleanup` (`data_dir()/models`) — `crates/avi-store/src/lib.rs`,
  `src/main.rs`.
- refactor(tts): elimina la conversión perezosa `reference.wav`→`.qvoice` (código
  muerto inalcanzable) y el campo `reference_audio` de `VoiceProfile`; la voz
  clonada resuelve solo por `reference.qvoice` — `crates/avi-tts/src/lib.rs`,
  `crates/avi-daemon/src/lib.rs`.
- refactor(store,daemon,cli): retira las escrituras de `speech-reference.wav`/
  `timbre-reference.wav` (nadie las lee; `find_reference` solo consulta
  `reference.qvoice`) y el barrido de limpieza legacy de `ensure_initialized`. El
  JSON de clonado local deja de emitir la clave `timbre` (paridad con el evento
  del daemon) — `crates/avi-store/src/lib.rs`, `crates/avi-daemon/src/lib.rs`,
  `src/main.rs`.
- chore(config): poda el campo muerto `daemon_port` de `AppConfig` (no se leía en
  producto; el arranque usa el env `AVI_DAEMON_PORT`) — `crates/avi-config/src/lib.rs`.

### Cambiado

- ci: adopta un modelo de **dos pipelines** en `.circleci/config.yml` reusando
  las mismas definiciones de jobs. Nuevo workflow `validate` (corrección) corre
  en cada push a `main` (`branches: only main`, sin `filters.tags`) con la
  triple puerta `test-linux`/`test-windows`/`test-macos`, cerrando la brecha de
  detección-al-tag de rupturas específicas de plataforma (antes CI corría **solo**
  al etiquetar `v*`). El workflow de release `build-all` se aligera: retira
  `test-windows`/`test-macos` de sus entradas y de los `requires:` de los 4
  `build-*` (de 9 gates a 7), dejando `test-linux` como red de humo + `coverage`
  (solo en el tag) + instaladores + licencias/changelog. El trabajo diario pasa
  a la rama `development` (sus commits no disparan CI); la garantía "commit
  taggeado probado" descansa en taggear el `HEAD` de `main` con `validate` verde.
- docs(reviews): pliega la estrategia de CI en `docs/BUILD.md §4` (modelo de dos
  pipelines, simetría, arquitectura y tabla de jobs reconciliadas) y **retira**
  `docs/reviews/cobertura-de-plataforma-en-ci.md` — la brecha que describía queda
  cerrada por el pipeline `validate` (mismo patrón que el cierre T7: no dejar un
  doc de "brecha abierta" ya remediada).
- refactor(tests): completa el aislamiento por instancia de los tests E2E de
  ciclo (`AVI_DAEMON_PORT=0` efímero + `AVI_DATA_DIR` sandbox + readiness por
  evento `daemon.ready`), re-ancla el residente `qwen_tts` a `resident_pid` +
  barrido por imagen, y retira la tolerancia al envenenamiento del `Mutex`
  (Eje 5): un `Mutex` envenenado vuelve a propagar fallo visible —
  `tests/cli_golden.rs`.
- docs: corrige el vocabulario impreciso «GPU/VRAM» al recurso real (una única
  inferencia pesada residente: proceso + RAM + puerto de servicio fijo) en
  nuestros archivos; se conservan las menciones legítimas al backend opcional del
  motor (`vendor/`) y el `CHANGELOG` histórico no se reescribe — `docs/`, `USAGE.md`,
  `tests/cli_golden.rs`.

## [0.19.0] — 2026-09-21

Corrección estructural de la superficie de flags de `setup`: `--language`
era texto libre inerte (ignorado salvo para imprimirse y emitirse en JSON), el
flag de clonado `--with-base` nombraba el artefacto interno en vez de la
capacidad, y `--force-update`/`--yes` estaban documentados pero no existían en la
implementación Rust, dejando sin forma no interactiva de re-descargar modelos.

### Cambiado

- **BREAKING** feat(setup): eliminar `--language` (parser, dispatch, handler,
  salida `--json` y mensaje humano) — el conjunto de modelos provisionados es
  fijo; el payload `--json` ya no incluye la clave `language`.
- **BREAKING** feat(setup): renombrar `--with-base` a `--with-voice-cloning` sin
  alias (`--with-clone`/`--clone` dejan de existir) — `src/main.rs`,
  `crates/avi-tts/src/lib.rs`, documentación de usuario y tests de contrato.

### Añadido

- feat(setup): `--force-update` purga los snapshots pinneados (respetando la
  selección de clonado) más la caché xet y re-provisiona desde cero; `--yes`/`-y`
  omite la confirmación destructiva (no-op sin `--force-update`) — `src/main.rs`;
  tests de contrato de `--help`/`--json` en `tests/cli_golden.rs`.
- feat(daemon): precarga en caliente al clonar por daemon (warm-on-clone):
  `POST /voices/clone` dispara en segundo plano el precalentamiento de la voz
  recién clonada y responde `precomputed: true` (semántica «precarga en caliente
  iniciada»; la completitud se refleja en `GET /health`), eliminando el
  cold-start del residente en el flujo clonar→sintetizar. La ruta local mantiene
  `precomputed: false` (motor efímero, sin residente que calentar) —
  `crates/avi-daemon/src/lib.rs`, `src/main.rs`; test
  `voices_clone_daemon_precomputed_true` en `crates/avi-daemon/tests/golden.rs`.
- feat(daemon): `--warm-voice <nombre>` (default `default`) en `daemon serve` y
  `daemon start` selecciona qué voz precalienta el daemon al arranque en vez de
  forzar `default`, propagado `start`→`serve`, con validación *fail-fast* (aborta
  antes del bind si la voz no existe, sin degradar en silencio). Se generalizó
  `warmup_tts`→`precalentar_voz(state, voz)` como primitiva compartida por
  arranque y warm-on-clone — `src/main.rs`, `crates/avi-daemon/src/{lib,spawn}.rs`;
  test `warm_voice_fail_fast_y_aceptacion` en `crates/avi-daemon/tests/golden.rs`.
- feat(cli): filtro por voz en `speech list`: `--voice/-v` opcional sin
  default (ausente = todas las voces); identificador ilegal sale con exit 2
  (`invalid_identifier`), voz inexistente con exit 3 (`voice_not_found`).
  Lectura acotada en el almacén (`SpeechStore::list_by_voice` en
  `crates/avi-store/src/lib.rs`, sin cambiar el contrato de `list()`); el
  envelope `--json` conserva su forma — `src/main.rs`; tests nuevos en
  `tests/cli_golden.rs` y unitario en `crates/avi-store`.
- **BREAKING** feat(cli): alfabeto estricto `es`/`en` en `translate --from/--to`
  `value_parser = ["es", "en"]` en `src/main.rs` conservando defaults y
  opcionales; cualquier otro valor —incluido `es-latam`— lo rechaza el parser
  con exit 2. Las guardas del handler y del daemon se conservan como defensa de
  la vía programática/IPC (que sigue normalizando `es-latam`); test migrado a
  rechazo de parser más cobertura vía daemon en `tests/cli_golden.rs` y
  `crates/avi-daemon/tests/golden.rs`.
- feat(cli): implementar push-to-talk real en `speech transcribe --mic`/
  `speech dub --mic` y el bucle interactivo de `speech synthesize
  --play`. Push-to-talk graba hasta que el usuario presiona Enter, con
  un techo de seguridad configurable por la variable de entorno
  `AVI_PUSH_TO_TALK_MAX_SECS` (default 300 s: al vencer, detiene la
  grabación, avisa por stderr y devuelve lo grabado con exit 0) y un aviso
  mínimo por stderr al iniciar la captura — elimina el panic previo por
  `duration` ausente en TTY. `--play` ofrece un menú de 4 opciones
  (reproducir de nuevo / aceptar y guardar / rechazar y regenerar / rechazar
  y descartar) por stderr; al aceptar, recomprueba la colisión de etiqueta en
  el instante de guardar (exit 6 sin `--force`); `--play` sigue siendo
  incompatible con `--json` (exit 2) y exige TTY (exit 2 sin ella) — captura
  siempre client-side, `crates/avi-audio`, `src/main.rs`; tests golden nuevos
  para ambos hallazgos en `tests/cli_golden.rs`.
- feat(daemon): streaming NDJSON con latidos en clonado y doblaje:
  `POST /voices/clone` y `POST /dub` responden con stream NDJSON
  (`application/x-ndjson`) emitiendo `started` inmediato tras validaciones
  baratas, latidos periódicos cada 500 ms (`STREAM_HEARTBEAT`) vía `con_latidos`
  en fases pesadas, y evento final `result` preservando el payload contractual
  (`precomputed: true` en clone, `status: "dubbed"` en dub) o `error`. Clientes
  CLI consumen con timeout de inactividad de 1500 ms (`STREAM_INACTIVITY_TIMEOUT`)
  y failsafe total de 120 s (`STREAM_TOTAL_DEADLINE`). `AbortHandle` en servidor
  cancela la inferencia ante desconexión del cliente — `crates/avi-daemon/src/lib.rs`,
  `src/main.rs`; tests invertidos en `tests/cli_golden.rs` y `crates/avi-daemon/tests/golden.rs`.
- feat(daemon): contabilidad portable de PID del residente en `daemon.pid` y
  retiro de `netstat`/`pkill`: extensión de `daemon.pid` con el
  campo `resident_pid` plano; persistencia atómica por tmp+rename en
  `arrancar_residente` (`crates/avi-tts`); parada unificada (`stop_daemon_and_resident`),
  reclamo degradado (`reclamar_residual_degradado`) y reaper del harness
  (`barrer_residente_por_puerto`) liquidan al residente por su PID registrado
  con verificación por puerto 8766 cerrado, eliminando dependencias de
  `netstat`, `pkill` y `taskkill /IM` — `src/main.rs`, `crates/avi-tts/src/lib.rs`,
  `tests/cli_golden.rs`.
- feat(tests): reloj tras locks, watchdog de supervisión y tests de rendimiento
  dedicados: arranque del reloj de trabajo inmediatamente tras
  adquirir locks en producto (`state.synthesis_lock`) y harness (`bloquear_estado`,
  `lock_tts`), desacoplando la contención en cola de los techos failsafe
  (`GUARD_PESADO_SECS` 180 s, `GUARD_DUB_SECS` 360 s); watchdog de supervisión en
  `run_supervised` (`SUPERVISION_PROGRESO_MIN` 10 s, `SUPERVISION_RACHA_MAX` 3)
  para aborto explícito ante caídas rápidas; tests de rendimiento dedicados
  `perf_*` en `tests/cli_golden.rs` — `crates/avi-daemon/src/lib.rs`,
  `tests/cli_golden.rs`.

### Corregido

- fix(tts): terminación del residente por PID directo en Unix. El cierre por
  árbol usaba `kill -9 -<pid>` (matanza del grupo cuyo pgid es `<pid>`), lo que
  exige que el residente sea líder de su propio grupo — invariante que el spawn
  deliberadamente nunca establece (el residente se lanza **sin** grupo/sesión
  propia para heredar el del daemon y que el cierre del daemon lo arrastre). En
  Unix esa rama era un no-op silencioso y, bajo el namespace de PIDs de Docker
  (pgid reciclados/bajos), rompía el reaping determinista: el test
  `residente_matar_arbol_por_pid_termina_al_hijo` colgaba indefinidamente solo
  en Linux/CI. Se elimina la matanza por grupo dejando SIGKILL al PID directo
  (el árbol lo cierra el daemon vía grupo heredado; la verificación la hace el
  llamante por puerto/deadline) y se reescribe el test sin sondeo `kill -0`
  (señal al PID + `child.wait()` que reapea + `!status.success()`) —
  `crates/avi-tts/src/lib.rs`.
- fix(daemon): gatear el reexport `spawn_uninstall_helper` a `#[cfg(windows)]`
  para igualar el gate de su definición en `spawn.rs`. El reexport no compartía
  el `cfg`, así que los builds no-Windows del pipeline de release rompían con
  E0432; el símbolo solo se consume en `src/main.rs` dentro de un bloque
  `#[cfg(windows)]`. El `cargo test --all` nativo de Windows no lo detectaba
  porque el símbolo sí existe bajo `cfg(windows)` — `crates/avi-daemon/src/lib.rs`.

### Documentación

- docs(cli): sanear el drift Python heredado de la migración en los 7 docs de
  comando restantes (`CLEANUP`, `DEVICES`, `DOCTOR`, `SPEECH`, `TRANSLATE`,
  `VERSION`, `VOICE` en `docs/CLI/commands/`), que describían la implementación
  como si fuera la CLI Python inexistente (`cli.py`, `cmd_*`, `emit_json`,
  `psutil`, `miniaudio`, `pycaw`, `shutil`, etc.). Reescritura desde la
  implementación Rust real tomando `SETUP.md`/`DAEMON.md` como exemplars, con
  cada contrato `--json` verificado contra la serialización del handler y anclas
  `archivo:línea` reales; se conservan solo las divergencias del oráculo
  explícitamente etiquetadas. Sin cambios de runtime.
- docs: extender el saneo del drift a la documentación transversal y a un
  comentario de código: `USAGE.md` y `docs/CLI/CONTRACT.md` describían la
  captura de micrófono con backend `miniaudio` «sin remuestreo», cuando el
  backend real es `cpal` y ambas rutas (mic y `--audio`) normalizan a
  16 kHz/mono/int16; `docs/CLI/CONTRACT.md` y `crates/avi-audio/src/lib.rs`
  citaban `Whisper` (motor reemplazado por Parakeet); `docs/PARITY.md` y
  `docs/GOAL.md` referían scripts Python inexistentes (`scripts/render_cask.py`,
  `scripts/build_*.py`) en vez de `cargo xtask cask` y el pipeline de CI.
  Además se retira el fallback de versión legado que leía
  `src/ai_voice_interconnector/__init__.py` en `crates/xtask/src/main.rs` (código
  muerto) y una mención Python en el comentario de `install-macos.sh`. Sin
  cambios de runtime.
- docs(daemon): purgar del contrato `--language`/`--with-stt` para `daemon
  start`/`serve` — figuraban en el oráculo/contrato heredado de la CLI Python
  migrada, pero nunca existieron en el parser Rust
  (`DaemonCommands::{Start,Serve}` en `src/main.rs` solo aceptan
  `--auto-restart`/`--max-retries`). Se formaliza en el contrato que ambos
  flags no se reimplementan: `daemon start`/`serve` precargan STT (Parakeet) +
  TTS (Qwen3) + el derivado CT2 de traducción (si está provisionado) de forma
  eager e incondicional al arrancar, sobre un set de modelos fijo;
  `native-stt`/`native-translation` son features de compilación, no flags de
   ejecución. Sin cambios de runtime.
- docs(cli): documentar `--voice/-v` opcional en `speech list` y el alfabeto
  estricto `es`/`en` en `translate --from/--to` en `docs/CLI/CONTRACT.md`,
  `docs/CLI/commands/SPEECH.md`, `docs/CLI/commands/TRANSLATE.md`, `USAGE.md` y
  `docs/MANUAL-VALIDATION.md` — `speech list` documenta `--voice/-v` con exits
  2/3 y `translate --from/--to` como opcionales con defaults y estrictos
  (`es`/`en`, salida deliberada de `es-latam` del CLI), con anclas
  `archivo:línea` re-ancladas al árbol. Sin cambios de runtime.

## [0.18.26] — 2026-09-02

En `v0.18.10–v0.18.25`, `uninstall --force` en Windows se auto-mataba: el
fallback `taskkill /F /IM ai-voice-interconnector.exe` de `handle_uninstall`
mataba al propio CLI —daemon y CLI comparten la imagen del binario— antes de
borrar PATH e `install_dir`, devolviendo `exit 1` sin tocar nada y bloqueando la
desinstalación del usuario final. Esta patch sustituye ese fallback por un kill
por **PID** leído de `daemon.pid` (con guarda `pid != process::id()`), consolida
la parada del daemon + `qwen_tts` en el helper compartido
`stop_daemon_and_resident()` para `cleanup`/`uninstall`, y añade una regresión
Windows-only que detectaría la auto-muerte en CI `test-windows`. De paso, los
`.ps1` del instalador ganan BOM UTF-8 para PowerShell 5.1 y se documenta `data_dir`.

### Corregido

- fix(uninstall): no auto-matarse en `--force` (kill por PID) — `src/main.rs`:
  helper `stop_daemon_and_resident()` (shutdown graceful + fallback `cfg(windows)`
  `taskkill /F /T /PID` con guarda `pid != process::id()`, nunca por imagen
  compartida) reemplaza el bloque 0 de `handle_cleanup`/`handle_uninstall`;
  `tests/cli_golden.rs`: harness `run_json_env`/`open_atomic_tmp` + regresión
  `uninstall_force_no_se_auto_mata` (sandbox aislado con `LOCALAPPDATA`/`HF_*`).
- fix(installer): añadir BOM UTF-8 a los `.ps1` para PowerShell 5.1 —
  `install-windows.ps1`, `upgrade-ai-voice-interconnector.ps1` y los tests del
  instalador.

### Cambiado

- docs(reviews): documentar `data_dir` y retirar la revisión de hallazgos
  colaterales de la E2E — `docs/SELF-HOSTED-INSTALL.md` documenta `data_dir`
  (la revisión añadida en el rango se elimina al quedar sus recomendaciones
  ejecutadas y sin usuarios afectados).

## [0.18.25] — 2026-09-01

Tras `v0.18.24` (heterogéneo con `target` en `build-*` y wall `14.6m`), quedó un drift menor de redacción: `docs/BUILD.md:322` seguía describiendo solo `test-windows`/`coverage` con `cargo_restore_caches` y omitía los 4 `build-*`. Esta patch corrige el párrafo para incluir `build-* variant:full` y, al no modificar lógica, permite medir el hit 100% de caché en el siguiente pipeline.

### Corregido

- fix(docs): corregir párrafo heterogéneo `docs/BUILD.md:322` para incluir `build-*` `variant:full` en `cargo_restore_caches`.

## [0.18.24] — 2026-09-01

La opción C pura (`build-*` sin `target`, solo `registry`+`sccache` por contenido `v0.18.21`) preserva determinismo pero deja el stack C++ (`ct2rs`/`oneDNN`/`sentencepiece`/`aws-lc-sys`) fuera de caché: `v0.18.23` midió Rust `87-100%` hit pero `build-windows 37m21s` y wall `50m50s` por `cmake` recompilado en cada tag. Esta patch heterogeneiza `target-v2-full` solo a los 4 `build-*` y añade `cargo clean -p ai-voice-interconnector` para determinismo del bump sin perder `OUT_DIR` C++, devolviendo el wall a `~32-35m` sin la complejidad de envolver C++ con `sccache`.

### Corregido

- fix(ci): heterogeneizar `target-v2` a `build-*` `full` con `cargo clean -p` — `.circleci/config.yml:75-143` invierte comentarios y 4 jobs `build-*` pasan de `cargo_restore_registry` a `cargo_restore_caches variant:full` + `cargo_save_target variant:full` con `cargo clean -p ai-voice-interconnector` antes de `cargo build`; `docs/BUILD.md:331,338` sincroniza matriz y bloque determinismo; `crates/xtask/src/main.rs:1097` guard exige `target` + `clean` en `build-*`.

## [0.18.23] — 2026-09-01

Tras el primer tag con opción C (`v0.18.22`, wall `48m21s` con `build-windows 40m23s` en frío), quedó un drift menor: el guard `test_pipeline_heterogeneo_y_sccache_condicional` cubría `test-*`/`coverage` pero no asertaba que los 4 `build-*` usaran `cargo_restore_registry` sin `target-v2`, y `docs/BUILD.md:338` carecía de baseline medido para validar la proyección `~12-18m` en hit. Esta patch completa el guard para los 4 builds y deja trazable la medición frío vs hit.

### Corregido

- fix(docs,ci): completar guard heterogéneo para build-* opción C y documentar medición v0.18.22 — `crates/xtask/src/main.rs:1084-1117` añade bucle que aserta `cargo_restore_registry` sin `cargo_restore_caches`/`cargo_save_target` en `build-windows-x64`/`build-linux-x64`/`build-linux-arm64`/`build-darwin-arm64`; `docs/BUILD.md:338` documenta wall `48m21s` frío y proyección hit `12-18m`.

## [0.18.22] — 2026-09-01

La migración a opción C (`build-*` sin `target/`, solo `registry`+`sccache`) dejó 8 drifts entre lo que el pipeline hace y lo que dicen sus comentarios, su doc y su guard: `docs/BUILD.md:322,324,331` y `config.yml:144,337,392,863` describían el heterogéneo inverso de `v0.18.8`, y `crates/xtask/src/main.rs:936-979` asertaba el heterogéneo antiguo enmascarado por `||` laxo. Esta patch corrige los 4 comentarios inline, la matriz heterogénea y el guard a su estado vigente (`test-windows`/`coverage` con `target-v2`, `test-linux`/`test-macos` sin `target`, `sccache` 85% en `config.yml:231`), restableciendo la fidelidad del modelo mental y la capacidad del guard para detectar futuras inversiones.

### Corregido

- fix(docs,ci): corregir drifts de modelo heterogéneo y guard `sccache` tras opción C — `.circleci/config.yml:144,337,392,863` comentarios reformulados a `sccache` por contenido sin `cargo clean`; `docs/BUILD.md:322,324,331` matriz corregida a `test-windows`/`coverage` con `target-v2`; `crates/xtask/src/main.rs:917-979` guard reescrito con scoping preciso y validación `85%` estricta.

## [0.18.21] — 2026-08-31

La `v0.18.20` garantizó determinismo con `cargo clean --release` en los 4 `build-*`, pero impuso un coste fijo de 15-45m por tag (`Removed 4.0GiB` en Windows) aunque `src/main.rs` solo cambiara `VERSION`. Esta release aplica la opción C — `build-*` sin `target/`, solo `registry`+`sccache` — donde `sccache` decide por hash de contenido de cada `*.rs`: hit cuando no hay cambios (`~3-5m`), miss solo para crates con `VERSION` bump, sin `cargo clean` ni `target-v2` cross-release. Mantiene la validación `version --json == CIRCLE_TAG` y reduce el wall de 53m a ~12-18m en hit.

### Cambiado

- perf(ci): migrar `build-*` a `registry`+`sccache` sin `target/` (opción C) — `.circleci/config.yml` cambia 4 `build-*` de `cargo_restore_caches` a `cargo_restore_registry`, elimina `Limpiar target/release` y `cargo_save_target`; `docs/BUILD.md` actualiza matriz `target-v2` y bloque de determinismo.

## [0.18.20] — 2026-08-31

La `v0.18.19` introdujo el fix determinista (`cargo clean --release` + validación `version --json`), pero el step de Windows contenía un bug de sintaxis PowerShell (`cargo clean --release -ErrorAction SilentlyContinue` se pasa como argumento `-E` a `cargo`, error `unexpected argument '-E'` en el log del job 896 del pipeline 155) que dejaba `target/release` sin limpiar y rompía la garantía en ese target. Esta patch corrige la sintaxis a `cargo clean --release; $global:LASTEXITCODE=0` para asegurar la invalidación en los 4 `build-*` sobre tag `v*`.

### Corregido

- fix(ci): corregir sintaxis PowerShell de `cargo clean` en `build-windows-x64` — `.circleci/config.yml:843` reemplaza `-ErrorAction SilentlyContinue` por `; $global:LASTEXITCODE=0` y actualiza el comentario, garantizando `Limpiar target/release` efectivo en Windows al igual que en Linux/macOS.

## [0.18.19] — 2026-08-31

Se detectó que los binarios publicados en `v0.18.18` (y `v0.18.17`) omitían el campo `version` en `version --json` pese a que el source del tag lo incluía (`src/main.rs:349`). La causa fue la reutilización cross-release de `target/` en CircleCI: la key `target-v2-…` depende de `Cargo.lock.cachekey` que neutraliza el bump de versión del crate raíz (`perl` en `.circleci/config.yml:104`), por lo que un bump sin cambio de dependencias hace hit y `cargo build --release` con `sccache` relinkeaba un binary stale previo a `67fc1bc`. Esta release corrige el pipeline para garantizar builds deterministas desde el checkout del tag y añade validación fail-fast del contrato JSON, asegurando que los artefactos de GitHub Release cumplan `schema_version=3` y que `version` coincida con el tag.

### Corregido

- fix(ci): garantizar builds deterministas de release y validar contrato `version --json` — `.circleci/config.yml` añade `cargo clean --release` en `build-windows-x64`, `build-linux-x64`, `build-linux-arm64` y `build-darwin-arm64` antes de `cargo build --release`, actualiza comentario `cargo_save_target` y amplía smoke-tests con `version --json` (`name`/`version`/`schema_version` y `version==CIRCLE_TAG`); `docs/BUILD.md` documenta la política de determinismo.
- fix(.gitignore): ignorar `.claude/skills/` y des-rastrear `SKILL.md` local

## [0.18.18] — 2026-08-31

Correcciones críticas en la auto-actualización B+C+D de los instaladores
POSIX. `$script_dir` quedaba sin definir en el wrapper de auto-actualización
(producción fallaba silenciosamente cuando el one-liner no está en PATH) y
los guards de sistema (glibc en Linux, arquitectura en macOS) se ejecutaban
antes del `exit --check`, provocando que el modo check abortara en sistemas
incompatibles en vez de solo reportar la transición. Esta release corrige
ambos defectos, reordena los guards después del exit y añade el test de
cobertura que faltaba.

### Cambiado

- fix(upgrade): definir `script_dir` en `upgrade-ai-voice-interconnector.sh`
  para reparar el fallback roto del one-liner
- fix(install-linux): mover guard de glibc después del `exit --check`
- fix(install-macos): mover guard de arquitectura después del `exit --check`
- test(install-macos): añadir test de --check sobre x86_64 sin abortar por
  arquitectura
- docs(install-linux): eliminar comentarios aspiracionales sobre
  build_utils.py y test_pin_consistency

### Corregido

- fix(install-windows): Add-Check param to Install-AIVoiceInterConnector and fix mock scope

- Add param([switch]$Check) to Install-AIVoiceInterConnector so
  'Install-AIVoiceInterConnector -Check' actually enters check-mode
  instead of falling through to the download path
- Pass -Check:$Check from the script body so 'install-windows.ps1 -Check'
  works end-to-end
- Fix install-windows.tests.ps1 modo -Check: use $Global:_UpgradeCheckMessages
  instead of $script:messages to avoid Pester v5 scope isolation

Co-Authored-By: Claude Code <noreply@anthropic.com>

## [0.18.17] — 2026-08-31

Corrección de drifts documentales en el repo: comentarios inline desactualizados,
documentación con versiones hardcodeadas y gaps en la suite de tests. Se
actualizan las referencias de versiones en SOURCE-OFFER.md, se elimina una
entrada duplicada de 0.18.13 en el CHANGELOG y se amplía la cobertura con
nuevos tests unitarios e integración.

### Corregido

- `fix`: corregir drifts documentales (SOURCE-OFFER.md, CHANGELOG.md), añadir
  tests unitarios (json_emitter) y fixtures de error, y clarificar comentarios
  inline ambiguos — `.claude/orchestration/revisar-docs-tests-release/`

## [0.18.16] — 2026-08-31

`v0.18.15` (`12m15s`) dejó `test-linux 345s 5m45s` con `cargo_restore_caches test` + `cargo_save_target test` reintroducido en `9116480` para Linux heterogéneo. Pero en Linux `sccache` da `hit 15%` (medido en `v0.18.7 #114`) y no cubre `proc-macro`/`build-script` outputs que el `target` sí; `target-v2-test 666 MiB 18s + cargo test 270s = 345s` es **peor** que `cargo_restore_registry + cargo test 210s = 265s`. En Windows sí compensa (`sccache 88%`). Esta patch quita `cargo_restore_caches test` y `cargo_save_target test` solo de `test-linux` (clave distinta a `test-windows` y a `coverage`-`cov`); `coverage` conserva `target-v2-cov` y `test-windows` conserva `target-v2-test windows`. Espera `test-linux 345s→265s` `-80s` y `pipeline 12m15s→11m35s` con `triple puerta` `docs/BUILD.md:215` intacta.

### Cambiado

- `ci`: `test-linux` usa `cargo_restore_registry` sin `target`; `coverage` y `test-windows` mantienen `target` — `.circleci/config.yml:354,386`.

## [0.18.15] — 2026-08-31

`v0.18.14` (`16m26s`) paga `cargo test 333-345s` en `test-windows` porque no hereda `target-v2 700 MiB` del `pipeline` anterior — `8a94363` lo eliminó para ahorrar `restore 23s + save 235s NTFS` pero subió `compile 86s` que no se amortiza cuando `sccache` solo cubre `~88%` Rust. Esta patch reintroduce `cargo_restore_caches test` y `cargo_save_target test` en `test-windows`, coherente con el heterogéneo `9116480` que ya tiene `target` en `test-linux`/`coverage` y `test-macos` sin `target`. Coste en `#139` (primer `pipeline`): `restore 20s 700 MiB` + `save 235s NTFS`. Beneficio sostenido desde `#140`: `cargo test` con `target` heredado + `sccache 88%` reduce `compile 333s → 200-220s`, **neto `~120s` por `pipeline`** sin perder la triple puerta `docs/BUILD.md:215`.

### Cambiado

- `ci`: `test-windows` reintroduce `target-v2 test` (`cargo_restore_caches:392` + `cargo_save_target:464`) coherente con `test-linux:315` heterogéneo — `.circleci/config.yml:392,464`.

## [0.18.14] — 2026-08-31

`v0.18.13` (`22.4m`) mostró que `sccache --start-server` con `SCCACHE_SERVER_PORT=4226` **empeoró** el pipeline: `test-windows 412s→622s` `+210s` y `build-windows 414s→663s` `+249s`, total `+5m32s` `+33%` vs `v0.18.12 16.9m`. El server vive en el `setup` step del job y muere con él; `proc-macro` y `build scripts` no comparten objetos con el `cargo` principal. Esta patch revierte `sccache server` dejando solo el setup original (`RUSTC_WRAPPER=sccache`, `SCCACHE_DIR`, `CARGO_INCREMENTAL=0`); `v0.18.12` 16.9m sigue siendo el óptimo medido con `triple puerta` `docs/BUILD.md:215` intacta.

### Cambiado

- `ci`: revierte `sccache --start-server` y `SCCACHE_SERVER_PORT=4226` de `sccache_setup_unix/windows`; vuelve a setup original sin server — `.circleci/config.yml:241-245,323-328`.

## [0.18.13] — 2026-08-31

`v0.18.12` (`16.9m`) confirmó que el cuello es `compile` puro, no `I/O` de caché: `test-windows 333.5s` `cargo test` y `build-windows 244.5s` `cargo build --release`. Esta patch arranca `sccache --start-server` con `SCCACHE_SERVER_PORT=4226` tras `sccache_setup_unix/windows` para que todos los `rustc` del job compartan objetos en RAM en vez de disco, evitando latencia de `~1ms` por objeto y permitiendo `hit 90%+` entre `proc-macro` y `bin`; ahorra `~30-50s` en `build-windows` por `hit` adicional y `~10s` en `test-windows`.

738611f6ab4660d0126c4efa2ce0ac5f25b3e4fd

### Corregido

- fix(ci): quitar sccache --status que rompe sccache 0.8.2

## [0.18.12] — 2026-08-31

`v0.18.11` (`15.8m`) eliminó el envenenamiento `sccache 107 B` pero `test-windows 510s` aún paga `save 1.1 GiB 57s` sin beneficio neto (`build 371s` ya hereda `1.1 GiB` del `pipeline` anterior). Esta patch omite `sccache_save_cache` por completo en `test-*`/`coverage`/`validate`/`publish-metadata` y deja solo `build-*` `841,1051,1180,1343` con `save` para alimentar el siguiente `pipeline`; `test-*` restauran el `1.1 GiB` del `pipeline` anterior, ahorra `~57s` en `test-windows` y `~30s` en `test-linux`/`macos` y debería acercar el `wall-clock` al óptimo `v0.18.8 13.9m` con `triple puerta` intacta.

### Cambiado

- `ci`: `test-linux/windows/macos`, `coverage`, `validate-licenses`, `validate-changelog` y `publish-metadata` ya no guardan `sccache`; solo `build-linux-x64/arm64`, `build-windows-x64` y `build-darwin-arm64` lo guardan — `.circleci/config.yml`.

## [0.18.11] — 2026-08-31

`v0.18.10` (`17.1m`) mostró que revertir `sccache_save_cache_conditional` solo en `test-*` arregla `build-windows` (`10.2m→5.0m`) pero `test-windows` pasa a `670s 11.2m` por `save 1.1 GiB 57s` sin beneficio. El condicional en `coverage/validate` también añade complejidad sin aportar (`save 1 GiB` ahí no envenena `build`). Esta patch elimina `sccache_save_cache_conditional` por completo — `sccache_save_cache` incondicional en `test-*`/`coverage`/`validate`/`publish-metadata` — volviendo a `heterogéneo puro` `8a94363+9116480` que dio `13.9m` con `triple puerta` intacta y `sccache` no envenenado.

### Corregido

- `ci`: `sccache_save_cache_conditional` removido, `coverage/validate/publish-metadata` vuelven a `sccache_save_cache` incondicional — `.circleci/config.yml:610,642,665,1608`.

## [0.18.10] — 2026-08-31

`v0.18.9` (`19.8m`) mostró `test-windows` con `hit 88.77%` vaciando `1.1 GiB→107 B` y `build-windows` restaurando `107 B 53ms` con `miss 100%` compilando `458s` vs `178s` previos, llevando `build 10.2m` vs `5.5m`. Esta patch revierte `sccache_save_cache_conditional` a `sccache_save_cache` incondicional en `test-linux/windows/macos` — `test-*` alimentan `build` del mismo `workflow` y no deben condicionar — mantiene condicional solo en `coverage/validate` donde no alimenta `build`, restaurando `build 5.5m` y `workflow ~14m` sin perder el ahorro `heterogéneo`.

### Corregido

- `ci`: `test-linux/windows/macos` vuelven a `sccache_save_cache` incondicional para no envenenar `build-windows` (`107 B`→`1.1 GiB`), `coverage/validate` mantienen condicional `85%` — `.circleci/config.yml:390,464,536`.

## [0.18.9] — 2026-08-31

`v0.18.8` (`13.9m`) equilibró `test-linux` con `target` (`195s`) y `test-windows` sin `target` (`413s`), pero `docs/BUILD.md` seguía describiendo cacheo uniforme, `SKILL.md` permanecía en `0.18.6` con pipeline homogéneo, `CASK` limpiaba `Chatterbox` muerto y `CONTRACT` prometía `faster-whisper` inexistente, y `THIRD-PARTY-LICENSES` declaraba `0.18.1`. Esta patch corrige todos los drifts documentales y de comentarios inline a la realidad heterogénea `0.18.8` y añade guard `sccache 85%`/`CASK zap` para que la suite falle si regresa, dejando `AGENTS.md` con política `timeout 300s` para `cargo test --all`.

### Corregido

- `docs`: `BUILD.md` heterogéneo `target-v2` solo `linux/coverage` + `sccache_save_cache_conditional 85%`, `SKILL.md` `0.18.6→0.18.8`, `CASK` `Chatterbox→Qwen/parakeet/opus-mt/xet`, `CONTRACT`/`commands` purga `faster-whisper`/`Chatterbox` — `docs/BUILD.md:320, SKILL.md:19, xtask:27`.
- `ci`: `AGENTS.md`/`CLAUDE.md` política `timeout 300s` para `cargo test --all` vs `120s` por defecto — `AGENTS.md:151`.
- `tests`: `xtask` `11/11` con `test_cask_zap_no_chatterbox` y `test_pipeline_heterogeneo_y_sccache_condicional` que afirman `pipeline` heterogéneo y `zap` real — `crates/xtask/src/main.rs:871`.

## [0.18.8] — 2026-08-31

`v0.18.7` (`14m36s`) mejoró `test-windows` (`-2.5m`) al quitar `target`, pero `test-linux` empeoró (`+57s`) por `hit Rust 15% 230 miss` sin `target` — `restore 8s` barato en `docker ext4` ahorra `50s` de `compile`. Esta patch heterogeneiza: reintroduce `target-v2` solo en `test-linux/coverage` donde `coste < beneficio`, mantiene `registry+sccache` en `test-windows/macos` donde `upload 235s NTFS` domina, equilibrando ambos sin tocar validaciones.

### Cambiado

- `ci`: heterogeneiza `target` — `test-linux`/`coverage` restauran `target-v2 test/cov` `8-15s`, `test-windows/macos` quedan `registry+sccache` — ` .circleci/config.yml:315,523`.

## [0.18.7] — 2026-08-31

El pipeline `v0.18.6` (#111 `17m26s`) mostraba `test-windows` como cuello con `9m53s` (`56%` del total) por el artefacto derivado `target` (`770 MiB restore` + `831 MiB save` `235s` `NTFS`) que duplicaba `sccache` (`1.0 GiB`, `82-97%` hit) y contenía `first-write-wins` entre los 3 `test-*` paralelos. Esta patch elimina `target-v2` de `test-*/coverage/validate` y deja solo `registry+sccache` content-addressed, coherente con el `hit-rate` ya medido y sin tocar la triple puerta ni los gates de licencias; `build-*` conservan `target-v2-full` para `release`.

### Cambiado

- `ci`: elimina `target` cache de `test-linux/windows/macos`, `coverage` y `validate`, deja `cargo registry + sccache` (`1 GiB`) como única caché de compilación en `test` — ` .circleci/config.yml:140,315,394,456,518`.

## [0.18.6] — 2026-08-30

La limpieza manual de `hub` sin `xet` dejaba `shard-cache` huérfano y el siguiente `setup` marcaba éxito en `1s` con `parakeet` solo `vocab.txt` y `blobs/*.incomplete`, validado como `is_provisioned` y `doctor ok` falso que derivaba en `daemon_unreachable`; además `cleanup`/`uninstall` dejaban `daemon.pid` vivo y no purgaban `xet`. Esta patch endurece la provisión a validación por ficheros críticos y atomicidad con rollback, purga `hub+xet` y detiene el daemon en `cleanup`/`uninstall` en Windows, Linux y macOS, y refina la skill E2E a purga inicial desde cero para un gate determinista.

### Corregido

- `store`: `is_provisioned` exige ficheros críticos `MODEL_FILE_PATTERNS` con `size>0` y `ensure_downloaded` valida/rollback de `snapshot`+`blobs` — `crates/avi-store/src/lib.rs:529,636`.
- `store`: `xet_cache_dir` y `remove_xet_cache` (+ `locks`) para coherencia `hub`/`xet` — `crates/avi-store/src/lib.rs:446,618`.
- `cli`: `cleanup`/`uninstall` paran daemon graceful `5s` + `remove_daemon_pid_file` y purgan `hub+xet+temp` — `src/main.rs:1387,1471`.
- `skill`: `test-windows-e2e-as-final-user` `0.18.6` con `0a Limpieza inicial` desde cero y `xet` — `.claude/skills/test-windows-e2e-as-final-user/SKILL.md`.
- `docs`: `SELF-HOSTED-INSTALL.md` con desinstalación `hub+xet+daemon` y contrato `install → setup reintentable`.

## [0.18.5] — 2026-08-30

El daemon instalado quedaba en `warm_failed` con `No está provisionado` y simulaba cuelgue al lanzarse desde un `CWD` distinto al `install_dir`, porque `resolve_binary` solo miraba `<cwd>/vendor` y `PATH` y no `<exe_dir>/vendor` donde vive `qwen_tts.exe` vendido; además el skill `test-windows-e2e-as-final-user` prescribía `daemon start` con pipe capturado (`| Out-String`/`Start-Job`) que hereda el write-end y deja al padre colgado 10s. Esta patch corrige la resolución a `env → exe_dir/vendor → cwd/vendor → PATH/HF` (con fallback HF para `qwen3-tts-0.6b`) y el skill a lanzamiento detached sin pipe con `Start-Process` y poll de `/health`, desbloqueando `warm: warm` desde cualquier `CWD` sin `QWEN3_TTS_BIN`.

### Corregido

- `tts`: resuelve `qwen_tts` y modelos `qwen3-tts-0.6b{,-base}` relativo a `current_exe` antes que `cwd` y añade fallback HF para `qwen3-tts-0.6b` — `crates/avi-tts/src/lib.rs:151-176,182-240,253-262`.
- `skill`: corrige drift en `test-windows-e2e-as-final-user` — launch detached con `Start-Process` sin pipe y `RedirectStandardOutput` + poll `/health`, overview a `0.18.5` y constraint contra pipe capture — `.claude/skills/test-windows-e2e-as-final-user/SKILL.md`.

## [0.18.4] — 2026-08-30

El pipeline `v0.18.3` (#100) finalizó en `success` con los cachés `tts-v1`/`ort-v1` guardados correctamente, pero el step `Generar .engine-cachekey` emitía tres líneas `File not found - *.c` por el sombreado del `find` de Windows (`System32`) sobre el de MSYS2 y el uso de `xargs` sin `-r`. Esta patch fuerza `/usr/bin/find` + `/usr/bin/sort` + `xargs -r` para un agregado silencioso y determinista, eliminando el ruido sin alterar la clave.

### Corregido

- `ci`: elimina ruido `File not found - *.c` en `Generar .engine-cachekey` forzando `/usr/bin/find`/`sort`/`xargs -r` — `.circleci/config.yml:844`.

## [0.18.3] — 2026-08-30

El pipeline `build-all` en `v0.18.2` (#97, 17m31s) estaba dominado por `build-windows-x64` (10m08s) y por una doble ejecución encadenada de la suite en `coverage` (4m33s) que mantenía el gate en 5m56s, además de dos pasos sin caché en Windows que re-descargaban ONNX Runtime y recompilaban el motor TTS en cada tag. Esta patch corrige la cobertura para rehusar los `.profraw` con `cargo llvm-cov report` y añade dos cachés con claves estables (`ort-v1` por `ort_version` y `tts-v1` por `.engine-cachekey` + pines de toolchain), reduciendo el wall a ~13m50s sin invalidar cachés `v2` vigentes y sin tocar `sccache`/`CARGO_INCREMENTAL`.

### Cambiado

- `ci`: corrige doble ejecución en `coverage` — `cargo llvm-cov report` en vez de segunda corrida completa (`273199` → ~3m50s, -~25s de wall) — `.circleci/config.yml:540`.
- `ci`: cachea `ort-bundle` con `ort-v1-win-x64-<< pipeline.parameters.ort_version >>` y guarda tras el bundling, con guarda `Test-Path onnxruntime.dll` — `.circleci/config.yml:884`.
- `ci`: cachea `qwen_tts.exe` con `tts-v1-{{ arch }}-gcc<<...>>-ob<<...>>-{{ checksum ".engine-cachekey" }}` y generación determinista de `.engine-cachekey` — `.circleci/config.yml:844`.
- `ci`: parametriza `ORT_VERSION` en los 4 builds vía `pipeline.parameters.ort_version` — `.circleci/config.yml:1077,1206,1370`.
- `docs`: actualiza `BUILD.md` con matriz de invalidación para `ort-bundle`/`tts` y pines reproducibles.

## [0.18.2] — 2026-08-28

La auditoría sistémica post-`v0.18.1` (pipeline #96 verde) reveló divergencia entre la documentación y el binario Rust: `speech synthesize` prometía flags `compute-backend` y métricas `t3_time` inexistentes, `voice clone` documentaba modo daemon sin implementación, `DAEMON.md` describía `FastAPI/uvicorn` legacy, y guías de validación referenciaban artefacto `setup.exe` y ejemplos `0.15.1`. Esta release sincroniza la doc al código verificado (`src/main.rs`, `crates/avi-daemon`), implementa el despacho `voice clone` 3-modos decidido y restaura `push-to-talk` en `transcribe/dub`, sin reintroducir superficie Python/Chatterbox.

### Corregido

- `src/main.rs:470` `voice clone` ahora respeta `--daemon/--no-daemon` (3 modos, `ForceDaemon` → `DaemonUnreachable` si no hay daemon, `Auto` con aviso de modelo caliente).
- `src/main.rs:681,937` `speech transcribe`/`dub` permiten `--mic` sin `--duration` en TTY (push-to-talk), exigen `--duration` solo sin TTY.
- `THIRD-PARTY-LICENSES.md:88` `0.13.0` → `0.18.1` y `README.md:103`/`docs/DESIGN.md:84` `0.15.1` → `X.Y.Z` placeholder.

### Cambiado

- `docs/CLI/CONTRACT.md:167` y `USAGE.md:177` corrigen contrato `speech synthesize/say` al payload real (`status/audio_path/voice`) y eliminan flags inexistentes.
- `docs/CLI/commands/DAEMON.md` reescrito a `Axum` (5 subcomandos, `/health`, `spawn_background` con `CREATE_NO_HANDLE_INHERIT`).
- `docs/MANUAL-VALIDATION.md:15` y `docs/GOAL.md:162` artefactos `setup.exe` → `zip/tar.gz`; `docs/BUILD.md:414` documenta `log on drift` de gcc (`v0.17.1`); `docs/CLI/README.md:34,79` y `CLAUDE.md:145` referencias muertas.

> **Nota de corrección:** la entrada anterior afirmaba que `push-to-talk`
> quedó «restaurado» en `--mic` sin `--duration` con TTY. Eso era falso: la
> validación dejaba pasar el caso, pero no existía implementación de
> push-to-talk y el proceso terminaba en panic (`duration.expect(...)`). La
> implementación real de push-to-talk —con el techo
> `AVI_PUSH_TO_TALK_MAX_SECS` y aviso mínimo por stderr— se entrega recién en
> «[No publicado]»; esta entrada histórica no se reescribe.

## [0.18.1] — 2026-08-28

El job `test-windows` fallaba de forma determinista en `daemon_status_coincide_con_fixture` con `panic` en `read_to_string` del `tempfile`, solo en `win/server-2022`, mientras `test-linux` y `test-macos` pasaban. La causa no estaba en `daemon status` sino en el harness `tests/cli_golden.rs:run_json`: `File::create` trunca sin atomicidad y, con la resolución gruesa de `SystemTime` en Windows más `cargo test` en paralelo, dos hilos generaban el mismo `tmp` y el `remove_file` de uno borraba el del otro. Esta patch reemplaza la creación por `OpenOptions::create_new(true)` (`O_CREAT|O_EXCL`) con reintento atómico, garantizando exclusión del SO sin añadir dependencia ni sobreingenierizar el harness.

### Corregido

- `tests/cli_golden.rs:run_json` pasa de `File::create` a creación atómica `O_EXCL` con contador y reintento en `AlreadyExists`, eliminando la carrera de `tempfile` que hacía fallar `daemon_status` solo en Windows.

## [0.18.0] — 2026-08-28

El checksum que formaba la clave exacta de las cachés de `cargo registry` y
`target/` en CI incluía la versión del propio crate dentro de `Cargo.lock`.
Como cada release bumpea esa versión, la clave cambiaba en cada corte aunque
las dependencias no variaran: nunca había acierto exacto entre releases y todo
dependía de un fallback por prefijo frágil, anclado a una caché vieja y casi
vacía, que forzaba recompilación en frío de las dependencias nativas pesadas y
builds de decenas de minutos. Esta release deriva la clave de un `Cargo.lock`
normalizado (versión del crate neutralizada) generado por un transform de texto
(`perl`, en `shell: bash`) en el primer step de `cargo_restore_caches`, y re-keya
`registry` y `target/` a un namespace limpio `v2`:
la clave exacta se vuelve estable entre releases y solo cambia ante cambios
reales de dependencias, restaurando el reuso de caché de forma predecible.

### Cambiado

- Deriva la clave de caché de `registry`/`target/` de un `Cargo.lock`
  normalizado (versión del crate neutralizada, generado por un transform de
  texto `perl` en vez de compilar `xtask` desde cero) en vez del `Cargo.lock`
  crudo, re-keyando ambas familias a `v2`; `toolchain`/`msys2`/`sccache`
  permanecen en `v1`.

## [0.17.1] — 2026-08-28

El guardrail de versión de gcc en el job `build-windows-x64` abortaba el build cuando la versión que `pacman -Sy` instalaba desde MSYS2 UCRT64 difería del pin declarado. Como `pacman -Sy` sincroniza siempre la versión vigente mientras el pin es una constante fija, cada avance de gcc upstream rompía el release y obligaba a un bump manual del parámetro para desbloquearlo. Esta release cambia el comportamiento a "log on drift": ante un desfase se advierte y se continúa, tomando la versión realmente instalada como fuente de verdad de la evidencia auditable de la GCC Runtime Library Exception, eliminando el mantenimiento manual obligatorio sin perder trazabilidad del compilador.

### Cambiado

- El bootstrap de MSYS2 en `build-windows-x64` ya no aborta cuando gcc difiere del pin declarado: registra una advertencia y continúa, usando la versión instalada como evidencia RLE. El pin se conserva como referencia esperada y clave de caché.

## [0.17.0] — 2026-08-28

El motor TTS `qwen_tts` se producía de forma inconsistente: los tres jobs Unix de CircleCI compilaban desde fuente con un bloque triplicado idéntico, mientras que Windows no compilaba y arrastraba un binario precompilado versionado en git (`vendor/qwen3-tts/qwen_tts.exe`, 33 MB) de origen opaco. Esta release unifica la producción del motor tras una única interfaz `cargo run -p xtask -- build-engine --self-test`, usada por los cuatro jobs de build: elimina la triplicación, hace que Windows compile fresco desde fuente, centraliza la política SIMD y convierte a `xtask` en la fuente única reutilizable por CI, dev local y documentación.

### Añadido

- Subcomando `xtask build-engine` (`--self-test`/`--simd`/`--jobs`) como driver uniforme de compilación del motor en las 4 plataformas, encapsulando el mecanismo por SO (Unix: `make`; Windows: `mingw32-make` con entorno UCRT64 augmentado) — `crates/xtask/src/main.rs`.

### Cambiado

- CI: los tres bloques Unix de compilación del motor se colapsan en un único step; `build-windows-x64` aprovisiona MSYS2 pineado + cacheado y compila el motor desde fuente — `.circleci/config.yml`.
- Baseline SIMD portable en ARM64 (aarch64): la rama ARM del `Makefile` honra `SIMD` con default `-march=armv8-a` (antes `-march=native`, que acoplaba el binario a la microarquitectura del runner y arriesgaba `SIGILL` en CPUs más antiguas) — `vendor/qwen3-tts/Makefile`.

### Notas de release

- El binario del motor deja de versionarse: `vendor/qwen3-tts/qwen_tts.exe` fue eliminado del árbol y **purgado del historial de git** (reescritura con `git filter-repo` + force-push a `main`). Los clones y ramas existentes deben re-clonar o rebasarse sobre el nuevo historial.

## [0.16.0] — 2026-08-27

Esta release corrige tres defectos de empaquetado que bloqueaban la validación E2E del daemon en Windows: onnxruntime.dll fallaba con ERROR 1114 por runtime VC++ VS2017 incorrecto, qwen_tts.exe ausente del release zip, y ruta del modelo STT CWD-relative vacía en vez del cache HuggingFace. El bump también elimina artefactos de sesión (prompt de continuidad desplazado, script de humo temporal).

### Corregido

- CRT: fuente de VC++ runtimes desde onnxruntime-win-x64 zip (`Microsoft.VC14[34]\.CRT` = VS2022+) en vez de VS Redist/System32 (VS2017 14.16 → ERROR 1114 en onnxruntime.dll).
- `qwen_tts.exe`: paso de empaquetado que copia `vendor/qwen3-tts/qwen_tts.exe` al stage del release.
- Ruta modelo STT: `ModelStore::model_dir("parakeet-tdt-v3")` (HF cache) en lugar de `models/parakeet-tdt-v3` CWD-relative; eliminada const muerta `STT_MODEL_DIR` en `src/main.rs` y `crates/avi-daemon/src/lib.rs`.
- `crates/avi-store/src/lib.rs`: eliminada función `model_dir()` asociada duplicada (error de compilación preexistente).
- `crates/avi-stt/src/lib.rs`: guards de tests Parakeet verifican existencia de `nemo128.onnx` (skip limpio en vez de panic).

### Cambiado

- `docs/session.md` eliminado — el prompt de continuidad vive en `.claude/continuity-prompt.md` por contrato del skill.
- `_smoke.ps1` eliminado — script de humo temporal tras validación end-to-end del daemon.

## [0.15.2] — 2026-08-27

La auditoría del 2026-08-27 contrastó el ground truth Rust 0.15.1 (Qwen3-TTS 0.6B + Parakeet TDT v3 int8 `ort` + CTranslate2 `ct2rs` + `cpal` + `tar.gz/zip`) contra 17 documentos y halló 20 drifts: `docs/BUILD.md` describía `whisper.cpp/GGUF` y `libclang` incondicional, `docs/DESIGN.md` diagramaba `whisper.cpp` en 0.10.7, `docs/CLI/CONTRACT.md` citaba rutas Python inexistentes y `SECURITY.md` modelaba `PyPI`. Esta patch reescribe cada documento al estado canónico sin notas históricas, condiciona `libclang` a `native-translation/full` y limpia artefactos `AppImage/PyInstaller`.

### Corregido

- `docs/BUILD.md`, `docs/DESIGN.md`, `docs/CLI/CONTRACT.md`, `SECURITY.md`, `USAGE.md`, `README.md`, `docs/GOAL.md`, `docs/MANUAL-VALIDATION.md`, `CONTRIBUTING.md`: sincronizados al stack Parakeet/`ct2rs`/`cpal` 0.15.1 y pesos `~9GB` base.
- `.circleci/config.yml`, `.cargo/config.toml`, `.gitignore`, `docs/DISTRIBUTION.md`, `docs/SELF-HOSTED-INSTALL.md`: comentarios y artefactos `whisper/AppImage/patchelf` a `ct2rs/ort`.

### Eliminado

- `.npmignore` (23 líneas) — reglas `src/tests/docs/.circleci` del canal `npm` retirado en Fase 7.

## [0.15.1] — 2026-08-27

El `cargo xtask release` anterior mutaba antes de validar el rango, dejando el working tree a medio bumpear cuando el rango estaba vacío. Este patch hace el corte atómico en ejecución —pre-valida árbol limpio y `v{last}..HEAD` antes de tocar archivos— y refina la skill `/release` para ser descubrible pero exigir confirmación explícita antes de `tag/push`.

### Corregido

- `crates/xtask/src/main.rs`: pre-validación atómica en `Commands::Release` que aborta sin mutar si el árbol está sucio o el rango `v{last}..HEAD` está vacío.
- `.claude/skills/release/SKILL.md`: descripción ampliada para descubrimiento ante `pipeline de tag fallido` y gate de confirmación explícita antes de bump/tag/push.

## [0.15.0] — 2026-08-27

El corte manual exigía tres acciones desacopladas (bump, regeneración de `SOURCE-OFFER.md` y `push --tags`) que se olvidaban y forzaban re-tagueos (pipelines `v0.13.0`/`v0.14.0` fallidos). Esta minor vuelve atómico el bump dentro de `cargo xtask release` —incluida la oferta GPLv3— y guía el flujo vía skill `/release`, eliminando la causa raíz de los re-tagueos.

### Añadido

- `crates/xtask/src/main.rs`: `bump_version` ahora escribe `SOURCE-OFFER.md` vía `render_source_offer` en la misma transacción del bump; `release` lista el artefacto entre los generados.
- `.claude/skills/release/SKILL.md`: skill orquestadora que valida `X.Y.Z`, ejecuta `xtask release`, guía la curación de `TODO`, valida gates y ejecuta `commit`/`tag`/`push --tags`.

## [0.14.0] — 2026-08-27

Incorporación del subcomando `cargo xtask release X.Y.Z` que une atómicamente el
bump de versión (src/main.rs, Cargo.toml, Cargo.lock, cli_version.json) con el
corte del borrador de CHANGELOG.md, pre-rellenado desde `git log` y dejado con
marcadores `TODO: curar` para que el humano cierre la narrativa editorial sin
reescribir desde cero. Añadido el job `validate-changelog` en CircleCI como
defensa temprana ante un tag creado sin su sección de CHANGELOG.

### Añadido

- `crates/xtask/src/main.rs`: subcomando `release X.Y.Z` con `bump_version`
  (regex dirigido, conserva el patrón de `get_version()`) y `scaffold_changelog`
  (último tag vía `git describe`, commits con `git log --pretty=format` y cuerpo
  parseado para extraer `Resumen de cambios:`; sección `## [X.Y.Z] — fecha`,
  entrada en el TOC y definición de enlace al final).
- `crates/xtask/src/main.rs`: subcomando `changelog --check` que falla con
  mensaje explícito si falta la sección `## [X.Y.Z]` para la versión de
  `Cargo.toml`.

### Cambiado

- `docs/RELEASING.md`: el prerequisito de corte manual del CHANGELOG se
  reemplaza por `cargo run -p xtask -- release X.Y.Z`.
- `.circleci/config.yml`: job `validate-changelog` requerido por los 4 builds;
  el `awk` de `publish-release` se mantiene como segunda barrera.

## [0.13.0] — 2026-08-27

Fix estructural del arranque del daemon: readiness inmediato tras enlazar el
puerto y warmup en segundo plano, desacoplando *readiness* (enlazado + motor
construido) de *warm* (pre-calentamiento). Elimina de raíz el acoplamiento
`warmup→bind` que retrasaba el `bind` hasta terminar una síntesis TTS real.

### Cambiado

- `crates/avi-daemon/src/lib.rs`: `run_daemon_server` enlaza el `TcpListener`
  antes del warmup; el warmup real corre en `tokio::task::spawn_blocking` sin
  bloquear el arranque. Un warmup fallido degrada (`warm_failed`) pero no derriba
  el daemon: sigue sirviendo y la primera petición paga cold-start.
- `src/main.rs`: el sondeo de arranque (`await_daemon_ready`) espera solo a que el
  daemon sea alcanzable (spawn+bind acotado), sin el deadline dimensionado para la
  síntesis; `daemon status` expone el estado `warm` para diagnóstico.

### Añadido

- Estado `warm` (`warming`/`warm`/`warm_failed`, con `warm_error` cuando falla) en
  `DaemonState`, expuesto en `/health` y en `daemon status`.
- Los tres E2E de daemon (`daemon_start_exito`, `daemon_restart_rearma`,
  `daemon_status_running`) vuelven a la suite por defecto (des-ignorados) al dejar
  `start` de pagar síntesis real.

### Corregido

- Depuración de warnings de clippy en `avi-tts`, `avi-stt`, `avi-translation` y
  `xtask` (default y `--all-features`): `doc_lazy_continuation`,
  `needless_range_loop`, `field_reassign_with_default`, dead code, entre otros.

### Notas de release

- **BREAKING**: `/health` cambia de `{status:"healthy"}` a
  `{status:"ready", warm, engine}`. El único consumidor es el CLI raíz, alineado
  en el mismo release.

## [0.12.0] — 2026-08-27

Arranque en segundo plano fiable del daemon: se corrige el falso negativo de
`daemon start`/`restart` (el sondeo se agotaba antes de que el warmup en frío
terminara, devolviendo `daemon_unreachable` con el daemon sano) y se añade
`spawn_background` desacoplado del proceso padre, con el modelo Base de clonado
resuelto desde el snapshot HF de `setup --with-base`.

### Añadido

- `crates/avi-daemon/src/spawn.rs`: `spawn_background` (Stdio nulo +
  `DETACHED_PROCESS` en Windows, `setsid` en Unix) para desacoplar el arranque en
  segundo plano del proceso padre.
- `crates/avi-tts/src/lib.rs`: capa de resolución HF en `resolve_base_model_dir`
  para el modelo Base de clonado desde el snapshot descargado por
  `setup --with-base`.
- `crates/avi-store/src/lib.rs`: pin auditable del modelo Base
  `qwen3-tts-0.6b-base` verificado + test.

### Corregido

- `src/main.rs`: `daemon start`/`restart` esperan readiness contra un deadline por
  reloj de pared (techo 60 s, retorno inmediato al primer `/health` sano),
  eliminando el falso negativo `daemon_unreachable`; `daemon.pid` se persiste solo
  tras confirmar readiness (sin PID stale ante un warmup fallido).

### Notas de release

- Los E2E de daemon quedan `#[ignore]` en el CI por defecto (disponibles bajo
  `--ignored`); el modelo Base de clonado pesa ~2,5 GB.

## [0.11.3] — 2026-08-26

Aislamiento de caches por SO en CircleCI: `sccache`/`target`/`toolchain` OS-específicos para evitar 0% hits en Windows (40m → ~2m).

### Corregido

- `.circleci/config.yml:34-130`: claves `sccache-v1-{{ arch }}-...`, `target-v1-...`, `toolchain-v1-...` ahora incluyen `<< parameters.os >>` (linux/windows/macos).

## [0.11.2] — 2026-08-26

Sincronización de fixture dorada `version` tras bump `0.11.1` (el tag anterior falló por golden desactualizada).

### Corregido

- `tests/golden/cli_version.json:4` `0.11.0` → `0.11.2` para alinear con `const VERSION` y `Cargo.toml`.

## [0.11.1] — 2026-08-26

Reconciliación de residuos de la migración STT `whisper/GGUF` → **Parakeet TDT 0.6B v3** (post-0.11.0).

### Corregido

- `src/main.rs:1503-1504` (`doctor`): verificación de `whisper-gguf` ausente en `MODEL_REVISIONS` → `parakeet-tdt-v3`; `doctor` ya no reporta falso negativo en instalación sana.
- `tests/cli_golden.rs:354-368` y helpers: `wer_vs_texto` de `Ct2SttEngine` (`whisper-rs`) → `ParakeetEngine` (`ort`); `whisper_model_disponible()` → `parakeet_model_disponible()` y skips actualizados — `cargo test --features native-stt` vuelve a compilar.

### Documentado

- `README.md:45,132,219-220`, `USAGE.md:120,260,329,563,606,814,925,999`, `CONTRIBUTING.md:23`, `.cargo/config.toml:11-15`, `THIRD-PARTY-LICENSES.md:27`: descripciones, tablas y comentarios de `whisper/GGUF` → `Parakeet TDT v3`.

## [0.11.0] — 2026-08-26

Motor de transcripción STT migrado de `whisper-rs`/`whisper.cpp` (formato GGUF)
a **Parakeet TDT 0.6B v3 int8** vía ONNX Runtime (feature `native-stt`, opt-in).
El crate `ort` opera en modo `load-dynamic`: la librería ONNX Runtime se empaqueta
junto al binario en los artefactos de release, manteniendo la app autocontenida.

### Añadido

- Motor STT nativo Parakeet TDT 0.6B v3 int8 (`crates/avi-stt/parakeet.rs`) sobre
  `ort =2.0.0-rc.13` ↔ ONNX Runtime 1.28.0 en modo `load-dynamic` (carga la
  librería dinámica en runtime desde el directorio del binario). Pipeline
  `nemo128 → encoder → decoder_joint` con decodificador TDT greedy; la salida
  `encoder_outputs` se consume con layout `[B, 1024, T']` sin transponer,
  `targets`/`target_length` como int32, y los estados LSTM del predictor se
  indexan por nombre `output_states_1`/`2`. Guardia heurística de idioma
  (`detectar_idioma`, `EN-SOSPECHOSO`) y campo aditivo `language_warning` en
  `/transcribe`.
- CLI raíz (`src/main.rs`): `speech transcribe`/`speech dub` usan ParakeetEngine
  in-process; Parakeet no necesita chunking VAD (RTF ~0.11 lineal sobre audio >22 s).
- Empaquetado de la librería ONNX Runtime 1.28.0 junto al binario en los cuatro
  jobs de build de CircleCI (`onnxruntime.dll` / `libonnxruntime.so` /
  `libonnxruntime.dylib` según plataforma). En Windows se incluyen además las
  DLLs del runtime VC++ (`vcruntime140.dll`, `vcruntime140_1.dll`, `msvcp140.dll`)
  para que la app sea autocontenida sin exigir el Visual C++ Redistributable.
- `crates/avi-store`: `MODEL_REVISIONS` → `parakeet-tdt-v3`
  (sha `8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce`).

### Cambiado

- `crates/avi-stt/Cargo.toml` y `crates/avi-daemon/Cargo.toml`: `whisper-rs`
  eliminado; feature `native-stt = ["dep:ort"]` (off por defecto).
- Docs: `docs/BUILD.md` documenta el consumo de ONNX Runtime vía `load-dynamic`
  y su empaquetado en release; el drift documental legacy en `docs/CLI/` y
  `docs/DAEMON-MODE.md` se preserva (subsistema Python).

### Notas de release

- WER real ~0.08–0.21 sobre corpus de voz sintética (umbral de paridad ≤0.25);
  el fixture `whisper_sample` (saludo breve) se emite en inglés y dispara la
  guardia de idioma → `EN-SOSPECHOSO`.
- `native-stt` es **opt-in**: `cargo build --release --features native-stt`;
  el build featureless no compila ONNX Runtime (R1 — tests/CI sin C++).

## [0.10.7] — 2026-08-24

Optimización de la infraestructura de CI (CircleCI). No hay cambios de contrato
ni de comportamiento del CLI ni del binario distribuido: los `build-*` siguen
compilando con `--features full` y el gating de los engines nativos es idéntico.
Los artefactos son funcionalmente idénticos a 0.10.6.

### Cambiado

- **Clave de caché `target` discriminada por variante de feature set**
  (`test`/`full`/`cov`): la clave `target-v1-…` codificaba arquitectura,
  toolchain y `Cargo.lock`, pero no el feature set, de modo que los jobs
  featureless (`test-linux`, `coverage`) y los `build-*` con `--features full`
  colisionaban en amd64 sobre una clave inmutable (first-write-wins). El job
  featureless ganaba la carrera y dejaba un `target/` sin C++ que obligaba al
  build a recompilar ~275 crates y los tres stacks C++ desde cero (pipeline #15:
  `build-linux-x64` 17m26s, `build-windows-x64` 38m56s vs `build-linux-arm64`
  1m20s). Cada familia de job restaura y guarda ahora su propia clave, y de paso
  el `target/llvm-cov-target` de `coverage` persiste bajo clave propia (antes
  nunca se cacheaba). La clave de registry (`cargo-v1-…`) permanece sin variante.
- **`sccache` como `RUSTC_WRAPPER` con directorio cacheado por arquitectura**:
  los objetos Rust se reutilizan por contenido entre corridas y variantes,
  sobreviviendo a bumps de `Cargo.lock` que invalidan `target/`. Envuelve
  `rustc`, no las builds CMake de whisper.cpp/CTranslate2; `sccache --show-stats`
  deja el hit-rate visible en el log. `CARGO_INCREMENTAL=0` acompaña al wrapper.
- **Caché de toolchain (`~/.rustup`, `~/.cargo/bin`)**: los executors
  Windows/macOS dejan de reinstalar el toolchain con rustup-init en cada corrida
  y `coverage` restaura `cargo-llvm-cov` en vez de recompilarlo desde fuente.

### Añadido

- **Workflow `branch-checks` de feedback temprano en rama**: un job `lint`
  (`cargo fmt --check` + `cargo clippy` sin features) y `test-linux` corren en
  pushes de rama, rompiendo el anti-patrón por el que el contrato tags-only
  difería todo el feedback al momento de etiquetar. El workflow `build-all`
  permanece tags-only e intacto como única puerta del release.

## [0.10.6] — 2026-08-24

### Cambiado

- **Engines nativos ahora opcionales tras Cargo features** (`native-stt` y
  `native-translation`, off por defecto): `whisper-rs` (whisper.cpp) y `ct2rs`
  (CTranslate2 + oneDNN) pasan a dependencias opcionales, de modo que
  `cargo test` y `cargo llvm-cov` compilan la workspace sin C++. Los builds de
  release activan `--features full`, por lo que el binario distribuido conserva
  STT y traducción con comportamiento byte-idéntico: el gating es en tiempo de
  compilación, de coste cero en runtime. Con esto el job `coverage` deja de
  morir por `no_output_timeout` mientras compilaba en silencio los stacks
  nativos, desbloqueando la cadena de release.
- **CI reproducible**: la imagen `cimg/rust:1.96.0` queda fijada por digest en
  sus cuatro referencias y las claves de caché de registry y target incorporan
  `rust_version`, para no mezclar imágenes ni artefactos de toolchains distintos.

## [0.10.5] — 2026-08-11

### Corregido

- **Provisión del modelo de traducción es↔en fallaba siempre**: el snapshot
  de HuggingFace se descargaba con un `allow_patterns` que omitía
  `vocab.json`, archivo que `TransformersConverter` necesita para construir
  el `MarianTokenizer` del par opus-mt. Sin él, la conversión CT2 abortaba
  con `TypeError: expected str, bytes or os.PathLike object, not NoneType`.
  `allow_patterns` ahora incluye `vocab.json` y `tokenizer_config.json`,
  cubriendo ambas direcciones (es→en y en→es).
- **El instalador de Windows reportaba "Instalación completa" pese a que la
  provisión de modelos hubiera fallado**: `install-windows.ps1` invoca
  `setup` como proceso nativo, y PowerShell no aborta automáticamente ante
  un exit code distinto de cero de un `.exe` (a diferencia de los
  instaladores Unix, que ya abortaban por `set -eu`). `Invoke-AIVoiceInterConnectorSetup`
  ahora comprueba `$LASTEXITCODE` y advierte de forma reintentable en vez de
  reportar éxito, sin abortar la instalación del binario.

## [0.10.4] — 2026-08-10

### Corregido

- **`setup --uninstall` roto en instalaciones nativas de Windows**: el
  instalador Inno Setup se generaba con el `AppId={{E8A1B2C3-...}}` de doble
  llave final, que Inno Setup no escapa: la clave de desinstalación quedaba
  como `{E8A1B2C3-...}}_is1` y la búsqueda de `cli.py` no la encontraba,
  abortando con exit 7 pese a una instalación legítima (había que ir a
  Configuración → Aplicaciones). El `AppId` ahora cierra con una sola llave:
  la clave `{AppId}_is1` coincide y `setup --uninstall --yes` vuelve a
  desinstalar en un comando en las instalaciones futuras.
- **Tests de Windows frágiles al orden de selección (numpy + `sys.platform`
  parcheado)**: los tests que simulan Linux parcheando `sys.platform`
  (p. ej. `TestSetupUninstall`) podían importar numpy por primera vez dentro
  de esa ventana, y numpy 2.x llama `os.uname()` cuando `sys.platform` es
  `"linux"`, atributo inexistente en Windows: 8 tests fallaban con
  `AttributeError` al correr aislados (la suite completa lo enmascaraba por
  el caché de `sys.modules`). `tests/conftest.py` fija
  `NUMPY_MADVISE_HUGEPAGE=0` y la rama `os.uname` queda excluida de raíz.

## [0.10.3] — 2026-08-10

### Optimizado

- **Descarga del language pack es-mx-latam ~1 GB más liviana**: se elimina
  `s3gen_v3.pt` de `MODEL_ALLOW_PATTERNS`. El `.pt` era el mismo checkpoint
  del vocoder S3Gen que `s3gen_v3.safetensors` (~1.008 GB c/u) en formato
  duplicado, y el loader (`model_loader.py`) siempre prefería el safetensors,
  que ya incluye verificación de integridad en la carga. El fallback al `.pt`
  solo se activaba si el safetensors no existía en caché (no ante un archivo
  dañado), así que no aportaba robustez real. El modelo pasa de ~4 GB a ~3 GB;
  con `en` (~3 GB), el total descargado baja de ~8 GB a ~6 GB. `en` mantiene
  `ve.pt` + `ve.safetensors` (~5.4 MB c/u, tamaños menores): no se toca en
  este cambio.

## [0.10.2] — 2026-08-10

### Añadido

- **Descarga ligera de modelos con `allow_patterns`**: `setup` y el engine
  descargan solo los checkpoints de inferencia que el runtime consume, en vez
  del snapshot completo. `MODEL_ALLOW_PATTERNS` (`model_cache.py`) fija los
  archivos por modelo: `es-mx-latam` y `en` dejan de bajar las variantes T3
  no usadas del repo base (varios GB de ahorro), y los modelos de traducción
  opus-mt ya no descargan `tf_model.h5` (~298 MB) ni `flax_model.msgpack`
  (~296 MB), que la conversión CT2 nunca consume.

## [0.10.1] — 2026-08-10

### Corregido

- **`speech transcribe --mic` roto por dependencia ausente**: `miniaudio`
  (backend único de captura de micrófono, CFFI) se añadió en su día solo a
  `requirements.txt` y a los hooks de PyInstaller, pero no a `pyproject.toml`
  (fuente única de runtime), por lo que los lockfiles nunca lo incluyeron y el
  comando fallaba con `ModuleNotFoundError` en producción (los tests usan
  dobles). Se declara `miniaudio>=1.71` en `pyproject.toml` y se regeneran los
  lockfiles: el venv vuelve a instalar `miniaudio==1.71` y la captura queda
  verificada funcionalmente (enumeración de micrófonos y grabación real).
  Bonus de la regeneración: `requirements-lock-linux-cpu.txt` ya no arrastra
  entradas win32/darwin (se generaba con `--universal` en vez del comando
  linux con `--python-platform`).

## [0.10.0] — 2026-08-09

### Añadido

- **`speech dub`, la composición voz→voz en un comando dedicado**: transcribe
  la entrada hablada (`--audio`/`--mic`, mutuamente excluyentes y exactamente
  una requerida), traduce si `--source-language` difiere de
  `--target-language` y sintetiza y reproduce con la voz elegida.
  `say`/`synthesize` no cambian: siguen siendo texto→voz con `--text`
  requerido. `speech transcribe` gana `--daemon`/`--no-daemon` (despacho de
  tres modos, como la síntesis); su `--json` conserva el shape `{text, source}`.
- **`TranscribeRequest` en el IPC del daemon, aditivo sin bump de
  `schema_version`**: `POST /transcribe` recibe las muestras PCM int16 en
  base64 (nunca rutas) y devuelve el texto; `schema_version` permanece en
  `"3"`. Un daemon de versión antigua (404 en `/transcribe`) se reporta como
  daemon inalcanzable (exit 5), sugiriendo actualizar el daemon o usar
  `--no-daemon`, sin degradación silenciosa.
- **Precarga opt-in del modelo de transcripción en el daemon**:
  `daemon start --with-stt` (simétrico a `setup --with-stt`) calienta
  `faster-whisper-small` en RAM con gate de provisión en disco (exit 4 si falta
  `setup --with-stt`), y `/health` lo reporta como `"transcribe:small"` en
  `model_loaded`.

## [0.9.1] — 2026-07-31

### Corregido

- **Doble emisión JSON en el canal `--json` (una clase de defecto, no un caso
  aislado)**: cuatro comandos (`doctor` y `daemon start/stop/restart`) violaban la
  promesa de `emit_json()` de «exactamente un objeto JSON por invocación»: emitían su
  payload y **luego** levantaban `CliError`, que `main()` traducía en un **segundo**
  objeto `{"error":{…}}` concatenado en stdout. El síntoma verificado: `doctor --json`
  con un FAIL escribía dos objetos JSON y reventaba el `JSON.parse` de cualquier
  consumidor programático. La raíz era doble: (a) el orden emit-then-raise en `daemon`
  (bug puro) y (b) un hueco de contrato en `doctor`, cuyo exit 1 es un **veredicto**
  (no un fallo), pero la arquitectura solo sabía salir con código ≠ 0 vía `CliError`,
  que siempre adjunta el objeto `error`.
- **Salida por veredicto como tercer formato del canal `--json`**: `main()` ahora honra
  un retorno entero ≠ 0 de un comando como `sys.exit(code)` sin emitir objeto `error`,
  preservando la invariante «ninguna salida no-cero fuera de `main()`». `doctor --json`
  con FAIL emite solo el reporte (`checks`, `failed`) y sale con 1; su ruta humana ya no
  duplica la línea de resumen en stderr.
- **`daemon start/stop/restart` levantan antes de emitir**: en fallo, cada subcomando
  emite solo el objeto `error` (vía `main()`) y sale con 5; en éxito, solo su payload de
  acción. Antes emitían el payload de acción incluso en fallo.

## [0.9.0] — 2026-07-31

### Cambiado

- **Cambio incompatible acumulado en los tres movimientos del rediseño**: recoge las tres rupturas de contrato que se consolidan en 0.9.0: (1) **desaparición del comando `speak`**, eliminado en el Movimiento 1 y reemplazado sucesivamente por `speech say` (Movimiento 2) y `speech synthesize` (Movimiento 3), sin que quede ningún alias de `speak` en la superficie de la CLI; (2) **remapeo de códigos de salida a enteros**, con las constantes `EXIT_*` en camelCase de `exit_codes.py` sustituyendo al antiguo sistema de nombres, y `main()` como único traductor de causas a enteros; (3) **clave `"error"` en los payloads `--json` del canal de error**, de modo que `main()` traduce toda salida no-cero a un objeto `{"schema_version","error":{"code","reason","message"}}` en stdout bajo `--json`, en lugar de dejar stdout vacío como ocurría con los errores de `speak`.

- **`voice clone` precomputa los conditionals en el momento de clonar**: antes el
  clonado solo validaba y copiaba los audios, y la preparación de la voz (cómputo
  de conditionals) se difería a cada síntesis — que, sin `conditionals.pt` en
  disco, la recomputaba **cada vez**. Ahora `voice clone` precomputa y guarda
  `conditionals.pt` al clonar, de modo que toda síntesis posterior los carga desde
  disco (latencia estable, sin sobrecosto en la primera reproducción). Con un
  daemon activo, el precómputo aprovecha el modelo caliente vía el nuevo endpoint
  IPC `POST /voices/precompute`; sin daemon, carga el modelo en modo directo.
- **`voice clone` ahora exige el modelo provisionado** (revierte el «clonado libre
  de modelo» de S2-15): el precómputo ejecuta el modelo, así que sin `setup`
  previo el comando aborta con exit 2. Un fallo del precómputo **no** aborta el
  clonado: la voz queda registrada con un aviso por stderr y sus conditionals se
  computan en la primera síntesis (red de seguridad on-the-fly conservada). El
  payload `--json` incluye la clave `precomputed`.

### Añadido

- **`peft` como dependencia directa**: se añade `peft>=0.13.0` a
  `pyproject.toml`. Con `peft` instalado, diffusers usa el backend PEFT
  en lugar de la clase legada `LoRACompatibleLinear`, eliminando el
  `FutureWarning` asociado desde la fuente (no a través de supresión).

### Corregido

- **Lista de warnings silenciados en `bootstrap.py`**: el filtro allow-list
  declaraba `(None, DeprecationWarning, r"^diffusers\.")` pero el warning
  real de diffusers es `FutureWarning`; la categoría errónea hacía que el
  filtro nunca lo alcanzara. Corregido a `FutureWarning`. Se añade una
  entrada para `torch.backends.cuda.sdp_kernel` (FutureWarning), advertencia
  deprecación de PyTorch que es transitiva vía chatterbox. El filtro usa un
  patrón de mensaje (`.*torch\.backends\.cuda\.sdp_kernel`) en lugar de un
  filtro por módulo, porque PyTorch usa un valor de `stacklevel` alto en ese
  warning que hace que el frame reportado sea `contextlib` y no un módulo
  `torch.*`. La entrada de LoRACompatibleLinear ya no necesita estar en la
  lista de supresión porque `peft` la elimina desde la raíz (diffusers usa
  el backend PEFT cuando peft está instalado).
- **Guía accionable cuando falta `libportaudio2` en Linux (canal PyPI)**: el
  wheel de `sounddevice` no trae PortAudio embebido (a diferencia del AppImage),
  y su ausencia levantaba un `OSError` no capturado (traceback crudo) con un
  mensaje engañoso que decía «Instala sounddevice» (sounddevice sí está; falta
  la librería del sistema). Ahora `_init_linux` captura ese `OSError` con un
  mensaje que remite a `apt install libportaudio2` / `dnf install portaudio`,
  `_play_audio` lo traduce a una `CliError` limpia con exit code coherente, y el
  detalle degradado de `doctor`/`setup` en Linux nombra libportaudio2 y su
  remediación.

### Eliminado
  habla sintética (`data_root()/synthetic-speech/`), incluida la voz
  `default`. Complementa `--voices` (que preserva `default`) y `--model`.
- **`--voices` arrastra las locuciones de habla sintética**: al borrar
  voces de usuario con `cleanup --voices`, las locuciones guardadas en los
  namespaces de habla sintética de esas voces se eliminan en la misma
  operación, excepto las de `default` (voz de fábrica de solo lectura).
  Anteriormente esos archivos huérfanos quedaban como residuo.
- **`voice clone --daemon` y `--no-daemon`**: el precómputo de conditionals
  al clonar una voz ahora despacha según los tres modos (autodetect,
  `--daemon`, `--no-daemon`), igual que las sub-acciones de `speech`. Sin
  flags se sondea el daemon y se usa solo si responde; con `--daemon` se
  exige y sale 5 si no está activo; con `--no-daemon` se fuerza modo
  directo.

### Eliminado

- **Método muerto `ChatterboxEngine.clone_voice`**: mezclaba copia de audios y
  precómputo y ningún llamador de producción lo usaba (solo sus tests). Se
  reemplazó por `ChatterboxEngine.precompute_voice(name)`, que precomputa una voz
  ya registrada, eliminando la divergencia de «dos caminos» de clonado.

## [0.8.0] — 2026-07-22

### Cambiado

- **`voice add` renombrado a `voice clone`**: el subcomando, la función
  `cmd_voice_add`, el método `add_voice` del motor y `register_voice_files`
  en `voices.py` se renombraron para reflejar con precisión la operación
  de clonado de voz. Toda la prosa, documentación y tests se actualizaron
  consistentemente.

## [0.7.8] — 2026-07-22

### Corregido

- **Hiss de alta frecuencia al final de la locución**: el fade-out fijo de 15 ms
  introducido en v0.7.7 era insuficiente para el hiss (~70 ms, 4-8 kHz) que el
  vocoder S3Gen produce en la cola de la síntesis. Se reemplaza por un fade
  adaptativo que detecta dinámicamente dónde termina el habla real (RMS > 0.004)
  y aplica un fade lineal completo desde ese punto, eliminando el "pss" audible
  al final de la reproducción en ambos backends (winsound y sounddevice).

## [0.7.7] — 2026-07-22

### Corregido

- **Eliminación de ruido/estática al final de la síntesis de audio**: se aplica un desvanecimiento suave (*fade-out* lineal de 15 ms) y un relleno de silencio de cola (50 ms) en `AudioWriter` (`_to_wav_bytes`) para prevenir la discontinuidad de fase y evitar estallidos de estática/interferencia al finalizar la locución en reproductores como `winsound` (WASAPI).

## [0.7.6] — 2026-07-20

### Corregido

- **Ventana de consola visible al iniciar el daemon en Windows**: el subproceso
  del daemon se lanzaba con `DETACHED_PROCESS | CREATE_NO_WINDOW`, pero
  `CREATE_NO_WINDOW` es ignorado por Windows cuando se combina con
  `DETACHED_PROCESS`, así que el daemon obtenía una consola nueva y visible
  (parpadeo). Se reemplaza por `CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP`:
  `CREATE_NO_WINDOW` suprime la consola por completo (sin ventana ni parpadeo) y
  `CREATE_NEW_PROCESS_GROUP` aísla al daemon en su propio grupo de proceso para
  que sobreviva al cierre de la terminal que lo lanzó. Sin cambios de contrato
  del CLI.

## [0.7.5] — 2026-07-17

Corrección de robustez del empaquetado (PyInstaller). No hay cambios de
contrato ni de comportamiento del CLI: los artefactos son funcionalmente
idénticos a 0.7.4 (las voces de fábrica ya viajaban por `--add-data`).

### Corregido

- **Fuente única de las voces de fábrica en el bundle**: se elimina
  `--collect-all ai_voice_interconnector` de los args de PyInstaller y se documenta que
  `--add-data` es la única fuente real de las voces en CI. Como el proyecto no
  se instala editable en el venv del build (solo `requirements-lock*.txt`),
  PyInstaller emitía *"collect_data_files - skipping data collection for module
  'ai_voice_interconnector' as it is not a package"* y `--collect-all` no aportaba nada; la
  redundancia era falsa. `--add-data` falla ruidosamente si falta el dir fuente,
  en vez de enmascarar la ausencia de voces en silencio.

## [0.7.4] — 2026-07-15

### Corregido

- **Ventana de consola visible al iniciar el daemon en Windows**: `daemon
  start` lanzaba el subproceso con `DETACHED_PROCESS`, que evita heredar la
  consola del padre pero no evita que Windows le asigne una consola nueva y
  visible (el ejecutable es de subsistema consola). Se agrega
  `CREATE_NO_WINDOW` junto a `DETACHED_PROCESS` para que el daemon arranque
  sin ninguna ventana visible. Sin cambios de contrato del CLI.

## [0.7.3] — 2026-07-15

Release de documentación que acompaña el lanzamiento del plugin de narración
para Claude Code. No hay cambios de contrato ni de comportamiento del CLI: los
artefactos son funcionalmente idénticos a 0.7.2.

### Añadido

- **Plugin de narración por voz para Claude Code**: se lanza
  [`tts-sidecar-narrator`](https://github.com/CristianRojas-SoftwareEngineer/tts-sidecar-narrator),
  un plugin que narra la actividad de la sesión de Claude Code usando este
  motor como sintetizador (verificado contra esta versión del CLI). Vive en su
  propio repositorio con ciclo de vida y versionado independientes.
- **`docs/NARRATION-INTEGRATION.md`**: el contrato de integración con el
  plugin, desde la perspectiva del motor (superficies de la CLI consumidas,
  estabilidad esperada). Contraparte del `docs/INTEGRATION.md` del plugin.

### Cambiado

- **`docs/CLAUDE-CODE-PLUGIN.md`** pasa a ser un puntero histórico: el diseño
  original del plugin se conserva como referencia, pero la fuente de verdad es
  el repositorio del plugin (el árbol `claude-plugin/` se extrajo del repo).
- **Documentación**: tablas de contenido en los documentos largos y formato
  refinado; `CLAUDE.md` se convierte en guía de comportamiento del agente con
  `AGENTS.md` como hardlink.

## [0.7.2] — 2026-07-14

Corrección del smoke test de release en Windows. No hay cambios de contrato ni
de comportamiento del CLI: los artefactos son funcionalmente idénticos a 0.7.0.
Se salta 0.7.1 (etiqueta de un intento previo, nunca publicada).

### Corregido

- **Smoke test de voces de fábrica en Windows (CI)**: el chequeo usaba
  `$voiceList -notmatch 'default'`, pero `-notmatch` sobre un **array** en
  PowerShell *filtra* los elementos que no coinciden en vez de devolver un
  booleano; la línea de encabezado `«Voces registradas:»` disparaba un falso
  negativo que abortaba `build-windows-x64` aunque la voz `default` sí estuviera
  empaquetada. Se reemplaza por `-notcontains '  - default'` (prueba de
  membresía exacta), espejo del `grep -qx '  - default'` que ya usaban los smoke
  de Linux y macOS. El empaquetado de la voz de fábrica nunca estuvo roto.

## [0.7.0] — 2026-07-14

Limpieza post-auditoría: eliminación de `docs/PRODUCTION-READINESS-AUDIT.md` (archivo de auditoría cerrada) y remoción de identificadores de hallazgos (`S<N>-<XY>`) filtrados en el código fuente y documentación. Los cambios son puramente documentales; no afectan el contrato del CLI ni el comportamiento funcional.

### Añadido

### Cambiado

- Los cambios de contrato anteriores son **aditivos**: `schema_version` del CLI y del protocolo NDJSON permanecen en `"1"`.

### Corregido

- **`--json` de la síntesis** acoplado a
  `--output` (el archivo es el canal de datos; `--json` solo emite metadatos a
  stdout), emite `{"schema_version","output","voice","t3_time","s3gen_time","daemon"}`
  a stdout, idéntico campo a campo en modo directo y vía daemon. `--json` sin
  `--output` falla con exit 4 antes de cualquier trabajo.
- **`daemon start/stop/restart --json`** payload de resultado de la
  acción `{"schema_version","action","ok","pid"?}` a stdout; los mensajes
  informativos pasan a stderr en modo `--json`. `daemon serve` queda
  deliberadamente sin `--json` (su contrato es el stream NDJSON del server).
- **Versionado del protocolo NDJSON del daemon**: los 5 modelos de
  `daemon/protocol.py` (`ProgressEvent`, `ResultEvent`, `ErrorEvent`,
  `HealthResponse`, `VoicesResponse`) heredan de una clase base común
  (`ProtocolModel`) con `schema_version` y `extra="ignore"` explícitos;
  `HealthResponse`/`/health` gana el campo `version` (la del paquete), que
  permite diagnosticar el skew entre un daemon residente y un CLI actualizado.
  Política de compatibilidad documentada en `docs/DAEMON-MODE.md`.
- **Test estructural del contrato `--json`**: `build_parser()` se
  extrajo de `main()` para ser introspeccionable; un test nuevo descubre desde
  el parser real qué subcomandos declaran `--json` y lo compara contra la
  cobertura declarada en los tests, rompiendo ante un comando nuevo sin cubrir
  o un flag retirado.
- **Oferta de código fuente GPLv3 §6 en los 4 artefactos**:
  `SOURCE-OFFER.md` (generado por `scripts/render_source_offer.py` desde la
  versión single-source, con la URL del tarball del tag y el enlace al
  release) viaja ahora dentro de los 3 bundles nativos (vía `LICENSE_FILES`)
  y del wheel/sdist de PyPI (vía `license-files`), de modo que la oferta
  acompaña al binario por cualquier vía de redistribución. Un test de
  consistencia byte-exacto falla si el archivo commiteado diverge del
  generador o de la versión.
- **Cobertura de tests medida y gateada por módulo**: `pytest-cov`
  pineado vía `pipeline.parameters.pytest_cov_version` (mismo mecanismo que el
  pin de `pytest`), configuración única en `[tool.coverage.*]` de
  `pyproject.toml`. Nuevo job `coverage` independiente en CI (Linux, no
  duplicado en los tres SO) que corre la suite bajo `pytest --cov` y aplica
  `scripts/check_coverage.py`, un gate diferenciado por módulo (`MODULE_FLOORS`
  como fuente única de los pisos, fijados por ratchet-desde-lo-medido) para los
  módulos de contrato (`cli.py`, `daemon/*`, `model_cache.py`, `voices.py`,
  `paths.py`); el resto se reporta sin gatear. Publica `coverage.xml` como
  artefacto. Coverage queda opt-in: `pytest tests/ -v` sigue verde sin
  `pytest-cov` instalado.
- **Verificación automatizada del inventario de licencias**:
  `scripts/check_third_party_licenses.py` compara el conjunto de paquetes de
  `requirements-lock.txt` contra la tabla de `THIRD-PARTY-LICENSES.md`
  (nombres normalizados PEP 503) y un test de la suite falla con diff legible
  ante cualquier faltante o sobrante — la desincronización del inventario
  legal deja de ser silenciosa.
- **Caveats de licencia en el Cask de Homebrew**: el Cask informa la licencia
  GPL-3.0-or-later y la ubicación de `SOURCE-OFFER.md` y
  `THIRD-PARTY-LICENSES.md` dentro del `.app` instalado (la stanza `license`
  no existe en el DSL de Casks).

### Cambiado

- Todos los cambios de contrato anteriores son **aditivos**: `schema_version`
  del CLI y del protocolo NDJSON permanecen en `"1"`. Internamente,
  el método de síntesis de la fachada, `SynthesisOrchestrator.synthesize()` y
  `DaemonIPCClient.synthesize()` ahora retornan un objeto de resultado
  `SynthesisResult` (audio + métricas `t3`/`s3gen`) en vez de `bytes` desnudos,
  unificando la fuente de métricas de ambas rutas de síntesis; y los emisores
  `--json` existentes del CLI se migraron a un helper único `emit_json()`
  (mismos payloads, sin cambios de clave).
- **create-dmg pineado por contenido**: el build de macOS ya no
  instala create-dmg vía `brew install` sin versión; `build_macos.py` descarga
  el tarball del release v1.3.0 pineado por URL + SHA-256 (`fetch_pinned_asset`,
  misma política que appimagetool) y ejecuta el script extraído. El step de
  Homebrew desapareció de `.circleci/config.yml` y la dependencia pasa a ser
  dura (su fallo aborta el build en vez de degradar con warning): el 100% del
  tooling de build queda fijado por contenido.
- **Wheel PyPI con inventario legal completo**: `THIRD-PARTY-LICENSES.md`
  (antes ausente del canal PyPI) y `SOURCE-OFFER.md` se incluyen ahora en el
  wheel y el sdist junto a `LICENSE`.

### Arreglado

- **Normalización de la criticidad de Inno Setup**: `create_installer_windows.py` declaraba Inno
  Setup con `required=False` y luego lo hacía fatal con un `sys.exit(1)` manual
  redundante, desacoplando la criticidad real del mecanismo declarativo. Ahora
  se resuelve con `required=True` en `ensure_build_dependency` y se elimina el
  `sys.exit` manual: el aborto por dependencia faltante queda gobernado en un
  único punto (igual que PyInstaller y sounddevice). Se añaden los tests de
  rama de fallo `tests/test_create_installer_windows.py::
  test_main_inno_missing_is_fatal` (Inno ausente → aborta) y
  `tests/test_build_linux.py::test_appimage_tooling_missing_degrades_without_abort`
  (tooling del AppImage ausente → degrada sin abortar), y se corrige el drift de
  `docs/BUILD.md`, que aún clasificaba a Inno Setup como empaquetador que degrada.

- **Cancelación cooperativa de la síntesis al desconectar el cliente**:
  en el modo daemon, `/synthesize` ahora detecta la desconexión del cliente y
  aborta la síntesis en curso en vez de malgastar GPU/CPU hasta completarla. El
  generador del stream setea un `threading.Event` al detectar la desconexión
  (vía `GeneratorExit`/`OSError`), el callback de progreso del worker eleva
  `SynthesisCancelled` (nueva excepción compartida en `exceptions.py`) y el
  engine la re-lanza selectivamente desde `_emit_progress`/`_token_counting_iter`
  sin romper el contrato best-effort para otras excepciones del callback. El
  `finally` del worker sigue liberando el semáforo de admisión y la memoria. Es
  la opción A híbrida: cancelación cooperativa en la fase T3, sin instrumentar
  S3Gen.

- **Test dedicado de `scripts/pyinstaller_wrapper.py`**: el componente crítico que evita el cuelgue COM
  del build Windows (`sys.coinit_flags = 0x8` antes del `import` de comtypes +
  `os._exit` para saltar el `CoUninitialize()` de `atexit`) ahora tiene
  `tests/test_build_utils.py::TestPyinstallerWrapper`. Cubre `main()` (propagación
  del `returncode` vía `os._exit` y limpieza del archivo temporal bootstrap) y el
  `_BOOTSTRAP` (la fijación de `coinit_flags` antes del `import` de PyInstaller).
  Es puramente aditivo y usa mocks, sin ejecutar PyInstaller ni tocar red/disco.
  Complementa `tests/test_build_utils.py::TestRunPyinstaller`, que ya ejercía la
  rama de timeout de `run_pyinstaller` (mata el árbol de procesos y retorna 1),
  dejando el timeout cubierto de extremo a extremo.

## [0.6.0] — 2026-07-11

Cierra la última brecha accionable de paridad de experiencia entre los 3 SO
registrada en `docs/PARITY.md`: la de *desinstalación en un comando*. Con ella,
`ai-voice-interconnector setup --uninstall` deja de ser solo-Linux y pasa a ser un comando
único en los tres SO (dispatch por SO sobre un contrato compartido: datos → PATH
→ binario, con cancelación atómica y guard de canal nativo). MINOR: capacidad
nueva en macOS y Windows, más un cambio de comportamiento deliberado en Linux.
Solo la brecha de *firma de código* (SmartScreen/Gatekeeper, binarios sin firmar)
queda diferida al goal a largo plazo.

### Añadido

- **`setup --uninstall` en macOS** (`_uninstall_macos`): desinstalación de un
  comando que encadena `cleanup --all`, quita el symlink per-user de
  `~/.local/bin` y borra el `.app` (localizado desde `sys.executable` con
  `resolve()`; cubre `~/Applications`, `/Applications` y el Cask con una sola
  expresión, con guard de sufijo `.app`). Si la instalación proviene de Homebrew
  (metadata del Caskroom), aborta sin borrar nada y remite a `brew uninstall
  --cask --zap ai-voice-interconnector` para no dejar el Caskroom inconsistente.
- **`setup --uninstall` en Windows** (`_uninstall_windows`): valida primero el
  `QuietUninstallString` del registro (HKCU, clave `{AppId}_is1`) sin efectos,
  borra los datos en proceso con `cleanup --all` y **delega** el binario y la
  reversión del PATH al desinstalador de Inno, lanzado desacoplado con
  `subprocess.Popen` (el SO mantiene el lock del `.exe`). El payload `--json`
  atestigua las rutas de datos en `removed` y el directorio de instalación en el
  campo aditivo `delegated`.
- **Guard de canal nativo** (`is_frozen`) en `setup --uninstall`, común a los
  tres SO: desde fuente o desde una instalación pip/uv, aborta remitiendo a `pip
  uninstall ai-voice-interconnector` en lugar de operar sobre rutas que no le pertenecen.

### Cambiado

- **Reorden de la rama Linux de `setup --uninstall`** al orden unificado del
  contrato compartido (`cleanup --all` → symlink → directorio de instalación, en
  vez de symlink → directorio → cleanup). Habilita la **cancelación atómica**:
  cancelar la confirmación del cleanup aborta la desinstalación sin borrar nada
  (salida 0), imposible con el orden anterior (el binario caía antes de la
  pregunta). Además el uninstall borra ahora el directorio raíz de datos
  (`data_root()`) si queda vacío tras el cleanup.
- **Payload `--json` de `setup --uninstall`**: `removed` incluye ahora las rutas
  de datos del `cleanup` encadenado (corrección de una omisión de la rama Linux)
  y el `data_root()` si se eliminó. En Windows se añade el campo `delegated`
  (directorio de instalación, borrado por Inno tras la salida del proceso).
  Ambos son cambios aditivos: `schema_version` no cambia.

## [0.5.0] — 2026-07-10

Cierra las brechas de paridad de experiencia entre los 3 SO registradas en
`docs/PARITY.md`: iguala macOS y Linux con la experiencia objetivo de Windows
(instalación de una línea sin admin, actualización sin residuo, desinstalación
con residuo cero). MINOR: añade capacidades y cambia el comportamiento de
instalación en macOS. Solo la brecha de *firma de código* (SmartScreen/Gatekeeper,
binarios sin firmar) queda diferida al goal a largo plazo.

### Añadido

- **Instalador macOS de una línea** (`install-macos.sh`, `curl | sh`): vía sin
  Homebrew ni `sudo`, homóloga a `install.sh`. Descarga el `.dmg` de arm64 y
  `SHA256SUMS.txt`, verifica el checksum con `shasum -a 256 -c` (aborta si no
  coincide), monta con `hdiutil`, copia el `.app` a `~/Applications` con
  `ditto`, limpia la cuarentena de Gatekeeper con `xattr`, crea el symlink
  per-user en `~/.local/bin` (con aviso de PATH) y encadena `setup`. Guard de
  arquitectura arm64 (Mac Intel no soportado). Smoke-test `bats` en el job CI
  `test-installer-macos` (executor macOS) como puerta de los 4 builds.
- **Desinstalador Linux de un paso** (`ai-voice-interconnector setup --uninstall`): quita
  el symlink de PATH, borra `~/.local/opt/ai-voice-interconnector/` y encadena `cleanup
  --all` (con confirmación; `--yes` la omite). Mutuamente excluyente con
  `--remove-path`/`--force-update`, con guard de SO y contrato `--json`
  (requiere `--yes`). Reemplaza los tres pasos manuales anteriores.

### Cambiado

- **Scripts `.command` del `.dmg` sin `sudo`**: la instalación y desinstalación
  incluidas en el `.dmg` de macOS crean/eliminan el symlink per-user en
  `~/.local/bin` en lugar de `/usr/local/bin` con `sudo`. Ninguna vía de
  instalación del proyecto pide ya la contraseña de administrador. **Nota de
  transición**: quien tenga un symlink legado en `/usr/local/bin` (de una
  versión anterior a 0.5.0) verá en el script de desinstalación la instrucción
  para quitarlo (`sudo rm /usr/local/bin/ai-voice-interconnector`).
- **`install.sh` limpia los AppImages anteriores**: tras instalar y dar
  permisos al AppImage nuevo, elimina los `ai-voice-interconnector-*.AppImage` previos de
  `~/.local/opt/ai-voice-interconnector/`, que antes se acumulaban (~1-2 GB por versión).
  Re-ejecutar el one-liner es ahora la vía de actualización limpia de Linux.

### Corregido

- **`zap` del Cask completo**: la stanza `zap trash:` del Cask de Homebrew ahora
  lista los **dos** repos del modelo en la caché de HuggingFace (el multilingüe
  `Chatterbox-Multilingual-es-mx-latam` y el base `chatterbox` del Voice
  Encoder); antes omitía el segundo, dejando cientos de MB de residuo a quien
  desinstalara con `brew uninstall --zap`. Se propaga al tap con este release
  vía `publish-metadata`.

## [0.4.0] — 2026-07-10

Extiende la instalación auto-hospedada de una línea a Windows y migra el
instalador Inno Setup a per-user, sin tocar el contrato del CLI (códigos de
salida, esquemas `--json`). MINOR: cambia el comportamiento de instalación
en Windows.

### Añadido

- **Instalador Windows de una línea** (`install.ps1`, `irm | iex`): resuelve
  el release más reciente, descarga el instalador x86_64 y `SHA256SUMS.txt`,
  verifica el checksum SHA-256 antes de instalar (aborta si no coincide),
  instala en silencio sin UAC y ejecuta `ai-voice-interconnector setup`. La descarga por
  CLI no aplica el Mark-of-the-Web, así que no dispara SmartScreen (detalle
  en `docs/SELF-HOSTED-INSTALL.md` y `SECURITY.md`). Smoke-test Pester en CI
  (`test-installer-windows`) como puerta de los 4 builds.

### Cambiado

- **Instalador de Windows per-user**: Inno Setup pasa de per-machine a
  per-user — `PrivilegesRequired=lowest` (sin prompt de UAC), instalación en
  `%LOCALAPPDATA%\Programs\ai-voice-interconnector` (antes Program Files) y PATH de
  usuario en `HKCU\Environment` (antes HKLM), incluida su reversión al
  desinstalar. **Nota de migración**: si tienes instalada una versión
  per-machine (anterior a 0.4.0), desinstálala primero desde el Panel de
  control (con admin) antes de instalar 0.4.0+; instalar la per-user encima
  puede dejar dos instalaciones y PATH duplicado.

## [0.3.0] — 2026-07-10

Extiende el canal nativo con instalación auto-hospedada por SO y reduce los
falsos positivos de antivirus en los binarios PyInstaller, sin tocar el
contrato del CLI (códigos de salida, esquemas `--json`) ni los canales
existentes (nativo/PyPI).

### Añadido

- **Instalador Linux de una línea** (`install.sh`): resuelve el release más
  reciente, elige el `.AppImage` por arquitectura (`uname -m`), verifica el
  checksum SHA-256 contra `SHA256SUMS.txt` antes de instalar, integra el PATH
  vía la variable `APPIMAGE` y ejecuta `setup`. Documentado en `README.md` y
  `USAGE.md` con su desinstalación limpia de 3 pasos.
- **Cask de Homebrew propio** (`homebrew-ai-voice-interconnector`): `brew install --cask
  ai-voice-interconnector` instala desde el `.dmg` del release; `publish-metadata` en CI
  reescribe el Cask con la versión y el `sha256` del `.dmg` en cada release
  (idempotente). Ver `docs/RELEASING.md` y `docs/DISTRIBUTION.md`.
- **Runbook de reporte de falso positivo** a Windows Defender Security
  Intelligence (WDSI) en `SECURITY.md`, acotado a la detección de Defender
  Antivirus (no afecta SmartScreen).

### Cambiado

- **Endurecimiento del build PyInstaller**: `--noupx` en los flags compartidos
  y metadata PE (`--version-file`) en el `.exe` de Windows, para mitigar las
  heurísticas de antivirus sobre el patrón de empaquetado. Cubierto por tests.

## [0.2.1] — 2026-07-08

Corrige la instalación vía `uv tool install ai-voice-interconnector`: quedaba rota por un
conflicto de resolución de dependencias entre `numpy` y `numba` (transitiva de
`librosa`/`chatterbox-tts`).

### Corregido

- **`uv tool install ai-voice-interconnector` fallaba** al intentar compilar
  `llvmlite==0.36.0` desde fuente en Python 3.13 (`RuntimeError: Cannot
  install on Python version 3.13.14; only versions >=3.6,<3.10 are
  supported`). Causa: `chatterbox-tts` declara `numpy>=2.0.0` sin tope
  superior para Python ≥3.13, mientras que `numba` (dependencia transitiva vía
  `librosa`) exige `numpy<2.5`. El resolvedor de `uv` fijaba primero la
  versión más reciente de `numpy` (sin tope) y, al no poder satisfacer el tope
  de `numba`, retrocedía sobre `numba` hasta versiones sin soporte para Python
  3.13, en vez de retroceder sobre `numpy`. `pip` no caía en esta trampa por
  las heurísticas de su propio resolvedor, por lo que el smoke test de CI
  (que usa `pip install`) no lo detectó. Fix: se fija explícitamente
  `numpy<2.5` como dependencia directa en `pyproject.toml`, acotando el rango
  antes de que cualquier resolvedor tenga que elegir entre `numpy` y `numba`.

## [0.2.0] — 2026-07-08

Añade un segundo canal de distribución (PyPI / `uv tool install` / `pipx`)
junto al canal nativo de binarios PyInstaller existente, sin afectar su
funcionamiento. Requirió reestructurar la ubicación de las voces de fábrica y
el modelo de rutas para que sean válidos en los tres modos de ejecución
(fuente, pip-installed, congelado) sin bifurcaciones. Registra además la
estrategia de firma de código (SignPath + notarización Apple) como compromiso
de roadmap en `docs/GOAL.md`.

### Añadido

- **Canal de distribución PyPI**: `uv tool install ai-voice-interconnector` / `pipx
  install ai-voice-interconnector` instala el CLI completo, incluida la voz `default`.
  Publicación automática en cada tag `v*` vía el job `publish-pypi` de CI, en
  paralelo a los cuatro builds nativos. Documentado en el nuevo
  `docs/DISTRIBUTION.md`, con la matriz de trade-offs frente al canal nativo
  y el registro de la decisión de mantener ambos canales en paralelo.
- **`src/ai_voice_interconnector/bootstrap.py`**: consolida en una única función
  idempotente (`apply()`) la supresión de warnings, las variables de entorno y
  el mock de `pkg_resources` que antes solo vivían en `bin/ai-voice-interconnector`,
  duplicados parcialmente en `daemon/run.py`. Corre igual desde el entry point
  de pip, `bin/ai-voice-interconnector`, `python -m ai_voice_interconnector` y el daemon.
- **`src/ai_voice_interconnector/__main__.py`**: habilita `python -m ai_voice_interconnector` como
  vía de invocación adicional.

### Cambiado

- **Voces de fábrica reubicadas** a `src/ai_voice_interconnector/voices/` (antes `voices/`
  en la raíz del repo), para que setuptools pueda empaquetarlas en el wheel
  (`package-data`); el bundle PyInstaller (`--add-data`) se actualizó al mismo
  origen.
- **Modelo de rutas uniforme** (`paths.py`): `bundled_voices_dir()` resuelve
  siempre relativa al paquete (sin distinguir fuente/congelado) y `data_root()`
  devuelve siempre el user-data-dir por SO, incluso en modo fuente (antes
  caía dentro del propio checkout).
- **`pyproject.toml` publicable**: entry point `ai-voice-interconnector = "ai_voice_interconnector.cli:main"`,
  versión dinámica (`dynamic = ["version"]`) resuelta desde
  `ai_voice_interconnector.__version__` como fuente única, metadata de PyPI completa
  (`readme`, `urls`, `classifiers`, `keywords`) y `package-data` para las
  voces de fábrica.

## [0.1.1] — 2026-07-07

Ciclo perfectivo que corrige los 12 hallazgos Menores 
identificados durante la revisión final del release `0.1.0`, más el ciclo
correctivo: cierra la única grieta
funcional (el release gate del pin de revisiones en la carga del engine) y siete
Menores (gate de `daemon serve`, identidad del health check, sandbox acotado del
daemon, exactitud documental y procedencia del lockfile). Todos los cambios
de contrato son aditivos: los códigos de salida existentes no cambian y
`schema_version` permanece en `"1"`.

### Añadido

- **`--json` en los cuatro comandos de escritura**: `voice clone`
  (`{name, reference, speech}`), `voice remove` (`{name, removed}`), `setup`
  (`{model, already_cached, downloaded, cache_dir}`, con variante para
  `--remove-path`) y `cleanup` (`{removed, dry_run}`). El contrato programático
  queda simétrico: ningún comando obliga a parsear texto. `cleanup --json`
  exige `--yes` o `--dry-run` (exit 4 sin ellos) y envía sus listados
  informativos a stderr.
- **Referencia de esquemas `--json` en `USAGE.md`**: las claves de los
  nueve payloads (tipo y significado) declaradas por escrito como parte del
  contrato, sin necesidad de ingeniería inversa.
- **Revisión fijada del modelo por release**: `setup` descarga ambos
  repos de HuggingFace con `revision=` (commit hash auditado, constantes
  `MODEL_REVISIONS`/`BASE_MODEL_REVISION` en `model_cache.py`) y la detección
  de caché valida el snapshot de esa revisión en ambos repos (ciclo posterior
  cerró el residuo del repo base); el bump del pin es un paso del
  runbook de release (`docs/RELEASING.md`) y su alcance está descrito en
  `SECURITY.md`.
- **Plantillas de Issue/PR en `.github/`**: formularios de bug (versión,
  SO, comando reproducible, salida) y de propuesta, `blank_issues_enabled:
  false` con la vía de seguridad señalizada, y checklist de PR alineado a
  `CONTRIBUTING.md`.

### Cambiado

- **Documentación del bloqueo SmartScreen/Gatekeeper ampliada**: `README.md`,
  `USAGE.md`, `SECURITY.md` y `docs/BUILD.md` explican por qué el sistema
  bloquea el primer arranque (binario sin firma + sin reputación por ser cada
  release un archivo nuevo), que no indica malware, cómo proceder paso a paso
  (incluido el bloqueo del navegador y la cuarentena de antivirus de terceros,
  siempre tras verificar el SHA-256) y la ruta prevista de firma de código vía
  SignPath Foundation (gratuita para proyectos open source).
- **`daemon stop` honesto durante la ventana de arranque**: detecta el
  daemon en arranque por cmdline (sin PID file), avisa «arrancando; aún no
  acepta conexiones» y termina con exit 5 en vez de reportar un éxito falso;
  no mata el proceso. Documentado en `docs/DAEMON-MODE.md`.
- **CI con imágenes fijadas por digest y pip pineado**: las tres
  referencias `cimg/python:3.13` usan `@sha256:<digest>` (manifest list
  multi-arch) y los siete `pip install --upgrade pip` pasaron a versión exacta.
  Excepciones documentadas: `brew upgrade pyenv` (necesario para el parche
  3.13.14; no altera el artefacto) y `create-dmg` (Homebrew no pinea).
  Implicaciones y procedimiento de bump en `docs/BUILD.md` §Reproducibilidad.
- **Exactitud documental**: stack de reproducción real
  (winsound/sounddevice/afplay) en `docs/DESIGN.md`
  (antes describían pycaw-WASAPI/pyalsaaudio/AVFoundation); árboles de
  estructura con `voices.py`, `paths.py` y `model_cache.py`; CI descrito como
  Linux/Windows/macOS en `CONTRIBUTING.md`; conteo de tests actualizado a
  **268** en `docs/GOAL.md`; inventario de licencias consistente (dependencias
  copyleft-compatibles mencionadas en `USAGE.md`/`CLAUDE.md`; los runtimes
  NVIDIA no van en ningún artefacto distribuido — `README.md` y
  `THIRD-PARTY-LICENSES.md`).

- **El engine honra las revisiones fijadas en la carga y en las descargas de
  respaldo** (release gate): la
  resolución de snapshot en tiempo de carga (language pack y snapshot base del
  Voice Encoder) y las dos redes de seguridad de descarga (`snapshot_download`
  del modelo, `hf_hub_download` de `ve.safetensors`) pasan `revision=`
  (`MODEL_REVISIONS`/`BASE_MODEL_REVISION`). Cierra la asimetría por la que la
  detección honraba el pin pero la carga caía al fallback `refs/main`→mtime: tras
  un bump futuro de revisión ya no puede producirse síntesis silenciosa con el
  modelo viejo. Simétrico con `setup` y la detección de caché.
- **`daemon serve` exige el modelo en caché antes de arrancar**: mismo gate que `daemon start`; sin modelo provisionado
  falla rápido remitiendo a `setup` (exit 2) sin cargar el engine ni disparar la
  descarga de su red de seguridad. Ningún subcomando descarga de forma implícita.
- **Sandbox de audio del daemon acotado a un subdirectorio namespaced**: `/synthesize` acepta audio bajo los
  directorios de voces (fábrica/usuario) y `<tempdir>/ai-voice-interconnector/`, pero ya no
  bajo el tempdir compartido general (`%TEMP%`/`/tmp`), reduciendo la superficie
  de temp compartido preservando el staging IPC. `docs/DAEMON-MODE.md` y
  `USAGE.md` describen la superficie real.
- **Exactitud documental de estados, conteos y `doctor`**: `daemon status` documenta los valores reales
  (`"healthy"`/`"initializing"`, ya no `"ready"`) en prosa y en la tabla del
  esquema JSON de `USAGE.md`; el ejemplo de `doctor` incluye el chequeo de RAM y
  el total de chequeos coherente (5); conteo de tests a **268**.
- **`requirements-lock.txt` regenerado con el comando canónico**: sin el `--constraint` a un archivo externo al repo; su
  header ya no referencia ningún override y la procedencia vuelve a ser
  reproducible desde `CLAUDE.md`/`docs/BUILD.md`. La resolución de versiones es
  idéntica a la anterior; instala con `--require-hashes`.

### Corregido

- **`voice list` ante un directorio de voces ilegible**: el mensaje
  apunta al directorio de voces de usuario implicado en vez de remitir a
  `ai-voice-interconnector setup` (que no resuelve un problema de filesystem); conserva
  exit 3.
- **`--daemon --no-daemon` en la síntesis**: los flags contradictorios producen
  un error claro en stderr y exit 4 antes de cualquier trabajo, en vez de que
  `--daemon` gane en silencio.
- **Validación de integridad de los tres checkpoints**: `is_model_cached`
  valida el header safetensors también de `s3gen_v3.safetensors` y
  `ve.safetensors` (antes solo del T3): una descarga truncada de cualquiera se
  reporta como «no cacheado» y `doctor` remite a `setup`, en vez de reventar
  con un error críptico en la primera síntesis.
- **Fixture `mock_daemon_client` alineada con el cliente real**: la
  firma de `synthesize` coincide con `DaemonIPCClient.synthesize`
  (`on_progress` en vez de los inexistentes `model`/`compute_backend`).
- **La detección de vida del daemon valida la identidad del servicio**: `DaemonIPCClient.is_running` ya no acepta
  cualquier `200` en `/health`, sino que valida el cuerpo contra `HealthResponse`;
  si otro servicio local ocupara el puerto 8765 y respondiera `200`, ya no se
  confunde con un falso «daemon ya corriendo» (que derivaba en síntesis fallidas
  con exit 5 difícil de atribuir). `DaemonManager` delega en el mismo chequeo.
- **Detección del Voice Encoder honra la revisión fijada del repo base**
  (residuo): `is_ve_cached` resuelve el snapshot del
  repo `ResembleAI/chatterbox` exclusivamente contra `BASE_MODEL_REVISION` (un
  VE de otra revisión ya no cuenta como caché válida), simétrico con la
  descarga de `setup` y con la rama del language pack. Cobertura nueva: caso
  positivo bajo `BASE_MODEL_REVISION` y caso negativo (revisión distinta) en
  `tests/test_engine_cache.py`. Párrafo de `USAGE.md` sobre actualización
  anclado al mecanismo real (revisión fijada por release + deduplicación por
  blob de la caché de HF).
- **Decisión de validación E2E documentada** (criterios 1-3, 9 de
  `docs/GOAL.md`): la validación end-to-end de los instaladores por SO es
  externa al pipeline por diseño (consume demasiada cuota de runner al cargar
  el modelo y los ~2 GB de pesos en cada build). El pipeline mantiene el smoke
  test automatizado del binario congelado. Fuera del pipeline: Windows la
  realiza el propietario sobre su equipo local; Linux y macOS dependen de
  feedback de usuarios reales. La decisión completa está en `docs/GOAL.md`
  §"Decisión de validación E2E" y `docs/BUILD.md` §"Verificación post-build".

## [0.1.0] — 2026-07-03

Release inaugural. Al ser la primera versión publicada, no hay base previa
respecto de la cual registrar cambios o correcciones: esta sección describe el
estado con el que nace el producto.

### Añadido

- **Motor de síntesis offline** con Chatterbox Multilingual (alias
  `es-mx-latam`, español latinoamericano): voz por defecto empaquetada
  (`default`, de fábrica) y clonación de voz vía `voice clone` con modelo
  dual-audio (`reference.wav` para timbre + `speech.wav` para conditioning).
  El audio generado no lleva marca de agua (watermark de PerthNet desactivado
  por diseño; ver «Uso ético y responsable»).
- **CLI multiplataforma** (Windows/Linux/macOS, idéntica en los tres SO) con
  los comandos `speak`, `voice` (`clone`/`list`/`remove`), `daemon`
  (`start`/`stop`/`restart`/`status`/`serve`), `devices`, `doctor`, `setup`,
  `cleanup` y `version`; salidas de usuario en español.
- **Contrato programático para orquestadores** (consumo vía `subprocess`):
  stdout reservado para datos y diagnóstico/progreso por stderr (UTF-8 forzado);
  mapa de códigos de salida congelado — `0` éxito, `1` error genérico, `2`
  modelo no provisionado, `3` voz/audio no encontrado, `4` entrada inválida,
  `5` daemon inalcanzable, `130` interrupción (Ctrl+C, sin traceback) —;
  `--json` con `schema_version` en los comandos de lectura (`version`,
  `doctor`, `devices`, `voice list`, `daemon status`).
- **Progreso real en vivo durante la síntesis**: eventos de etapa (conditionals →
  T3 → S3Gen → encoding → guardado) y conteo de tokens del T3 alimentan un
  indicador sobre stderr (solo en TTY), en modo directo y daemon.
- **Modo daemon**: servidor HTTP persistente en loopback (puerto fijo 8765,
  sin autenticación — control de acceso delegado al SO) que mantiene el modelo
  en memoria entre invocaciones; `/synthesize` responde un stream NDJSON
  (`progress` → `result`/`error`, modelos Pydantic en `daemon/protocol.py`);
  sandbox de rutas de audio (solo directorios de voces) con degradación
  automática a modo directo o error accionable según el despacho; auto-reinicio
  opcional (`--autorestart`, `--max-retries`).
- **Validación de entrada de la síntesis**: `--text` acotado a 5000 caracteres
  (exit 4 en ambas rutas, directa y daemon) con advertencia no bloqueante por
  encima de 2000; `--compute-backend` (`auto`/`cpu`/`cuda`/`mps`) con aviso
  cuando el daemon lo ignora; `--output` crea los directorios padres.
- **Ciclo de vida de provisión completo**: `setup` idempotente (chequeos de
  entorno + descarga ligera vía `snapshot_download`, sin cargar el modelo en
  RAM; incluye `ve.safetensors` para que ninguna síntesis posterior necesite
  red), pre-chequeo de espacio en disco, `--force-update` para re-descarga
  limpia, e integración de PATH en Linux/AppImage (`--remove-path` la
  revierte); la síntesis/`daemon start` fallan rápido remitiendo a `setup` sin
  descargas silenciosas; `cleanup` desaprovisiona quirúrgicamente
  (`--model`/`--voices`/`--all`/`--dry-run`, confirmación interactiva, `--yes`
  y EOF tratado como cancelación limpia para uso programático).
- **Distribución por SO**: instalador de Windows (Inno Setup, PATH + casilla de
  `setup`), AppImages de Linux x86_64/arm64 (runtime estático, sin `libfuse2`;
  requiere glibc ≥ 2.35, documentado con troubleshooting) y `.dmg` de macOS
  arm64 con scripts de instalación/desinstalación y `LSMinimumSystemVersion`
  derivada dinámicamente del toolchain.
- **Cadena de suministro y CI**: lockfile universal con hashes
  (`requirements-lock.txt`, instalado con `--require-hashes`) y lock CPU-only
  de Linux x86_64 (sin el stack `nvidia-*-cu12`, AppImage de cientos de MB en
  vez de GB); triple puerta de tests en CI (Linux/Windows/macOS nativos) que
  bloquea los 4 builds; smoke test del binario congelado en cada build; SHA-256
  de cada artefacto emitido en el log y `SHA256SUMS.txt` en el Release; runbook
  de publicación en `docs/RELEASING.md`.
- **Documentación y gobernanza**: `USAGE.md` (guía por caso de uso),
  `docs/DESIGN.md`, `docs/DAEMON-MODE.md`,
  `docs/BUILD.md`, `docs/RELEASING.md`, sección de uso ético y responsable
  (README/USAGE), `CONTRIBUTING.md`, `SECURITY.md`, este `CHANGELOG.md` y
  `THIRD-PARTY-LICENSES.md` (inventario de licencias generado del lockfile).
  Código propio bajo GPL-3.0-or-later; modelo MIT.

[0.10.5]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.10.4...v0.10.5
[0.10.4]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.10.3...v0.10.4
[0.10.3]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.10.2...v0.10.3
[0.10.2]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.10.1...v0.10.2
[0.10.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.10.0...v0.10.1
[0.10.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.9.1...v0.10.0
[0.9.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.7.8...v0.8.0
[0.7.8]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.7.7...v0.7.8
[0.7.7]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.7.6...v0.7.7
[0.7.6]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.7.5...v0.7.6
[0.7.5]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.7.4...v0.7.5
[0.7.4]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.7.3...v0.7.4
[0.7.3]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.7.2...v0.7.3
[0.7.2]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.7.0...v0.7.2
[0.7.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/tag/v0.4.0
[0.3.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/tag/v0.3.0
[0.2.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/tag/v0.2.1
[0.2.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/tag/v0.2.0
[0.1.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/tag/v0.1.0
[0.14.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.12.0...v0.14.0
[0.15.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.14.0...v0.15.0
[0.15.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.15.0...v0.15.1
[0.15.2]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.15.1...v0.15.2
[0.16.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.15.2...v0.16.0
[0.17.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.16.0...v0.17.0
[0.17.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.17.0...v0.17.1
[0.18.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.17.1...v0.18.0
[0.18.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.0...v0.18.1
[0.18.2]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.1...v0.18.2
[0.18.3]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.2...v0.18.3
[0.18.4]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.3...v0.18.4
[0.18.5]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.4...v0.18.5
[0.18.6]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.5...v0.18.6
[0.18.7]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.6...v0.18.7
[0.18.8]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.7...v0.18.8
[0.18.9]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.8...v0.18.9
[0.18.10]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.9...v0.18.10
[0.18.11]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.10...v0.18.11
[0.18.12]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.11...v0.18.12
[0.18.13]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.12...v0.18.13
[0.18.14]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.13...v0.18.14
[0.18.15]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.14...v0.18.15
[0.18.16]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.15...v0.18.16
[0.18.17]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.16...v0.18.17
[0.18.18]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.17...v0.18.18
[0.18.19]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.18...v0.18.19
[0.18.20]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.19...v0.18.20
[0.18.21]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.20...v0.18.21
[0.18.22]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.21...v0.18.22
[0.18.23]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.22...v0.18.23
[0.18.24]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.23...v0.18.24
[0.18.25]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.24...v0.18.25
[0.18.26]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.25...v0.18.26
[0.19.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.18.26...v0.19.0
[0.20.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.19.0...v0.20.0
[0.20.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.20.0...v0.20.1
[0.20.2]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.20.1...v0.20.2
[0.20.3]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.20.2...v0.20.3
[0.20.4]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.20.3...v0.20.4
[0.20.5]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.20.4...v0.20.5
[0.20.6]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.20.5...v0.20.6
[0.20.7]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.20.6...v0.20.7
[0.20.8]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.20.7...v0.20.8
[0.20.9]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.20.8...v0.20.9
[0.20.10]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.20.9...v0.20.10
[0.20.11]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.20.10...v0.20.11
[0.20.12]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.20.11...v0.20.12
[0.21.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.20.12...v0.21.0
[0.22.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.21.0...v0.22.0
[0.23.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.22.0...v0.23.0
[0.23.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.23.0...v0.23.1
[0.24.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.23.1...v0.24.0
[0.25.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.24.0...v0.25.0
[0.26.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.25.0...v0.26.0
[0.27.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.26.0...v0.27.0
[0.27.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.27.0...v0.27.1
[0.28.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.27.1...v0.28.0
[0.29.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.28.0...v0.29.0
[0.29.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.29.0...v0.29.1
[0.29.2]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.29.1...v0.29.2
[0.29.3]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.29.2...v0.29.3
[0.29.4]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.29.3...v0.29.4
[0.29.5]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.29.4...v0.29.5
[0.30.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.29.5...v0.30.0
[0.30.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.30.0...v0.30.1
[0.31.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.30.1...v0.31.0
[0.31.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.31.0...v0.31.1
[0.31.2]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.31.1...v0.31.2
[0.32.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.31.2...v0.32.0
[0.33.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.32.0...v0.33.0
[0.33.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.33.0...v0.33.1
[0.34.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.33.2...v0.34.0
[0.35.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.34.0...v0.35.0
[0.36.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.35.0...v0.36.0
[0.36.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.36.0...v0.36.1
[0.36.2]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.36.1...v0.36.2
[0.37.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.36.2...v0.37.0
[0.37.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.37.0...v0.37.1
[0.37.2]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.37.1...v0.37.2
[0.37.3]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.37.2...v0.37.3
[0.37.4]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.37.3...v0.37.4
[0.38.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.37.4...v0.38.0
[0.38.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.38.0...v0.38.1
[0.39.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.38.1...v0.39.0
[0.40.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.39.0...v0.40.0
[0.40.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.40.0...v0.40.1
[0.41.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.40.1...v0.41.0
[0.41.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.41.0...v0.41.1
[0.41.2]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.41.1...v0.41.2
[0.41.3]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.41.2...v0.41.3
[0.41.4]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.41.3...v0.41.4
[0.42.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.41.4...v0.42.0
[0.43.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.42.0...v0.43.0
[0.44.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.43.0...v0.44.0
[0.45.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.44.0...v0.45.0
[0.45.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.45.0...v0.45.1
[0.45.2]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.45.1...v0.45.2
[0.46.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.45.2...v0.46.0
[0.46.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.46.0...v0.46.1
[0.47.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.46.1...v0.47.0
[0.48.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.47.0...v0.48.0
[0.49.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.48.0...v0.49.0
[0.50.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.49.0...v0.50.0
[0.51.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.50.0...v0.51.0
[0.52.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.51.0...v0.52.0
[0.53.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.52.0...v0.53.0
[0.53.1]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.53.0...v0.53.1
[0.53.2]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.53.1...v0.53.2
[0.54.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.53.2...v0.54.0
