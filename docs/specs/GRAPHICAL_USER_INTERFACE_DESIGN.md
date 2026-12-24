# Diseño técnico: sesión local de cámara y doblaje

> Estado: diseño vigente de la [especificación del MVP](GRAPHICAL_USER_INTERFACE.md), con el alcance v1 congelado el 2026-12-21 y validado en Windows el 2026-12-23. Este documento es la única fuente del *cómo vigente* y de la evidencia que respalda cada decisión; la especificación es la única fuente del *qué* y manda sobre el comportamiento ante cualquier conflicto. Las secciones fechadas son registro histórico: describen exploraciones ya cerradas, no el diseño en vigor, y se señalan como tales donde aparecen. Las cuestiones aún abiertas están consolidadas en el «Registro de decisiones abiertas» de este documento; ningún pendiente vive en otro sitio.

## Contexto y propósito

La aplicación permite a una persona capturar video y voz, escuchar una salida original o artificial en español o inglés y producir videos locales. El sistema debe conservar el material necesario para revisar la sesión, sin depender de un servicio remoto. La interfaz usa tecnología web y se abre en un navegador compatible ya instalado; el motor y cualquier detector de actividad vocal incorporado al proyecto se implementan en Rust.

## Capacidades existentes verificadas al abrir el diseño (2026-12-07)

> Esta sección es una foto fechada, tomada antes de implementar el backend de la GUI. Describe el estado del que partió el diseño, no el actual: donde contradiga a las secciones posteriores o al código, mandan las posteriores y el código. El estado vigente del backend (canales WebSocket, almacén de sesiones y comando `app` implementados; pantallas y exportador pendientes) se deduce de las «Decisiones de construcción» y del registro de decisiones abiertas.

- La clonación crea una voz desde una muestra en WAV de cualquier formato, FLAC, MP3, Ogg Vorbis o M4A, o desde el micrófono, y permite sintetizar en español e inglés; la voz `default` está disponible sin crear una voz propia. El almacén conserva la representación de voz. Véanse `README.md`, `docs/CLI/commands/VOICE.md` y `crates/avi-store/src/lib.rs`.
- `ParakeetEngine` recibe PCM mono a 16 kHz y expone transcripción y marcas temporales por palabra para un bloque completo. La agrupación de marcas utiliza los tokens y frames emitidos; estas marcas no prueban límites acústicos exactos. Véanse `crates/avi-stt/src/parakeet.rs` y `crates/avi-core/src/engine.rs`.
- El doblaje existente transcribe un bloque completo, traduce si cambian los idiomas y sintetiza. La síntesis puede entregar audio por fragmentos; eso no constituye captura continua ni doblaje simultáneo implementados. Véase `docs/CLI/commands/SPEECH.md`, sección `speech dub`.
- El daemon rechaza solicitudes con cabecera `Origin` y las que carecen de un `Host` aceptado de loopback; una solicitud de navegador que envíe `Origin` no puede invocar directamente ese contrato. El filtro no acredita la identidad de otros procesos locales. Véase `crates/avi-daemon/src/lib.rs`, `reject_foreign_origin`.
- `daemon start` ya inicia el servidor como proceso hijo en segundo plano, publica su dirección y PID, y espera a que `/health` responda; `daemon serve` lo ejecuta en primer plano. Ninguno de los comandos actuales abre una interfaz en navegador. La GUI debe definir cómo iniciar o reutilizar ese daemon, navegar a la dirección publicada y detenerlo sin interferir con clientes CLI ni con una instancia ya activa. Véase `docs/CLI/commands/DAEMON.md`, «Foreground vs background».
- `avi-audio` captura desde el dispositivo predeterminado y acumula las muestras en memoria para operaciones push-to-talk que terminan por Enter o un límite; `capture_mono_pcm_until_enter` devuelve un `Vec<i16>` al finalizar. Es una base de captura de micrófono y remuestreo, no todavía un canal de bloques para una sesión web continua. Véase `crates/avi-audio/src/lib.rs`.
- El paquete distribuye un ejecutable FFmpeg y `denoise` lo invoca para extraer audio de archivos y remuxar un video existente con una pista procesada. La ruta `remux_video` copia el video existente y limita el archivo de salida a la duración del video fuente; no genera cuadros adicionales. Eso acredita operaciones sobre archivos, pero no captura de cámara, grabación continua ni el video de sesión requerido por el MVP, y no implementa el requisito de mantener el último fotograma si el audio doblado termina después. Véanse `packaging/bundle-manifest.json` y `crates/denoise/src/ffmpeg_io.rs`.
- El sistema procesa audio de archivos de video para limpieza, lo que no demuestra captura de cámara ni sincronización de doblaje. Véase `docs/DESIGN.md`, sección de limpieza de audio y vídeo.
- Las funciones de captura de `AudioService` acumulan muestras y entregan el PCM al finalizar; su interfaz actual no ofrece bloques continuos al consumidor. `StreamPlayer` acepta bloques y espera el vaciado, pero no proporciona por sí mismo una pista persistida sincronizada. Véase `crates/avi-audio/src/lib.rs`, `capture_mono_pcm`, `capture_mono_pcm_until_enter` y `StreamPlayer`.
- La respuesta de `/dub` puede entregar fragmentos de audio antes de informar un error de síntesis; el audio ya reproducido no puede retirarse. El endpoint recibe una entrada completa y el límite vigente de doblaje es de 30 segundos. Véanse `docs/CLI/commands/SPEECH.md`, sección `speech dub`, y `crates/avi-core/src/limits.rs`.

### Relación entre necesidades y capacidades actuales

| Necesidad del MVP | Capacidad existente | Trabajo que exige el diseño |
|---|---|---|
| Obtener una voz propia o usar `default` | Clonación desde muestra y selección de voz ya disponibles en el motor. | Integrar la selección y creación en la interfaz, sin cambiar la voz durante una sesión. |
| Transcribir el habla en ventanas sucesivas | Parakeet procesa PCM completo por llamada y puede devolver marcas por palabra. | Proporcionar ventanas, decidir qué texto queda confirmado y conciliar bordes; las marcas son estimaciones. |
| Detectar actividad de voz y cerrar segmentos | La captura existente acumula audio; no expone al consumidor el flujo continuo necesario. El proyecto no dispone aún de VAD. | Proporcionar audio incremental, incorporar detección compatible con Rust y especificar la política de segmentos. |
| Traducir y sintetizar las intervenciones | Existen traducción español-inglés y síntesis con la voz seleccionada. | Coordinar llamadas sucesivas y sus resultados, modo por segmento, orden, espera y fallos. |
| Escuchar y conservar la salida en vivo | El reproductor consume bloques; el daemon puede entregar audio por streaming. | Establecer una salida lógica con monitorización opcional y conservarla con referencias temporales. |
| Revisar tomas y generar videos | Existe limpieza de audio de archivos de video. | Diseñar captura, organización de sesión, selección, sincronización, generación y recuperación; la limpieza no implementa estas funciones. |
| Usar una interfaz web local | Existe un daemon de loopback que rechaza solicitudes con `Origin`. | Definir el contrato de integración y su control de acceso sin suponer que el filtro actual puede omitirse. |

Esta tabla no afirma que una capacidad sin citar sea inexistente en todo el repositorio. Identifica qué debe demostrarse o diseñarse para cumplir el recorrido descrito.

## Comportamiento y arquitectura de referencia

La captura produce audio y video con referencias temporales. Un segmentador asigna a cada segmento un intervalo de audio y el modo que le corresponde. Los segmentos artificiales pasan por transcripción, traducción cuando procede y síntesis; los resultados se entregan en orden. La captura continúa durante el procesamiento. La sesión conserva audio original, video y salida en vivo, junto con la información necesaria para relacionarlos.

La interfaz permite elegir voz e idioma de entrada antes de la sesión, solicita cambios de modo y muestra tanto el modo aplicado a la entrada como el que corresponde a la salida lógica. Al detener, termina la captura de micrófono, se vacían los segmentos pendientes y la cámara continúa hasta un segundo después del más tardío entre el cierre del micrófono y el final de la última salida. Si no hay salida pendiente, la cámara continúa un segundo desde el cierre del micrófono. Los fallos de transcripción, traducción o síntesis no bloquean segmentos posteriores y el contenido faltante se registra como omisión.

Estos bloques describen responsabilidades y no fijan procesos, protocolos, formatos o bibliotecas. La ruta original y la artificial tienen latencias diferentes: el diseño definitivo debe preservar el orden acordado sin emitir simultáneamente dos modos para el mismo segmento y debe especificar cómo se almacena la salida lógica aunque la monitorización esté silenciada.

### Estados y relaciones temporales

La aplicación distingue la captura del audio de entrada, la salida lógica y su monitorización local. Silenciar la monitorización no interrumpe la salida lógica ni modifica la pista conservada. En modo original se conserva el audio capturado sin reproducirlo al hablante. El modo original debe preservar los silencios y el ambiente del intervalo seleccionado; no basta con concatenar solo las regiones que un detector de habla clasifique como voz. La forma de mantener esa continuidad al intercalar modos está pendiente de diseño.

Los estados funcionales mínimos son preparación, sesión en captura, finalización de captura, revisión y generación de videos. Al entrar en finalización deja de aceptarse audio nuevo del micrófono, se cierra en ese instante cualquier toma abierta, se termina el segmento abierto y continúa la cámara. La salida se vacía sin bloquear los segmentos posteriores cuando falla una síntesis; después se mantiene la cámara hasta un segundo después del más tardío entre el cierre del micrófono y el final de la última salida. Esta regla incluye el caso sin salida pendiente: un segundo de cámara desde el cierre del micrófono, para conservar un cierre visual también en modo original.

| Estado | Entrada o acción principal | Condición para avanzar | Material que debe conservarse |
|---|---|---|---|
| Preparación | Seleccionar idioma y voz; opcionalmente crear una voz. | El usuario inicia la sesión con la selección realizada. | La voz creada se conserva localmente para poder reutilizarse. |
| Captura | Capturar cámara y micrófono, procesar segmentos, solicitar cambios y marcar tomas. | El usuario solicita detener. | Video, audio original, salida lógica y referencias necesarias para revisión. |
| Finalización | Cerrar la entrada de micrófono y cualquier toma abierta; completar la salida pendiente mientras continúa la cámara. | Transcurre un segundo desde el más tardío entre el cierre del micrófono y el final de la última salida; sin salida pendiente, desde el cierre del micrófono. | El tramo de video del vaciado y su salida lógica, además de lo capturado antes. |
| Revisión | Revisar sesión y tomas, elegir fragmentos y solicitar versiones o descartar. | La persona realiza una selección o descarta el material temporal. | Lo necesario para generar las versiones solicitadas y, si se elige, revisar después la sesión. |
| Generación | Producir y guardar las versiones solicitadas. | Cada versión concluye correctamente, falla o es abandonada por el usuario. | Las versiones correctas y el material necesario para trabajos fallidos que sigan pendientes. |

Esta tabla describe estados observables, no exige que cada uno corresponda a un proceso o pantalla. Las versiones solicitadas se generan una a la vez y la revisión sigue disponible mientras se genera, como indica la generación de versiones. En particular, una selección o generación no debe interpretarse como autorización para descartar la sesión antes de cumplir la decisión de conservación del usuario.

Cada segmento necesita un identificador ordenado, los límites temporales de su audio de entrada, el modo y la voz asignados, el estado del procesamiento y, si existe salida, sus posiciones de inicio y fin en la línea temporal de la sesión. Los eventos de fallo deben asociarse al segmento afectado; una omisión no debe confundirse con un silencio intencional. Las tomas y selecciones conservan sus límites de entrada y deben relacionarse con los segmentos que los cruzan. La representación física y el reloj compartido son decisiones de implementación, no capacidades ya existentes.

Por ejemplo, si una intervención se captura entre los segundos 2 y 5 y su traducción se emite entre los segundos 4 y 8 de la misma sesión, el registro debe relacionar ambos intervalos. Una selección del video entre los segundos 2 y 5 incluye el habla original, pero su salida doblada termina en el segundo 8. Si otra salida asociada a habla posterior comienza antes del segundo 8, la extensión del video debe excluir esa salida externa; el audio exportado puede diferir de lo que sonó en ese intervalo durante la sesión. Estos tiempos son ilustrativos y no son un requisito de latencia.

El usuario puede solicitar cambios mientras continúan la captura y la salida. El segmento abierto mantiene su modo; los cambios se aplican en un límite y la reproducción conserva el orden de los segmentos. Si llegan varias solicitudes antes de ese límite, prevalece la última; durante silencio sin segmento abierto, el cambio se asigna al próximo segmento de habla. Un fallo de transcripción o traducción omite la salida artificial de ese segmento y permite continuar. La salida puede comenzar durante la síntesis; si esta falla, la parte ya emitida permanece y se omite el resto. En los tres casos se indica la incidencia, se conserva el original y no se cambia automáticamente a este.

### Información que debe intercambiar el sistema

La siguiente tabla define información necesaria para satisfacer los requisitos, no nombres de mensajes, formatos de serialización ni endpoints ya implementados. El contrato definitivo debe especificar tipos, unidades, reglas de orden y forma de comunicar errores para la alternativa de integración elegida.

| Operación o suceso | Información necesaria | Relación que debe preservar |
|---|---|---|
| Iniciar sesión | Identidad local de la sesión, idioma de entrada, voz artificial seleccionada y modo inicial. | El idioma y la voz permanecen asociados a la sesión y a las versiones posteriores. |
| Capturar | Bloques de audio y cuadros de video con sus posiciones temporales y una forma de asociarlos a la sesión. | El audio original debe poder recuperarse independientemente de la salida artificial y de la monitorización. |
| Informar estado de captura | Confirmación de que cámara y micrófono iniciaron, se interrumpieron o terminaron; causa observable si alguno no está disponible. | La interfaz no muestra una sesión en curso cuando no existe la captura requerida; las muestras recibidas antes de una interrupción siguen asociadas a la sesión. |
| Solicitar cambio de modo | Modo solicitado y posición de la solicitud respecto a la captura. | Los segmentos anteriores y el segmento abierto conservan su modo; en el límite posterior se aplica la última solicitud pendiente. Durante silencio sin segmento abierto se asigna al próximo segmento de habla. |
| Informar progreso de salida | Modo ya aplicado, segmento actual, salida reproducida, segmentos pendientes y fallos por etapa. | Distinguir el modo solicitado del que todavía se oye; el cliente puede silenciar la monitorización sin cancelar el procesamiento. |
| Cerrar segmento | Identificador y orden, intervalo de entrada y modo asignado. | Una intervención prolongada puede producir varios segmentos; sus resultados no deben adelantarse a los anteriores. |
| Procesar segmento | Resultado de transcripción y, cuando corresponda, traducción y audio sintetizado; estados de éxito o fallo. | Debe poder identificarse qué intervalo original produjo cada salida u omisión. |
| Emitir salida | Identificador del segmento, posiciones temporales de salida y bloques de audio o incidencia. | La salida lógica y su registro conservan el orden; silenciar audífonos no modifica la salida guardada. |
| Marcar o seleccionar | Intervalo de entrada de la toma o selección y relación con los segmentos que lo cruzan. | La revisión permite distinguir el intervalo elegido de cualquier extensión requerida por el doblaje. |
| Finalizar captura | Momento en que cesa el micrófono y estado de la salida pendiente. | Los segmentos capturados antes del cierre pueden finalizar; la cámara continúa durante el vaciado y el segundo final. |
| Confirmar sesión finalizada | Estado terminal, límite temporal del video y segmentos emitidos u omitidos. | La revisión no comienza hasta que finaliza el vaciado definido; un fallo de un segmento no impide confirmar los posteriores. |
| Generar versión | Intervalo, variante solicitada, sesión y voz asociada, estado y resultado de guardado. | Cada versión puede tener éxito o fallo independiente; los recursos necesarios se conservan mientras siga pendiente. |

El tiempo de entrada y el tiempo de salida representan posiciones distintas de la misma sesión. Un reloj de pared por sí solo no garantiza esa correspondencia: el diseño definitivo debe explicar cómo obtiene las posiciones, cómo las conserva al remuestrear y cómo detecta o representa discontinuidades. No debe afirmarse sincronización exacta hasta verificarla en la implementación. El contrato de transporte debe incluir, además, la identificación de sesión en cada operación, correlación de eventos con segmentos, mensajes de error tipados, cancelación o cierre y comportamiento de reconexión. La codificación de audio/video, el transporte elegido y las garantías de entrega pertenecen a la decisión técnica pendiente; NDJSON de la síntesis actual no satisface por sí mismo esos requisitos.

### Modelo temporal candidato

Este modelo describe las relaciones que debe poder reconstruir la aplicación. No prescribe una base de datos, un formato de archivo, nombres de campos de API ni un esquema ya existente.

| Entidad lógica | Información mínima | Uso |
|---|---|---|
| Sesión | Identificador, idioma de entrada, voz seleccionada, estado y origen temporal de la sesión. | Relacionar todas las pistas y conservar la selección de voz para las versiones posteriores. |
| Captura original | Video y audio original con sus intervalos y discontinuidades conocidas. | Revisar la sesión y producir la versión original sin depender de la síntesis. |
| Segmento | Identificador, posición de orden, intervalo propio de entrada, modo y estado; intervalo de contexto adicional si se utiliza. | Identificar qué audio se procesa y evitar confundir contexto repetido con contenido nuevo. |
| Salida lógica | Orden, intervalo de salida, contenido producido y referencia al segmento; incidencias cuando falte contenido. | Reconstruir lo emitido durante la sesión, aun con la monitorización silenciada. |
| Selección | Identificador, intervalo elegido en la línea temporal de entrada y origen como toma marcada o selección posterior. | Conservar lo seleccionado y calcular las relaciones con los segmentos que lo cruzan. |
| Versión solicitada | Selección, variante, voz asociada, estado de generación y ubicación del resultado si se guardó. | Mantener independientes los resultados y reintentos de cada versión. |

Cada intervalo debe expresar sus unidades y convención de extremos. Como alternativa para estudiar, los intervalos de muestras de audio pueden representarse como `[inicio, fin)`: incluyen la muestra de inicio y excluyen la de fin. Dos intervalos contiguos `[a, b)` y `[b, c)` no asignan dos veces la muestra `b`. Esto organiza el audio de entrada, pero **no prueba que Parakeet reconozca correctamente una palabra que cruce `b`**.

Si un tramo de audio es continuo y tiene frecuencia de muestreo `f`, la distancia temporal entre dos posiciones de muestra `a` y `b` es `(b - a) / f`. Esta relación solo describe ese tramo de audio: no sincroniza automáticamente los relojes del micrófono y la cámara, ni corrige pérdidas de muestras, remuestreo o deriva. El diseño elegido debe especificar cómo se representan esas condiciones y cómo se relaciona el tiempo de salida con el video.

**Invariantes que el diseño y las pruebas deben preservar:**

