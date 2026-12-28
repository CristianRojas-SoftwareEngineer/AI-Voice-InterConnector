# Análisis del pipeline de CI (CI.md)

Este documento explica **por qué** el pipeline de CircleCI tiene la forma que tiene y cómo se comportan sus cachés. No describe cada job ni el flujo de publicación: la definición ejecutable (claves exactas, pines, parámetros y comentarios de cada caché) está en [`.circleci/config.yml`](../.circleci/config.yml), las versiones fijadas en [`packaging/pins.json`](../packaging/pins.json) y el flujo de release paso a paso en [`docs/RELEASING.md`](RELEASING.md).

## Tabla de contenidos

- [Análisis del pipeline de CI (CI.md)](#análisis-del-pipeline-de-ci-cimd)
  - [Tabla de contenidos](#tabla-de-contenidos)
  - [1. Forma del pipeline](#1-forma-del-pipeline)
    - [Por qué el release es un solo pipeline](#por-qué-el-release-es-un-solo-pipeline)
    - [Feedback pre-release](#feedback-pre-release)
    - [Simetría de puertas y builds](#simetría-de-puertas-y-builds)
    - [Modos de ejecución de la suite](#modos-de-ejecución-de-la-suite)
    - [Mediciones del doblaje en vivo](#mediciones-del-doblaje-en-vivo)
    - [Divergencia aceptada: pruebas `unix` con `full`](#divergencia-aceptada-pruebas-unix-con-full)
    - [Hueco de cobertura de ARM64](#hueco-de-cobertura-de-arm64)
    - [Cumplimiento de licencias](#cumplimiento-de-licencias)
  - [2. Cachés](#2-cachés)
    - [Qué se restaura y qué se recompila](#qué-se-restaura-y-qué-se-recompila)
    - [Raíz del job en la clave](#raíz-del-job-en-la-clave)
    - [Clave normalizada de `Cargo.lock`](#clave-normalizada-de-cargolock)
    - [Parches vendorizados en la clave de `target/`](#parches-vendorizados-en-la-clave-de-target)
    - [Guardado inmutable frente a rolling](#guardado-inmutable-frente-a-rolling)
    - [Descargas verificadas](#descargas-verificadas)
    - [Cobertura de `sccache`](#cobertura-de-sccache)
  - [3. Invalidación](#3-invalidación)
    - [Escenarios de invalidación](#escenarios-de-invalidación)
    - [Causas ajenas al repositorio](#causas-ajenas-al-repositorio)
  - [4. Determinismo de releases](#4-determinismo-de-releases)

## 1. Forma del pipeline

### Por qué el release es un solo pipeline

La publicación es irreversible, así que debe estar condicionada a los tests por una dependencia real, no por confianza. CircleCI no encadena pipelines distintas: un job solo puede depender de otro dentro del mismo workflow. La única forma de que los tests **bloqueen** el release es tenerlos en el grafo de `requires:` de la publicación, es decir, en el mismo pipeline (`build-all`, disparado solo por tags `v*`). Las puertas (`test-shared-process`, `test-macos`, `validate-policy` y las suites de bootstrap) son `requires:` de `publish-release`, junto con los builds y las verificaciones de portabilidad. Los builds nativos no consumen nada de las puertas, así que no las esperan: corren en paralelo con ellas y la ruta crítica deja de sumar la suite más lenta al build más lento.

`build-all` es el único workflow: corre solo en tags `v*` y reúne las puertas, los 4 builds, las 4 verificaciones de portabilidad y la publicación. La validación local de `cargo xtask cut` es la puerta previa al tag; no hay gate remoto.

### Feedback pre-release

El repo es trunk-based sobre `main`, sin ramas de larga vida. La validación local la ejecuta `cargo xtask cut` una sola vez y con la matriz completa: no hay clasificación por riesgo, y la skill `release` no repite sus puertas; el tag conserva las comprobaciones que dependen del estado del repositorio etiquetado. La condición de terminal que expone los ANSI bajo `cargo llvm-cov` no se reproduce en nextest, que captura la salida de cada prueba: esa la ejerce `test-shared-process` con `cargo llvm-cov`, dentro del tag. La red de seguridad de la publicación es `build-all`: si la suite completa falla, nada se publica (se corrige hacia adelante o se revierte y se vuelve a taggear). Como los builds corren en paralelo con las puertas, un test fallido no evita que los builds se ejecuten: ese tiempo de executor se gasta en una release que no se publica, a cambio de no esperar a la suite en cada release que sí se publica. El corte empuja `main` y luego el tag; no hay gate remoto previo.

### Simetría de puertas y builds

Las puertas de test y los builds responden a **ejes distintos**:

- Los tests son **por familia de SO** y validan lógica específica de cada una (en Windows, el lanzamiento con lista explícita de handles, el borrado diferido, `PATH` en HKCU y WASAPI; en macOS, CoreAudio y la cuarentena de Gatekeeper; en Linux y macOS, `setsid`, señales e identidad de proceso por `/proc` y `proc_pidinfo`; en Linux, ALSA). Cada SO tiene un dueño: Linux lo cubre `test-shared-process`, macOS lo cubre `test-macos` y Windows lo cubre el corte local.
- Los builds son **por target de distribución**, y Linux publica dos arquitecturas.

Son ejes ortogonales (SO × target). El runner de `test-shared-process` es x86_64 porque es el executor Docker más barato y rápido; la suite es independiente de la arquitectura y mockea el motor, así que basta la más barata.

Ningún job de CI ejecuta las pruebas de Windows: son del mantenedor, que desarrolla y publica desde Windows y no empuja un cambio sin haberlo validado allí por completo, con el corte local y la validación de extremo a extremo como usuario final. La CI prueba Linux y macOS porque son los SO que no puede ejercitar en persona. `cargo xtask cut` no exige un SO e imprime al terminar en cuál ejecutó las pruebas; un corte desde otro SO es legítimo, pero no cubre Windows, y esa línea lo hace visible.

### Modos de ejecución de la suite

La misma suite corre en dos modos, y cada uno destapa fallos distintos:

- El job `test-macos` usa `cargo nextest run --workspace --locked --no-fail-fast` sin features: **un proceso por prueba**, así que ninguna prueba comparte estado de proceso con otra, y una corrida roja reporta todos los fallos en vez de abortar en el primero. Corre sin `full` para no arrastrar la compilación C++, y sin él compila el código exclusivo de macOS que ningún otro job compila.
- `test-shared-process` usa `cargo llvm-cov --workspace`, con el arnés de `cargo test`: **todas las pruebas de un binario son hilos del mismo proceso**. Es la única ejecución del CI que cubre ese modo. Destapa lo que el aislamiento por proceso oculta, como un descriptor que un hijo lanzado por otra prueba hereda hasta su `exec`. Por eso `test-shared-process` no se pasa a nextest.
- `test-shared-process` falla si el porcentaje de líneas cubiertas baja del 75 % (`--fail-under-lines 75`). El umbral es la última línea base medida, 76,47 %, truncada a entero, menos un punto: ese margen absorbe la variación entre corridas sin dejar pasar una caída real. Se sube a mano cuando la cobertura crece de forma sostenida, y nunca se baja para hacer pasar un cambio sin pruebas.
- `test-shared-process` descarta con un aviso los perfiles de cobertura que no se pueden leer (`--failure-mode all`). Un proceso instrumentado escribe su perfil al salir, y `daemon stop` mata al daemon que deja de responder sin haber terminado de salir: si coinciden, el perfil queda truncado. Se pierde solo la cobertura de ese proceso, y el umbral del 75 % sigue vigilando el total.

La puerta local de `cargo xtask cut` asegura los bundles fijados antes de ejecutar las pruebas. La fase ordinaria usa `cargo nextest run --workspace --features full --locked`, con un proceso por prueba y el FFmpeg fijado al principio del `PATH`; no hereda las variables del motor ni de ONNX Runtime. La fase de recursos ejecuta solo las pruebas ignoradas, salvo las mediciones de doblaje en vivo. Usa `cargo test` con `--test-threads 1` porque las pruebas comparten el motor de síntesis. El corte comprueba que `cargo-nextest` coincide con el pin de `packaging/pins.json`. La puerta de calidad compila la interfaz y ejecuta Vitest (`cargo xtask ui --test`). En Windows, la puerta de recursos termina con el recorrido de Playwright en Chrome y Edge instalados en el sistema, sobre el binario con `full` y los mismos bundles.

Los golden comprueban la respuesta del ejecutable real y, para los rechazos tempranos, que no se alcanzaron las fronteras instrumentadas de consulta de voz y selección de síntesis. Solo los casos que comprueban ese orden o diagnostican el arranque y el estado activan la traza; `xtask` verifica sus etiquetas y rechaza activaciones adicionales o duplicadas. El tiempo interior de la CLI y el de extremo a extremo son diagnósticos, no criterios de aprobación de estos contratos. Los plazos de disponibilidad, terminación y recolección siguen protegiendo el ciclo de vida.

La tabla siguiente asigna cada combinación de ejecución a un único entorno. Es la referencia de qué corre dónde; los jobs pertenecen al workflow `build-all` y los comandos locales viven en `crates/xtask/src`.

| Combinación | Entorno | Comando / job |
|---|---|---|
| Suite completa Windows `--features full`, pruebas ordinarias | Local, `cargo xtask cut` | `cargo nextest run --workspace --features full --locked` |
| Suite completa Windows `--features full`, pruebas `#[ignore]` | Local, `cargo xtask cut` | `cargo test --workspace --features full --locked -- --ignored --skip live_session_gate_ --test-threads 1` |
| [Mediciones del doblaje en vivo](#mediciones-del-doblaje-en-vivo) | Local, a mano | `cargo test --release --locked -p avi-daemon --features native-stt,native-translation --test live_session_gate -- --ignored --nocapture` |
| Workspace Linux sin features, proceso compartido y cobertura | CI, `build-all` | `test-shared-process` (`cargo llvm-cov --workspace --lcov`) |
| Workspace macOS sin features, un proceso por prueba | CI, `build-all` | `test-macos` (`cargo nextest run --workspace --locked --no-fail-fast`) |
| Limpieza de ruido con NEON en Linux ARM64 | CI, `build-all` | `build-linux-arm64` (`cargo test --locked -p denoise --lib`); en macOS la cubre `test-macos` |
| Instaladores Linux | CI, `build-all` | `test-bootstrap-linux` (bats) |
| Instaladores Windows | CI, `build-all` | `test-bootstrap-windows` (Pester) |
| Instaladores macOS | CI, `build-all` | `test-bootstrap-macos` (bats) |
| Portabilidad de bundles Linux x64 | CI, `build-all` | `verify-portability-x64-alma8`, `verify-portability-x64-debian` |
| Portabilidad de bundles Linux arm64 | CI, `build-all` | `verify-portability-arm64-alma8`, `verify-portability-arm64-debian` |
| `fmt` | Local, `cargo xtask cut` | `cargo fmt --all --check` |
| Node fijado (compilación de la interfaz) | Local, `cargo xtask cut` y cada build con `full` | `cargo xtask ui` (exige la versión mayor de Node de `packaging/pins.json`) |
| Vitest (pruebas web puras) | Local, puerta de calidad del corte | `cargo xtask ui --test` |
| Playwright (E2E web, Chrome y Edge) | Local en Windows, paso final de la puerta de recursos | `npm run test:e2e` en `web/` (fuera de Windows se omite siempre con aviso) |
| `clippy` sin features y con `full` | Local, `cargo xtask cut` | `cargo clippy --all-targets --locked -- -D warnings`; `cargo clippy --all-targets --features full --locked -- -D warnings` |
| Los 13 assets del Release, antes y después de publicar | CI, `build-all` | `publish-release` (`xtask release-assets --dir artifacts` antes de `gh release create`; `--check` sobre `gh release view` después) |
| Licencias y `SOURCE-OFFER.md` | Local, `cargo xtask cut` antes de escribir | `check_licenses_gate`; `check_source_offer` |
| `language`, `comments`, `headers`, `pins`, `features` | Local, hook `pre-commit`; CI repite `pins` y `features` en las suites y los builds, y `comments` y `headers` en `validate-policy` | hook; `validate_pins`, `validate_features`, `validate-policy` |
| `CHANGELOG` de la versión | Local, `cut`, y CI | `validate_changelog_text`; `cargo xtask changelog --check` |
| Builds, empaquetado y publicación | CI, `build-all` | `build-*`, `publish-release`, `publish-metadata` |

La puerta local no se reduce a `--ignored`: las 9 pruebas de binarios exclusivos de Windows y los bloques `cfg(windows)` y `cfg(feature)` no están ignorados y CI no los compila. Reducir la puerta a las ignoradas los dejaría sin entorno.

Si `publish-release` falla en cualquiera de las dos verificaciones de assets, el job falla y `publish-metadata`, que depende de él, no se ejecuta: el Cask no se actualiza hacia un Release defectuoso.

### Mediciones del doblaje en vivo

Las pruebas `live_session_gate_*` de `crates/avi-daemon/tests/live_session_gate.rs` miden atraso, ocupación e integridad de las palabras con los motores reales. No forman parte de ninguna puerta: solo valen con compilación optimizada y sin otra carga en el equipo, la del corpus completo dura más de una hora, y la de voz real y las de limpieza (`live_session_gate_cleaning_*`) usan grabaciones que no se versionan. Estas últimas las buscan en `AVI_GATE_DIR`: `ruido.wav` y, por idioma y con su texto en `.txt`, `lectura-<idioma>.wav` y `voces-<idioma>.wav`; ahí guardan también el habla que sintetizan, para no repetirla. Solo la del atraso (`live_session_gate_cleaning_lag`) exige el equipo sin otra carga, salvo un navegador grabando: mide sin limpiar al principio y al final, y si alguna de esas dos sesiones incumple un límite no da veredicto, porque el equipo no estaba en condiciones. Además desplaza el audio 10,7 ms, donde limpiar no cambia ningún corte entre frases: así mide solo el gasto de limpiar, y si algún corte cambia tampoco da veredicto. Se ejecutan a mano cuando cambia la captura, la limpieza de ruido, la segmentación, la traducción con contexto, la síntesis o el control de ritmo de la sesión, y su resultado se registra en el [diseño de la interfaz](specs/GRAPHICAL_USER_INTERFACE_DESIGN.md#estabilidad-de-la-reproducción-y-puerta-vigente).

### Divergencia aceptada: pruebas `unix` con `full`

La prueba Unix de señales inicia el ejecutable real sin features nativas con snapshots ficticios y exige un registro de readiness válido antes de enviar SIGTERM y SIGHUP. La variante con motores y modelos reales permanece ignorada y requiere recursos provisionados; Windows no compila las ramas `cfg(unix)`.

Las pruebas bajo `cfg(unix)` que además requieren `--features full` no las compila ningún entorno: el corte local corre en Windows, `test-shared-process` y `test-macos` corren sin features, y `full` solo se compila en los builds, que no ejecutan pruebas. Es una divergencia aceptada: compilar `full` en Linux y macOS para probarlas añadiría la compilación C++ de cada SO a la ruta de cada release.

### Hueco de cobertura de ARM64

Es una divergencia aceptada: la publicación del artefacto arm64 queda condicionada por tests en x86_64, y en ARM solo corren las pruebas unitarias de la limpieza de ruido, que tiene cuentas propias para ese procesador, las dos `verify-portability-arm64-*` y el smoke test de [Verificación post-build](BUILD.md#verificación-post-build): arrancar el binario (lo que exige resolver sus librerías dinámicas), `voice list`, el `--self-test` de los kernels del motor y el humo de `self install`. Ni la traducción (CTranslate2) ni la transcripción (ONNX Runtime) se ejecutan en ARM dentro del pipeline.

### Cumplimiento de licencias

El cumplimiento de licencias se vigila con comprobaciones, no con copias manuales. `cargo xtask cut` ejecuta `cargo xtask licenses --check` (el inventario y los avisos de `THIRD-PARTY-LICENSES.md` coinciden con las dependencias que se distribuyen) y calcula en memoria la oferta de fuentes antes de escribir nada; ambas cosas necesitan el motor y los recursos, y por eso viven en la puerta local, no en el tag.

`validate-policy` es el job de política del tag y ejecuta exactamente tres comprobaciones, en este orden: `cargo xtask comments --check` (entre otros controles, rechaza el carácter de reemplazo U+FFFD en las fuentes propias y en los Markdown, `docs/` y la raíz incluidos), `cargo xtask headers --check` (todo archivo propio lleva la cabecera MPL-2.0) y `cargo xtask changelog --check` (`CHANGELOG.md` tiene la sección de la versión del tag). No aprovisiona el motor ni descarga recursos, porque ninguna de las tres los necesita, y comprueba que el commit etiquetado sigue cumpliendo lo que el corte validó localmente. Las mismas reglas corren en `cargo test` y en el hook `pre-commit`, de modo que el tag solo valida lo que únicamente la CI puede validar.

`publish-release` corre en la imagen con Rust (`cimg/rust`, con el mismo digest que `validate-policy` y `publish-metadata`) porque ejecuta `cargo xtask`: `ffmpeg --sources` descarga las fuentes de FFmpeg y verifica su hash fijado en `packaging/pins.json`, y `source-offer --notes` genera el pie de las notas de release desde la misma fuente que `SOURCE-OFFER.md`. Las fuentes y la configuración de build de FFmpeg que persiste cada job de build se publican como assets del Release.

## 2. Cachés

Las familias de caché, sus contenidos y sus claves exactas están comentadas en la cabecera y en el bloque «Cachés compartidas» de [`.circleci/config.yml`](../.circleci/config.yml). Aquí se explica el razonamiento.

### Qué se restaura y qué se recompila

Intervienen dos mecanismos independientes. Distinguirlos explica por qué un cambio de código siempre llega al binario publicado y, aun así, el pipeline puede ser rápido.

1. **Qué restaura CircleCI.** Ninguna clave depende del código fuente del workspace: dependen de la raíz del job, de las dependencias de `Cargo.lock`, de la versión de Rust, del SO, de la variante de compilación y de los pines de herramientas. Editar `src/` o `crates/*` no cambia ninguna clave, así que se restaura el mismo `target/` y la misma caché de `sccache`.
2. **Qué recompila cargo dentro de lo restaurado.** Cargo decide unidad por unidad con su *fingerprint*:
   - Las dependencias de crates.io se identifican por versión y checksum; si no cambiaron quedan `Fresh`. Eso incluye la cadena nativa C++ (CTranslate2, oneDNN, SentencePiece, aws-lc), la parte más cara.
   - Los crates del workspace se identifican por la fecha de modificación (`mtime`). El checkout de CI les da la fecha actual, posterior a la de `target/`, así que quedan `Dirty` y se recompilan en cada corrida, se hayan editado o no.
   - `sccache` atiende esas recompilaciones por hash de contenido: si el archivo y los flags no cambiaron, devuelve el objeto guardado casi al instante. Los crates `bin` (el binario final, `xtask` y los build scripts) no son cacheables por `sccache` y siempre pasan por `rustc`.

Un cambio en el código fuente no invalida ninguna caché y siempre se compila; su costo es solo el de recompilar los crates afectados. Lo que alarga el pipeline es un cambio de clave de la caché de `target/` (dependencias reales o parche vendorizado), porque entonces `target/` parte vacío y las dependencias externas se recompilan con la ayuda de `sccache`.

El `variant` de la clave (`test`, la de `test-macos`; `shared`, `full`, `xtask`) separa conjuntos de features distintos y el `os` separa los targets: sin ellos, jobs distintos compartirían una entrada incompatible. La variante `xtask` es la de los jobs pequeños que solo ejecutan `cargo xtask` (`validate-policy`, que la guarda, y `publish-release` y `publish-metadata`, que la restauran): con ella `xtask` solo recompila los crates propios, y esos jobs no restauran `sccache`. La variante `shared` añade el pin de `cargo-llvm-cov` a su clave; la caché `toolchain` acepta un `extra` vacío por defecto y `test-shared-process` lo usa para incluir ese pin. `validate-policy` además restaura, descarga y guarda registry.

Los jobs bootstrap también cachean: `install_bats` guarda `~/.local` con la clave `bats-v2-…` en Linux y macOS, `test-bootstrap-windows` guarda PowerShell 7 con `pwsh-v2-…` y el módulo Pester con `pester-v1-…`. Las claves de `toolchain`, `pwsh` y `bats` llevan además el checksum de `.ci-tools-sha256`, así que cambiar un hash invalida la caché en vez de saltárselo. En los cuatro builds, los tres `save_cache` de ort, ffmpeg y engine van al final del job con `when: on_success`: un fallo de compilación no guarda un bundle incompleto y el reintento reutiliza el bundle si la corrida anterior tuvo éxito.

### Raíz del job en la clave

CircleCI restaura cada caché en la ruta absoluta desde la que se guardó, así que una clave solo es correcta si determina esa ruta. Los ejecutores no comparten raíz. En Linux x86_64, `test-shared-process` y los jobs pequeños usan `cimg/rust` como usuario `circleci` (`/home/circleci/project`), y `build-linux-x64` usa manylinux como root (`/root/project`). Con una clave común, el acierto de uno se extraería donde el otro no lo busca, y el job volvería a descargar o compilar aunque la caché acertara. Ocurrió en v0.41.1: `build-linux-x64` restauraba el FFmpeg y el registry que había guardado un job `cimg/rust`, se extraían en `/home/circleci` y el job descargaba FFmpeg de nuevo.

La regla es uniforme y no depende de qué familias coinciden hoy entre ejecutores. Cada job con cachés ejecuta el command `cache_root` tras `checkout`, que escribe `.cache-root` con `HOME` y el directorio de trabajo. Toda clave de caché lleva su checksum justo tras el prefijo `familia-vN-`, también los prefijos de restauración por los que restauran `sccache` y el registry. Solo comparten entrada los jobs con las mismas rutas, y una familia nueva queda cubierta sin pensar en ello. La vigila `test_every_cache_key_is_scoped_to_job_root`, que recorre todas las claves del config y exige `cache_root` antes de la primera caché de cada job, incluidas las que se restauran a través de un command.

### Clave normalizada de `Cargo.lock`

Las claves de `cargo-v2` y de la caché de `target/` no usan `Cargo.lock` directamente, sino `Cargo.lock.cachekey`, que genera el command `cargo_lock_cachekey` como primer paso de la restauración. Reemplaza la versión del propio crate por `0.0.0` con `perl` (disponible en los tres executors con `shell: bash`). Cada release cambia esa versión; sin la normalización, la clave cambiaría en cada corte aunque las dependencias fueran las mismas, y la caché de `target/`, que no tiene fallback, partiría siempre en frío.

El paso falla si la sustitución no ocurre exactamente una vez, para que un `Cargo.lock` con otro formato no degrade la caché en silencio. Se usa un transform de texto y no `xtask` para no compilar `xtask` y su árbol de dependencias antes de restaurar la caché.

Esto sostiene una invariante de orden en todos los jobs que usan cargo: ningún paso compila antes de restaurar las cachés. Una restauración extraída sobre un `target/` ya poblado deja el estado de dos ejecuciones, y el enlazado puede reutilizar objetos que esperan símbolos que el código actual ya no define. Las puertas `validate_pins` y `validate_features` son la primera compilación del workspace y ocurren tras restaurar el registry y las cachés. La vigila `test_cargo_jobs_compile_only_after_cache_restore`.

### Parches vendorizados en la clave de `target/`

El `Cargo.toml` raíz reemplaza varios crates por copias parcheadas locales bajo `vendor/` (`[patch.crates-io]`). Al ser paquetes locales, cargo los identifica por `mtime`, y el `mtime` nuevo del checkout los marcaría `Dirty` en cada corrida. Para `cmake` eso arrastraría la recompilación de toda la cadena nativa que depende de él, y para `ct2rs` y `onednn-src` la de CTranslate2 y oneDNN, aunque su contenido no hubiera cambiado.

Para evitarlo, la restauración:

1. Toma como parches los directorios que cumplen el glob `vendor/*/Cargo.toml`, en orden `LC_ALL=C` y sin analizar TOML, de modo que un parche nuevo entra en la clave sin tocar el pipeline.
2. Escribe en `.vendor-patches.tree` el tree hash git de cada uno (`git rev-parse HEAD:<directorio>`) y lo incorpora a la clave de `target/`.
3. Como esa clave no tiene fallback, un acierto garantiza que `target/` se compiló con el mismo contenido de los parches, y es seguro fijarles un `mtime` antiguo para que cargo los vea `Fresh`. Si un parche cambia, cambia la clave y `target/` parte vacío.

El paso aborta si `vendor/` no contiene ningún crate o si alguna línea no tiene 40 caracteres hexadecimales, para no cachear nunca bajo una clave degenerada. Las pruebas de `xtask` exigen que el conjunto coincida con los paquetes de ruta ajenos al workspace que resuelve `cargo metadata --all-features` (detectan parches sin usar, parches fuera de `vendor/` y crates vendorizados sin `[patch]`) y que ninguna regla de ignorado alcance sus ficheros, que se compilan enteros desde ahí.

Se usa git y no `find | sort` porque en el executor de Windows `sort` resuelve al `sort.exe` de System32, y el tree hash es además inmune a la conversión de fin de línea del checkout.

### Guardado inmutable frente a rolling

- **La caché de `target/` es inmutable.** `save_cache` solo escribe si la clave no existe, así que la entrada refleja la primera corrida que la creó. Todos los jobs la guardan solo si tuvieron éxito, para no persistir un `target/` vacío o a medio compilar bajo una clave que ya no se puede reescribir.
- **`sccache` se guarda en un cubo semanal.** La clave de guardado lleva la semana ISO UTC (`.sccache-week`, que se escribe antes de restaurar porque la clave se forma en tiempo de config) y la restauración es por prefijo, así que toma la entrada más reciente. Cada variante sube su caché como mucho una vez por semana, en lugar de en cada corrida, y aun así se renueva frente a la retención. El coste es que los objetos que compilen las demás corridas de la semana no se guardan: la siguiente vuelve a compilarlos mientras `target/` no los cubra. El guardado ocurre solo si el job tiene éxito: la primera corrida que guarda ocupa la clave toda la semana, y un job que falla antes de compilar la ocuparía con lo restaurado sin cambios y bloquearía el guardado de la corrida corregida. Cada cambio de `Cargo.lock` agrega objetos que ya nadie usa, así que el tamaño se acota con el parámetro de pipeline `sccache_cache_size`, dimensionado por encima del working set del job más grande. Al superarlo, `sccache` desaloja por LRU: un acierto actualiza el `mtime` de la entrada, también en una caché recién restaurada desde el tar de CircleCI, así que se desalojan los objetos sin uso y no los vigentes.

### Descargas verificadas

Toda herramienta que la CI descarga se verifica antes de usarse contra `packaging/pins.json`, en el mismo paso que la descarga:

- **Hash por URL exacta.** `ci_tool_sha256` indexa el SHA-256 por la URL de descarga, el único nombre que identifica el asset sin ambigüedad (`ninja-win.zip` y `rustup-init` no llevan versión en el nombre). Cubre `sccache` (Linux x64 y arm64 musl, macOS arm64 y Windows), Ninja, PowerShell 7, `cargo-nextest` y `rustup-init`. Cada paso lee su hash con `sed` (bash) o `ConvertFrom-Json` (PowerShell) y lo comprueba con `sha256sum -c`, `shasum -a 256 -c` o `Get-FileHash` antes de extraer o ejecutar. `cargo xtask pins --check` deriva de las versiones el conjunto exacto de URL y falla ante un hash ausente, sobrante o mal formado.
- **De dónde sale cada hash.** De descargar el asset oficial y contrastarlo con la suma que publica su proyecto (el `.sha256` de `sccache` y de `rustup`, el `hashes.sha256` de PowerShell). Ninja y `cargo-nextest` no publican suma: su hash declara la confianza en el primer uso.
- **`rustup`.** Se instala ejecutando el `rustup-init` verificado de la ruta versionada de `static.rust-lang.org` (parámetro `rustup_pin`), nunca el instalador flotante.
- **`sccache` sin caché.** Se instala siempre en la versión fijada, sin aceptar uno preinstalado de otra versión ni restaurarlo de la caché del toolchain: en Unix en `/usr/local/bin` (y el paso aborta si otro `sccache` lo tapa en el `PATH`) y en Windows en `$env:TEMP\sccache`.
- **`bats` por commit.** Un tag se puede mover: tras clonar `v<bats>`, el paso aborta si `git rev-parse HEAD` difiere de `bats_commit`.
- **`gh` por huella.** La llave del repositorio apt se descarga a un fichero y solo se instala si contiene la huella `gh_keyring_fingerprint`; se instala únicamente esa llave.
- **`.ci-tools-sha256`.** `cache_root` escribe en ese fichero los hashes, el commit y la huella, y las claves de caché que guardan una herramienta (`toolchain`, `pwsh`, `bats`) incluyen su checksum.
- **Aceptado sin hash propio.** Pester (las versiones de PSGallery son inmutables; la importación con `-RequiredVersion` falla en el paso de ejecución si no es la fijada) y `brew` (Homebrew verifica los hashes de sus bottles).

La primera ejecución del pipeline en el próximo tag es la que confirma estas descargas verificadas en CI.

### Cobertura de `sccache`

`sccache` envuelve tres tipos de compilación: `rustc` (`RUSTC_WRAPPER=sccache`); los nativos que compila el crate `cc` (`aws-lc-sys`, `ring`, `blake3`…), que detecta `RUSTC_WRAPPER` y lo usa como wrapper; y, en los builds de release, los proyectos CMake (`ct2rs`/CTranslate2, `onednn-src`, `sentencepiece-sys`) mediante `CMAKE_C_COMPILER_LAUNCHER` y `CMAKE_CXX_COMPILER_LAUNCHER`. CMake ≥ 3.17 lee esas variables del entorno al configurar, así que no se toca ningún `build.rs`. En Linux y macOS se exportan a `$BASH_ENV`. En Windows hacen falta tres piezas más, todas en el paso de compilación de `build-windows-x64`:

- **Ninja como generador** (`CMAKE_GENERATOR=Ninja`): el generador Visual Studio, el que el crate `cmake` elige por defecto con MSVC, ignora los launchers. Ninja se descarga en cada corrida con la versión fijada por el parámetro `ninja_pin`, fuera de toda caché, y se verifica su hash (ver «Descargas verificadas») y su versión.
- **Entorno de MSVC**: Ninja no carga `INCLUDE`/`LIB` por sí mismo (el generador Visual Studio sí), así que el paso localiza Visual Studio con `vswhere`, importa `vcvars64.bat` y solo después antepone `sccache`, Ninja y `.cargo\bin` al `PATH`.
- **`CC`/`CXX` con la ruta absoluta de `cl.exe`**: el crate `cc` solo usa `RUSTC_WRAPPER` como wrapper en MSVC cuando el compilador es la ruta de un ejecutable existente.

Por eso en Windows el C de `cc` solo se cachea en `build-windows-x64`. Los demás jobs de Windows no importan `vcvars64` ni fijan `CC`/`CXX`: los build scripts de `cc` (`aws-lc-sys`, `blake3`) vigilan esas variables y las de MSVC, y sus pasos de `xtask` compilan sin ellas, así que importarlas solo en un paso recompilaría toda la cadena de `cc` dos veces por corrida. Con un único entorno en el job, `cc` y `rustc` localizan la toolchain por sí mismos; solo se pierde `sccache` para ese C cuando `target/` parte vacío.

`CARGO_INCREMENTAL=0` está en el `environment:` de cada job que usa cargo, porque `sccache` no cachea compilaciones incrementales y el estado incremental no debe viajar en la caché de `target/`; lo vigila `test_cargo_jobs_disable_incremental_at_job_level`.
El parche `vendor/cmake-*` fija `CMAKE_<LANG>_FLAGS_RELEASE` con los flags que calcula el crate `cc` (runtime estático `/MT`) más `/O2 /Ob2 /DNDEBUG`, tanto sin generador explícito como con Ninja. La rama de Ninja es necesaria porque los proyectos con la política CMP0091 en OLD (oneDNN) heredarían `/MD` del valor por defecto de CMake mientras Rust enlaza con `/MT`, y el enlace fallaría con `LNK2038`. Así, los objetos C++ de Windows se compilan con los mismos flags de optimización y runtime que con Visual Studio.

El mismo parche fija `CMAKE_INSTALL_LIBDIR=lib` salvo que el llamador lo defina: en distribuciones tipo RHEL de 64 bits (la imagen `manylinux_2_28`), `GNUInstallDirs` instala las librerías en `lib64`, y los build scripts que solo buscan en `<out>/lib` (`onednn-src`) no las encontrarían.

## 3. Invalidación

### Escenarios de invalidación

De menor a mayor costo en los `build-*`:

| Escenario | Cachés que se invalidan | Efecto |
|-----------|-------------------------|--------|
| Cambio en el código fuente del workspace, bump de versión de una release, documentación o `CHANGELOG.md` | Ninguna | Todas aciertan. Cargo recompila los crates del workspace (siempre `Dirty` por `mtime`): `sccache` devuelve los que no cambiaron y compila de verdad los editados y el binario final. Es el caso más barato. |
| Cambio de `[profile.*]` en `Cargo.toml` | Ninguna (ninguna clave incluye `Cargo.toml`) | Todas aciertan, pero cargo recompila las unidades cuyo perfil cambió, con ayuda de `sccache`, en cada corrida hasta el próximo cambio de clave de `target/`. |
| Cambio de `packaging/pins.json` (por ejemplo, el pin de FFmpeg) | `ffmpeg` | Una descarga nueva de FFmpeg en cada job de prueba y de build, que cachea su propio triple. Un cambio de otro pin del JSON también renueva esta caché. |
| Cambio de `ort_pin` (con el SHA-256 de su paquete NuGet) | `ort-bundle` | Una descarga nueva de ONNX Runtime en cada build, que cachea su propio triple. |
| Cambio del pin del motor TTS (`voice_engine`) | `engine` | Una descarga nueva del motor en cada build, que cachea su propio triple; el resto acierta. |
| Cambio real de dependencias Rust en `Cargo.lock` sin tocar nativos | `target/` (sin fallback) y `cargo-v2` (cae a su fallback por prefijo) | `target/` parte vacío, pero `sccache` sirve por contenido Rust y C/C++: costo moderado en Unix y notablemente mayor en Windows, el executor más lento. |
| Edición, alta o baja de un parche vendorizado, o cambio de versión de un crate nativo (`ct2rs`, `onednn-src`, `sentencepiece-sys`, `aws-lc-sys`…) | `target/`; `sccache` falla solo para las unidades cuyo fuente o flags cambiaron (si el parche de cmake cambia los flags, afecta a toda la cadena CMake) | Recompilación de la cadena nativa afectada. Si alcanza a oneDNN o CTranslate2, el costo se acerca al frío total. |
| Cambio de `rust_pin` | `toolchain`, `cargo-v2`, `target/` y `sccache` (todas llevan la versión en la clave) | Frío total: se reinstala Rust y se recompila todo, Rust y C/C++, sin ayuda de `sccache`. Es el caso más caro. |
| Cambio del ejecutor de un job que altera su `HOME` o su directorio de trabajo (imagen, usuario o `working_directory`) | Todas las familias de ese job (todas llevan `.cache-root` en la clave) | Frío para ese job, como un cambio de `rust_pin` limitado a él; los demás jobs aciertan. |

### Causas ajenas al repositorio

Invalidan sin que cambie ningún archivo:

- **Cambio de semana.** La clave de guardado de `sccache` lleva la semana ISO: la primera corrida de cada semana sube una entrada nueva por variante, restaurada por prefijo desde la de la semana anterior.
- **Cambio de `{{ arch }}` del executor.** Las claves de cargo, `toolchain` y `sccache` llevan `{{ arch }}`, y en los executors Linux x86-64 ese valor incluye la familia y el modelo de CPU. Si CircleCI asigna un hardware distinto, todas esas familias fallan en ese job y la corrida es fría; `ffmpeg`, `ort-bundle`, `engine` y `pwsh` se identifican por triple o por pin y no dependen de la CPU.
- **Expiración por retención.** CircleCI borra las cachés según la política de retención de la organización. Tras un período sin corridas más largo que la retención, la siguiente es fría. `sccache` se renueva con la primera corrida de cada semana; las familias inmutables (`target/`, `toolchain`, `ffmpeg`, `ort-bundle`, `engine`, `pwsh`) solo existen mientras no expiren, y al expirar la siguiente corrida las vuelve a crear.
- **Actualización de la imagen del executor.** Una versión nueva del compilador (Xcode/clang, gcc) cambia la identidad del compilador que `sccache` hashea: la clave restaura, pero la primera corrida no obtiene aciertos C/C++ y vuelve a sembrar la caché. La imagen de Windows no cambia sola: los tres jobs de Windows la toman de `windows_image_pin` (espejo de la clave `windows_image` de `packaging/pins.json`, vigilado por `cargo xtask pins --check`), así que subir MSVC y su redist es un cambio deliberado de ese pin, con el mismo efecto sobre `sccache` en la primera corrida. Ninja no se cachea: se descarga en cada corrida con la versión de `ninja_pin`.

## 4. Determinismo de releases

Restaurar un `target/` de una release anterior nunca produce un binario con la versión vieja, y no hace falta ningún paso de limpieza:

- **El crate raíz siempre se recompila.** El checkout deja `src/main.rs` y `Cargo.toml` con un `mtime` posterior al de cualquier artefacto restaurado, y el bump de versión cambia además la `-C metadata` con la que cargo nombra la unidad de compilación.
- **`sccache` no puede servir un binario viejo.** No cachea crates `--crate-type bin`: el binario final, los build scripts y `xtask` siempre pasan por `rustc`.
- **El humo de `xtask package` lo comprueba.** Cada build compila el binario dentro de `xtask package`, que falla si la versión del `Cargo.toml` no es la de `CIRCLE_TAG` o si la que informa el binario no es la del `Cargo.toml`.
