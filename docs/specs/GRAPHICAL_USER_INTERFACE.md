# Especificación del MVP: sesión local de cámara y doblaje

> Estado: alcance v1 congelado el 2026-12-21, con confirmaciones pendientes en la validación E2E (umbrales de RNF-04 sobre el recorrido implementado y unión con voces reales) registradas en el anexo final y en el registro de decisiones abiertas del [diseño técnico](GRAPHICAL_USER_INTERFACE_DESIGN.md). Esta especificación es la única fuente del *qué* (alcance, requisitos y criterios de aceptación); el diseño técnico es la única fuente del *cómo vigente* y de la evidencia que lo respalda. Ante un conflicto, manda esta especificación sobre el comportamiento y se corrige el diseño; la transcripción de la conversación de origen que dio lugar a ambos documentos es solo historia y procedencia, sin autoridad normativa.

## Propósito

Permitir que una persona se grabe frente a una cámara y experimente con su voz original o con voz artificial en español e inglés. La aplicación debe procesar el habla localmente y permitir conservar la sesión o fragmentos como videos. El objetivo de la demostración es mostrar la creación de una voz y su uso mientras la persona continúa hablando.

## Alcance y restricciones

La aplicación utiliza tecnología web para su interfaz gráfica, se abre en un navegador compatible ya instalado y ejecuta el procesamiento y almacenamiento en el equipo local. La interfaz gráfica requiere ese navegador como dependencia previamente instalada; el canal nativo no lo instala y la CLI no depende de él. El motor y cualquier VAD incorporado al proyecto se implementan en Rust. El MVP admite un único hablante y español e inglés como idiomas de entrada y salida. Los navegadores y versiones compatibles deben determinarse y validarse como parte del diseño de distribución.

Quedan fuera las videollamadas, la comunicación entre participantes, la identificación de varios hablantes, el SaaS y la cancelación de eco acústico. Para la demostración se utilizan audífonos. El diseño debe contemplar Windows, Linux y macOS, de acuerdo con el objetivo de equivalencia del proyecto. La demostración puede presentarse tras validarse en Windows; la compatibilidad gráfica en Linux y macOS permanecerá pendiente hasta que se valide allí. La disponibilidad de la demo en Windows no demuestra por sí sola la paridad multiplataforma.

## Alcance v1 congelado (2026-12-21)

- Plataforma de la demo: Windows, con Chrome 159.0.8154.108 y Edge 159.0.4402.72 como versiones mínimas validadas (RF-28). Linux y macOS quedan fuera de la afirmación de la demo hasta su propia validación.
- Un único hablante; idioma de entrada español o inglés, fijado antes de la sesión (RF-04); voz artificial `default` o propia durante toda la sesión y sus versiones derivadas (RF-01–RF-03).
- La voz propia se crea desde el micrófono en WAV o subiendo un archivo FLAC, MP3, Ogg Vorbis o M4A, formatos que el motor de clonación ya acepta; la subida es parte del v1.
- En vivo se procesa un solo modo a la vez (RF-24), con los cambios aplicados al segmento siguiente (RF-07) y captura de vídeo a 1280×720@30 según el diseño técnico.
- La revisión abarca la sesión completa, las tomas marcadas y los fragmentos libres (RF-15), con las cuatro versiones por elemento —original, en vivo, español artificial e inglés artificial— generadas tras la sesión a ritmo natural (RF-16, RF-19).
- Orden de implementación: captura (preparación y sesión en vivo), después el exportador, después la revisión; la validación E2E (T23) confirma los umbrales de RNF-04 y la unión con voces reales (D-union).

## Conceptos

- **Sesión:** intervalo desde el inicio de la captura de cámara y micrófono hasta su finalización, incluido el vaciado del doblaje pendiente.
- **Toma:** intervalo de la sesión señalado por el usuario durante la captura.
- **Fragmento:** intervalo de la sesión seleccionado durante la revisión.
- **Segmento:** unidad de audio que el sistema cierra y asigna a un modo para su procesamiento. Puede contener parte de una frase.
- **Salida en vivo:** secuencia lógica de audio producida durante la sesión, con sus cambios de modo, tiempos y eventuales omisiones. Se conserva aunque la monitorización esté silenciada.
- **Monitorización:** reproducción local para que el hablante escuche la salida con sus audífonos. Silenciarla no silencia la salida en vivo conservada.

## Recorrido previsto