1. La captura original es independiente de la voz elegida, de la monitorización y de que la síntesis tenga éxito; una omisión en la salida no se convierte en borrado del original.
2. Cada unidad de entrada conserva el modo asignado y una posición de orden. El contexto que se reutilice para reconocer bordes no debe considerarse automáticamente contenido nuevo de la salida.
3. Un resultado de síntesis y cualquier fallo se relacionan con su segmento de entrada. Si el fallo ocurre tras emitir audio, esa parte permanece en la salida lógica y la parte faltante se registra como omisión.
4. La posición de salida se registra en la línea temporal de la sesión, no se supone igual a la posición de entrada. Desactivar la escucha de audífonos no cambia esa relación.
5. Una toma o fragmento conserva sus límites elegidos. La extensión de una exportación en vivo se registra como límite de salida de esa versión y no sustituye silenciosamente la selección original.
6. Una versión guardada correctamente permanece identificable aunque otra versión falle. Los recursos necesarios para completar las versiones pendientes no se descartan antes de la decisión de conservación del usuario.
7. Tras una interrupción, solo puede ofrecerse como recuperable la información que se haya conservado. El mecanismo de escritura y la forma de detectar datos incompletos siguen pendientes de diseño y prueba.

**Comprobaciones necesarias:** utilizar una captura con marcadores temporales conocidos, un cambio de modo y un segmento con retraso; comparar los intervalos capturados, la salida lógica y las versiones exportadas. Repetir con monitorización silenciada y con un fallo de síntesis para verificar independencia del original, orden y registro de omisiones. La recuperación exige interrumpir el proceso durante captura y durante generación en un entorno de prueba y comprobar qué datos quedaron realmente utilizables. Estas pruebas aún no se han ejecutado.

## Registro de decisiones abiertas

Único registro de lo que falta por medir o decidir. Cada fila se cierra con evidencia medida —hipótesis y criterio fijados antes de medir, equipo limpio— y su resultado se traslada a la decisión correspondiente de este documento; al cerrarse, la fila desaparece.

No hay decisiones abiertas para Windows. Linux y macOS quedan fuera del alcance de esta validación.

## Decisiones que deben cerrarse con evidencia

### Actividad vocal y segmentación

**Problema:** delimitar audio continuo con latencia útil sin perder ni duplicar palabras y sin confundir una pausa breve con el final de una intervención. El VAD estima actividad vocal; no reconoce por sí mismo límites gramaticales o entre palabras.

**Alternativas a investigar:** detector de actividad vocal compatible con Rust seguido de segmentación por pausas y límite de duración; ventanas temporales con transcripción y reconciliación; o combinación de detección y ventanas. Comparar con el export y motor Parakeet utilizados por el proyecto.

**Evidencia necesaria:** muestras representativas en español e inglés, habla continua y con pausas, y cortes cercanos a palabras; medir pérdidas y duplicaciones de palabras, demora hasta producir texto estable y carga del equipo. Registrar método, condiciones y resultados; decidir cómo conservar contexto y confirmar texto. Las marcas por palabra son candidatas para orientar la reconciliación, no una garantía de exactitud.

