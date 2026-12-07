# Diseño técnico: sesión local de cámara y doblaje

> Estado: investigación y diseño incompletos. Este documento identifica capacidades comprobadas, decisiones aceptadas y cuestiones que deben resolverse antes de aprobar la implementación de producción.

## Contexto y propósito

La aplicación permite a una persona capturar video y voz, escuchar una salida original o artificial en español o inglés y producir videos locales. El sistema debe conservar el material necesario para revisar la sesión, sin depender de un servicio remoto. La interfaz usa tecnología web y se abre en un navegador compatible ya instalado; el motor y cualquier detector de actividad vocal incorporado al proyecto se implementan en Rust.

## Capacidades existentes verificadas

- La clonación crea una voz desde una muestra WAV o micrófono y permite sintetizar en español e inglés; la voz `default` está disponible sin crear una voz propia. El almacén conserva la representación de voz. Véanse `README.md`, `docs/CLI/commands/VOICE.md` y `crates/avi-store/src/lib.rs`.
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

Esta tabla describe estados observables, no exige que cada uno corresponda a un proceso o pantalla. La política de salida sin segmentos pendientes y las operaciones que pueden coincidir durante revisión y generación requieren especificación adicional. En particular, una selección o generación no debe interpretarse como autorización para descartar la sesión antes de cumplir la decisión de conservación del usuario.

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

## Decisiones que deben cerrarse con evidencia

### Actividad vocal y segmentación

**Problema:** delimitar audio continuo con latencia útil sin perder ni duplicar palabras y sin confundir una pausa breve con el final de una intervención. El VAD estima actividad vocal; no reconoce por sí mismo límites gramaticales o entre palabras.

**Alternativas a investigar:** detector de actividad vocal compatible con Rust seguido de segmentación por pausas y límite de duración; ventanas temporales con transcripción y reconciliación; o combinación de detección y ventanas. Comparar con el export y motor Parakeet utilizados por el proyecto.

**Evidencia necesaria:** muestras representativas en español e inglés, habla continua y con pausas, y cortes cercanos a palabras; medir pérdidas y duplicaciones de palabras, demora hasta producir texto estable y carga del equipo. Registrar método, condiciones y resultados; decidir cómo conservar contexto y confirmar texto. Las marcas por palabra son candidatas para orientar la reconciliación, no una garantía de exactitud.