Una persona puede crear su voz a partir de una muestra y seleccionarla, o utilizar `default`. Antes de empezar elige si hablará español o inglés. Al iniciar la sesión se capturan cámara y micrófono; durante ella puede cambiar la salida y marcar tomas. La captura temporal comienza con la sesión, por lo que un fragmento no marcado también puede seleccionarse después.

Al terminar de hablar solicita la detención: deja de capturarse el micrófono, continúa la cámara mientras se completa la salida pendiente y se conserva un segundo de video después de la última salida. En la revisión, la persona selecciona tomas, fragmentos libres o la sesión completa y elige las versiones que desea guardar. También decide si conserva la sesión para una revisión posterior o si se descarta cuando los videos solicitados estén listos.

La versión original conserva la voz capturada. La versión en vivo de la sesión completa conserva la salida lógica con el retraso y los cambios que ocurrieron en la sesión, aun si el hablante silenció la monitorización. En la versión en vivo de una toma o fragmento, se conserva la salida asociada al contenido seleccionado y se excluye la asociada a intervenciones fuera de él; por ello, el audio exportado puede diferir de lo que sonó durante la misma extensión temporal. Las versiones artificiales completas se generan después de la sesión con la voz seleccionada al iniciarla; se intenta acercar cada intervención al momento en que se pronunció.

### Idiomas de entrada y salida

| Entrada hablada | Salida seleccionada | Contenido de la salida |
|---|---|---|
| Español | Original | Audio capturado en español. |
| Español | Español artificial | Contenido en español generado con la voz seleccionada. |
| Español | Inglés artificial | Traducción al inglés generada con la voz seleccionada. |
| Inglés | Original | Audio capturado en inglés. |
| Inglés | Español artificial | Traducción al español generada con la voz seleccionada. |
| Inglés | Inglés artificial | Contenido en inglés generado con la voz seleccionada. |

### Cambio con salida pendiente

Si las intervenciones A y B se asignaron a inglés artificial y, mientras se procesa B, el usuario solicita español artificial, el segmento que esté abierto mantiene su modo. El nuevo modo se asigna a partir del siguiente segmento; A, B y los demás segmentos previos conservan su lugar en la salida. Por tanto, el indicador de modo aplicado a la entrada puede mostrar español mientras todavía se emite inglés. Si se solicitan varios cambios antes del mismo límite, solo se aplica la última selección pendiente.

## Requisitos funcionales

### Voz y preparación

- RF-01. El usuario puede utilizar la voz `default` o crear una voz propia a partir de una muestra grabada localmente. La clonación es opcional.
- RF-02. Una voz propia creada queda disponible localmente para seleccionarse en sesiones posteriores, sin requerir una cuenta.
- RF-03. El usuario selecciona antes de la sesión la voz artificial que se utilizará durante toda ella y para las versiones artificiales derivadas. Si no selecciona una voz propia se utiliza `default`.
- RF-04. El usuario selecciona español o inglés como idioma de entrada antes de iniciar la sesión; ese idioma se mantiene durante la sesión.

### Captura y salida

- RF-05. La aplicación captura cámara y micrófono y conserva temporalmente el material necesario para revisar la sesión completa, las tomas y los fragmentos.
- RF-06. El usuario puede solicitar los modos original, español artificial e inglés artificial. El modo original utiliza audio capturado; los artificiales utilizan la voz seleccionada y traducen cuando difieren los idiomas de entrada y salida.
- RF-07. Solo se asigna un modo a cada segmento. Una solicitud de cambio se aplica al segmento siguiente; el segmento en curso y los pendientes conservan sus modos y se reproducen en orden. Si llegan varias solicitudes antes de ese límite, se aplica únicamente la última. Si la solicitud ocurre durante silencio sin segmento abierto, se asigna al próximo segmento de habla; la salida anterior pendiente conserva su orden.
- RF-08. La interfaz distingue el modo aplicado a la entrada del modo de la salida lógica cuando hay segmentos pendientes, incluso si la monitorización está silenciada.
- RF-09. La captura continúa mientras se procesan y se emiten segmentos anteriores. La salida artificial debe poder reproducirse mientras el usuario sigue hablando; su latencia y sostenibilidad se validarán mediante medición.
- RF-10. La segmentación intenta aprovechar pausas, pero puede dividir intervenciones prolongadas antes del fin de una frase. Cada segmento se traduce y se sintetiza al cerrarse, aunque no complete una frase. Sus reglas y el tratamiento de palabras en los límites deben especificarse y validarse en el diseño técnico.
- RF-11. La escucha artificial está activada inicialmente y puede silenciarse sin detener la generación ni alterar la salida conservada. El modo original se conserva sin reproducirse al usuario por los audífonos.