**Decisión sobre el proceso de selección:** comparar candidatos con Parakeet y elegir el VAD según la evidencia obtenida antes de cerrar el diseño. [Earshot](https://github.com/pykeio/earshot) ofrece detección continua implementada en Rust; [Silero VAD](https://github.com/snakers4/silero-vad) ofrece un modelo ONNX que podría evaluarse con el runtime ya usado por el proyecto. Eran candidatos identificados; la comparación de la sección «Comparación con referencia programada» eligió Silero VAD v6.3. Licencias verificadas: Silero VAD v6.3, MIT según el archivo `LICENSE` de su repositorio, y Earshot 1.2.2, MIT o Apache-2.0 según su `Cargo.toml`. La distribución del modelo está en la decisión del detector de actividad vocal, y la carga junto con STT y TTS se mide en la prueba de integración de la sesión.

La documentación consultada de Earshot ejemplifica ventanas de 256 muestras a 16 kHz; la implementación de referencia consultada de Silero ONNX recibe 512 muestras a 16 kHz y mantiene estado y contexto entre llamadas. Esas ventanas representan 16 y 32 milisegundos de audio, respectivamente; **no son la latencia del doblaje ni determinan cuándo cerrar un segmento**. Fuentes: [ejemplo de Earshot](https://github.com/pykeio/earshot) y [adaptador de referencia de Silero](https://github.com/snakers4/silero-vad/blob/master/src/silero_vad/utils_vad.py). Las fuentes enlazadas pueden cambiar: cualquier evaluación debe registrar la versión exacta, el modelo y las opciones empleados.

Para preparar una comparación reproducible, pueden evaluarse la versión de [Earshot 1.2.2](https://docs.rs/crate/earshot/1.2.2) y el modelo ONNX de [Silero VAD v6.3](https://github.com/snakers4/silero-vad/releases/tag/v6.3), fijando además la huella de cada artefacto realmente utilizado. La publicación de Silero declara cambios de modelo y de segmentación respecto a versiones anteriores, por lo que sus umbrales y resultados no deben trasladarse entre versiones sin comprobación. Estas referencias identifican candidatos para el experimento; no son decisiones de adopción ni mediciones de este proyecto.

| Aspecto de comparación | Earshot | Silero ONNX |
|---|---|---|
| Integración candidata | Biblioteca Rust que recibe ventanas de audio. | Modelo ONNX invocado por código Rust; el proyecto ya usa ONNX Runtime para Parakeet. |
| Adaptación de entrada | Preparar las muestras con la tasa y tamaño exigidos por la versión evaluada. | Preparar muestras y mantener o reiniciar los estados según el contrato del modelo evaluado. |
| Distribución | Evaluar dependencia compilada, versión y licencias. | Evaluar distribución y licencia del modelo, runtime existente y compatibilidad del export. |
| Decisión que no resuelve | La política de inicio, fin, cortes forzados y reconciliación de texto. | La misma política: una puntuación de actividad no identifica límites gramaticales. |

La captura puede entregar audio con tasa y número de canales propios del dispositivo, mientras Parakeet espera PCM mono a 16 kHz. El diseño definitivo debe especificar cómo se convierten las muestras para VAD y STT, cómo se conserva la correspondencia temporal con el video y cómo se manejan el estado y los límites al iniciar o cerrar la captura. La conveniencia de reutilizar una conversión no demuestra que el procesamiento conjunto cumpla el rendimiento necesario.

#### Algoritmo candidato inicial: VAD por ventanas y segmentos acotados (histórico)

Primera alternativa estudiada, ya sustituida por el segmentador por piezas fijado en «Decisiones de construcción»: una máquina de estados sobre ventanas del detector (espera, confirmación de inicio, segmento abierto) con parámetros de umbral, confirmación, cierre y duración máxima que nunca llegaron a fijarse. Su planteamiento dejó dos límites que el diseño vigente conserva: las marcas por palabra de Parakeet orientan la reconciliación pero no son límites acústicos exactos, y el reconocedor reinicia su estado por llamada, así que el solape por sí solo no decide qué texto conservar (véase la prueba histórica de corte forzado). Las condiciones de comparación que proponía —mismas grabaciones para cada alternativa, contraste contra el bloque completo y contra texto verificado, registro de pérdidas, duplicaciones, tiempos y consumo— son las que heredaron las pruebas posteriores. El benchmark de STT de `crates/avi-stt/tests/benchmark_latency.rs` sigue siendo la referencia de medición del reconocedor aislado. Nota de corpus: `parakeet_sample_16k.wav` contiene un saludo en inglés («Hello, how are you?»), verificado al escucharlo el 2026-12-21; su referencia anterior en español era incorrecta.

#### Referencia medida de STT por bloques completos (histórico, 2026-12-06)

El 6 de diciembre de 2026 se ejecutó el benchmark existente en un equipo AMD Ryzen 7 5825U, Windows NT 10.0.26300.0, con la revisión `39740dbe`, Rust 1.96.0 y ONNX Runtime 1.28.0. Se usó el modelo Parakeet ya provisionado, la compilación de pruebas sin optimización de release y las muestras WAV del repositorio. La ejecución fue offline y utilizó dos calentamientos y cinco transcripciones medidas por muestra, según el código del benchmark.

La ejecución usó PowerShell con `ORT_DYLIB_PATH` apuntando a `onnxruntime.dll` de la instalación local y el comando:

```powershell
cargo test --offline -p avi-stt --features native-stt --test benchmark_latency -- --ignored --nocapture
```

| Muestra | Duración de entrada | Mínimo | Mediana | Máximo | RTF mostrado | Error de palabras mostrado |
|---|---:|---:|---:|---:|---:|---:|
| `corpus_synthesis_16k.wav` | 8,00 s | 681,7 ms | 718,6 ms | 814,3 ms | 0,09 | 0,2143 |
| `corpus_watermark_16k.wav` | 6,56 s | 601,8 ms | 606,5 ms | 640,1 ms | 0,09 | 0,0833 |
| `corpus_responses_16k.wav` | 4,72 s | 460,5 ms | 482,3 ms | 549,6 ms | 0,10 | 0,1111 |
| `parakeet_sample_16k.wav` | 2,96 s | 321,2 ms | 334,7 ms | 380,5 ms | 0,11 | 1,3333 |

El RTF mostrado es la mediana de transcripción dividida por la duración de entrada. La última muestra produjo texto en inglés frente a la referencia en español del benchmark; por ello su error de palabras no debe utilizarse como evaluación de calidad bilingüe sin verificar la referencia audible. El benchmark terminó con resultado correcto, pero registra las métricas y no establece una puerta de aceptación de calidad para cada muestra.

Estos resultados son una referencia de **transcripción de bloques completos con el modelo ya cargado**, no de segmentación, traducción, síntesis, captura continua, consumo combinado ni latencia de extremo a extremo. No demuestran el cumplimiento de un objetivo de tiempo real. El benchmark informa mínimo, mediana y máximo; no conserva en su salida los tiempos individuales ni cuantifica su variación entre ejecuciones.

**Comparaciones experimentales independientes:**

1. **Reconocimiento:** con un mismo audio y referencia humana, comparar el resultado del bloque completo con la concatenación de ventanas sin reconciliar. Registrar inserciones, omisiones y cambios de orden especialmente en los bordes. Esto separa la degradación debida a dividir el audio del error de reconocimiento que ya existe con el bloque completo.
2. **Unión de ventanas:** mantener el mismo conjunto de ventanas y comparar la concatenación simple con cada estrategia candidata de reconciliación. Registrar contenido perdido, duplicado y tiempo hasta confirmar texto. El contexto retenido debe medirse: no basta con afirmar que el solapamiento evita errores.
3. **Detección:** usar las mismas grabaciones anotadas para cada detector, con sus versiones y configuraciones registradas. Comparar inicio y fin de habla, voz omitida y tiempo de cómputo. Un resultado binario de VAD representa actividad probable y no demuestra dónde termina una palabra o frase.
4. **Pipeline integrado:** una vez elegidas las condiciones anteriores, medir captura, detección, STT, traducción, TTS y salida durante intervenciones sucesivas. Registrar tiempo desde el habla hasta la salida correspondiente y evolución de la cola; un STT rápido en aislamiento no demuestra que el conjunto pueda sostener la entrada.

Las pruebas 1 a 3 reducen incertidumbre de componentes; la prueba 4 comprueba su interacción. No se debe presentar una comparación como medición realizada mientras no existan resultados y condiciones documentadas.

#### Comparación preliminar de los dos detectores (histórico)

En Windows NT 10.0.26300.0, con un AMD Ryzen 7 5825U, se ejecutó un comparador **temporal** en Rust, compilado en perfil `release`, con Earshot 1.2.2 y Silero VAD v6.3 sobre ONNX Runtime 1.28.0. Cada combinación de muestra y detector se ejecutó en un proceso distinto; se hicieron dos pasadas de calentamiento y cinco pasadas medidas. El tiempo informado comprende la puntuación de las ventanas y la preparación de datos de cada llamada, pero excluye la lectura del WAV, la carga del modelo, Parakeet, traducción, síntesis y reproducción. Silero se ejecutó con un hilo de inferencia. No se controló la carga externa del equipo ni se comparó el costo de integración final de ambos métodos.

Se utilizaron `voz65s_clean.wav` y `voz65s_noisy.wav` de `crates/denoise/tests/data/`: el repositorio los describe como la misma voz real limpia y con ruido a 10 dB SNR. Ambos son mono a 48 kHz. Para el experimento se convirtieron con `scipy.signal.resample_poly` de 48 a 16 kHz y se cuantizaron a PCM16; se obtuvieron 1 040 000 muestras por archivo. Se usaron NumPy 2.4.6 y SciPy 1.18.0. Las huellas SHA-256 de las entradas convertidas fueron `34b786cd47aa9a918376804255ff7b5ff276f8b873290b7f4cc3d05b08ea5e0d` para la limpia y `02e05e81f49665bd89227f57f5902ccfcfe030a7c2ed0c65ea5ed5b31ced6b0c` para la ruidosa. El modelo ONNX de Silero utilizado tuvo SHA-256 `f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31`.

Cada detector puntuó ventanas consecutivas, de 256 muestras para Earshot y 512 para Silero. Para esta comparación se clasificó provisionalmente como habla una puntuación de al menos 0,5; **ese valor no es un umbral aprobado para el producto**. El desacuerdo entre detectores se calculó sobre la línea temporal de 16 ms de Earshot, aplicando a cada par de sus ventanas la puntuación correspondiente de Silero. No se aplicaron las reglas de cierre de segmentos de la app.

Para reproducir la preparación de entrada, se convirtió cada muestra PCM16 de 48 kHz a `f64` dividiéndola por 32768, se aplicó `resample_poly` con factores 1 y 3, y se cuantizó el resultado redondeado a PCM16 tras limitarlo al rango representable. Cada pasada reinició el detector y el estado de Silero. Para Silero se normalizaron las muestras dividiéndolas por 32768, se antepusieron las 64 muestras de contexto de la ventana anterior —ceros en la primera— y se pasó el estado de tamaño `[2, 1, 128]`; la ventana final incompleta se rellenó con ceros. Las ventanas incompletas de Earshot también se rellenaron con ceros. Al calcular duraciones clasificadas solo se contó el audio original, no el relleno.

| Entrada | Detector | Duración clasificada como habla | Tiempo de puntuación: mínimo / mediana / máximo |
|---|---|---:|---:|
| Limpia | Earshot | 14,608 s | 34,138 / 35,034 / 35,628 ms |
| Limpia | Silero | 14,528 s | 237,760 / 238,582 / 257,330 ms |
| Ruidosa | Earshot | 23,472 s | 34,882 / 35,378 / 37,448 ms |
| Ruidosa | Silero | 24,096 s | 239,455 / 241,924 / 254,079 ms |

Los cinco tiempos observados, en orden de ejecución y en milisegundos, fueron:

| Entrada | Detector | Pasadas medidas 1 a 5 |
|---|---|---|
| Limpia | Earshot | 35,034; 35,591; 34,138; 34,522; 35,628 |
| Limpia | Silero | 238,582; 237,760; 257,330; 238,356; 254,689 |
| Ruidosa | Earshot | 34,882; 35,378; 34,947; 37,448; 36,869 |
| Ruidosa | Silero | 240,284; 243,424; 254,079; 241,924; 239,455 |

Con ese umbral, los detectores discreparon en 0,400 s de la grabación limpia y en 1,136 s de la ruidosa. Entre la entrada limpia y la ruidosa cambió la clasificación de 9,280 s para Earshot y 9,824 s para Silero. Estos son cambios entre clasificaciones, **no tasas de error**: no hay una anotación humana de actividad vocal para decidir cuál era correcta en cada instante.

Como contraste adicional con Parakeet, ambos detectores se ejecutaron sobre `corpus_synthesis_16k.wav`, una muestra sintética de ocho segundos. Una llamada independiente a `speech transcribe --word-timestamps` produjo 14 intervalos de palabra estimados. Al medir cuánto de cada intervalo coincidía con ventanas clasificadas como habla, la mediana fue 100 % para ambos; el menor solapamiento correspondió al intervalo reconocido como «en»: 46,2 % para Earshot y 57,6 % para Silero. Las marcas temporales y el texto proceden del propio reconocimiento, no de una anotación humana: esos porcentajes **no demuestran que se haya perdido una palabra**. El sistema candidato todavía no aplica padding, segmentación ni reconciliación de texto.

Se realizó después una prueba exploratoria de **recorte y transcripción**, separada de la comparación de puntuaciones: para cada detector, se agruparon ventanas con puntuación de al menos 0,5 cuando la separación entre ellas no superaba 300 ms y se añadieron 150 ms de margen a cada extremo, limitados a los ocho segundos del archivo. Estos valores son condiciones del experimento, no parámetros aprobados para la aplicación. Earshot produjo un solo recorte, entre 0,330 y 7,622 s; Silero produjo uno entre 0,330 y 7,638 s. Se transcribió cada recorte una vez con la CLI instalada y `--word-timestamps --no-daemon`.

En esta muestra, el texto reconocido para ambos recortes fue idéntico al del archivo completo; los tres resultados conservaron también los mismos errores frente a la referencia utilizada por el benchmark. No se obtuvieron unidades sucesivas ni un corte forzado dentro del habla, por lo que esta prueba no evalúa reconciliación entre segmentos ni demuestra que todos los cortes con esos parámetros conserven palabras. Tampoco mide la latencia de una sesión continua.

Las marcas de la última palabra reconocida ilustran otro límite: su final se estimó en 7,842 s al transcribir el archivo completo; al transcribir el recorte de Earshot se estimó en 7,133 s desde el inicio del recorte, equivalente a 7,463 s de la entrada original, y en el de Silero en 7,149 s desde el recorte, equivalente a 7,479 s de la entrada. No se dispone de una anotación humana para establecer cuál marca corresponde mejor al audio. Estas diferencias muestran que no debe usarse una marca de Parakeet como corte acústico exacto sin validación adicional.

#### Prueba exploratoria de corte forzado y contexto (histórico)

Sobre `corpus_synthesis_16k.wav`, de ocho segundos y 16 kHz mono, se eligió el instante 4,200 s para simular un corte forzado. Está dentro del intervalo 3,802–4,594 s que Parakeet atribuyó a la palabra reconocida como «clonacin» en la transcripción completa; esa ubicación es estimada, no una anotación acústica humana. La referencia de la muestra contiene la palabra «clonación».

Se compararon dos condiciones sobre el mismo archivo: dos bloques contiguos `[0, 4,2)` y `[4,2, 8)` sin audio compartido, y dos bloques `[0, 4,6)` y `[3,8, 8)` con 0,8 s de audio compartido. Cada bloque se transcribió una vez con la CLI local instalada, versión 0.52.0, y `speech transcribe --source-language es --no-daemon`. Los valores de corte y contexto son condiciones de este ensayo, no parámetros elegidos para el MVP. No se aplicó una regla de reconciliación al texto resultante.

| Condición | Primer bloque: final reconocido | Segundo bloque: inicio reconocido |
|---|---|---|
| Sin audio compartido | «…local con clon.» | «Nacin de Voz en espato…» |
| Con audio compartido | «…local con Clonazín.» | «con Clonacin de Voz en espato…» |

En el primer caso, el modelo devolvió partes distintas de la zona de la palabra a ambos lados del corte. En el segundo, reconoció contenido compartido en ambos bloques, pero produjo variantes distintas de la palabra. Por ello, simplemente concatenar los textos puede fragmentar contenido o repetirlo, y el solapamiento por sí solo no determina qué resultado conservar. Además, ninguna de las variantes anteriores reproduce exactamente «clonación».

Para contrastar también el inglés se generó localmente, con el TTS instalado y una voz sintética, la frase «This demonstration translates my voice while I continue speaking naturally.»; Parakeet reconoció ese mismo texto en el archivo completo. El audio resultante se convirtió de 24 a 16 kHz con `resample_poly` y se cuantizó a PCM16: 4,08 s y SHA-256 `bd34bcae7b8c787da57ae320c4ebe6e52b61a35b6fb652d8555cfd4c0b3785e2`. Con el mismo umbral exploratorio, cada detector clasificó 3,904 s como habla y sus clasificaciones discreparon en 0,032 s. Al agrupar con las mismas condiciones anteriores, ambos conservaron el intervalo completo; esto no permite comparar su precisión sin una referencia humana.

Se cortó después esa muestra en 1,300 s, dentro del intervalo 0,942–1,648 s atribuido por Parakeet a «translates». En bloques contiguos `[0, 1,3)` y `[1,3, 4,08)`, la primera transcripción terminó en «translates» y la segunda comenzó por «translates». Con bloques `[0, 1,7)` y `[0,9, 4,08)`, la primera terminó en «translates my» y la segunda comenzó por «translates my». Una concatenación directa repetiría palabras en ambas condiciones; no se aplicó reconciliación. Las marcas son estimaciones del modelo y no prueban la posición acústica exacta del corte.

Estos ensayos ilustran riesgos concretos, no miden una tasa de fallos: utilizan dos voces sintéticas, un corte elegido por muestra y una sola ejecución por bloque. Las transcripciones proceden de un ejecutable instalado cuya versión coincide con la versión declarada del paquete, pero no se ha verificado que ese binario sea idéntico al compilado desde la revisión de trabajo. Deben probarse otros cortes y voces, incluidos hablantes reales de ambos idiomas, y compararse con anotaciones humanas. Las pruebas de corte no miden procesamiento sostenido ni latencia del doblaje en vivo.

**Conclusión y límite:** en estas condiciones Earshot puntuó las ventanas en menos tiempo y ambos detectores modificaron sus clasificaciones al introducir ruido. Una sola grabación real, dos muestras sintéticas y un umbral exploratorio no permiten establecer cuál detecta mejor el habla ni elegir el VAD. Para cerrar la decisión faltan intervalos anotados, evaluación representativa en español e inglés, cortes y reconciliación con Parakeet, y carga del pipeline completo. Los tiempos de puntuación de audio ya capturado no son la latencia del doblaje en vivo.

#### Prueba exploratoria de unión de ventanas con habla continua (histórico; fundamento de la alineación por texto vigente)

El 7 de diciembre de 2026 se ejecutó, en el mismo equipo y con el ejecutable 0.52.0 instalado (no se verificó que sea idéntico al compilado desde la rama), una prueba de corte y recomposición sobre habla continua. Se usaron tres audios sin pausas intencionales: un pasaje sintético en español con la voz `default` (30,08 s, 97 palabras), uno en inglés (31,12 s, 92 palabras) y una lectura de voz real de una persona en español (18,00 s, 40 palabras, en silencio). La referencia es el texto que se sintetizó o se leyó, no una transcripción.

Cada audio se cortó en ventanas que se transcribieron por separado con marcas de palabra: 8 s para los sintéticos y 5 s para la voz real. En la unión con solape el paso fue de 6,5 s y 4 s, es decir, 1,5 s y 1 s compartidos. Todos los cortes cayeron dentro de una palabra: «tiempo», «y» y «artificial» en español; «almost», «cloning» y «Spanish» en inglés; «cámara», «mismo» y «datos» en voz real. Las reglas de unión comparadas, con las mismas ventanas, fueron:

1. **Directa:** concatenar las transcripciones de ventanas contiguas sin solape.
2. **Solape con deduplicación por tiempo:** cada ventana aporta las palabras cuyo punto medio queda antes del punto medio de la zona compartida.
3. **Retención del borde:** la última palabra de cada ventana no se confirma y la ventana siguiente aporta desde donde terminó lo confirmado, según los tiempos estimados.
4. **Solape con alineación por texto:** se alinean las últimas 10 palabras acumuladas con las primeras 12 de la ventana nueva; se toma el último bloque coincidente de al menos 2 palabras (de 1 si no hay otro), se descarta lo acumulado tras ese bloque y se añade el resto de la ventana nueva.

Una **palabra afectada** es una palabra del texto de referencia que, en el texto recompuesto, falta, aparece repetida o fue sustituida.

| Condición | Español sintético (97) | Inglés sintético (92) | Voz real, español (40) |
|---|---:|---:|---:|
| Archivo completo sin cortar | 0 | 0 | 0 |
| 1. Directa | 3 (3,1 %) | 2 (2,2 %) | 1 (2,5 %) |
| 2. Solape con deduplicación por tiempo | 6 (6,2 %) | 4 (4,3 %) | 2 (5,0 %) |
| 3. Retención del borde | 6 (6,2 %) | 4 (4,3 %) | 4 (10,0 %) |
| 4. Solape con alineación por texto | 0 | 0 | 0 |

En ninguna condición se perdieron palabras: todos los errores fueron palabras de más. Cortar y concatenar sin regla introduce palabras repetidas o inventadas cerca del borde, y los tiempos por palabra de cada ventana no bastan para deduplicarlas, porque cada ventana los estima por separado; esto confirma el límite ya descrito para las marcas de Parakeet. La alineación por texto de la regla 4 no produjo ninguna palabra afectada en los tres audios.

**Límites de esta evidencia:**

- La regla 4 se formuló después de observar el fallo de las reglas 2 y 3 y se evaluó sobre los mismos audios; no es una validación independiente. Se trata de una regla candidata, no adoptada.
- Hubo 4 cortes por pasaje sintético y 3 en la voz real. Sirve para mostrar que el mecanismo puede funcionar, no para estimar una tasa ni para acreditar el criterio de 2 %.
- Ningún corte coincidió con el inicio de una consonante oclusiva. Ese caso no se evaluó.
- Una sola toma, una sola persona, sin ruido de fondo y con el micrófono del equipo. Los sintéticos usaron una sola voz.
- La prueba recompone el texto cuando ya están todas las ventanas. En operación continua, las últimas palabras de una ventana no se pueden traducir hasta transcribir la siguiente, lo que añade espera en cada frontera. Esa espera no se midió.
- No se midió la traducción de fragmentos que cortan una frase, la síntesis ni la capacidad sostenida del conjunto. No se ejecutó la comparación de detectores sobre estos audios: los cortes fueron a tiempo fijo.

Con esta evidencia no hay motivo para descartar el modo simultáneo, y la alineación por texto es la regla a implementar primero. La decisión del detector de actividad vocal y la medición del recorrido completo siguen abiertas.

#### Comparación con referencia programada (histórico; la decisión Silero VAD v6.3 sigue vigente)

El 7 de diciembre de 2026 se compararon, en el mismo equipo, Earshot 1.2.2 y Silero VAD v6.3 con un comparador temporal en Rust compilado en perfil `release`. El modelo de Silero es el mismo de la comparación preliminar (SHA-256 `f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31`) y se ejecutó sobre ONNX Runtime 1.28.0 con un hilo. Cada detector tuvo un calentamiento y tres pasadas medidas.

**Corpus.** Por idioma, español e inglés, diez frases cortas sintetizadas con la voz `default`, sin comas, con los silencios de borde recortados por un umbral de energía (2 % del RMS máximo por tramo de 10 ms) y concatenadas con silencios de longitud exacta de 150, 300, 600 y 1000 ms, en ese orden cíclico. Eso da 9 pausas por archivo y 36 en total. Cada archivo se generó en dos condiciones: ruido de fondo gaussiano a −55 dBFS y ruido blanco a 10 dB de relación señal-ruido respecto de la habla. En total, 86,8 s de audio. Como la referencia son las posiciones programadas, no hubo anotación manual. Sus bordes son aproximados, por lo que se excluyen 30 ms en cada extremo de cada intervalo.

**Criterios fijados antes de medir.**
- **Pausa perdida:** una pausa programada cuyo interior queda menos del 80 % clasificado como no habla.
- **Falsa pausa:** un tramo de no habla de al menos 100 ms completamente dentro de una frase.
- **Habla perdida:** tiempo de habla de referencia clasificado como no habla. Un detector que pierde más del 2 % del tiempo de habla queda descalificado.
- **Umbral:** cada detector usa el mejor de 0,3, 0,5 y 0,7 entre los no descalificados. Es optimista, porque se elige sobre los mismos datos, y lo es igual para ambos.
- **Ganador:** el que acumula menos eventos, pausas perdidas más falsas pausas. Si la diferencia es de 2 eventos o menos, gana el más rápido.

**Resultados.**

| Detector | Umbral | Pausas perdidas (de 36) | Falsas pausas | Habla perdida |
|---|---:|---:|---:|---:|
| Earshot | 0,3 | 33 | 0 | 0,03 s (0,05 %) |
| Earshot | 0,5 | 14 | 2 | 0,59 s (0,88 %) |
| Earshot | 0,7 | 0 | 9 | 3,94 s (5,84 %), descalificado |
| Silero | 0,3 | 11 | 2 | 0,54 s (0,81 %) |
| Silero | 0,5 | 4 | 3 | 0,90 s (1,33 %) |
| Silero | 0,7 | 2 | 4 | 1,44 s (2,14 %), descalificado |

Con el mejor umbral permitido, 0,5 en ambos, Earshot acumula 16 eventos y Silero 7. La diferencia, de 9 eventos, supera el margen de 2, y gana Silero. Por longitud de pausa con umbral 0,5, Earshot perdió 11 de 12 pausas de 150 ms, 2 de 8 de 300 ms, 1 de 8 de 600 ms y ninguna de 1000 ms. Silero perdió 4 de 12 de 150 ms y ninguna de las demás. Esto se mantuvo en los cuatro archivos: Earshot perdió entre 3 y 4 de 9 pausas por archivo y Silero perdió 1 de 9 en todos. Excluidas las pausas de 150 ms, Silero perdió 0 de 24 y Earshot 3 de 24, así que la conclusión no depende de las pausas más cortas.

**Velocidad.** El tiempo total de puntuación fue de 41 ms para Earshot y de 425 ms para Silero sobre 86,8 s de audio, es decir, el 0,05 % y el 0,5 % del tiempo real. Frente a Parakeet, medido con un RTF de entre 0,09 y 0,11, no es un factor de decisión.

**Control con voz real.** Sobre la lectura de 18 s de una persona usada en la prueba de unión de ventanas, ambos detectores coinciden en el 98,3 % de los tramos de 16 ms y encuentran los mismos tres silencios de al menos 200 ms: un silencio inicial de 1,15 s y otros cerca de los 10,6 s y los 17,3 s. Esa toma no tiene referencia independiente, así que solo comprueba que no discrepan y no se usó para decidir.

**Decisión: Silero VAD v6.3.**

**Límites de esta evidencia:** la habla y las pausas son sintéticas; el ruido es blanco o gaussiano y no ruido de una habitación real; el umbral se eligió sobre los mismos datos; el control con voz real no tiene referencia; y no se midió la carga junto con STT y TTS ni el comportamiento con el segmentador completo.

**Variables y forma de observación:**

- Para reconocimiento, la variable independiente es el tratamiento del mismo audio: bloque completo o división en ventanas. La salida se compara con una transcripción humana fijada antes de ejecutar ambas condiciones. Se registran inserciones, omisiones y sustituciones; un cambio en el texto no se interpreta automáticamente como fallo del corte, porque el reconocimiento del bloque completo también puede equivocarse.
- Para reconciliación, las ventanas de entrada deben permanecer iguales y cambia únicamente la regla de unión de sus resultados. Se registran la cantidad de palabras duplicadas u omitidas en las zonas cercanas a cada límite y el tiempo desde el fin de cada ventana hasta la confirmación del texto. Una comparación de métodos que use límites de audio distintos no aísla el efecto de la reconciliación.
- Para detección, la referencia es una anotación temporal humana de habla y no habla sobre el mismo conjunto de grabaciones. Se comparan los intervalos detectados, el habla omitida y el tiempo de ejecución; identificar habla no demuestra que el contenido transcrito sea correcto.
- Para la prueba integrada, cada intervención necesita al menos la posición temporal del habla de entrada, el cierre del segmento, el inicio de la transcripción, la disponibilidad de texto, el inicio de síntesis y la primera muestra de salida. Se registra también la cantidad y edad de los segmentos pendientes a lo largo de la prueba. La diferencia entre la primera muestra de salida y el fin del habla correspondiente mide una demora distinta del tiempo desde que comienza la intervención; ambas deben etiquetarse.
- En todas las condiciones se identifican equipo, versión y configuración de cada componente, duración de los audios y estado de calentamiento. Se presentan resultados individuales y agregados sin sustituir la inspección de errores de borde por una media global. Los umbrales de aceptación se deciden después de disponer de observaciones representativas.

El benchmark existente de STT no demuestra la fidelidad de la voz sintética. La calidad perceptiva y la sincronización de video requieren evaluación propia.

### Integración de interfaz y motor

**Problema:** comunicar una interfaz de navegador local con el motor sin desactivar indiscriminadamente la protección existente frente a peticiones con `Origin`.

**Decisión adoptada:** la interfaz web y las operaciones gráficas se integran en el servicio local existente; no se añade un puente local separado. El servicio debe seguir enlazado a loopback, servir la interfaz y ofrecer rutas gráficas específicas. Esta decisión reduce procesos y ciclo de vida, pero amplía el daemon y exige diseñar y probar autorización para la interfaz sin rebajar las restricciones de las rutas CLI actuales. El canal nativo no instalará ni distribuirá navegador; la GUI exige que el usuario ya tenga uno compatible, y la CLI no depende de él.

#### Condiciones verificadas para una interfaz en navegador

Un **origen web** se identifica por esquema, host y puerto. `http://localhost:8000` y `http://localhost:8765` son orígenes diferentes aunque ambos apunten al equipo local. La captura mediante `getUserMedia` requiere un contexto seguro y autorización para cámara o micrófono; los navegadores consideran `localhost` un contexto potencialmente confiable. Esto permite estudiar una página servida localmente, pero no concede permisos de cámara ni acceso al daemon automáticamente. Véanse [MDN: captura de audio y video](https://developer.mozilla.org/en-US/docs/Web/API/MediaDevices/getUserMedia) y [MDN: contextos seguros](https://developer.mozilla.org/en-US/docs/Web/Security/Defenses/Secure_Contexts).

El daemon comprueba el encabezado `Host` y rechaza las solicitudes que llevan `Origin`, incluso si representan el origen de una página local. Los navegadores envían `Origin` también en peticiones `POST` del mismo origen, por lo que el middleware actual impediría las operaciones gráficas si se aplicara sin cambios. La integración elegida debe mantener el rechazo actual en las rutas CLI y definir middleware separado para rutas gráficas que valide el origen esperado. CORS controla qué respuestas puede leer JavaScript entre orígenes; no identifica por sí mismo al cliente local ni impide todas las solicitudes que cambian estado. Fuentes: `reject_foreign_origin` en `crates/avi-daemon/src/lib.rs`, [MDN: encabezado Origin](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Origin) y [MDN: CORS](https://developer.mozilla.org/en-US/docs/Web/HTTP/Guides/CORS).

El daemon actual atiende en una dirección loopback suministrada al preparar el servidor y su middleware permite hosts `127.0.0.1`, `localhost` o `[::1]` con puerto opcional. Para peticiones web, sin embargo, rechaza cualquier `Origin`; el propio comentario del middleware explica que sus clientes actuales son procesos locales que no envían esa cabecera. Por tanto, el servicio no está hoy listo para recibir directamente llamadas `fetch` de una página web. El contrato de `POST /synthesize` recibe texto y devuelve eventos NDJSON, entre ellos fragmentos de PCM de 16 bits, mono y 24 kHz; no recibe bloques de audio capturado ni representa una sesión de cámara/micrófono. Fuentes: `prepare_server`, `build_router_with_state`, `reject_foreign_origin` y `synthesize_handler` en `crates/avi-daemon/src/lib.rs`.

El archivo `crates/avi-daemon/src/lib.rs` contiene pruebas existentes para host ajeno, petición con `Origin`, petición sin `Host`, hosts de loopback y `shutdown` desde origen ajeno. Esas pruebas verifican la política vigente, no una futura interfaz. Si el diseño introduce rutas accesibles desde navegador, deberá conservar los casos aplicables al contrato existente y añadir comprobaciones específicas del nuevo límite de acceso. No se considera demostrada esa compatibilidad por el solo hecho de que las pruebas actuales existan.

El servicio loopback no debe tratar la dirección local como autenticación: un sitio web puede intentar enviar solicitudes al servicio local, y DNS rebinding puede conservar el mismo origen del atacante mientras cambia el destino a loopback. **Decisión adoptada para las rutas gráficas:** comprobar el nombre `Host`, aceptar solo el origen gráfico exacto y exigir un token impredecible ligado a la sesión, transmitido en una cabecera propia, en solicitudes que cambian estado. Las rutas CLI conservan su rechazo de cualquier `Origin`; no se habilita CORS general. OWASP recomienda validar `Host`, exigir autenticación en servicios locales y comprobar `Origin` en cambios de estado; MDN documenta que una cabecera propia activa la política de mismo origen para solicitudes del navegador. Fuentes: [OWASP: DNS rebinding](https://owasp.org/www-project-web-security-testing-guide/latest/15-Client-side/19-DNS_Rebinding/) y [OWASP: prevención CSRF](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html).

El 6 de diciembre de 2026 se ejecutó `cargo test --offline -p avi-daemon --lib origin` en la revisión `39740dbe`, con Rust 1.96.0 y sin features adicionales. Pasaron dos pruebas: `request_with_origin_is_rejected` y `shutdown_from_a_foreign_origin_does_not_stop_the_daemon`; se filtraron las otras 68 pruebas de la biblioteca. Estas pruebas construyen peticiones contra el router en el proceso de prueba. El resultado respalda esos dos comportamientos del daemon actual, pero no prueba una interfaz de navegador, una conexión de red real ni el resto de la política de `Host`.

#### Alternativas de integración

| Alternativa | Recorrido | Ventaja | Trabajo y límites que debe resolver |
|---|---|---|---|
| Servicio local único — elegido | El navegador habla con rutas nuevas del daemon, y el mismo proceso coordina captura recibida, segmentación Rust, inferencia y persistencia. | Un solo proceso de servicio y acceso directo al estado del motor. | Modificar el daemon para autenticar la interfaz web y autorizar cada operación gráfica sin ampliar los privilegios de `/shutdown` ni las demás rutas existentes; diseñar un canal apto para audio continuo, sesiones y cámara; verificar no regresión de los clientes actuales. |
| Puente local separado | El navegador habla con un servicio gráfico local dedicado; este valida las solicitudes y se comunica con el motor mediante una interfaz interna de proceso o del daemon. | La política de clientes locales del daemon puede conservarse separada de la entrada web. | Distribuir y supervisar un componente adicional; definir IPC o autenticación para el salto interno, cierre coordinado, errores y propiedad de cada sesión; el puente también debe resistir peticiones web ajenas y procesos locales no autorizados. |

La alternativa elegida sigue siendo local y requiere definir dónde se ejecuta la captura, cómo llegan los bloques al segmentador y quién conserva los datos. La compatibilidad de origen entre página y servicio no autentica por sí misma al usuario ni al proceso local. El diseño pendiente debe precisar el protocolo de eventos y audio, ciclo de vida de la sesión de grabación, manejo de reconexiones y cierre seguro; después debe verificarse que la CLI y los contratos existentes se mantengan.

**Duración del token de la GUI:** el daemon genera un token aleatorio por proceso y lo entrega al cargar la interfaz. El token vence al detener o reiniciar el daemon; las pestañas abiertas comparten esa autorización hasta ese reinicio. Es una decisión independiente de la sesión de grabación: el token protege las operaciones gráficas, no identifica una grabación ni su contenido.

#### Distribución y validación

El canal nativo distribuye el binario y sus dependencias declaradas; los modelos se aprovisionan por separado. La interfaz gráfica requiere un navegador compatible ya instalado y no distribuye uno embebido. Esta dependencia se limita a la GUI: el paquete no instala navegador y la CLI mantiene su contrato actual. El diseño debe identificar navegadores y versiones compatibles y el comportamiento cuando no haya uno disponible. La compatibilidad y el ciclo de instalación de los recursos gráficos siguen pendientes de validación.

El diseño contempla Windows, Linux y macOS. La demo puede presentarse tras su validación en Windows; Linux y macOS siguen requiriendo comprobación para respaldar la equivalencia multiplataforma. La validación de la alternativa elegida debe comprobar en cada plataforma: carga de interfaz sin servicio remoto, solicitud y rechazo de permisos de cámara y micrófono, operación con permisos concedidos, límites ante un origen web ajeno, conservación de las rutas actuales del daemon y ciclo de instalación y desinstalación. La compatibilidad no se considera demostrada por la documentación general de la API del navegador.

#### Decisiones de construcción

- **Canal de audio:** un WebSocket entre el navegador y el daemon, en ambos sentidos: bloques de audio capturado hacia el motor y, hacia el navegador, el audio doblado, el estado y los avisos. Hay que habilitar esa capacidad en el servidor: `crates/avi-daemon/Cargo.toml` declara `axum = "0.7"` sin funciones adicionales, y debe confirmarse al compilar que WebSocket no viene activado. En la versión 1 no hay reconexión. El orden de los bloques lo da el número de secuencia de su cabecera, y un salto en la secuencia o en la posición de la primera muestra se registra como discontinuidad en el registro de la sesión. El cierre está descrito en el ciclo de vida de la sesión.
- **Video de la sesión:** lo graba el navegador y envía trozos al daemon, que los escribe de forma continua para poder recuperar la sesión tras un cierre. El audio original se conserva aparte con un reloj común. La alineación entre el reloj de la cámara y el del audio se resuelve por calibración al exportar, como indica el reloj de sesión.
- **Pantalla:** Preact con TypeScript y Vite. Las librerías gráficas independientes del framework, como wavesurfer.js con sus plugins de regiones y línea de tiempo para elegir fragmentos libres, se montan dentro de los componentes mediante envoltorios finos. No se ha probado esa integración.
- **Compilación:** la pantalla se compila con un paso de `cargo xtask`; el resultado compilado no se versiona y no se compila desde `build.rs`. La interfaz queda tras una feature `app`: sin ella, compilar no requiere Node; con ella, si falta la interfaz compilada, la compilación falla con error. Los archivos compilados se incrustan en el binario. Debe comprobarse el encaje con `packaging/bundle-manifest.json`, la CI y los controles de coherencia de features.
- **Detector de actividad vocal:** Silero VAD v6.3 sobre ONNX Runtime, que el proyecto ya usa para Parakeet, con un modelo de 2,2 MB (SHA-256 `f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31`). Se eligió por la comparación con referencia programada y se integra detrás de una interfaz que permita sustituirlo. El umbral inicial de clasificación es 0,5. El modelo debe provisionarse como los demás, con su pin y su verificación de integridad, y su licencia debe añadirse al aviso de licencias de terceros.
- **Segmentador:** corta el habla en unidades completando piezas entre pausas, nunca a ciegas por tiempo. Una pausa es una racha de no-voz de 128 ms o más, con el corte 64 ms dentro de la racha; cada pieza entre pausas tenidas en cuenta se transcribe una sola vez, con 600 ms de lo que sigue tras el fin de la pausa para que el reconocedor puntúe bien su última palabra y al menos 1 s de voz previa, desde un corte pasado. Antes de transcribir, cada silencio de más de 1 s que quede dentro del tramo se acorta a 1 s y las marcas de las palabras se devuelven a su posición real: ese silencio solo existe entre intervenciones, porque 1 s ya es fin de turno, así que el habla continua no cambia. Sin acortarlo, un tramo con frases cortas y pausas largas llegaba a 38 s, tardaba en transcribirse en proporción y el reconocedor omitía frases (véase «Frases cortas entre silencios largos»). Las palabras del anticipo posterior pasan a la pieza siguiente por tiempo (empiezan cuando la voz ya paró: el margen antes del fin de la pausa es la duración de esa pausa, entre 0,2 y 0,45 s; un margen fijo de 0,45 s pasaba también la última palabra anterior a una pausa corta, con el signo que cierra la oración), y las del audio previo se quitan alineando por texto. La clase de la pausa es la puntuación de la última palabra conservada. Una pausa breve (64–96 ms) solo se tiene en cuenta con la unidad en 8 s o más; un fin de turno (1 s de no-voz) transcribe su pieza al momento y cierra siempre. La unidad se cierra en una oración desde 2 s, en una cláusula desde 2,5 s con entrada en español o 3 s en inglés, en cualquier pausa desde 14 s y, sin pausa utilizable a los 20 s, por el corte de seguridad inteligente (tras el último «. ? !», si no tras el último «, ; :», si no en el hueco entre palabras de menor voz). Si una pieza sin signo es seguida por una que empieza con mayúscula, la anterior se cierra como oración en su corte. En modo original se aplican las mismas reglas y también se transcribe cada pieza, porque los cortes dependen de la puntuación; una unidad doblada sin palabras no se emite. El texto de cada unidad es la unión de las palabras conservadas de sus piezas, sin una segunda transcripción al cerrar. El registro de la sesión anota el motivo de cada corte (`segment.cut`: `natural`, `sentence`, `clause`, `safety`, `end`).
  - El diseño anterior cortaba a ciegas a los 12 s y rehacía la cola con 1 s de solape, uniendo textos. Con habla continua, casi todos esos cortes caen dentro del habla y el WER sube a 7–9 %; con el segmentador por piezas queda en ~2 % y el reconocedor trabaja menos de la mitad.
  - Umbral de habla del detector, 0,5; confirmación de inicio de habla, 100 ms; margen previo al inicio, 200 ms.
- **Arquitectura de la sesión:** la lógica de la sesión en vivo —segmentador de audio, procesamiento de cada segmento y orden de la salida— vive en un crate nuevo, independiente del transporte, que usa los motores solo a través de los contratos de `avi-core` (`SttEngine` y `TranslationEngine`). Segmentar requiere al reconocedor: un hilo propio segmenta y transcribe en el orden del audio, así el hilo que recibe el audio nunca espera al reconocedor, y `mode.applied` se emite cuando ese hilo alcanza la solicitud. El daemon es un adaptador que expone ese crate por WebSocket y HTTP. El recorrido voz→voz de un segmento se implementa una sola vez en ese crate (`SegmentPipeline`) y lo comparten la sesión en vivo, `POST /dub` del daemon con su destino NDJSON y el doblaje local de la CLI (`speech dub --no-daemon`) con un destino propio que inyecta sus motores locales, de modo que no queda un recorrido duplicado: cualquier corrección del recorrido vale en las tres vías. Esto modifica rutas existentes: sus pruebas actuales (las de doblaje del daemon, las golden y la conformidad de contrato) deben seguir en verde. `avi-core` ya define un `Segmenter` y un `HierarchicalSegmenter`; el segmentador de audio debe llevar un nombre distinto. El crate se llama `avi-session`; su organización interna es una decisión de implementación.
  - El atraso de la reproducción entra al recorrido por la abstracción `LagSource`: la sesión provee su línea de tiempo de salida, que sigue en serie lo emitido, lo entregado y lo que el navegador informa con `output.played`; `POST /dub` y la vía local doblan un segmento suelto sin nada por delante y aportan atraso nulo (`NoQueue`). El control de tempo lee ese atraso proyectado al planificar cada frase.
- **Concurrencia con otros clientes:** mientras hay una sesión en vivo activa, la sesión reserva los motores de transcripción, traducción y síntesis. Las demás peticiones que los necesiten se rechazan con un error tipado que debe añadirse al contrato de la CLI y documentarse; las operaciones de solo lectura, como el estado y la lista de voces, siguen disponibles. Hoy el daemon sintetiza una operación a la vez con un candado global, `synthesis_lock`, y una petición que llega con el candado ocupado espera y avisa con el estado `queued`; la sesión no usa esa cola. La reserva se libera siempre que la sesión finaliza, también si el canal se corta, como indica el ciclo de vida de la sesión. El nombre del código de error lo fija el contrato de la CLI al documentarlo.
- **Unidad de traducción:** la unidad que cierra el segmentador es la que se traduce y se sintetiza, y su texto ya viene conservado de sus piezas. Todos los recorridos usan los modelos OPUS-MT tc-big con haz 1, que trabajan por oración: si reciben varias juntas, traducen una y descartan el resto sin avisar. Por eso ningún recorrido les entrega más de una. En la sesión en vivo la unidad se parte en trozos y cada uno se traduce como continuación de la oración que siga abierta, con hasta dos trozos anteriores ya emitidos como contexto (fuente combinada y prefijo duro de destino, con reglas de signo y reinicio tras cada oración cerrada, en la fuente o en la traducción). Se corta tras «. ? !»; un punto seguido de minúscula es una pausa que el reconocedor tomó por final, así que pasa a coma y el trozo siguiente continúa la misma oración. En `/dub` y en el doblaje local, que entregan la grabación entera como una sola unidad, se traduce por oraciones sin contexto.
- **Formato del audio:** el navegador envía el audio del micrófono como PCM de 16 bits mono a la frecuencia nativa del dispositivo, y el canal declara esa frecuencia al abrirse. El daemon convierte a 16 kHz mono para el detector de actividad vocal y para Parakeet con el remuestreo en Rust, y conserva el audio original a su frecuencia nativa. El audio sintetizado viaja de vuelta como PCM de 16 bits mono a la frecuencia de síntesis, 24 kHz según el contrato actual de `/synthesize`, sin conversión en el daemon. La conversión a 16 kHz debe usar el remuestreador con filtro antialias que ya alimenta a Parakeet en el camino del micrófono, `resample_antialias` de `avi-audio`, basado en `rubato` y con pruebas de 48 a 16 kHz de longitud exacta, sin desplazamiento y con rechazo de aliasing. Esa función trabaja sobre un buffer completo, y el remuestreador por bloques existente, `StreamResampler`, es lineal y no filtra al decimar, como advierte el propio código. La sesión necesita por tanto un remuestreador antialias por bloques con estado, que debe añadirse a `avi-audio` reutilizando `rubato`, con las mismas pruebas y compensando el retardo propio del filtro en el reloj de sesión. Medido en Chrome 159 sobre la máquina de la demo (2026-12-21): el contexto de audio por defecto negoció 48 kHz; la pista real entregó 48 kHz estéreo y la falsa, 44,1 kHz estéreo con las restricciones de eco activadas. La interfaz crea el contexto después de obtener la pista, con la frecuencia de la pista si el navegador la admite, y el procesador de captura reduce a mono explícitamente contando fotogramas, no canales: el conteo por un solo canal entregó exactamente 14.400.000 fotogramas en 300 s con el dispositivo falso. Dentro del procesador, las marcas se toman del reloj de audio (`currentTime`): `performance.now()` no existe en ese ámbito y su uso lo desactivaba en cuanto lanzaba la primera.

Continuidad de la captura (misma medición, 5 min): con el dispositivo falso no hubo ninguna ventana de 133 ms que se retrasara más de 9,1 ms sobre su cadencia. Con el micrófono real aparecieron 2247 ventanas para 14.380.800 fotogramas (el total que casa con el reloj de audio transcurrido, 299,661 s) y una sola ventana se retrasó 86,6 ms sobre su cadencia, así que el protocolo debe tolerar paradas ocasionales de ese orden y la detección de discontinuidad por secuencia y primera muestra sigue siendo obligatoria, no defensiva. El reloj del contexto de audio con el micrófono real quedó 350 ms por detrás del reloj de pared en 300 s (−1167 ppm); con el falso, 33 ppm por delante. Como todas las posiciones de la sesión son índices de muestra del mismo conteo, esa deriva no desalineaba nada interno —solo desplaza la correspondencia con el reloj de pared y con la pista del vídeo, que es exactamente lo que la calibración lineal de la exportación debe corregir (véase D-reloj).

#### Comprobación con dispositivos reales (2026-12-21)

Sesión guiada en Chrome 159 —la versión verificada del equipo de la demo— contra el daemon local, con la cámara USB y el micrófono reales y la escucha juzgada por el mantenedor con audífonos: español, voz `default`, unos 3,9 min, 17 segmentos y cero incidencias. La denegación de permisos mostró «No se pudo abrir la cámara y el micrófono; revisa los permisos del navegador y vuelve a intentarlo.» sin iniciar la sesión; con los permisos concedidos funcionaron la vista previa, el habla continua en ambos modos, un cambio de modo en pausa, una toma marcada y terminada, el silencio y la reactivación de la escucha y la detención con salida pendiente. El mantenedor no reportó retroalimentación.

Ajustes observados: la sesión registró 48000 Hz, 232,8 s de PCM original y `video/webm` en la ficha. La ficha por sí sola no identifica el códec ni los canales de la pista física.

Reloj: los 17 `output.played` llevan `reported_input_sample`. La diferencia entre la llegada y la muestra declarada tuvo mediana 78,3 ms. Los quince primeros avisos (66–119,3 ms) quedaron dentro de la tolerancia de 0,5 s. Los dos últimos (1375,3 y 1414,3 ms) la superaron y en ellos prevaleció la llegada. El servidor deja de leer al recibir `session.stop`, por lo que esos avisos son anteriores a la parada del canal. Falta el registro local de esa sesión para calcular el retardo de detección del navegador.

El procesador declaró 5821 posiciones adelantadas en 64 muestras al incluir el paquete en curso. Tras pasar a contar las muestras ya emitidas, la siguiente sesión registró cero discontinuidades.

El mantenedor escuchó cortes al empezar algunas frases. Con la espera fija de 250 ms, en los segmentos 2 y 5 había solo 190 ms de audio al comenzar la reproducción. Al agotarse, la cola añadió otros 250 ms a unos 10,7 ms de retraso y programó dos huecos de 260,7 ms. Se cambió el arranque para esperar 400 ms de audio disponible, contando la reproducción pendiente anterior, o el fin del segmento si es corto. El margen de programación de 30 ms se aplica solo al inicio tras silencio. En Chrome 159.0.8154.108 con dispositivos simulados y el corpus sintético, 97 bloques en siete segmentos encadenaron sin huecos internos programados. La CPU total muestreada cada segundo alcanzó el 61 %. Los cinco avisos anteriores al vaciado coincidieron en muestras con el servidor; los dos segmentos emitidos durante el vaciado solo tienen evidencia local de reproducción. Queda pendiente confirmar la escucha con dispositivos reales.
- **Estructura de los mensajes:** un solo WebSocket. Los mensajes de control y los avisos son JSON; los bloques de audio son binarios y llevan una cabecera mínima con el tipo, el identificador de segmento y un número de secuencia. El protocolo es propio y lleva versión. El catálogo de la versión 1 está en la sección «Catálogo de mensajes».
- **Reloj de sesión:** la referencia común es el contador de muestras del micrófono, que empieza en cero al iniciar la sesión. Cada segmento, toma y selección se expresa en esa unidad. El navegador informa, con `getOutputTimestamp`, en qué muestra de entrada empezó a sonar cada salida. Si el reloj del contexto de audio se detiene, la captura pierde audio mientras el tiempo real sigue: el navegador lo detecta al llegar cada bloque, comparando el reloj del equipo con el del contexto (salto de 250 ms o más), y suma lo perdido a la primera muestra de los bloques siguientes y a `output.played`. El daemon registra la `discontinuity` y rellena el hueco con silencio, hasta 60 s, también en el audio original; un salto mayor solo se registra. Así el atraso proyectado no se infla y el audio sigue alineado con la pista del video. La voz dicha durante el hueco no se dobla, aunque el video puede conservarla. El video se ancla al inicio de la sesión y debe grabarse con su pista de audio: al exportar se mide el desfase de arranque y la deriva comparando el audio original guardado con esa pista y se corrige. `MediaRecorder` no entrega marcas de tiempo por trozo y MDN describe `performanceTime` solo como una estimación, así que la precisión alcanzada debe medirse. La calibración estima el desfase de arranque y la deriva con una correlación cruzada entre el audio original guardado y la pista de audio del video, en ventanas al inicio y al final de la sesión, y aplica una corrección lineal entre ambas. La búsqueda gruesa se hace a 2 kHz, con pasos de 0,5 ms, y después se afina a 16 kHz: la voz deja de parecerse a sí misma en pocos milisegundos, y el paso anterior de 10 ms se saltaba el desfase correcto en algunas sesiones y dejaba sus videos sin generar (medido en 38 ventanas de 12 sesiones, donde la búsqueda nueva coincide siempre con la exhaustiva). No se fija una tolerancia de desfase, porque no se exige sincronización labial perfecta; el desfase residual se mide en la validación y se informa. Precisión de `output.played` (medida el 2026-12-21, 200 salidas programadas a 48 kHz en Chrome 159): la conversión directa por `getOutputTimestamp` llega sistemáticamente ~48 ms tarde frente al instante programado en el reloj del contexto, casi exactamente la latencia de salida declarada del contexto (42 ms), con una dispersión de pocos milisegundos (el grueso entre +44 y +54 ms); la primera marca tras crear el contexto es un atípico de −224 ms hasta que la salida se establece. La implementación descuenta descartar esa primera marca y corregir por la latencia de salida del contexto, con lo que el residual medido queda dentro de ±10 ms (p95 ≈ +6 ms tras la corrección), suficiente para el lazo de tempo. Prototipo de calibración en el scratchpad (2026-12-21): tres casos sintéticos de 120 s con desfases de +437, −812 y +50 ms y derivas de +1200, −1167 y +200 ppm —uno de ellos tras codificar la pista del vídeo a Opus en WebM y decodificarla— recuperaron el desfase con error ≤11 ms en los tres puntos de control tras la corrección lineal entre ventanas de 10 s, buscando también retardos negativos con acolchado de silencio virtual. Confirmado sobre una grabación real de `MediaRecorder` de 123 s (cámara USB a 720p30, Chrome 159, pitidos de calibración a los ~0, ~60 y ~114 s): la correlación entre la pista del vídeo y el audio original recuperó el desfase inicial en −9 ms y la deriva en −1628 ppm, con residuo ≤5 ms frente a los tres pitidos conocidos tras la corrección lineal. Ese residuo es el que cabe esperar al exportar en este equipo; la calibración se aplica igual sobre voz, cuya ventana de 10 s puede acotar aún más el error al principio y al final.

En una segunda comprobación con dispositivos reales, el mantenedor indicó que en general se escuchó bien. No recuerda si percibió un corte en el primer audio. De los 83 bloques programados, el quinto del primer segmento dejó un hueco de 221,3 ms respecto al fin programado del anterior. En el PCM guardado hay un tramo de baja energía entre 1,13 y 2,27 s de ese segmento. No se registró la señal que salió por los audífonos, por lo que queda indeterminado si el hueco produjo un corte audible. La CPU total alcanzó el 63 % en muestras de un segundo; ese dato no permite atribuir el hueco a la carga del equipo.

La pista de entrada entregó dos canales a 48 kHz y la cámara 1280×720 a 30 fps. Las diez muestras declaradas coincidieron exactamente con el registro del servidor. El retardo de detección tuvo mediana de 4,76 ms y máximo de 14,31 ms; la latencia de salida declarada fue de 42–43 ms.

| Segmento | Muestra del navegador | Muestra del servidor | Retardo de detección (ms) |
|---:|---:|---:|---:|
| 0 | 454560 | 454560 | 0,74 |
| 1 | 639904 | 639904 | 12,93 |
| 2 | 1143456 | 1143456 | 1,17 |
| 3 | 1758752 | 1758752 | 14,31 |
| 4 | 2317472 | 2317472 | 5,74 |
| 5 | 2731680 | 2731680 | 0,34 |
| 6 | 3310624 | 3310624 | 3,79 |
| 10 | 4586016 | 4586016 | 6,90 |
| 11 | 5038624 | 5038624 | 2,30 |
| 12 | 5456160 | 5456160 | 8,13 |

**Comprobación de la señal renderizada (2026-12-21).** La sonda opcional `node web/diagnostics/playback.mjs` registra en una carpeta temporal el PCM recibido (`received.wav`), la señal tras la ganancia de escucha (`rendered.wav`), los tiempos por bloque y el informe (`report.json`). En caso de cierre anticipado conserva la parte recibida y la medición queda incompleta. El control `--control` distinguió una pausa presente en la fuente, un hueco añadido de 100 ms entre bloques y una pérdida de 40 ms dentro de un tono. La comparación con la referencia renderizada sin conexión señala ventanas de 10 ms con RMS de referencia ≥ 0,01 y RMS observado < 0,001, separando los silencios solicitados por el usuario. La sonda mide hasta la salida del grafo de Chrome; quedan fuera el sistema de audio de Windows y los audífonos.

Sesión real `20261221t224828z-mgyn9w`, Chrome 159.0.8154.108, 67,24 s de señal registrada a 48 kHz: los 44 bloques recibidos (10,55 s de síntesis a 24 kHz) coincidieron byte por byte con `live-output.pcm`. En siete segmentos se observaron 37 uniones internas sin huecos, cero ventanas con señal ausente, cero discontinuidades de entrada y cero incidencias. La correlación por bloque entre la señal recibida y la renderizada, tomando una muestra de cada dos de la salida a partir del inicio programado, superó 0,99999 en los 44 bloques. La espera desde la llegada del primer bloque hasta el inicio programado fue de 110–550 ms (mediana 281 ms); la CPU total máxima muestreada cada segundo fue del 53,1 %. Esta corrida no determina la causa del hueco anterior de 221,3 ms ni acredita todas las condiciones de carga.

| Segmento | Muestra del navegador | Muestra del servidor | Retardo de detección (ms) |
|---:|---:|---:|---:|
| 0 | 300064 | 300064 | 7,94 |
| 1 | 753696 | 753696 | 12,46 |
| 2 | 1181344 | 1181344 | 15,63 |
| 3 | 1534624 | 1534624 | 15,75 |
| 4 | 2116896 | 2116896 | 11,93 |
| 5 | 2579104 | 2579104 | 15,56 |
| 6 | 3051424 | 3051424 | 14,41 |

Retardo de detección: mediana 14,41 ms y máximo 15,75 ms. El mantenedor confirmó que escuchó bien la sesión y aceptó la comprobación de captura el 2026-12-21.

- **Canal del video:** los trozos de video suben por un segundo WebSocket, distinto del de audio y control, para que un trozo grande no pueda retrasar los bloques de audio que fijan el retraso del doblaje. Como el video se alinea al exportar por calibración y no por el canal, ambos canales no necesitan sincronizarse entre sí. Ese segundo canal usa la misma autorización con token y la misma comprobación de origen. Cada trozo lleva el identificador de la sesión y un número de secuencia, y el daemon confirma cada trozo recibido; tras una reconexión, el navegador reenvía desde el último trozo confirmado y el daemon descarta duplicados. El formato de esos mensajes está en el catálogo de mensajes.
- **Almacenamiento de la sesión:** cada sesión es una carpeta bajo el directorio de datos de la aplicación (`data/sessions/<id>/`), junto a las voces y los audios sintetizados. Contiene archivos de solo añadir: el audio original en PCM de 16 bits a su frecuencia nativa, el video como los trozos recibidos concatenados en orden, la salida en vivo en PCM de 16 bits a 24 kHz y un registro de eventos con un objeto JSON por línea. No hay base de datos. Cada evento se escribe y se vuelca a disco al producirse. Al reabrir, el daemon revisa las carpetas cuya sesión no está finalizada, descarta la última línea del registro si quedó incompleta y ofrece recuperar o descartar lo conservado. Una sesión recuperada queda finalizada y deja de ofrecerse. Las sesiones reciben el mismo tratamiento que las voces clonadas: son estado de la aplicación y la desinstalación las elimina con la confirmación que ya pide; esto exige añadir la categoría correspondiente a `cleanup` y documentar el cambio. El registro refleja los eventos del catálogo de mensajes. Los archivos de la carpeta son `session.json` (identificador, idioma de entrada, voz y estado), `original.pcm`, `video.<ext>`, `live-output.pcm` y `events.jsonl`; la extensión del video depende del tipo que informa `video.start`. Cada bloque de audio y cada trozo de video se escriben y se vuelcan a disco al recibirse. Por cada trozo de video, el daemon anota en el registro su número de secuencia y el tamaño acumulado del archivo antes de enviar la confirmación. Al recuperar, el archivo de video se trunca al último tamaño anotado y el audio original a un múltiplo de 2 bytes, de modo que lo que se ofrece como recuperable es lo que se confirmó.
- **Apertura de la interfaz:** un comando nuevo de la CLI, `app`, arranca el daemon si no está en marcha, con el mismo procedimiento que `daemon start`, y abre el navegador predeterminado en la dirección de la interfaz. Si el daemon ya está en marcha, lo reutiliza sin reiniciarlo. Si no puede abrir el navegador, termina con error y muestra la dirección para abrirla a mano. Cerrar la pestaña no detiene el daemon; se detiene con `daemon stop`. Los fallos de arranque del daemon conservan sus códigos de salida (4 `model_missing`, 5 `daemon_unreachable`, 6 `port_in_use` y 16 `daemon_stop_failed`). La imposibilidad de abrir el navegador sale con 1 y el `reason` `browser_unavailable`, porque el contrato de la CLI reserva ese tratamiento a las precondiciones de entorno cuyo remedio no es un comando de la CLI. El sobre JSON reutiliza las claves comunes del contrato y añade `url` y el estado del daemon, `started` o `already_running`. Hay que implementar la apertura del navegador en Windows, macOS y Linux. Arrancar el daemon en una medición con esta rama tardó entre 9,7 y 11,5 s, casi todo por el calentamiento del motor; la primera apertura tarda lo mismo. El comando se añade al contrato de la CLI con su documentación y sus pruebas golden. La feature de compilación que incluye la interfaz se llama `app`, igual que el comando.
- **Ciclo de vida de la sesión:** si el canal de audio y control se corta sin `session.stop`, por ejemplo al cerrar la pestaña, se trata como detener: se vacía la salida pendiente, se finaliza la sesión y se libera la reserva de los motores. No hay reconexión en la versión 1. `daemon stop` con una sesión activa es una parada ordenada: el daemon la trata como una solicitud de detener, vacía y finaliza antes de apagarse, con un tope de 30 s sin progreso, es decir, sin completar un segmento ni emitir audio, un valor inicial con un margen amplio sobre los 7 s máximos que tardó en servirse un segmento de 5 s en la medición del recorrido; superado el tope, se apaga conservando lo guardado hasta ese momento y la sesión queda recuperable. Si se solicita iniciar una sesión con una operación de la CLI en curso, el inicio se rechaza con el error de motor ocupado y no espera.
- **Navegadores:** Chrome y Edge, es decir, Chromium. Firefox y Safari no se validan en el MVP: la interfaz debe detectar un navegador no soportado, mostrar un mensaje claro y no iniciar la sesión. La pantalla pide a `MediaRecorder` el tipo `video/webm;codecs=vp9,opus` si `isTypeSupported` lo admite y, si no, `video/webm`; el tipo elegido viaja en `video.start`. Las versiones mínimas de Chrome y Edge son las versiones con las que se valide el MVP, y se registran en la validación. Parámetros de captura adoptados (medición del 2026-12-21 en la Ryzen 7 5825U de la demo, Chrome 159, equipo limpio): la pantalla pide 1280×720 a 30 fps como ideal y no solicita más resolución, con `timeslice` de 1000 ms. Medido: con el dispositivo falso, la codificación aislada costó 0,17–0,43 núcleos según resolución y códec (el patrón falso genera a 20 fps); con la cámara real USB a 720p30, 0,73 núcleos y 2,19 Mbps (~16 MB/min de material temporal). En contención con el pipeline de doblaje (5 repeticiones por fase, corpus de 8 s), la mediana de síntesis pasó de 3,2 s sin grabación a 3,4 s grabando a 720p (+6 %, igual con cámara real) y a 3,6 s a 1080p falso (+12,5 %); el tiempo total por doblaje apenas varió (+0,4 % a 720p, +2 % a 1080p) porque domina la reproducción a ritmo real. El `timeslice` de 5000 ms no redujo el coste de codificar de forma medible y retrasa los trozos, así que se adopta 1000 ms por su cadencia de confirmación y recuperación. La puerta sintética completa sigue cumpliendo con el navegador grabando a la vez. En Edge 159 con el dispositivo falso, la misma grabación de 720p vp9 costó 0,26 núcleos y 0,57 Mbps, equivalente a Chrome, y con la cámara real grabó a 720p30 vp9 con audio a 48 kHz (30 s de CPU del navegador en 30 s de grabación, ~2,8 Mbps). Versiones validadas el 2026-12-21: Chrome 159.0.8154.108 y Edge 159.0.4402.72, que quedan como versiones mínimas soportadas del MVP hasta que una validación posterior las baje con evidencia; el comportamiento ante permisos denegados se confirma en la validación E2E de las pantallas.
- **Generación de versiones:** las versiones solicitadas tras una sesión se generan una a la vez, en una cola secuencial en el orden en que se pidieron. La generación usa los motores de voz, de modo que mientras hay una en curso no se puede iniciar una sesión nueva: el inicio se rechaza con el error de motor ocupado. La revisión no usa los motores y sigue disponible; las solicitudes nuevas se añaden a la cola. Abandonar la versión en curso libera los motores para la siguiente de la cola o, si no quedan, para una sesión nueva. No existe pausa ni reanudación de una generación. La espera que esto impone entre dos sesiones consecutivas se midió en una sesión de 213 s con 106 s de habla: unos 53 s por versión original o en vivo y unos 110 s por versión artificial. Una versión artificial sintetiza solo las frases de su selección; si hay que traducir, las anteriores se traducen también, sin sintetizarlas, porque cada traducción continúa las precedentes. La revisión muestra el avance y el tiempo restante de cada versión: la parte de habla ya doblada y los segundos ya codificados que informa FFmpeg, ponderados por el coste previsto de cada etapa (4 s de preparación, 0,23 s por segundo de vídeo y 0,57 s por segundo de habla), y corregidos con el ritmo real de la cola.
- **Distribución del detector de actividad vocal:** `setup` lo descarga como los demás modelos, desde un repositorio propio de Hugging Face (`CristianRojaas/silero-vad-v6.3-onnx`) con una copia idéntica del archivo medido: 2.204.103 bytes y la SHA-256 ya registrada. El proyecto original solo lo publica en GitHub. Es la v6.3, la más reciente (2026-11-23) y la que distribuye el paquete oficial. El modelo es opcional al arrancar el daemon, y una sesión sin él falla con `model_missing`.
- **Ubicación del código ONNX del detector:** `avi-stt`, tras el contrato de `avi-core`, porque ese crate ya concentra el código de ONNX Runtime y así `avi-session` queda sin dependencia nativa.
- **Parada ordenada:** el vaciado vive en el daemon y aplica a toda rutina que lo detenga (`daemon stop`, `cleanup`, `self update`, `self uninstall` y `setup --force-update`). La rutina compartida de parada espera mientras `/health` informa progreso de vaciado, en lugar de aplicar su tope global.
- **Voz borrada o reemplazada:** la sesión se conserva. Las versiones original y en vivo se exportan, y las versiones artificiales fallan con `voice_not_found`, porque necesitan la voz para sintetizar.
- **Exportación:** MP4 con H.264 y AAC, siempre recodificado, en `<Videos>/AI Voice-InterConnector/<id de sesión>/`. La carpeta Videos se resuelve con `directories::UserDirs::video_dir` y puede desviarse con `AVI_VIDEOS_DIR`. Los videos exportados son del usuario: sobreviven a `cleanup` y a la desinstalación.
- **Pista de las versiones artificiales:** la voz sintetizada sobre silencio, sin el audio original.
- **Colocación:** cada frase empieza en el inicio de su segmento o justo al terminar la anterior, sin cambiar la velocidad. Si la última termina después del video, se prolonga el último fotograma. El ritmo de síntesis de estas versiones es el natural, sin control de tempo: decidido el 2026-12-21 tras medir en el scratchpad una frase inglesa de 10,325 s para una ventana de 8 s —a ritmo natural desborda 2,325 s y se escucha íntegra; encajada estirando el audio por 1,29 perdió además una palabra en la retranscripción (WER 0,036 → 0,071)— y tras la escucha del mantenedor, que juzgó la versión natural más inteligible y natural que las estiradas. El control de tempo queda para el lazo de atraso en vivo, no para la exportación.
- **Atribución de selecciones:** un segmento completamente dentro se incluye, uno completamente fuera se excluye, y uno que cruza el límite se avisa con la propuesta de mover el límite al borde del segmento.
- **Detección de frase cortada:** Silero sobre el original guardado. Si el límite cae en habla, se propone el punto medio del silencio de al menos 400 ms más cercano. Comprobado el método en el scratchpad (2026-12-21) con un VAD de energía sobre una señal construida con silencios conocidos (0,8 s, 0,15 s y 1,2 s entre ráfagas de voz): detectó exactamente los dos silencios largos insertados, no propuso mover ningún límite ya dentro de ellos y propuso el punto medio del silencio largo más cercano para los límites en habla o en el silencio corto; el desplazamiento resultante llegó a 4,12 s cuando el silencio largo más cercano estaba lejos, así que la revisión debe mostrar ese salto al usuario antes de aceptarlo. Con el Silero real del producto sobre la misma señal controlada, las fronteras detectadas coincidieron dentro de una ventana (32 ms) y el comportamiento fue idéntico; falta su confirmación sobre voz real en la validación de las pantallas.
- **Corpus de medición:** voz `default` con textos versionados y semilla 4, más 1 minuto de voz real leída por el mantenedor, solo como confirmación. Ningún audio sintetizado ni grabado se versiona.
- **Motivos nuevos:** `engines_reserved` (6), `browser_unavailable` (1), `app_unsupported` (1), `unauthorized` (1), `unsupported_version` (1) e `invalid_frame` (1). Una sesión desconocida no tiene motivo propio: se responde con el preexistente `invalid_identifier` (2).
- **Calibración de reloj:** ventanas de 10 s al inicio y al final, o la sesión entera si dura menos de 20 s, con búsqueda de desfase de ±1 s. Son valores iniciales y el desfase residual se mide en la validación de Windows.

#### Catálogo de mensajes

Versión 1 del protocolo. Todas las posiciones de entrada son índices de muestra de 64 bits, contados desde el inicio de la sesión según el reloj de sesión. Los enteros de las cabeceras binarias van en little-endian y el audio es PCM de 16 bits con signo, también en little-endian.

```
CANAL DE AUDIO Y CONTROL (WebSocket 1)

Navegador -> daemon (JSON)
  session.start  {v, token, input_language: es|en, voice,
                  mode: original|es|en, sample_rate}
  mode.request   {mode}
  take.mark      {action: start|end}
  output.played  {segment_id, input_sample}
                 muestra de entrada en que empezó a sonar una salida
  session.stop   {}

Navegador -> daemon (binario)
  audio.in  [tipo=1][seq u32][primera_muestra u64]
            + PCM16 mono, frecuencia nativa

Daemon -> navegador (JSON)
  session.ready    {session_id, v}
  mode.applied     {mode, from_segment_id}   modo asignado a la entrada
  segment.closed   {segment_id, start_sample, end_sample, mode}
  output.started   {segment_id, mode}        modo que está sonando
  output.ended     {segment_id, status: complete|partial|omitted}
  incident         {segment_id, stage: segmentation|transcription|translation|synthesis,
                    reason}
  backlog          {pending_segments, oldest_wait_ms}
  session.draining {}
  session.ended    {final_input_sample, emitted, omitted}
  error            {reason, message}

Daemon -> navegador (binario)
  audio.out [tipo=2][segment_id u32][seq u32]
            + PCM16 mono 24 kHz

CANAL DE VIDEO (WebSocket 2)
  video.start  {session_id, token, mime_type}
  video.chunk  [tipo=3][seq u32] + bytes
  video.ack    {seq}        (daemon -> navegador)
  video.end    {last_seq}
```

**Autorización:** el primer mensaje de cada canal, `session.start` en el de audio y control y `video.start` en el de video, lleva el token. El navegador no permite cabeceras propias en un WebSocket: el constructor solo acepta la URL y los subprotocolos. El daemon valida `Host` y `Origin` en el saludo, rechaza cualquier mensaje anterior al primero con token válido y cierra la conexión si ese mensaje no llega en 5 s. El estándar del protocolo exige que un navegador incluya `Origin` en el saludo: «The request MUST include a header field with the name Origin if the request is coming from a browser client» ([RFC 6455, sección 4.1](https://www.rfc-editor.org/rfc/rfc6455)). El daemon puede por tanto validarlo en el saludo.

**Registro de la sesión:** una línea JSON por evento, con todos los mensajes del daemon enumerados arriba (`session.ready` incluido: lo emite el adaptador del daemon al abrir el canal), con `backlog` y `session.draining` si se producen, más `take.mark` y `output.played` enviados por el navegador y, por cada trozo de video escrito, su número de secuencia y el tamaño acumulado del archivo. Quedan además dos eventos solo de registro al recibir el audio: `discontinuity`, cuando el número de secuencia o la primera muestra se apartan de lo esperado, con el campo `kind` (`seq` o `position`) y los valores esperado y recibido. Toda línea lleva `session_ms`, los milisegundos desde el inicio de la sesión en un reloj monotónico común a todos los hilos, junto a la muestra de entrada y el tamaño de la salida en vivo. Solo quedan en el registro y no viajan al navegador: `segment.cut`, con el motivo del corte de cada segmento (`natural`, `sentence`, `clause`, `safety` o `end`); `segment.transcribed`, con su texto confirmado; `segment.translated`, con su traducción; `segment.decision`, con el rango transcrito, sus palabras, el resultado (`cut`, `no_cut` o `failed`) y el tiempo de la transcripción; y `segment.tempo`, con la velocidad elegida, la duración propia y el atraso proyectado.

**Errores:** el campo `reason` reutiliza el vocabulario del contrato de la CLI y añade los de sesión `unauthorized`, `unsupported_version`, `invalid_frame` y el rechazo de otras peticiones mientras hay una sesión activa, que lleva el nombre que fije el contrato de la CLI al documentarlo. La etapa `segmentation` se emite cuando la transcripción que decide un corte falla: la sesión continúa sin cortar ese segmento, que se cierra en su pausa natural o en el tope de 20 s.

#### Evaluación del decisor de frase completa: Smart Turn no adoptado (histórico)

Se evaluó si un decisor podía señalar que el texto pendiente termina una idea, para esperar antes de traducir cuando no fuera así. Candidato: Smart Turn v3.2 (BSD-2-Clause, 23 idiomas), que recibe las últimas 8 s de audio y declara completa una probabilidad superior a 0,5. Corpus: por idioma, 20 frases con cláusula subordinada y principal sintetizadas con la voz `default`; de cada una, el clip completo y el cortado en la cláusula (40 completos y 40 incompletos), con 400 ms de ruido de fondo a −55 dBFS, más un control de 5 cortes y 1 completo en voz real. Criterio fijado antes de medir: aprobar si declaraba completa al menos el 80 % de los finales de frase y como máximo el 10 % de los cortes a mitad de frase.

Resultado: con 0,5 declaró completos el 97,5 % de los finales, pero también el 65 % de los cortes a mitad de frase (85 % en español, 45 % en inglés; en voz real, 4 de 5 cortes). El barrido de umbrales dio, para completos/cortes declarados completos: con 0,95, el 87,5 % y el 35 %; con 0,98, el 80 % y el 17,5 %. Ningún umbral cumplió ambos criterios a la vez. **Decisión: no se adopta.** Traducir tras su decisión no evitaría traducir fragmentos; la unidad de traducción sigue siendo el segmento que cierra el segmentador por piezas. Límites: corpus sintético de una sola voz, cortes en pausas naturales y un modelo entrenado para turnos de conversación, no para doblaje; Namo y LiveKit no se evaluaron. Fuentes: [Smart Turn](https://github.com/pipecat-ai/smart-turn), [Namo](https://huggingface.co/videosdk-live/Namo-Turn-Detector-v1-Multilingual) y [LiveKit](https://github.com/livekit/agents).

### Línea temporal y exportación

El diseño debe identificar cuándo se captura cada tramo y cuándo se reproduce su salida. La exportación en vivo de un fragmento se extiende hasta incluir la salida correspondiente al habla seleccionada y excluye la salida asociada a intervenciones externas. En consecuencia, no garantiza que el audio del fragmento exportado sea idéntico a toda la pista que sonó en ese intervalo durante la sesión. La versión en vivo de la sesión completa conserva la pista lógica de la sesión.

El problema tiene dos extremos independientes. Al **principio** de un fragmento puede seguir sonando el doblaje de una intervención anterior; al **final** puede ser necesario extender el video hasta que termine una intervención incluida. Los segmentos de entrada también pueden cruzar cualquiera de los límites seleccionados. La tabla contrasta las consecuencias de ambas estrategias; se ha elegido excluir la salida asociada a intervenciones externas, y la atribución en los límites sigue las reglas de atribución de selecciones de las decisiones de construcción:

| Caso | Si se recorta la pista tal como sonó | Si se reconstruye por intervención |
|---|---|---|
| El doblaje de habla anterior ya está sonando al comenzar el fragmento. | La exportación puede empezar con una frase que pertenece a audio anterior e incluso comenzar a mitad de esa frase. | Se excluye esa intervención; el inicio deja de reproducir fielmente lo que sonó en la sesión. |
| Una intervención incluida termina de sonar después del límite final. | La extensión conserva la salida y puede incluir intervenciones posteriores que ya suenen en ese intervalo. | Se limita el audio a intervenciones seleccionadas; puede diferir de la pista original y dejar huecos. Esta es la alternativa elegida. |
| Un segmento de entrada cruza el inicio o el fin seleccionado. | Una regla basada solo en segmentos completos puede incluir o excluir palabras fuera del intervalo preciso. | Si no se puede separar con precisión el audio seleccionado, se avisa y se ofrece ajustar el límite. Si no se acepta, se conserva la selección y no se genera esa versión en vivo hasta ajustarla. Las marcas de Parakeet no garantizan límites acústicos exactos. |

Los segmentos se atribuyen a la selección completos: uno dentro se incluye, uno fuera se excluye y uno que cruza el límite se avisa. Si no puede separarse con precisión el audio doblado seleccionado, la aplicación avisa y ofrece ajustar el límite. Si el usuario rechaza el ajuste, se conserva la selección, pero esa versión en vivo no se genera hasta ajustar el límite; las demás versiones no quedan bloqueadas por esa condición. Para la sesión completa se conserva la salida tal como ocurrió; para una selección se prioriza excluir intervenciones externas, aunque esto cambie la pista exportada respecto de la salida original.

Cada frase de la versión en vivo empieza donde el navegador avisó que empezó a sonar. Las que se cierran al detener suenan con la sesión ya cerrada y no llegan a avisar: se colocan cuando empezaron a enviarse o, si la anterior seguía sonando, justo después de ella, para no cortarla.

Las versiones completas artificiales deben aproximar el contenido a su momento en video, priorizando inteligibilidad e integridad. Cada frase empieza en el inicio de su segmento o justo al terminar la anterior, sin cambiar la velocidad, de modo que un solapamiento se resuelve desplazando la frase siguiente. Si la última frase doblada termina después del video, la imagen se prolonga con el último fotograma hasta que termina el audio.

### Capacidad y calidad

La calidad de clonación y el rendimiento del TTS están aceptados para el equipo de la demo; este documento no incorpora mediciones independientes de esas características. Esa aceptación no mide el pipeline completo bajo captura continua. La evaluación debe registrar condiciones del equipo, audio de entrada, demora desde el habla hasta la salida, evolución de la cola y calidad de reconocimiento y traducción. Umbrales numéricos adoptados el 2026-12-21 para el recorrido completo en navegador, a confirmar en la validación E2E una vez implementadas las pantallas: los mismos de la puerta sintética —Δ de atraso ≤ 3 s, ocupación ≤ 0,95, p95 del atraso ≤ 11 s, unión cumplida y cero incidencias—, porque la puerta ya verificó esos valores sobre el motor y la captura en navegador quedó medida en D-video y D-captura; lo que falta es confirmarlos con la interfaz real de por medio.

#### Medición del recorrido por segmento (histórica, 2026-12-07)

El 7 de diciembre de 2026 se midió, con el daemon y el ejecutable 0.52.0 instalado, el tiempo de servicio de segmentos de voz real: la lectura de 18 s cortada en segmentos de 5, 5, 5 y 3 s, por todo el recorrido de transcripción, traducción al inglés cuando procede y síntesis completa. Se usaron las voces `default` y `mi_voz_mic` y dos modos: español artificial, que resintetiza el mismo texto, e inglés artificial. Cada voz se midió en un bloque con su propio calentamiento, en dos pasadas y alternando el orden de los idiomas. Una primera medición que alternaba las voces en cada llamada mezclaba la carga de la voz residente con la síntesis y se descartó: cambiar de voz añadió entre 2 y 2,5 s a esa llamada. El equipo no estaba limpio: RustDesk y Tailscale estaban en ejecución, con la CPU al 4 %, así que los tiempos son una cota superior. Las etapas se ejecutaron en secuencia, sin solape entre segmentos y sin contención entre motores.

| Voz y modo | Servicio / duración de entrada | Audio doblado / duración de entrada | Síntesis / duración del audio generado |
|---|---:|---:|---:|
| `default`, inglés | 0,61 a 0,90 | 0,51 a 1,02 | 0,75 a 0,81 en 5 s; 1,01 en 3 s |
| `default`, español | 0,66 a 0,79 | 0,61 a 0,90 | 0,77 a 0,83 en 5 s; 0,95 en 3 s |
| `mi_voz_mic`, inglés | 0,79 a 0,97 | 0,72 a 1,12 | 0,78 en 5 s; 0,98 en 3 s |
| `mi_voz_mic`, español | 0,83 a 0,95 | 0,80 a 1,07 | 0,78 a 0,82 en 5 s; 0,94 en 3 s |

El tiempo de servicio de un segmento fue menor que su duración en todos los casos, entre el 61 % y el 97 %. En secuencia y sin contención, el procesamiento sostiene el ritmo del habla, con un margen estrecho en la voz clonada. El audio doblado superó la duración de la entrada en 4 de 8 casos con `mi_voz_mic` y en 1 de 8 con `default`, hasta un 12 %. En habla continua sin pausas, la salida acumula entonces un retraso de hasta unos 0,1 s por segundo hablado. Esa medición es anterior al lazo de tempo sobre el atraso real (subsección «Estabilidad de la reproducción y puerta vigente»), que es hoy el mecanismo que contiene ese retraso; no existe ningún aviso al usuario para que haga una pausa.

**No se midió:** el tiempo hasta el primer audio, el solape entre etapas de segmentos distintos, la contención entre motores que trabajan a la vez ni el recorrido con el segmentador real. Esta medición no sustituye a la prueba de integración del tramo 2, pero acota lo que cabe esperar de ella.

#### Prueba de integración del tramo 2 (histórica)

El 7 de diciembre de 2026 se midió el recorrido completo —captura, segmentación, transcripción, traducción y síntesis— con el canal de sesión real y el audio reproducido a ritmo de tiempo real. Se usó el corpus de habla continua del repositorio, sintetizado con la voz `default` y la semilla 4, y enviado en bloques de 20 ms a 48 kHz. Cada dirección se repitió tres veces. Equipo: AMD Ryzen 7 5825U, 31,4 GB de RAM, Windows 10.0.26300, Rust 1.96.0.

**Condiciones:** el equipo no estaba limpio. Tailscale estaba activo y RustDesk instalado sin transmisión de video, por decisión del mantenedor, que trabajaba en remoto. La CPU de fondo antes de medir fue del 5,6 % de media y 13,0 % de máxima. Estas condiciones hacen que los tiempos sean una cota superior.

**Criterios históricos de esta corrida, fijados antes de medir (ya no juzgan la puerta):** el de cola exigía que, en cinco minutos de habla continua, la mediana de segmentos pendientes en los últimos 60 s no superara en más del 20 % la de los primeros 60 s, evaluado sobre la mediana de tres repeticiones por dirección; el de unión pedía como máximo un 2 % de palabras afectadas y ninguna palabra con oclusiva inicial perdida en un borde. El de unión sigue vigente; el de cola fue reemplazado por las magnitudes de estabilidad de la subsección «Estabilidad de la reproducción y puerta vigente».

| Dirección | Rep. | Segmentos | Cortes forzados | Incidencias | Primer audio (s) | Demora fin→salida mediana / p95 / máx. (s) | Cola primeros 60 s | Cola últimos 60 s | Palabras afectadas | Oclusivas perdidas | CPU media / máx. (%) |
|---|---:|---:|---:|---:|---:|---|---:|---:|---:|---:|---:|
| es→en | 1 | 90 | 60 | 2 | 6,87 | 6,11 / 8,51 / 11,38 | 1,0 | 2,0 | 48 (4,96 %) | 29 | 47 / 95 |
| es→en | 2 | 90 | 60 | 2 | 6,69 | 6,09 / 8,43 / 10,98 | 1,0 | 2,0 | 48 (4,96 %) | 29 | 46 / 96 |
| es→en | 3 | 90 | 60 | 2 | 6,76 | 6,15 / 7,85 / 8,68 | 2,0 | 2,0 | 48 (4,96 %) | 29 | 50 / 95 |
| en→es | 1 | 87 | 55 | 1 | 6,84 | 14,72 / 24,63 / 26,02 | 3,0 | 7,0 | 48 (4,78 %) | 20 | 55 / 96 |
| en→es | 2 | 87 | 55 | 1 | 6,73 | 11,13 / 20,32 / 21,55 | 2,0 | 6,0 | 48 (4,78 %) | 20 | 51 / 92 |
| en→es | 3 | 87 | 55 | 1 | 6,77 | 16,11 / 27,02 / 28,17 | 3,0 | 8,0 | 48 (4,78 %) | 20 | 55 / 97 |

**Veredicto histórico de esta primera corrida: no cumplió ninguno de los dos criterios entonces vigentes, en ninguna de las dos direcciones.** Es la corrida que motivó el diagnóstico y cuyos datos lo sostienen; el efecto de la calibración que salió de él está en la subsección siguiente, y con ella el criterio de unión pasa. En español→inglés la cola pasó de mediana 1,0 a 2,0 segmentos pendientes frente al tope histórico de 1,2, y la dirección sostenía el ritmo con una demora de 6,1 s. En inglés→español la cola pasó de 3,0 a 7,0 y la demora alcanzó 28,2 s en el peor caso: el sistema no sostenía el ritmo del habla. La pérdida de palabras fue del 4,96 % y del 4,78 % frente al 2 % admitido, con 87 y 60 oclusivas iniciales perdidas frente al cero admitido.

**Método de las métricas.** Las palabras se cuentan normalizando el texto, alineando el texto origen contra el texto que el sistema confirmó segmento a segmento por distancia de edición a nivel de palabra, y contando como afectadas las que quedan a tres palabras o menos de un borde de corte forzado. La demora fin→salida es el tiempo entre el envío del bloque que contiene el fin de habla de un segmento y su primera muestra de audio doblado. El error global de la transcripción fue del 5,17 % y del 5,28 %, prácticamente igual al de las zonas de borde, lo que sitúa el problema en la costura entre segmentos y no en la transcripción repartida.

**Reproducibilidad.** La segmentación y las palabras perdidas son idénticas en las tres repeticiones de cada dirección, incluidas las palabras concretas que desaparecen. Esa constancia indica un comportamiento determinista del sistema, no una fluctuación por carga del equipo. Lo que sí varía entre repeticiones es la cola y la demora, que dependen del tiempo de servicio de los motores.

**Límites.** El audio es voz sintetizada, sin respiraciones ni vacilaciones, y el corpus se escribió sin pausas intencionales para forzar el peor caso. La medición no incluye la confirmación con voz real leída por el mantenedor, que queda pendiente de que se grabe el audio. La atribución de errores a los bordes usa una vecindad de tres palabras, y el recuento se informa también sin deletrear los números para descartar ese artefacto de normalización.

#### Diagnóstico de la segmentación (histórico; segmentador anterior)

Tras el veredicto se midió por qué dos de cada tres segmentos se cierran por corte forzado. Sobre el audio del corpus español, con 328,6 s y un 10,6 % de no habla, se contaron los tramos sin habla por duración: 90 tramos de al menos 100 ms, 75 de al menos 200 ms, 54 de al menos 300 ms y solo 34 de al menos 400 ms. La pausa mediana dura 336 ms, por debajo del silencio de cierre de 400 ms, de modo que 56 de las 90 pausas quedan por debajo del umbral y el segmentador las atraviesa.

Alimentando esas mismas probabilidades al segmentador con otros parámetros se separan dos efectos:

| Silencio de cierre | Máximo de segmento | Segmentos | Cerrados por silencio | Cortes forzados | De los forzados, en mitad de palabra |
|---:|---:|---:|---:|---:|---:|
| 400 ms | 5 s | 90 | 30 | 60 | 7 |
| 300 ms | 5 s | 96 | 53 | 43 | 7 |
| 250 ms | 5 s | 99 | 68 | 31 | 7 |
| 200 ms | 5 s | 100 | 73 | 27 | 7 |
| 400 ms | 8 s | 61 | 34 | 27 | 0 |
| 400 ms | 12 s | 48 | 35 | 13 | 0 |
| 300 ms | 12 s | 62 | 55 | 7 | 0 |

El silencio de cierre de 400 ms descarta pausas que existen: bajarlo a 300 ms casi duplica los cierres por silencio y recorta los cortes forzados de 60 a 43; a 250 ms los reduce a la mitad. El máximo de 5 s es un efecto independiente y es el que explica los cortes dentro de habla: con 8 o 12 segundos de margen el segmentador puede esperar a la pausa siguiente y los cortes en mitad de palabra pasan de siete a cero. Con ambos ajustes a la vez, los cortes forzados bajan de 60 a 7 y ninguno parte una palabra.

De los 60 cortes forzados con los parámetros anteriores, 53 caían dentro de una pausa y 7 dentro de habla. La pérdida se localizó después: transcribiendo el mismo audio de una sola pieza el motor comete un 0,93 % de error, de modo que el motor no pierde texto; la pérdida se concentra en la cabeza y la cola de cada segmento, con un 9,4 % y un 10,4 % de error frente al 6,2 % del centro, y las palabras que desaparecen son casi siempre enlaces cortos —«y», «que», «o», «lo», «de»— justo en la juntura. La causa dominante es dónde se corta: las cinco uniones que descartaban palabras reales eran todas cortes dentro de habla. La regla de empalme es el lugar donde el defecto se materializa, no su origen: con pocos cortes forzados deja el texto casi intacto.

**Efecto de la calibración.** Repetida la prueba de integración con el máximo en 12 s y el silencio de cierre en 300 ms, y sin tocar los criterios:

| Dirección | Segmentos | Cortes forzados | Palabras perdidas | Oclusivas perdidas | Error global | Cola primeros → últimos 60 s | Demora mediana |
|---|---:|---:|---:|---:|---:|---|---:|
| es→en | 62 | 7 | 0 (0,00 %) | 0 | 0,31 % | 1,0 → 1,0 | 4,8 s |
| en→es | 58 | 1 | 0 (0,00 %) | 0 | 0,70 % | 1,0 → 3,0 | 8,6 s |

El criterio de unión pasa en las dos direcciones, con cero palabras perdidas frente a las 48 anteriores. El criterio de cola pasa en español→inglés y sigue fallando en inglés→español, donde el sistema se atrasa unos dos segmentos en cinco minutos. Queda por determinar de dónde sale ese déficit antes de concluir nada sobre la viabilidad del modo simultáneo.

#### Cuello de botella, motor 2.1.2 y control de tempo (registro fechado; el mecanismo vigente es el control de tempo y la puerta de la subsección final)

Para saber qué etapa sostiene el atraso se midió cada etapa por separado, alimentando el recorrido con el corpus completo tan rápido como lo acepta —no a ritmo de tiempo real— de modo que el tiempo de pared mida la capacidad y no la llegada. En inglés→español la confirmación ocupa el 100 % del tiempo de pared, y dentro de ella la síntesis aporta 284,3 s frente a 7,5 s de traducción; la transcripción ocupa el 15 % en su propio hilo. **El único cuello de botella es la síntesis.** Repartirla entre hilos empeora el conjunto un 18 %, porque el residente ya satura el recurso compartido con una sola petición y la CPU no pasa del 52 %.

El propio residente anota su desglose interno. Para 45,52 s de audio: prefill 179 ms, Talker 10,7 s, predictor de códigos 17,8 s, decodificador 22,2 s y drenaje 254 ms, con 575 fotogramas. Comparando sus corridas, el coste tiene dos sumandos:

- **Un coste fijo por llamada de unos 0,4 s** (prefill más drenaje), que se paga igual con audio largo que corto.
- **Un coste proporcional de 0,61 a 0,64 s por segundo de audio**, a 12,63 fotogramas por segundo de audio, con independencia de la voz.

El ajuste sobre las 58 llamadas de una sesión real da `tiempo = 0,49 s + 0,78 s × segundo de audio`. El sumando constante coincide con el que anota el motor; el proporcional es mayor porque la sesión añade contención con la transcripción y el viaje HTTP.

**El motor 2.1.2 abarata la síntesis y acepta un ritmo por petición.** Toda voz clonada nace de su referencia comprimida a 1,5× y guarda una compensación de ritmo: al sintetizar, el motor genera menos audio —que es lo costoso— y lo estira hasta el ritmo natural. Además, la petición admite un `rate` entre 0,25 y 4,0 que estira el audio ya generado conservando el tono, sin cambiar el coste de generar. Medido en el spike del 2026-12-14 (20 frases pareadas × 3 rondas, equipo limpio), el coste por segundo de audio entregado baja de 0,759 s (motor 1.4.0) a 0,605 s (motor 2.1.2), un −19,4 %, y la 2.1.2 es más barata en las 20 frases. La fidelidad del `rate` entre 1,10 y 1,40 es alta (error mediano ≤ 0,105 % frente a natural/`rate`) y la tasa de error de palabras de la voz `default` se mantiene ≤ 0,017 en ambos idiomas hasta 1,40; ese tope es el mayor valor probado, no un límite medido, y la naturalidad a esa velocidad no se evaluó por escucha.

**El control de tempo por frase sustituye a la voz acelerada a mano.** Con el motor anterior, la única palanca disponible era clonar la voz desde una referencia acelerada a 1,5×: dentro de una misma corrida el audio generado bajaba un 16,6 % y el tiempo de síntesis un 17,9 %, y la puerta pasaba en las dos direcciones, pero la voz hablaba más rápido que una persona y no se adoptó como capacidad del producto. Ahora el propio motor comprime la referencia al clonar, y AVI elige el `rate` de cada frase con un control (`crates/avi-session/src/tempo.rs`): estima la duración natural del texto traducido y fija un objetivo que recupera la mitad del atraso de la reproducción que excede los 3 s de objetivo, acotando el ritmo entre 1,0 y 1,40 y la duración objetivo de las frases largas a 10 s (una frase larga a ritmo natural imponía su reproducción entera en serie a la siguiente). El atraso entra al recorrido por la abstracción `LagSource` (`crates/avi-session/src/timeline.rs`): la sesión en vivo provee su línea de tiempo de salida, que sigue en serie lo emitido, lo entregado y lo que el navegador informa con `output.played`, y proyecta cuándo empezaría a sonar el segmento en curso; `/dub` y la vía local doblan un segmento suelto sin nada por delante y aportan atraso nulo. Actúa en la sesión en vivo, en `/dub` del daemon y en la vía local de `speech dub`, sin exponerse en ninguna interfaz pública; `synthesize` y `say` siguen al ritmo natural. La velocidad elegida, la duración propia y el atraso proyectado usado quedan en el registro como `segment.tempo`. La puerta del doblaje verifica el control en la corrida real con las magnitudes de estabilidad de la subsección «Estabilidad de la reproducción y puerta vigente».

**Puerta del 2026-12-14 con el motor 2.1.2: no cumple.** Equipo limpio y CPU de fondo media 2,4 % antes de medir (muestreo de la propia puerta); el corpus se sintetizó con la voz `default` y semilla 4. Las tres repeticiones por dirección dieron:

| Dirección | Rep. | Segmentos | Cortes forzados | Incidencias | Primer audio (s) | Demora mediana / p95 / máx. (s) | Cola primeros 60 s | Cola últimos 60 s | Afectadas | Afectadas sin deletrear números | WER global / sin deletrear | Oclusivas omitidas | Bordes en oclusiva | CPU media / máx. (%) | Sincronía mediana / p95 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| es→en | 1 | 58 | 6 | 0 | 7.02 | 1.59 / 8.28 / 11.55 | 1.0 | 1.0 | 0 (0.00 %) | 0 (0.00 %) | 0.52 % / 0.62 % | 0 | 5 | 26 / 71 | 0.880 / 1.141 |
| es→en | 2 | 58 | 6 | 0 | 6.87 | 1.81 / 9.17 / 11.61 | 1.0 | 1.0 | 0 (0.00 %) | 0 (0.00 %) | 0.52 % / 0.62 % | 0 | 5 | 33 / 97 | 0.880 / 1.141 |
| es→en | 3 | 58 | 6 | 0 | 6.97 | 1.77 / 9.51 / 12.16 | 1.0 | 1.0 | 0 (0.00 %) | 0 (0.00 %) | 0.52 % / 0.62 % | 0 | 5 | 32 / 94 | 0.880 / 1.141 |
| en→es | 1 | 44 | 10 | 0 | 6.55 | 8.24 / 15.42 / 18.01 | 1.0 | 2.0 | 1 (0.10 %) | 1 (0.10 %) | 0.60 % / 0.70 % | 0 | 10 | 42 / 97 | 0.985 / 1.058 |
| en→es | 2 | 44 | 10 | 0 | 6.63 | 8.37 / 13.79 / 15.25 | 1.0 | 2.0 | 1 (0.10 %) | 1 (0.10 %) | 0.60 % / 0.70 % | 0 | 10 | 41 / 97 | 0.985 / 1.058 |
| en→es | 3 | 44 | 10 | 0 | 6.44 | 7.64 / 13.87 / 15.37 | 1.0 | 2.0 | 1 (0.10 %) | 1 (0.10 %) | 0.60 % / 0.70 % | 0 | 10 | 38 / 91 | 0.985 / 1.058 |

es→en cumple cola y unión, pero no la sincronía: su p95 mediano es 1,141 frente al máximo 1,10. en→es cumple unión y sincronía, pero no la cola: la mediana pasa de 1,0 a 2,0 segmentos, por encima del factor 1,2 permitido. Frente a la línea base con el motor anterior, en→es mejora la cola (de 1,0 → 3,0 a 1,0 → 2,0) y la demora mediana (de 8,6 s a 8,24 s en la primera repetición y 7,64 s en la tercera), pero no llega al criterio en ninguna de las dos direcciones.

**Diagnóstico de los dos fallos (2026-12-17).** Una copia instrumentada de la puerta, con el mismo montaje, el mismo envío a ritmo real y tres repeticiones por dirección, registró cuándo empieza y termina cada etapa de cada segmento. Reprodujo la segmentación (58 y 44 segmentos, con 6 y 10 cortes forzados) y la sincronía de la puerta. La cola de en→es dio 1,0 → 2,0, 1,0 → 1,0 y 1,0 → 1,5 en sus tres repeticiones: ese criterio está en el límite y cambia de veredicto entre corridas. Un diagnóstico anterior había atribuido los dos fallos al estimador de duración, pero midió con un audio del corpus sintetizado antes del motor 2.1.2 y de la voz `default` vigente, y sin ritmo real. Esa atribución queda descartada.

- **La cola de en→es la crea la retención completa de los cortes forzados, que entrega dos segmentos a la vez al único hilo de síntesis.** No es una síntesis más lenta que el habla.
  - En promedio, la síntesis tarda entre 0,66 y 0,77 s por cada segundo de habla de entrada, así que el recorrido no se atrasa sin límite.
  - `pending_segments` cuenta un segmento desde que se cierra hasta que termina su síntesis, incluido el que se está sintetizando: un valor de 1 es el segmento en curso, y uno de 2 significa que otro espera turno.
  - Un segmento cerrado por corte forzado se retiene entero hasta transcribir el siguiente, aunque la unión de texto solo compara, y puede cambiar, sus últimas 10 palabras. Al soltarse, ese segmento y el siguiente llegan juntos al hilo que traduce y sintetiza en serie, y el segundo espera la síntesis completa del primero.
  - Los segmentos que siguen a uno retenido esperan una mediana de 6,4 s antes de entrar al hilo, frente a 0,5 s del resto, y acumulan el 43 % de toda la espera.
  - En el último minuto, el tiempo pendiente se reparte en un 43 % de síntesis en curso, un 44 % de espera de ese hilo, un 8 % de retención y un 4 % de transcripción.
  - La reproducción por eventos de las tres corridas coincide segundo a segundo con la cola observada. Según ella, la cola cumple en las tres repeticiones en cualquiera de estos casos: si el segmento retenido confirma enseguida todo menos sus últimas 10 palabras y estas pasan al segmento siguiente; si no hay retención; o si la síntesis cuesta un 10 % menos.
  - Eliminar la retención descartaría la unión que evita perder palabras en los bordes. El control de tempo no puede corregir la cola, porque el `rate` estira el audio ya generado sin abaratar la generación.
- **El criterio de cola no es monótono.** En la misma reproducción, con una síntesis un 35 % más barata o más, la mediana del primer minuto baja a 0. El criterio exige entonces 0 también en el último minuto, así que un sistema más rápido vuelve a no cumplir. Una corrección que abarate mucho la síntesis debe tenerlo en cuenta al leer la puerta.
- **La sincronía de es→en sí depende del estimador.** Una réplica del control de tempo reproduce el `rate` registrado de cada segmento con un error ≤ 0,00001. Con ella se simularon estimadores alternativos, con validación cruzada en cinco particiones, estimando cada frase con parámetros ajustados sin ella.
  - En inglés, las frases de menos de 45 caracteres consumen más tiempo por carácter: 0,078 s frente a 0,060 s.
  - El audio sintetizado lleva en mediana 0,29 s de silencio entre el inicio y el final, lo que explica buena parte del término fijo del ajuste afín, que en inglés es de 0,45 s.
  - El peor caso es una frase de 25 caracteres con 1,24 s de silencio en los bordes. Otro lleva una hora en cifras («7:15»), que se pronuncia más larga de lo que sus caracteres indican.
  - El p95 de 58 segmentos es el tercer peor valor, así que el fallo lo deciden tres o cuatro frases cortas, de 6 a 25 caracteres. En ellas, el silencio y la pronunciación de las cifras pesan más que los caracteres, el control estima una duración menor que la original y no acelera.
  - Ninguna variante probada es una corrección válida:
    - Un modelo afín simple deja el p95 de es→en en 1,139.
    - Recortar el silencio de los bordes a 0,10 s, con el control recalculando el `rate`, lo deja en 1,113.
    - Un modelo afín con rasgos del texto (cifras, signos y palabras) da 1,056 en es→en y 1,078 en en→es. Pero su ganancia descansa en dos frases con cifras y el peso de las cifras cambia de signo entre direcciones: está sobreajustado al corpus.
    - Un margen al percentil 90 cumple la sincronía, pero topa más segmentos en en→es (6 frente a 4).
  - Queda por probar un estimador con término fijo sobre el texto tal como se pronuncia, con las cifras deletreadas.
  - en→es ya cumple con el estimador actual (p95 1,058).
  - La simulación usa el mismo corpus que la puerta: la mejora solo se confirma repitiendo la puerta con el estimador implementado y sin cambiar ningún umbral.

**Correcciones adoptadas y veredicto (2026-12-17).** Con estas cuatro correcciones, y sin cambiar ningún umbral, la puerta cumple en las dos direcciones en sus tres repeticiones, con el equipo limpio.

- **Retención parcial.** De un segmento con corte forzado se confirmaba enseguida todo salvo las últimas 10 palabras, las únicas que la unión podía cambiar. La reemplazó después el segmentador que corta en unidades completas, descrito abajo, que ya no corta a ciegas ni une textos.
- **Cifras en palabras.** El motor pronuncia mal las cifras: en inglés «7:15» suena como en español y «2500» sale como «two hundred and fifteen»; en español, «2500 copias» sale como «200 quietas». Toda síntesis viaja ahora con las cifras escritas en palabras del idioma de destino (horas, porcentajes, decimales, miles, años y cardinales, con concordancia de género y apócope en español). El control de tempo cuenta ese mismo texto.
- **Recorte de bordes.** Cada síntesis de la sesión conserva a lo sumo 0,10 s de silencio en cada borde (tramos de 10 ms bajo −40 dBFS).
  - Con el audio recortado, el reconocedor cometió 16 errores en 80 frases, frente a 14 sin recortar.
  - Al rellenar con ceros hasta el largo original, 79 de 80 transcripciones son idénticas y los errores quedan en 14 = 14. La diferencia la causa el largo del audio, no habla borrada: la energía máxima recortada es −45,5 dBFS.
- **Estimador calibrado.** La duración natural se estima como `a + b·caracteres + c·límites de frase`, por idioma: en inglés a = 0,3639 s, b = 0,0518 s y c = 0,2808 s; en español a = 0,3398 s, b = 0,0563 s y c = 0,2670 s.
  - Se calibró con un corpus independiente de 40 frases por idioma. Los intervalos de confianza al 95 % de los tres coeficientes excluyen el 0.
  - Fuera de muestra da p95 1,071 en es→en y 1,057 en en→es.
  - La puntuación interior alarga una frase unos 0,7 s en promedio, sobre todo por prosodia.
  - El control adapta solo `b`, con peso 0,05: con 0,3 perseguía el ruido de cada frase.

| Dirección | Cola histórica, primer → último minuto | Unión afectada | Cociente mediana / p95 (histórico) | Demora mediana |
|---|---|---|---|---|
| es→en | 1 → 1 | 0 % | 0,867 / 1,027 | — |
| en→es | 1 → 1 (en las tres) | 0,10 % | 0,975 / 1,046 | 3,5–4,7 s (antes 7,6–8,4 s) |

La «cola histórica» y el «cociente» de esta tabla corresponden a los criterios entonces vigentes, sustituidos después por las magnitudes de estabilidad de la subsección «Estabilidad de la reproducción y puerta vigente»; hoy son solo diagnóstico.

Para comprobar que no hay defectos nuevos se fijaron criterios antes de medir:
- todas las pruebas del workspace pasan;
- 17 de 17 frases con cifras se oyen con el número correcto;
- traducir un segmento en dos partes no empeora la retrotraducción (ΔWER −0,001), y ninguno de 16 prefijos partidos recibe un punto final añadido.

La sesión registra el texto confirmado de cada segmento como `segment.transcribed` en `events.jsonl`, sin enviarlo al navegador, y la puerta toma de ahí el texto. Además, Parakeet usa 4 hilos intra-op sin espera activa. En un experimento aislado, con todos los núcleos y espera activa encarecía la síntesis simultánea un 13–24 %; con 4 hilos, un 5–9 %, sin volverse más lento en los segmentos de la sesión. Su efecto sobre la transcripción de archivos largos en la CLI no está medido.

**Segmentación en unidades completas (2026-12-17, historial).** El corte forzado a los 12 s era el defecto de fondo del segmentador. Con habla continua, simulada acortando a 150 ms cada pausa de más de 150 ms, 33 de 34 y 28 de 29 cortes caían dentro del habla, y el WER subía a 7,33 % en español y 8,67 % en inglés, frente a 1,96 % y 3,69 % con las pausas originales. La retención y la unión de textos eran remedios de ese corte a ciegas. Ese segmentador ya fue sustituido por el segmentador por piezas descrito en las decisiones.

En un experimento aislado, el WER bajó a 1,76 %, 2,17 %, 1,39 % y 1,79 % (español normal, español continuo, inglés normal, inglés continuo). Integrado en la sesión, en una repetición de la puerta con la variante continua, bajó la demora: p95 de 6,30 a 4,1–5,2 s en es→en y mediana de 3,4 a 2,4–2,8 s en en→es. Esa corrida es anterior a la atribución de errores al corte que sigue: su veredicto de unión no es el vigente. Lo aprendido al integrarlo fijó tres reglas de diseño y una de medición:

- **El texto de cada segmento se transcribe solo con su propio audio.** Todo corte cae en no-voz, así que el segmento empieza y termina en silencio. Reutilizar el texto de la transcripción que decidió el corte, que termina dentro de la frase siguiente, o añadir 2 s de contexto previo, empeoró el WER en las cuatro corridas (de 0,83 a 0,62 %, de 1,14 a 0,52 % y de 1,10 a 0,80 % en las dos de en→es). Rellenar con silencio lo empeora otra vez.
- **Dentro de una decisión, cada palabra pertenece al segmento por su punto medio**, comparado con el centro del hueco entre palabras donde se cortó el anterior. Asignarlas por su inicio perdía palabras («pongo», «I») que el reconocedor marca antes de que suenen.
- **El reconocedor del daemon reenvía las marcas por palabra.** Su envoltorio solo implementaba la transcripción de texto, y sin marcas el segmentador no puede decidir.
- **La puerta atribuye los errores de unión al corte.** Los errores propios del reconocedor (~0,5–1 %) cambian de lugar según la ventana de audio. Con 13 a 53 cortes decididos por corrida, frente a 6–10 forzados, caen junto a un borde mucho más a menudo, aunque el corte esté en una pausa real: exigir una pausa mínima de hasta 128 ms no cambia el resultado. Un error junto a un borde cuenta solo si la transcripción sin cortar de ±4 s alrededor del corte no lo comete. La puerta mide además cada dirección con la variante de habla continua.
- **El cociente por segmento queda con poco margen como diagnóstico.** El estimador subestima un 5–11 % algunas frases largas en español, y las unidades de una oración corta topan el `rate` en 1,40, porque ya no se promedian con sus vecinas. El p95 del cociente en en→es quedó entre 1,054 y 1,101 según la corrida. Ese cociente ya no juzga la puerta: lo que juzga es el atraso de la reproducción en serie, descrito en la subsección «Estabilidad de la reproducción y puerta vigente».
- **El cómputo del reconocedor crece.** Las transcripciones de decisión llevan el audio transcrito a 4–6 veces la duración de la entrada. Con 4 hilos sin espera activa, el reconocedor ocupa entre el 22 % y el 34 % del tiempo de la entrada.

#### Estabilidad de la reproducción y puerta vigente

La puerta juzga ahora el atraso que percibe quien escucha, no la llegada del audio. La salida doblada se reproduce en serie: una frase empieza cuando llega su primer audio o cuando termina la anterior, lo que ocurra después. Para el segmento `i`, con `inicio_i = max(primer_audio_i, inicio_{i−1} + entregado_{i−1})`, el atraso es `L_i = inicio_i − fin_propio_i`, donde `fin_propio_i` es el instante en que terminó de enviarse su audio original. De esa serie salen tres magnitudes, y cada repetición debe cumplirlas todas, la unión incluida:

- **Δ atraso ≤ 3 s:** la media de `L_i` en el último minuto menos la del segundo, ambos por `fin_propio_i`. El primer minuto se excluye porque ahí la cola se ceba desde vacía: con segmentos de varios segundos, esa rampa inicial sola supera la cota aunque la cola luego se mantenga constante; una cola que deriva de verdad sigue creciendo medido desde el segundo minuto.
- **Ocupación ≤ 0,95:** Σ entregado / duración de la entrada. Cerca de 1 la línea de salida no tiene margen y el atraso crece en sesiones largas.
- **p95 de `L_i` ≤ 11 s**, por rango más cercano.

El lector de la puerta emula ese navegador: al llegar el primer bloque de un segmento calcula su inicio y programa el `output.played` para ese instante, con la muestra calculada desde el reloj emulado. Ese mensaje alimenta el lazo de tempo de la sesión, así que debe tener la semántica real. La puerta exige además cero incidencias de cualquier etapa: un segmento omitido no puede aprobar la estabilidad en silencio, y se niega a medir sin compilación optimizada, porque sin optimizar los tiempos no representan al producto. La puerta de voz real conserva solo el criterio de unión, porque con una lectura breve las ventanas del Δ coinciden y carecen de sentido.

El control de tempo cierra su lazo sobre ese mismo atraso: al planificar una frase proyecta cuándo empezaría a sonar — el mayor entre el instante actual más la latencia del primer audio (0,9 s, mediana medida entre 0,81 y 0,93 s) y el momento en que la línea de reproducción quede libre — y fija la duración objetivo recuperando la mitad del exceso sobre los 3 s de objetivo, acotando a 10 s el objetivo de las frases largas para que ninguna bloquee en serie a las siguientes. La adaptación de `b` y los topes de velocidad entre 1,0 y 1,40 se conservan.

El reconocedor expone un único contrato: un método que devuelve el texto y sus marcas por palabra, con la regla «si hay texto, hay palabras». Un fallo del motor en una pieza se emite como incidencia visible `segmentation`; la pieza no aporta palabras, la unidad sigue abierta con el texto que tenga (un fin de turno cierra igual) y el texto vacío sigue siendo el caso legítimo de «sin palabras». El registro de la sesión lleva `session_ms` en toda línea y tres eventos solo de registro: `segment.translated`, `segment.decision` (rango nativo, palabras, resultado y tiempo de transcripción) y `segment.tempo` (velocidad elegida, duración propia y atraso usado). Con ello la línea de tiempo por etapa se reconstruye sin instrumentación externa.

**Mediciones en release (historial, con el segmentador anterior).** Con ese código compilado optimizado, 1 repetición de las 4 configuraciones: ocupación es→en 0,849/0,897 y en→es **0,974/0,979**; p95 del atraso 7,1/9,2/**11,6/13,0** s; Δ −0,9/+0,9/**+5,5**/+1,4 s. En en→es el habla natural en español dura entre 1,13 y 1,19 veces el inglés de entrada: sin el lazo, la reproducción queda al límite y el atraso crece, aunque los criterios antiguos (conteo de cola y cociente por segmento) lo aprobaban. Con el corpus derivante medido (Δ +6,6/+13,6 s, p95 14,6/20,6 s, ocupación 0,871/0,976) los tres umbrales discriminan lo que deriva de lo que es estable. La **verificación intermedia** con el lazo ya implementado (2 repeticiones × 4 configuraciones, release) dio CUMPLE en las 8 repeticiones, con Δ −0,76…+1,70 s, ocupación máxima 0,906 y p95 máximo 10,35 s (el más cercano a su cota, con 0,65 s de margen); cero incidencias. La velocidad media en en→es quedó en 1,29–1,35 sin que ninguna frase topase en 1,40. La **puerta final** con el lazo integrado (3 repeticiones × 4 configuraciones, release, equipo limpio: CPU de fondo media 2,2 %, máxima 6,1 %) dio **CUMPLE en las 12 repeticiones**, con cero incidencias y unión cumplida en todas: es→en Δ −0,71…+0,72 s, ocupación 0,828–0,852, p95 7,01–9,16 s (velocidad media 1,07–1,12, 0 % de frases en el tope 1,40); en→es Δ +0,12…+1,65 s, ocupación 0,886–0,907, p95 9,01–9,98 s (velocidad media 1,29–1,36, 0 % en el tope). La afirmación respaldada es el doblaje continuo estable con atraso acotado en las condiciones validadas (corpus sintético es/en, voz `default`, ritmo real, release, equipo limpio), no una garantía para voz real arbitraria.

**Frases cortas entre silencios largos (2026-12-21).** Una sesión real con frases sueltas se atrasó hasta 6,9 s sin ocupar la línea de reproducción: el doblaje sumó 26,7 s frente a 40,3 s de habla. El atraso venía de transcribir el silencio arrastrado como contexto, a razón de un 9 % de su duración. Con la voz `default`, 96 frases de texto conocido en ambos idiomas, silencios de 1,5 a 30 s y ruido de sala real:

| Tramo que recibe el reconocedor | Palabras erróneas | Frases omitidas |
|---|---:|---:|
| Con todo el silencio | 56 | 11 |
| Silencios acortados a 0,6 s | 20 | 2 |
| **Silencios acortados a 1 s (adoptado)** | 20 | 2 |
| Audio previo limitado a 5 s | 18 | 1 |
| Audio previo limitado a 10 s | 20 | 1 |

Se adopta 1 s porque no altera las pausas de una misma intervención. Limitar el audio previo dejaba decisiones de más de 2,5 s tras un silencio largo. Sobre 11 minutos del corpus de la puerta, los segmentos con y sin el cambio son idénticos. En la sesión real, la decisión más lenta bajó de 2,6 a 0,9 s, conservando los límites de sus 19 segmentos. La prueba `live_session_gate_short_phrases_between_long_silences` exige que no se omita ninguna frase. Los tiempos se midieron con otros programas activos en el equipo: valen para comparar, no como cifra absoluta.

En esa sesión la captura perdió además 4,37 s que la pista del video sí conservaba, sin causa conocida; rellenar el hueco devolvió el desfase entre ambas a un valor constante (de −0,25 a −0,31 s en toda la sesión).

**Modelo de reconocimiento y margen de corte (2026-12-22).** Los errores con voz real venían de la compresión INT8 de la exportación de Parakeet, que usaba una sola escala por capa. La exportación posterior la corrige, pero guarda los pesos con signo y ONNX Runtime desborda con ellos en los x86-64 sin VNNI, como el equipo de la demo: devuelve texto sin sentido. El modelo adoptado parte de esa exportación, con los pesos sin signo, y es un 27 % más rápido que el anterior. Palabras erróneas, con grabaciones no usadas para elegirlo:

| Conjunto | Palabras | Modelo anterior | Modelo adoptado |
|---|---:|---:|---:|
| Lectura en español (FLEURS, 600 grabaciones) | 15.501 | 3,70 % | 2,96 % |
| Lectura en inglés (FLEURS) | 1.605 | 7,41 % | 5,42 % |
| Conversación en inglés con acento hispano (EdAcc) | 2.053 | 18,85 % | 15,05 % |

En una lectura limpia de 138 palabras comete 5 errores y el anterior 2; el mantenedor aceptó esa excepción. Se comprobó también en Linux x64 y ARM, macOS ARM y Windows con Intel.

Con ese modelo, la puerta larga incumplía el Δ en habla continua (+4,1 s es→en y +4,9 s en→es): el margen fijo de 0,45 s dejaba fuera de la pieza la última palabra anterior a una pausa corta, con su punto, y las unidades se alargaban. Con el margen según la duración de la pausa, y con Chrome grabando a la vez 1280×720 a 30 fps en VP9 desde una cámara simulada (1,3 núcleos de media), dio **CUMPLE en las 12 repeticiones** y cero incidencias. Estas son las cifras del 2026-12-23: el Δ es el intervalo de las tres repeticiones y las demás columnas, su peor valor.

| Configuración | Δ atraso | Ocupación | p95 del atraso | Palabras afectadas |
|---|---:|---:|---:|---:|
| es→en original | −0,37…−0,08 s | 0,824 | 5,81 s | 0,62 % |
| es→en continua | +0,04…+0,07 s | 0,832 | 6,21 s | 0 % |
| en→es original | −0,61…−0,33 s | 0,917 | 7,43 s | 0,10 % |
| en→es continua | −0,80…+1,57 s | 0,926 | 8,27 s | 0,10 % |

La traducción dejó después de descartar oraciones, de modo que hay más texto que doblar. Se repitió una vez el caso con menos margen, en→es continua, con la misma cámara: **CUMPLE**, con Δ −0,16 s, ocupación 0,927, p95 7,98 s y cero incidencias.

El resultado depende de que el equipo no tenga otra carga. Un intento anterior se descartó porque se lanzaron órdenes de diagnóstico durante la medición: frenaron la síntesis y la primera repetición llegó a un p95 de 11,33 s, por encima del límite. Consultar el escritorio por acceso remoto durante la medición válida no lo impidió.

**Audio que empieza en plena voz.** De 238 recortes de 1,5 a 3,5 s de lecturas humanas que empezaban a mitad de una frase, 138 salieron vacíos con el modelo adoptado y 141 con el anterior. Anteponer 512 ms de silencio recupera 87 de los 138, con texto correcto. Un archivo completo se reintenta así solo cuando sale vacío y hay voz detectada, para no alterar los que ya se reconocen bien. En la sesión en vivo no se reintenta, porque la ventana siguiente repite el audio: hacerlo subía de 12 a 15 los errores de las grabaciones reales.

**Idioma y frases omitidas (2026-12-23).** Con el modelo adoptado, un archivo largo en español podía salir en inglés y uno en inglés perder frases enteras. Son dos causas independientes, y las dos están en el modelo original de NVIDIA: ejecutado en PyTorch, sin convertir ni comprimir, comete los mismos errores.

- **El idioma se decide en las capas 20 a 23 del codificador.** Hasta la 19, el español se representa bien; con ruido de sala o más audio, las últimas capas se van al inglés y el texto sale medio traducido («the apariencias», «an hermano suyo»). El programa sabía el idioma, pero no se lo decía al reconocedor. Ahora el modelo lo recibe y corrige solo los tramos que se alejan de él.
- **Las frases se perdían en el decodificador.** Tras una pausa arrastraba su estado y callaba. Ahora empieza de nuevo tras 2 s sin texto.

El modelo de la 0.52.0 no se iba al inglés porque su compresión anulaba casi todos los canales de tres capas y lo oía peor. Palabras erróneas, con grabaciones no usadas para elegir la corrección:

| Conjunto | 0.52.0 | 0.53.0 | Vigente |
|---|---:|---:|---:|
| 40 lecturas en español de 20 personas, con ruido de sala | 9,87 % | 25,99 % | 4,87 % |
| De ellas, con texto en inglés | 1 | 10 | 0 |
| Las mismas lecturas, sin ruido | 5,24 % | 4,87 % | 4,11 % |
| Cuatro lecturas del mantenedor, dos por idioma (errores de 835 palabras) | 81 | 200 | 23 |
| Lectura en español corta (FLEURS, 600 grabaciones) | — | 3,39 % | 3,39 % |

Limitar cuánto audio atiende el codificador, limpiar el ruido o forzar el idioma al escribir no lo corregían.

En vivo se repitieron las frases cortas, las dos lecturas reales y seis minutos de habla continua de inglés a español con Edge grabando: **CUMPLE**, con cero incidencias, Δ +0,30 s y p95 de 5,20 s. Los cortes afectan al 0 % de las palabras de español a inglés y al 0,77 % de inglés a español (una palabra). Reconocer cuesta un 6,6 % más de tiempo. El modelo se comprobó también en Linux x64 y ARM, macOS ARM y Windows con Intel.

**Pendientes diagnosticados, con su solución estructural propuesta:**

1. **La demora de cierre por cláusula (resuelto).** El segmentador por piezas cierra en cláusula desde 2,5 s con entrada en español y 3 s en inglés, en cualquier pausa desde 14 s y con el corte de seguridad inteligente a los 20 s, sin los umbrales de 10 s y hueco más largo del diseño anterior.
2. **El cómputo de las decisiones (resuelto).** Cada pieza se transcribe una sola vez, con 600 ms posteriores y audio previo desde un corte pasado; la unidad ya no se retranscribe en cada pausa ni al cerrarla.
3. **El decodificador TDT (verificado).** Contrastado contra `onnx-asr` int8 con el mismo `nemo128.onnx` del pin sobre los 4 audios fijados del reconocedor: tokens, piezas y texto exactos en los 4; el bucle greedy es fiel. Las marcas llevaban un sesgo sistemático porque repartían la duración del audio entre los frames y forzaban un frame mínimo de fin de token: el periodo real del encoder es fijo (80 ms; hop 160 × submuestreo 8 a 16 kHz) y el fin de token es `t + step`, ambos ya corregidos en su único punto. Queda una diferencia residual de ±1 frame en tokens concretos entre versiones de ONNX Runtime (1.28 del producto frente a 1.32 de la referencia de contraste), que no cambia tokens ni texto; se tolera ±80 ms en la regresión permanente (`parakeet_reference_int8.txt`), que exige texto y palabras exactos sin acoplar el producto a Python.
4. **El límite de capacidad de en→es.** A velocidad 1,40, la ocupación mínima alcanzable con este corpus es 0,81–0,85, y un hablante más rápido que el corpus la superaría: ni el tope de inteligibilidad alcanza. Es un límite del par de idiomas y del motor, no un defecto corregible en el control.

#### Validación en Windows (2026-12-23)

Equipo de la demo: AMD Ryzen 7 5825U, 32 GB y Windows 11, con el binario optimizado y los modelos descargados desde cero. Navegadores: Chrome 159.0.8154.108 y Edge 159.0.4402.78.

| Comprobación | Resultado |
|---|---|
| Recorrido completo, de la preparación a las cuatro versiones en MP4 | Cumple en Chrome y en Edge |
| Sesión final del mantenedor en Edge, con cámara, micrófono y audífonos reales | Dos lecturas de 37 frases, 2,7 minutos de español a inglés y 3,8 de inglés a español, con cero incidencias y un percentil 95 del atraso de 5,0 y 4,0 s. Recuperó los permisos bloqueados con las indicaciones de la pantalla. Su juicio: el doblaje se entiende y se sigue bien en los dos idiomas, y el video exportado se ve y se oye bien. Echó en falta una frase, que descubrió el defecto de traducción descrito abajo |
| Estabilidad con el navegador grabando a la vez | Cumple en las 12 repeticiones, con cero incidencias (tabla de la subsección anterior) |
| Sesión continua de 12 minutos, de inglés a español, en Edge | 155 frases y cero incidencias. El atraso no crece (Δ −1,10 s) y su percentil 95 es de 7,09 s. Se midió este sentido porque es el que más ocupa la línea de salida |
| Integridad de las palabras con voz real | 0 % de palabras afectadas en ambos sentidos (límite, 2 %) y ninguna oclusiva omitida: una lectura de un minuto por idioma, tres repeticiones idénticas por sentido |
| Retardo entre el inicio de una frase y su aviso `output.played` | Percentil 95 de 13,1 a 16,3 ms y máximo de 17,9 ms, en cinco recorridos de 21 frases (tres en Chrome y dos en Edge) |
| Continuidad de lo que suena | Ningún hueco ni tramo sin señal en 1.217 bloques; el audio recibido es idéntico al guardado por el servicio |
| Desfase entre imagen y sonido que añade la exportación | Mediana de 1, 5 y 34 ms en tres sesiones reales, con un máximo de 39 ms: poco más de un fotograma. La medida distingue pasos de 8 ms y no incluye el desfase propio de la cámara |
| Primera apertura, con el servicio detenido | De 6,2 a 6,5 s hasta poder iniciar la sesión, en seis aperturas; 5,7 a 6,0 s son del arranque del motor |
| Cierre forzado durante la captura | La sesión se ofrece al reabrir, se recupera y se puede revisar, en Chrome y en Edge |
| Cierre forzado durante una exportación | La versión queda como interrumpida y al reintentarla se genera, en Chrome y en Edge |
| Datos que salen del equipo | Ninguno: en 212 muestras tomadas durante 130 s de doblaje, las conexiones del servicio, del motor de voz y de FFmpeg fueron todas locales, igual que las peticiones de la página |

El desfase corregido al exportar no es el de la tabla: la cámara empieza a grabar unos 0,3 s después que el micrófono, y la calibración lo compensa.

Una sesión anterior de 12 minutos perdió una frase y descubrió un defecto: en Windows, si el plazo de lectura de un socket vence justo cuando llegan datos, esos datos se pierden. El servicio espera ahora a que haya datos y solo entonces lee la respuesta del motor de voz. Con esa espera no se perdió ninguno de 104.351 mensajes, con 4.801 esperas vencidas.

En la sesión final, «Y eso es todo. Gracias por escucharme.» se dobló solo como «And that's it.»: el traductor recibía varias oraciones juntas y descartaba parte sin dejar incidencia. En esa lectura se perdieron seis. Con la regla vigente de la unidad de traducción, las dos grabaciones del mantenedor, repetidas por el recorrido completo, se traducen sin perder ninguna oración, con cero incidencias; en la de español, medida sin otra carga, el percentil 95 del atraso es de 5,8 s. Dentro de una misma oración el modelo aún puede omitir o cambiar una palabra. Ninguna medición anterior comparaba el texto con su traducción, y por eso no lo detectaron.

Otros dos recorridos en Chrome no se completaron: la sonda se detuvo a los 11 y a los 69 s porque el reloj de audio del navegador contó 128 muestras (2,9 ms) menos de las que había procesado. No es un corte: en ambos momentos sonaba una frase, y el audio reproducido coincide con el entregado por el servicio en todo el bloque, sin desplazamiento. En los dos casos era el primer recorrido tras arrancar el servicio; la causa no está determinada.

**Diferencias con lo previsto para esta validación:**

- Tras el arreglo de la traducción no se repitieron las 12 repeticiones ni la sesión de 12 minutos, por decisión del mantenedor: cinco minutos de habla continua bastan para ver si el atraso crece, y los demás casos tienen margen de sobra.
- Las sesiones reales del mantenedor duraron unos 4 minutos y no 10 por idioma. La estabilidad en sesiones más largas se apoya en la sesión de 12 minutos, con la lectura en inglés del mantenedor repetida como micrófono; cada repetición de la puerta con el corpus dura de 5 a 6 minutos.
- La puerta con el corpus usó una cámara simulada (1280×720 a 30 fps, VP9) y no la real, por decisión del mantenedor: así se repite sin ocuparlo, y la codificación del navegador, que es la carga que compite con el doblaje, es comparable.
- El desfase se midió comparando imagen y sonido entre la grabación y el video exportado, sin palmadas: no depende de una marca manual y da un valor en cada tramo.
- La voz real de las sesiones es de un solo hablante, el mantenedor. Con otras voces solo está medido el reconocedor.

## Cómo se lee este documento

El diseño vigente son las «Decisiones de construcción», el catálogo de mensajes, la línea temporal y exportación, y las subsecciones «Estabilidad de la reproducción y puerta vigente» y «Validación en Windows», leídos junto con la especificación del MVP, que manda sobre el comportamiento. El resto —la foto de capacidades del 2026-12-07 y las subsecciones marcadas como históricas— es el registro fechado de cómo se llegó a esas decisiones: se conserva porque sostiene su evidencia, pero no impone trabajo ni parámetros. Lo que aún falta por decidir o medir está únicamente en el «Registro de decisiones abiertas»; cuando una fila se cierre, su resultado se traslada a la decisión correspondiente y deja de ser un pendiente.

Para el doblaje continuo, la evidencia vigente es la de la subsección «Estabilidad de la reproducción y puerta vigente»: la puerta juzga cada repetición por el Δ atraso (≤ 3 s), la ocupación de la reproducción (≤ 0,95) y el p95 del atraso (≤ 11 s), más la unión, con cero incidencias y compilación optimizada. Los criterios anteriores de cola por conteo y de sincronía por cociente no forman parte del veredicto.