**Decisión sobre el proceso de selección:** comparar candidatos con Parakeet y elegir el VAD según la evidencia obtenida antes de cerrar el diseño. [Earshot](https://github.com/pykeio/earshot) ofrece detección continua implementada en Rust; [Silero VAD](https://github.com/snakers4/silero-vad) ofrece un modelo ONNX que podría evaluarse con el runtime ya usado por el proyecto. Son candidatos identificados, no seleccionados. Su existencia no demuestra que funcionen con las restricciones del producto. Antes de adoptar cualquiera deben comprobarse versiones, licencias de código y modelos, compatibilidad de plataformas, calidad, distribución y carga junto con STT y TTS.

La documentación consultada de Earshot ejemplifica ventanas de 256 muestras a 16 kHz; la implementación de referencia consultada de Silero ONNX recibe 512 muestras a 16 kHz y mantiene estado y contexto entre llamadas. Esas ventanas representan 16 y 32 milisegundos de audio, respectivamente; **no son la latencia del doblaje ni determinan cuándo cerrar un segmento**. Fuentes: [ejemplo de Earshot](https://github.com/pykeio/earshot) y [adaptador de referencia de Silero](https://github.com/snakers4/silero-vad/blob/master/src/silero_vad/utils_vad.py). Las fuentes enlazadas pueden cambiar: cualquier evaluación debe registrar la versión exacta, el modelo y las opciones empleados.

Para preparar una comparación reproducible, pueden evaluarse la versión de [Earshot 1.2.2](https://docs.rs/crate/earshot/1.2.2) y el modelo ONNX de [Silero VAD v6.3](https://github.com/snakers4/silero-vad/releases/tag/v6.3), fijando además la huella de cada artefacto realmente utilizado. La publicación de Silero declara cambios de modelo y de segmentación respecto a versiones anteriores, por lo que sus umbrales y resultados no deben trasladarse entre versiones sin comprobación. Estas referencias identifican candidatos para el experimento; no son decisiones de adopción ni mediciones de este proyecto.

| Aspecto de comparación | Earshot | Silero ONNX |
|---|---|---|
| Integración candidata | Biblioteca Rust que recibe ventanas de audio. | Modelo ONNX invocado por código Rust; el proyecto ya usa ONNX Runtime para Parakeet. |
| Adaptación de entrada | Preparar las muestras con la tasa y tamaño exigidos por la versión evaluada. | Preparar muestras y mantener o reiniciar los estados según el contrato del modelo evaluado. |
| Distribución | Evaluar dependencia compilada, versión y licencias. | Evaluar distribución y licencia del modelo, runtime existente y compatibilidad del export. |
| Decisión que no resuelve | La política de inicio, fin, cortes forzados y reconciliación de texto. | La misma política: una puntuación de actividad no identifica límites gramaticales. |

La captura puede entregar audio con tasa y número de canales propios del dispositivo, mientras Parakeet espera PCM mono a 16 kHz. El diseño definitivo debe especificar cómo se convierten las muestras para VAD y STT, cómo se conserva la correspondencia temporal con el video y cómo se manejan el estado y los límites al iniciar o cerrar la captura. La conveniencia de reutilizar una conversión no demuestra que el procesamiento conjunto cumpla el rendimiento necesario.

#### Algoritmo candidato: VAD por ventanas y segmentos acotados

La siguiente es una alternativa concreta para investigar, **no una decisión aprobada ni una garantía de que funcione en tiempo real**. Su objetivo es convertir las estimaciones de actividad en límites reproducibles sin atribuir al VAD conocimiento de frases o palabras.

**Entrada y parámetros:** el detector recibe ventanas consecutivas de muestras a la tasa exigida por su versión y entrega para cada ventana una puntuación o clasificación de actividad. Cada ventana conserva sus posiciones de inicio y fin respecto al audio capturado. El segmentador utiliza parámetros de umbral de actividad, duración mínima para confirmar inicio, duración de silencio para cierre, margen anterior al inicio y duración máxima del segmento. Los valores, y si conviene usar umbrales diferentes para entrar y salir del estado de habla, deben elegirse con la evaluación; no se fijan aquí.

**Estados y transiciones del candidato:**

| Estado | Entrada y condición | Acción | Estado siguiente |
|---|---|---|---|
| Espera | Ventana clasificada como habla probable. | Acumular la duración consecutiva candidata a inicio; conservar un margen de audio anterior. | Confirmación de inicio. |
| Confirmación de inicio | El habla probable alcanza la duración mínima configurada. | Abrir un segmento desde el punto elegido con el margen disponible; asignarle el modo vigente. | Segmento abierto. |
| Confirmación de inicio | La actividad no alcanza la duración mínima y vuelve a clasificarse como no habla. | Descartar la candidata como inicio; conservar la captura original independientemente. | Espera. |
| Segmento abierto | Ventana clasificada como habla probable. | Acumularla y poner a cero el contador consecutivo de silencio. | Segmento abierto. |
| Segmento abierto | Ventana clasificada como no habla. | Iniciar o aumentar el contador consecutivo de silencio sin cerrar aún el segmento. | Segmento abierto. |
| Segmento abierto | El silencio consecutivo alcanza la duración configurada para cierre. | Cerrar el segmento en un punto de ese silencio y entregarlo al procesamiento. | Espera. |
| Segmento abierto | Se alcanza la duración máxima antes de confirmar el cierre. | Elegir un silencio candidato reciente si existe; de lo contrario, cerrar en el límite máximo. Conservar el audio posterior al corte para la siguiente unidad. | Espera o nuevo segmento, según la actividad posterior. |
| Cualquier estado | Se detiene la captura de micrófono. | Finalizar la unidad de habla abierta con las muestras disponibles y comunicar el fin de entrada. | Entrada terminada. |

Los contadores deben avanzar según la duración de las muestras procesadas, no según la velocidad a la que se reciban callbacks. Un silencio más breve que el configurado puede permanecer dentro del segmento. Las muestras se conservan en la grabación original tanto si el VAD las clasifica como habla como si no; un falso negativo puede afectar el doblaje, pero no debe eliminar esa parte del original.

**Límites y contexto:** el margen previo y un eventual solapamiento pueden volver a enviar muestras a Parakeet como contexto. Eso no significa que deban asignarse dos veces a la salida: el diseño definitivo debe distinguir el intervalo propio de cada unidad del audio adicional utilizado para reconocerla. Como `decode_tdt` reinicia el estado del predictor por llamada y devuelve resultados para un bloque completo, las ventanas solapadas pueden producir hipótesis distintas o repetidas; las marcas de palabra ayudan a compararlas, pero no determinan de forma infalible qué texto confirmar. Véase `crates/avi-stt/src/parakeet.rs`, `decode_tdt` y `group_word_timestamps`.

El corte forzado puede partir una palabra. Conservar muestras posteriores no basta para garantizar que Parakeet la transcriba una sola vez: se requiere una regla de reconciliación y evidencia de sus errores. También queda por definir el tratamiento de una candidata de inicio todavía no confirmada al detener la captura.

**Qué debe demostrar la evaluación:** que, para grabaciones y parámetros identificados, el algoritmo produce límites y asignaciones ordenadas; conserva el original; y permite medir errores de inicio, cortes forzados, omisiones, duplicaciones y retraso. Un resultado favorable en un conjunto de pruebas no garantiza detección perfecta en todas las condiciones.

**Casos mínimos para contrastar el candidato:**

| Secuencia controlada de clasificación | Resultado esperado del segmentador candidato | Límite de la comprobación |
|---|---|---|
| Habla probable durante menos tiempo que el mínimo de inicio, seguida de no habla. | No confirma un segmento por esa candidata; las muestras permanecen en el original. | Comprueba la transición ante la clasificación suministrada, no si el detector acertó. |
| Habla confirmada, silencio menor que el umbral de cierre y nueva actividad. | Conserva una unidad abierta y no cierra durante esa pausa breve. | El contenido reconocido puede seguir siendo incorrecto o la pausa puede ser semánticamente importante. |
| Habla confirmada seguida de silencio que alcanza el criterio de cierre. | Cierra una unidad y la entrega una vez al procesamiento, identificada por su intervalo y modo. | El VAD no demuestra que el corte coincida con una frase completa. |
| Habla confirmada que alcanza el máximo sin silencio candidato. | Cierra en el máximo y conserva las muestras posteriores para la siguiente unidad. | Una palabra puede cruzar el corte; la prueba debe evaluar reconciliación aparte. |
| Detención con una unidad abierta y salida de unidades anteriores pendiente. | Cierra la entrada con las muestras disponibles y mantiene el orden de las salidas anteriores y la final. | El caso de candidata de inicio sin confirmar sigue sin decisión; no se presupone qué texto reconocerá STT. |

Para las pruebas de esta tabla se suministran clasificaciones controladas al segmentador; en una prueba separada se alimenta el detector con audio real y se contrastan sus clasificaciones contra anotaciones. Así se distingue un error de la máquina de estados de un error de detección de habla. El valor de cada umbral utilizado en la prueba debe quedar registrado y no se transforma en requisito del producto por aparecer en un caso de prueba.

**Protocolo propuesto:** utilizar las mismas grabaciones de referencia y el mismo equipo para cada alternativa; incluir ambas lenguas, pausas cortas, habla prolongada, comienzos y finales de palabra y ruido representativo. Comparar la transcripción de cada grabación completa como referencia del motor con las transcripciones por ventanas, contrastando también contra texto verificado por una persona. Registrar para cada ensayo orden, palabras ausentes o duplicadas, tiempos de emisión y consumo de recursos. Hacer un calentamiento y repetir las condiciones, informando valores por ensayo y mediana. La prueba debe separar el efecto de elegir límites del efecto de reconciliar ventanas; el número de repeticiones y los umbrales de aceptación se definirán al establecer el experimento, no se infieren de la documentación. Un resultado favorable indica viabilidad solo en las condiciones medidas.

**Punto de partida disponible:** `crates/avi-stt/tests/benchmark_latency.rs` contiene un benchmark opcional que carga el motor real, realiza calentamientos y mide transcripción de archivos completos, tiempo y tasa de error de palabras frente a referencias. Es útil como referencia de medición del STT aislado, pero no prueba VAD, ventanas consecutivas, traducción, TTS ni grabación de video. Las muestras y sus referencias deben revisarse antes de emplearlas para una evaluación de ambos idiomas.

El repositorio contiene además pares de audio limpio y ruidoso en `crates/denoise/tests/data/`, que pueden servir para explorar el efecto del ruido. Su existencia no demuestra que sean representativos de la cámara, el micrófono o la voz de la demo, ni sustituye un corpus anotado en ambos idiomas. Los resultados del experimento deben identificar por separado las muestras sintéticas, las grabaciones reales y sus condiciones de captura.

En particular, el benchmark compara `parakeet_sample_16k.wav` con un texto de referencia en español definido en el propio código, mientras que la prueba de `crates/avi-stt/src/lib.rs`, `parakeet_engine_matches_reference`, documenta que Parakeet ha emitido ese saludo en inglés y para ese archivo solo comprueba que el resultado no esté vacío. Esto describe el tratamiento distinto de la misma muestra en dos pruebas; no determina, sin escuchar y anotar el audio, cuál es su transcripción correcta ni demuestra una regresión. Para evaluar idiomas y errores de reconocimiento debe validarse por separado el contenido audible de las muestras y no tomarse el idioma de la salida del modelo como referencia humana.

#### Referencia medida de STT por bloques completos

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

#### Comparación preliminar de los dos detectores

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

#### Prueba exploratoria de corte forzado y contexto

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

### Línea temporal y exportación

El diseño debe identificar cuándo se captura cada tramo y cuándo se reproduce su salida. La exportación en vivo de un fragmento se extiende hasta incluir la salida correspondiente al habla seleccionada y excluye la salida asociada a intervenciones externas. En consecuencia, no garantiza que el audio del fragmento exportado sea idéntico a toda la pista que sonó en ese intervalo durante la sesión. La versión en vivo de la sesión completa conserva la pista lógica de la sesión.

El problema tiene dos extremos independientes. Al **principio** de un fragmento puede seguir sonando el doblaje de una intervención anterior; al **final** puede ser necesario extender el video hasta que termine una intervención incluida. Los segmentos de entrada también pueden cruzar cualquiera de los límites seleccionados. La tabla contrasta las consecuencias de ambas estrategias; se ha elegido excluir la salida asociada a intervenciones externas, pero la atribución en los límites sigue por diseñar:

| Caso | Si se recorta la pista tal como sonó | Si se reconstruye por intervención |
|---|---|---|
| El doblaje de habla anterior ya está sonando al comenzar el fragmento. | La exportación puede empezar con una frase que pertenece a audio anterior e incluso comenzar a mitad de esa frase. | Se excluye esa intervención; el inicio deja de reproducir fielmente lo que sonó en la sesión. |
| Una intervención incluida termina de sonar después del límite final. | La extensión conserva la salida y puede incluir intervenciones posteriores que ya suenen en ese intervalo. | Se limita el audio a intervenciones seleccionadas; puede diferir de la pista original y dejar huecos. Esta es la alternativa elegida. |
| Un segmento de entrada cruza el inicio o el fin seleccionado. | Una regla basada solo en segmentos completos puede incluir o excluir palabras fuera del intervalo preciso. | Si no se puede separar con precisión el audio seleccionado, se avisa y se ofrece ajustar el límite. Si no se acepta, se conserva la selección y no se genera esa versión en vivo hasta ajustarla. Las marcas de Parakeet no garantizan límites acústicos exactos. |

Antes de implementar la exportación, el contrato debe precisar cómo se atribuyen las muestras de audio, palabras estimadas y segmentos a ambos extremos de la selección. Si no puede separarse con precisión el audio doblado seleccionado, la aplicación avisa y ofrece ajustar el límite. Si el usuario rechaza el ajuste, se conserva la selección, pero esa versión en vivo no se genera hasta ajustar el límite; las demás versiones no quedan bloqueadas por esa condición. Para la sesión completa se conserva la salida tal como ocurrió; para una selección se prioriza excluir intervenciones externas, aunque esto cambie la pista exportada respecto de la salida original.

Las versiones completas artificiales deben aproximar el contenido a su momento en video, priorizando inteligibilidad e integridad. Cuando el audio no encaje, puede ajustarse moderadamente su velocidad si mantiene la comprensión y desplazarse el audio siguiente cuando sea necesario. Si la última frase doblada termina después del video, la imagen se prolonga con el último fotograma hasta que termina el audio. Los límites concretos del ajuste y la resolución de solapamientos deben definirse y evaluarse; no se presupone un porcentaje válido sin pruebas.

### Capacidad y calidad

La calidad de clonación y el rendimiento del TTS están aceptados para el equipo de la demo; este documento no incorpora mediciones independientes de esas características. Esa aceptación no mide el pipeline completo bajo captura continua. La evaluación debe registrar condiciones del equipo, audio de entrada, demora desde el habla hasta la salida, evolución de la cola y calidad de reconocimiento y traducción. No se fija un umbral numérico sin resultados.

## Condiciones para aprobar este diseño

El diseño debe concretar las decisiones anteriores, los contratos entre componentes, la asignación de modo a cada segmento y los escenarios de aceptación, con evidencia y restricciones conocidas. Debe resolver la distribución y el alcance de plataformas de manera coherente con el objetivo general del proyecto. Hasta entonces no constituye una especificación de implementación completa.