### Retraso, fallos y detención

- RF-12. Ante acumulación normal de retraso, los segmentos se conservan y reproducen en orden. La aplicación avisa para que el usuario pueda hacer una pausa.
- RF-13. Si falla la transcripción o la traducción de un segmento, se omite su salida artificial y se continúa con los segmentos siguientes sin bloquear la sesión. La aplicación puede emitir el audio de un segmento mientras continúa su síntesis; si esta falla, se conserva la parte ya emitida, se omite la parte faltante y se continúa. En todos esos fallos la aplicación conserva el original e indica el contenido faltante; la versión en vivo queda identificada como incompleta. No se cambia automáticamente al audio original.
- RF-14. Al solicitar la detención, el micrófono deja de capturar y los segmentos ya recibidos se finalizan y procesan. La cámara sigue capturando hasta un segundo después del más tardío entre el cierre del micrófono y el final de la última salida pendiente; si no hay salida pendiente, sigue un segundo desde el cierre del micrófono. Después finaliza la sesión. Silenciar la monitorización no cancela el vaciado. El tratamiento de un fallo persistente durante el vaciado debe impedir una espera indefinida y conservar el material disponible.

- RF-26. Si la conexión de la sesión se corta sin haber pedido detenerla, por ejemplo al cerrar la pestaña, se trata como una solicitud de detener: se vacía la salida pendiente, se finaliza la sesión y se liberan los motores. En esta versión no hay reconexión. Una solicitud `daemon stop` con una sesión activa se comporta igual y apaga el daemon al terminar, con un tope de espera tras el cual se conserva lo guardado hasta ese momento.
- RF-27. Si se solicita iniciar una sesión mientras otra operación usa los motores, incluida la generación de videos de una sesión anterior, el inicio se rechaza con un error de motor ocupado y la interfaz informa el motivo.
- RF-29. Las versiones solicitadas tras una sesión se generan una a la vez, en el orden en que se pidieron. La revisión sigue disponible durante la generación y las solicitudes nuevas se añaden a la cola. Abandonar la versión en curso libera los motores.

### Tomas, revisión y conservación

- RF-15. El usuario puede marcar el inicio y el fin de tomas durante la sesión y, después, revisar las tomas, seleccionar fragmentos libres o elegir la sesión completa. Una toma que siga abierta al detener la sesión se cierra automáticamente en el momento en que se detiene la captura de micrófono; su versión en vivo puede extenderse para incluir el doblaje pendiente.
- RF-16. Por cada elemento elegido puede solicitar una o varias versiones: original, español artificial, inglés artificial y salida en vivo. Las versiones completas artificiales se generan después de la sesión y utilizan la voz seleccionada para ella. Cada versión se guarda como MP4 (H.264 y AAC) en la carpeta Videos del usuario, dentro de `AI Voice-InterConnector/<id de sesión>/`. Si la voz se borra o reemplaza después de la sesión, la sesión se conserva: original y salida en vivo se exportan y las versiones artificiales fallan con `voice_not_found`.
- RF-17. La versión en vivo de la sesión completa conserva los tiempos de reproducción y los cambios de modo de la salida lógica. Una toma o fragmento se extiende cuando es necesario para incluir el doblaje pendiente de lo dicho dentro de la selección y excluye la salida asociada a intervenciones externas a ella. Por ese filtrado, su audio puede diferir de la salida oída durante la sesión. Los segmentos se atribuyen completos según las reglas del diseño. Si la aplicación no puede separar con precisión el audio doblado de la selección del audio externo, avisa y ofrece ajustar el límite. Si el usuario no acepta, se conserva la selección, pero esa versión en vivo no se genera hasta que se ajuste el límite; esta condición no bloquea por sí sola las demás versiones.
- RF-18. La versión original respeta los límites seleccionados. Cuando la aplicación identifique un posible corte de frase, avisa y ofrece ajustar los límites, dejando la decisión al usuario; no se presupone detección perfecta. El método de detección y la propuesta de ajuste son los fijados en el diseño.
- RF-19. Las versiones completas artificiales intentan acercar cada frase a su momento en video, priorizando contenido íntegro y comprensión sin exigir sincronización labial perfecta. La colocación sigue las reglas del diseño: cada frase empieza en el inicio de su segmento o justo al terminar la anterior, sin cambiar la velocidad. Si la última frase doblada supera el final del video, se prolonga la imagen mostrando el último fotograma hasta que termine el audio.
- RF-20. Al terminar la selección, el usuario elige conservar la sesión para después o descartarla cuando los videos elegidos se hayan guardado correctamente.
- RF-21. Si falla una versión, se conservan las versiones guardadas y la sesión necesaria para reintentar. El usuario puede reintentar o abandonar la versión fallida.
- RF-22. Tras un cierre inesperado, la aplicación ofrece recuperar o descartar el material temporal disponible; el último instante puede estar incompleto.
- RF-23. El usuario puede terminar la revisión sin guardar videos y descartar la sesión temporal.
- RF-24. Durante la sesión, cada segmento se procesa únicamente para el modo que tiene asignado. Las demás versiones artificiales seleccionadas para guardar se generan después de la sesión; no se exige producirlas simultáneamente durante la captura.

### Apertura de la aplicación

- RF-25. La aplicación se abre con un único comando de la CLI, `app`, que inicia el motor local si no está en marcha y abre la interfaz en el navegador predeterminado. Si no puede abrir el navegador, termina con error e informa la dirección para abrirla a mano. Cerrar la pestaña no detiene el motor.
- RF-28. La interfaz funciona en Chrome y Edge. En un navegador no soportado muestra un mensaje claro y no inicia la sesión.

## Requisitos de calidad y validación

- RNF-01. La captura, inferencia, datos temporales y videos permanecen en el equipo local; el MVP no requiere servicios remotos de procesamiento.
- RNF-02. La interfaz comunica el estado de captura, el modo seleccionado, el retraso y las omisiones, sin presentar una salida incompleta como completa.
- RNF-03. Deben evaluarse la comprensión y continuidad de la transcripción, traducción y voz generada en español e inglés usando el recorrido completo.
- RNF-04. La latencia y la capacidad sostenida se medirán en condiciones representativas. Umbrales numéricos adoptados el 2026-12-21, a confirmar sobre el recorrido completo en navegador en la validación E2E: Δ de atraso ≤ 3 s, ocupación de la reproducción ≤ 0,95, p95 del atraso ≤ 11 s, unión cumplida y cero incidencias, con los mismos criterios de la puerta sintética del diseño técnico.
- RNF-05. Los datos temporales deben permitir recuperar la sesión disponible tras una interrupción, sin prometer recuperar muestras que no llegaron a conservarse.
- RNF-06. El daemon permanece en loopback y valida `Host`. Las rutas gráficas aceptan únicamente el origen exacto de la interfaz y exigen un token de sesión impredecible en una cabecera propia para operaciones que cambian estado. En los canales WebSocket, donde el navegador no permite cabeceras propias, el token va en el primer mensaje del canal y se rechaza todo mensaje anterior. Las rutas CLI mantienen el rechazo de solicitudes con `Origin`; no se habilita CORS general.
- RNF-07. Mientras hay una sesión en vivo activa, el daemon reserva los motores de transcripción, traducción y síntesis para ella y rechaza con un error tipado las demás peticiones que los necesiten. Las operaciones de solo lectura, como el estado y la lista de voces, siguen disponibles. El rechazo queda documentado en el contrato de la CLI.

## Criterios de aceptación

Cada escenario debe comprobarse en la implementación integrada, en las plataformas que se definan para la entrega. Los ejemplos de contenido sirven para comprobar relaciones y orden; no fijan duraciones ni calidad perceptiva sin medición.

| ID | Escenario y resultado observable | Requisitos |
|---|---|---|
| CA-01 | Sin voz propia seleccionada, iniciar una sesión y generar salida artificial: la aplicación identifica y usa `default`. Crear una voz, cerrar y volver a abrir la app: la voz creada sigue disponible y, al seleccionarla antes de otra sesión, se utiliza en sus salidas artificiales. | RF-01–RF-03 |
| CA-02 | Iniciar una sesión con entrada española y otra con entrada inglesa; en cada una, seleccionar ambos idiomas artificiales. La entrada seleccionada se mantiene durante la sesión; cuando el destino difiere se traduce y cuando coincide no se traduce. El modo original conserva la voz capturada. | RF-04, RF-06 |
| CA-03 | Solicitar varios cambios mientras hay un segmento abierto y salida anterior pendiente: el segmento abierto mantiene su modo, el siguiente utiliza la última selección pendiente y la salida permanece en orden. Solicitar un cambio durante silencio sin segmento abierto: el próximo segmento utiliza el nuevo modo. La interfaz distingue modo de entrada y modo de salida lógica, incluso con la monitorización silenciada. | RF-07–RF-08 |
| CA-04 | Continuar hablando mientras se reproduce un segmento anterior: la captura de la nueva intervención continúa y la salida original permite recuperar lo hablado. La prueba registra el retraso y la evolución de la cola. | RF-05, RF-09, RNF-04 |
| CA-05 | Silenciar la escucha artificial durante la sesión: deja de sonar para el usuario, pero la salida generada se conserva; reactivar la escucha no cambia el modo asignado. El modo original no se monitoriza. | RF-11 |
| CA-06 | Acumular segmentos sin fallo: se mantiene el orden y se avisa del retraso. Provocar por separado un fallo de transcripción, traducción o síntesis: se indica el contenido faltante, los segmentos posteriores continúan, el original permanece disponible y no se cambia automáticamente a ese audio. Si la síntesis falla después de emitir audio, se conserva la parte emitida. | RF-12–RF-13 |
| CA-07 | Detener con segmentos pendientes: el micrófono deja de incorporar audio, la cámara continúa, los resultados pendientes se emiten en orden en la salida lógica y la sesión termina un segundo después del más tardío entre el cierre del micrófono y el fin de la última salida. Sin salida pendiente, termina un segundo después del cierre del micrófono. Ambos casos se prueban también con monitorización silenciada. Si falla una síntesis se aplica CA-06. | RF-13–RF-14 |
| CA-08 | Marcar dos tomas, dejar una abierta al detener y seleccionar un fragmento libre después: la toma abierta se cierra al detener el micrófono; se pueden revisar las selecciones y la sesión completa. Por cada elemento se pueden elegir varias versiones. | RF-15–RF-16 |
| CA-09 | Seleccionar un intervalo cuyo último doblaje suena después del final y cuyo tramo extendido contiene salida asociada a una intervención posterior: la versión en vivo incluye el doblaje de la selección, conserva sus tiempos y excluye la intervención externa. Si no puede separar con precisión el audio que cruza el límite, la app avisa y ofrece ajustarlo. Si el usuario rechaza el ajuste, la selección se conserva, esa versión no se genera y las demás versiones no quedan bloqueadas por esa condición. | RF-17 |
| CA-10 | Ante un límite identificado como corte de frase, la aplicación informa y permite aceptar o rechazar el ajuste. La versión original utiliza los límites finalmente elegidos. | RF-18 |
| CA-11 | Solicitar versiones completas en ambos idiomas: cada una usa la voz seleccionada para la sesión y se procesa después. Ante una frase demasiado larga para su intervalo, se comprueba que no se corte contenido y que el desplazamiento de las frases siguientes mantenga la comprensión, sin exigir sincronización labial perfecta. Si la última frase sobrepasa el final del video, la imagen muestra el último fotograma hasta que termina el audio. | RF-16, RF-19 |
| CA-12 | Conservar una sesión para después permite volver a revisarla. Si se elige descartarla cuando los videos estén listos, el material necesario permanece hasta que las versiones solicitadas se guarden correctamente o se abandonen. | RF-20–RF-21 |
| CA-13 | Si falla la generación de una de varias versiones, las ya guardadas permanecen disponibles; la fallida puede reintentarse o abandonarse y no se descarta el material que necesita mientras esté pendiente. | RF-21 |
| CA-14 | Tras un cierre inesperado, al reabrir se ofrece recuperar o descartar el material temporal disponible, sin prometer recuperar el último instante no conservado. | RF-22, RNF-05 |
| CA-15 | Con el sistema preparado y modelos disponibles, ejecutar el recorrido de captura, doblaje y generación sin servicio remoto de procesamiento; comprobar que los datos del recorrido permanecen en el equipo. | RNF-01 |
| CA-16 | Utilizar intervenciones con pausas e intervenciones prolongadas: verificar que el sistema procesa segmentos sin exigir el fin gramatical de toda una intervención. Evaluar aparte pérdida, duplicación y continuidad de palabras en los límites. | RF-10, RNF-03 |
| CA-17 | Durante captura, acumulación de salida y fallo de síntesis, comprobar que el estado, los modos y la incidencia son visibles; una salida con contenido omitido aparece identificada como incompleta. | RNF-02 |
| CA-18 | Finalizar la revisión sin seleccionar versiones y elegir descartar: no se genera un video guardado y la sesión temporal deja de ofrecerse para revisión. | RF-23 |
| CA-19 | Durante una sesión con salida artificial en inglés, observar las operaciones asignadas a un segmento: se genera esa salida y no se procesa ese mismo segmento para obtener simultáneamente la versión artificial en español. Después de la sesión, solicitar ambas versiones de una toma y comprobar que se generan. | RF-16, RF-24 |
| CA-20 | Enviar a una ruta gráfica una operación de cambio de estado con el origen exacto y token de sesión válidos: se acepta. Repetir con origen ajeno, sin token, con token incorrecto y con `Host` ajeno: se rechaza. Enviar `Origin` a una ruta CLI: continúa rechazándose. Comprobar que no se habilitó CORS general. En un WebSocket, enviar cualquier mensaje antes de un primer mensaje con token válido, o no enviar ese primer mensaje en el plazo fijado: se rechaza y se cierra la conexión. | RNF-06 |
| CA-21 | Con una sesión en vivo activa, enviar una petición de síntesis, de traducción o de doblaje desde la CLI: se rechaza con el error tipado documentado y no altera el orden ni el retraso de la salida de la sesión. Consultar el estado y la lista de voces: se responde con normalidad. Al terminar la sesión, la misma petición se acepta. | RNF-07 |
| CA-22 | Con el motor detenido, ejecutar `app`: el motor arranca, el navegador abre la interfaz y la salida informa la dirección. Con el motor en marcha: se reutiliza sin reiniciarlo. Sin navegador disponible: termina con error `browser_unavailable` y muestra la dirección. Cerrar la pestaña: el motor sigue en marcha. | RF-25 |
| CA-23 | Cerrar la pestaña con una sesión activa y salida pendiente: el daemon vacía la salida, finaliza la sesión, libera los motores y la sesión puede revisarse. Ejecutar `daemon stop` con una sesión activa: se vacía y finaliza antes de apagarse; si el vaciado supera el tope, el daemon se apaga conservando lo guardado y la sesión es recuperable. | RF-26 |
| CA-24 | Iniciar una sesión mientras una síntesis de la CLI está en curso: el inicio se rechaza con el error de motor ocupado y la interfaz muestra el motivo. Lo mismo mientras se generan los videos de una sesión anterior. Al terminar esa operación, el inicio se acepta. | RF-27 |
| CA-25 | Abrir la interfaz en Chrome o Edge: funciona. Abrirla en un navegador no soportado: muestra un mensaje claro y no inicia la sesión. | RF-28 |
| CA-26 | Solicitar dos versiones de una toma: se generan una tras otra en el orden pedido. Mientras se genera la primera, solicitar una tercera la añade a la cola y la revisión sigue disponible. Abandonar la versión en curso libera los motores: la cola continúa o, si no quedan versiones, se puede iniciar una sesión. | RF-29 |

La atribución de segmentos que cruzan una selección y la detección de frases cortadas siguen las reglas fijadas en el diseño. Quedan por formular los criterios de latencia y calidad, que dependen de resultados medidos.

## Pendientes de medición (anexo)

Cada pendiente se cierra midiendo en el scratchpad antes de implementar su parte, con hipótesis y criterio fijados antes de medir; al cerrarse, su resultado se traslada a los requisitos o al diseño técnico y la fila desaparece. El registro completo de decisiones abiertas —incluidas las técnicas, no solo las de esta especificación— vive en el diseño técnico, en su sección «Registro de decisiones abiertas».

| Pendiente | Qué falta medir o decidir | Cierra con |
|---|---|---|
| Unión de ventanas con más voces | La alineación de texto en bordes de consonante oclusiva con voces distintas de las medidas. El detector, Silero VAD v6.3, y los parámetros del segmentador por piezas (pausa de 128 ms, una transcripción por pieza con 600 ms posteriores y 1 s previo, cierres por puntuación con mínimos de 2 s en oración y 2,5/3 s en cláusula según el idioma) ya están fijados en el diseño. | Medición de unión con el corpus ampliado. |
