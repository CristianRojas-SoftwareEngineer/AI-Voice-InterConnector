# Publicación de una versión (RELEASING.md)

`ai-voice-interconnector` publica sus releases de forma **automática**. Al pushear un
tag `v*`, CircleCI ejecuta el pipeline `build-all`:

1. Corre las puertas: tests, cobertura, instaladores y la política del commit
   etiquetado (comentarios, cabeceras de licencia y CHANGELOG). El inventario de
   licencias y la oferta de fuentes los valida el corte local, antes del tag.
2. Compila los 4 artefactos nativos.
3. Publica el GitHub Release directamente sobre el tag, sin borrador, con los
   artefactos y `SHA256SUMS.txt`.
4. Actualiza el Cask de Homebrew.

La distribución es solo de archivos comprimidos con el binario Rust (ver
[docs/DISTRIBUTION.md](DISTRIBUTION.md)). Los binarios no están firmados, así que
la integridad se verifica cotejando los checksums SHA-256.

## Tabla de contenidos

- [Prerrequisitos](#prerrequisitos)
  - [Configuración única](#configuración-única)
  - [Antes de cada corte](#antes-de-cada-corte)
  - [Aprovisionamiento de los recursos antes de cortar](#aprovisionamiento-de-los-recursos-antes-de-cortar)
- [Política de versionado](#política-de-versionado)
- [1. Corte y publicación](#1-corte-y-publicación)
  - [Corte local: `cargo xtask cut X.Y.Z`](#corte-local-cargo-xtask-cut-xyz)
  - [Publicación: `cargo xtask publish X.Y.Z`](#publicación-cargo-xtask-publish-xyz)
- [2. Automático: lo que hace el CI](#2-automático-lo-que-hace-el-ci)
- [3. Verificación post-publicación](#3-verificación-post-publicación)
- [4. Verificación del usuario final](#4-verificación-del-usuario-final)

## Prerrequisitos

### Configuración única

- **Context `github-release`** en CircleCI (Organization Settings → Contexts).
  Contiene la variable `GH_TOKEN`, un PAT fine-grained con permiso
  `contents: write` sobre el repo. Lo usan solo `publish-release` y
  `publish-metadata`.
- **Context `homebrew-tap`** en CircleCI. Contiene la variable
  `HOMEBREW_TAP_PAT`, un PAT fine-grained con permiso `Contents:RW` solo sobre el
  repositorio tap público `homebrew-ai-voice-interconnector`. Lo usa solo
  `publish-metadata`, que en cada release crea o reescribe
  `Casks/ai-voice-interconnector.rb` en el tap. El diseño del canal está en
  [docs/DISTRIBUTION.md](DISTRIBUTION.md).

### Antes de cada corte

- **Sección `## [No publicado]` curada en `CHANGELOG.md`.** Se escribe a mano
  mientras avanza el desarrollo (Keep a Changelog) y no conserva marcadores
  `TODO: curar`. El corte no genera contenido: **promueve** esa sección a la
  versión que se publica.
- **Árbol de trabajo limpio y al menos un commit desde el último tag.** Los
  cambios previos al bump —incluida la curación del CHANGELOG— deben estar
  commiteados antes de invocar `cargo xtask cut`; el comando aborta si no se cumple.
- **`THIRD-PARTY-LICENSES.md` en sincronía con las dependencias distribuidas.**
  Cada vez que cambian las dependencias que se distribuyen o
  `packaging/notices/`, hay que regenerar el inventario y los avisos con
  `cargo xtask licenses` y revisar el diff. La comprobación
  `cargo xtask licenses --check` compara las dos regiones completas:
  paquetes, versiones, licencias, familias, totales y textos de licencia. Si
  sube el pin de ONNX Runtime, hay que actualizar también la copia de sus avisos
  en `packaging/notices/onnxruntime-<versión>/`: `cargo xtask package` falla si
  difiere de la del paquete NuGet.
- **Revisiones de los modelos auditadas.** Los seis modelos fijados (el Base de
  Qwen3-TTS, los dos OPUS-MT tc-big, Parakeet, DPDFNet y Silero VAD) se descargan con
  `ai-voice-interconnector setup` y no se empaquetan. Para incorporar una
  revisión nueva de alguno:
  1. consultar el `sha` vigente en `https://huggingface.co/api/models/<repo>`;
  2. auditar el diff de esa revisión en HuggingFace;
  3. verificarla con `setup` y `doctor`;
  4. actualizar `tests/golden/model_pins.json` con la nueva `revision`,
     `approx_bytes` o lista de ficheros: el E2E de Windows lee los modelos de
     ese fixture y el test `model_pins_match_fixture` falla si difiere de
     `MODEL_REVISIONS`, cuyo campo `ModelPin.files` declara los ficheros de
     cada modelo.
- **Herramientas de la CI.** Subir la versión de `sccache`, `ninja`, `pwsh`,
  `nextest` o `rustup` exige fijar en `ci_tool_sha256` de `packaging/pins.json`
  el hash de cada URL de descarga nueva (la URL exacta es la clave) y retirar las
  anteriores: `cargo xtask pins --check` deriva el conjunto de URL de las
  versiones y falla ante un hash ausente, sobrante o mal formado. El hash se
  obtiene descargando el asset oficial y contrastándolo con la suma que publica
  su proyecto (`.sha256` de sccache y de rustup, `hashes.sha256` de PowerShell);
  Ninja y nextest no publican suma y se fija la del primer uso. Subir `bats`
  exige fijar también `bats_commit` (el commit al que apunta el tag, desreferenciado
  con `git ls-remote`).
- **Versión del motor TTS.** El motor es el binario publicado de
  `qwen-tts-engine`, fijado por versión y SHA-256 en `packaging/pins.json`. Para
  subirlo:
  1. editar `qwen_tts_engine` con la versión nueva, sin la `v` del tag, y
     `qwen_tts_engine_sha256` con el hash de cada archivo del `SHA256SUMS` de la
     release, por triple de AVI: el artefacto público de Windows es el de
     `x86_64-pc-windows-gnu`, que corresponde a la clave `x86_64-pc-windows-msvc`
     de AVI;
  2. actualizar `qwen_tts_engine_source_sha256` con el hash del
     `qwen-tts-engine-<versión>-src.tar.gz` de la release, que es el que
     `SOURCE-OFFER.md` ofrece al receptor;
  3. `cargo xtask pins --check` y `cargo xtask bootstrap`, que vuelve a
     aprovisionar `engine-bundle/` con el paquete verificado.
- **La publicación es irreversible.** El Release se publica directamente sobre
  el tag. La versión y el CHANGELOG deben estar correctos **antes** de crear el
  tag, porque corregirlos después exige borrar un Release público.

### Aprovisionamiento de los recursos antes de cortar

La puerta de pruebas con recursos asegura por sí misma FFmpeg y ONNX Runtime
de los pines; exige el motor TTS en `engine-bundle/` y los seis modelos completos. Cuatro
modelos bloquean el arranque del daemon (los dos OPUS-MT, Parakeet y el Base de Qwen); los
otros dos pines, `dpdfnet8` y Silero VAD, son `startup_optional`, aunque `dpdfnet8` sigue
siendo requerido por las superficies `--denoise` y `speech denoise`.

**Ensayo del bootstrap desde cero.** `clean --all` no arranca sin binario del
producto: su capa app delega en `self uninstall`. Usa la siguiente secuencia para
probar la desinstalación y, después, arrancar el bootstrap realmente en frío:

```bash
cargo xtask clean --repo --dry-run             # revisar artefactos del repositorio
cargo xtask clean --repo --yes                 # primera limpieza; no necesita binario de producto
cargo build --package ai-voice-interconnector  # semilla para self uninstall
cargo xtask clean --app --dry-run              # revisar el plan de desinstalación
cargo xtask clean --app --yes                  # exigir resultado `uninstalled`, no aceptar `not_installed` como prueba
cargo xtask clean --repo --dry-run             # retirar también la semilla compilada
cargo xtask clean --repo --yes                 # deja target/ y bundles fuera para el cold start
cargo xtask bootstrap --models --yes           # ORT, FFmpeg, motor y seis modelos
cargo xtask verify-resources --json            # debe dar exit 0 y `ok: true` sin otro paso
```

La primera capa `--repo` puede compilar `xtask` para ejecutar el limpiador; su
propio ejecutable se retira al terminar. La compilación semilla posterior crea
el binario que necesita `--app`; la segunda capa `--repo` elimina los artefactos
del producto antes del aprovisionamiento. Así `bootstrap` arranca sin el binario
del producto, bundles nativos ni binario del motor. `xtask` deberá
recompilarse para ejecutar cada orden Cargo que lo invoque. Cierra
`rust-analyzer` y procesos del producto o de `xtask` antes de cada borrado de
repo. Si `clean --repo --yes` cierra con «Limpieza programada», `target/` sigue
borrándose en segundo plano hasta que el comando salga. En Windows, no continúes mientras
exista `target/` o `target.removal-failed.log`; identifica el proceso que retiene
el DLL y comprueba que la retirada terminó. La sesión del editor puede mantener
`async_trait-*.dll` abierto a través de `rust-analyzer`: cierra el editor,
verifica que `target/` desapareció y vuelve a abrir la terminal antes de seguir. Si `--app` o el borrado diferido fallan,
detente el procedimiento y resuelve la causa. Ninguno de estos comandos toca
`CARGO_HOME`, rustup, MSYS2 ni `CARGO_HOME/bin`.

**Preparación normal del gate.** `cargo xtask bootstrap --models --yes` deja
listos ONNX Runtime y FFmpeg en sus versiones fijadas, el motor en
`engine-bundle/` y los modelos.
La gate vuelve a asegurar ONNX Runtime y FFmpeg con la misma función que
`bootstrap`, así que tras él no descarga nada. Si no se ensaya desde cero,
conserva los recursos ya verificados y ejecuta `bootstrap` solo cuando falte o
esté dañado alguno. `cargo xtask resource-gate` solo sirve para reproducir un
fallo de la gate tras un corte abortado, nunca como paso previo al corte: el
corte ya ejecuta la gate. Si `cargo xtask verify-resources --json` da
`ok: false` justo después de un `bootstrap` terminado con éxito, es un defecto
de `xtask` que se reporta; no se rodea con otros comandos.

La descarga acota el silencio por dos vías: el cliente corta la lectura tras
sesenta segundos sin bytes y el vigilante de `bootstrap` aborta `setup` tras diez
minutos sin recibir el latido de bytes de `TransferObserver`. El latido viene del
avance de archivo HTTP y de los eventos agregados de xet: las muestras repetidas
sin bytes nuevos no lo renuevan. El avance se compara por archivo y por grupo
xet, sin mezclar contadores. No depende del tamaño del árbol, que puede quedar
estable porque hf-hub preextiende los blobs. El plazo es sin progreso, no total:
una transferencia lenta puede durar más de diez minutos si sigue informando bytes.
Un fallo al leer el stderr del hijo interrumpe la supervisión e intenta terminar
y recoger el proceso; si no se puede confirmar la terminación o la recogida, el
error lo indica. Un fallo al mostrar un diagnóstico no detiene la lectura de los
latidos.

**Nunca esperes a un `setup` que «parece lento».** La selección completa son
3,7 GB y a 30-60 MB/s se completa en minutos. Si el progreso queda mudo durante
el límite, el proceso falla explícitamente en vez de seguir esperando.

**Cómo se mide el avance, si hay que mirarlo.** El tamaño del directorio de la
caché **no** sirve como señal: `hf-hub` preextiende algunos ficheros y el total
puede quedarse plano durante minutos con la transferencia viva. Las señales
fiables son los bytes escritos por el proceso
(`(Get-CimInstance Win32_Process -Filter 'ProcessId=<pid>').WriteTransferCount`
en Windows) y el tamaño y la fecha de cada `blobs/*.incomplete`. Una sola muestra
no concluye nada: compara el mismo valor en dos muestras separadas por varios
minutos.

**Después de cualquier interrupción, verifica independientemente los recursos.**
`doctor` es el diagnóstico integral de una instalación y no la gate de recursos
de un bootstrap local. Ejecuta la comprobación específica de recursos:

```bash
cargo xtask verify-resources --json
```

Exige exit code 0 y un único objeto JSON con `ok: true`, los seis modelos
íntegros, bundles FFmpeg/ONNX Runtime y motor verificados y sin artefactos incompletos.
En Windows, desde Git Bash, comprueba además que no queden cuerpos `.incomplete`:

```bash
find "$(cygpath -u "$LOCALAPPDATA")/ai-voice-interconnector/cache/models" -name '*.incomplete' | wc -l  # debe dar 0
```

Usa la raíz de modelos que informa la propia gate. Para validar la integración
real del usuario final, ejecuta después el recorrido de instalación publicada
y exige que `doctor` integral termine con exit code 0 desde una terminal nueva.

Si el estado es dudoso o quedan restos, repara mediante el producto:

```bash
cargo run -q -- setup --force-update --yes   # re-descarga todos los modelos sobre la copia existente
```

Un `setup` normal repara un snapshot al que le faltan ficheros del contrato —un
pin sin sus pesos no cuenta como provisionado—; `--force-update` vuelve a
descargar todos los modelos aunque estén presentes, con el daemon detenido, y
si la descarga falla por la red deja los que había.

`bootstrap --models` puede informar que falta `sccache` en el paso `doctor`; sin
`--system`, es una recomendación informativa. La condición de éxito es código 0
y que las verificaciones independientes confirmen todos los recursos.

## Política de versionado

El proyecto sigue [Versionado Semántico](https://semver.org/lang/es/). Mientras la
versión mayor sea 0, lo que el integrador necesita saber de cada versión es esto:

- **Sube el menor (`0.X.0`) con todo cambio incompatible.** Es incompatible
  retirar o renombrar una clave del `--json`, un flag, un comando o un `reason`;
  cambiar el significado de una clave; y cambiar el código de salida o el
  `reason` de una situación que ya existía. Cada uno se anuncia en la subsección
  «Cambios incompatibles» de la sección de esa versión del CHANGELOG.
- **Sube el parche (`0.X.Y`) con todo cambio compatible.** Son compatibles las
  correcciones y los añadidos: una clave nueva, un flag nuevo, un comando nuevo o
  un `reason` nuevo con su código. Un consumidor que ignora lo que no conoce no
  se entera.
- **`schema_version` y la versión del paquete son contratos distintos.** Cada
  esquema (`CLI_SCHEMA_VERSION` y `DAEMON_SCHEMA_VERSION`, en
  `crates/avi-core/src/json_emitter.rs`) solo sube cuando cambia la forma del
  JSON que describe, con el criterio de las reglas de compatibilidad de
  [`docs/CLI/CONTRACT.md`](CLI/CONTRACT.md). Un cambio incompatible que no toca la
  forma del JSON, como el código de salida de una situación existente, sube el
  menor del paquete y deja el esquema como está.
- **Cada cambio incompatible nombra su efecto en el integrador.** La entrada de
  «Cambios incompatibles» dice qué observaba antes, qué observa ahora y, cuando
  existe, qué debe cambiar el consumidor.

## 1. Corte y publicación

El repo es **trunk-based sobre `main`**. Cortar y publicar son dos operaciones con
riesgos distintos y frontera dura: `cut` es local y reversible con git; publicar
crea el tag que CircleCI convertirá en un Release público.

### Corte local: `cargo xtask cut X.Y.Z`

```bash
cargo xtask cut X.Y.Z   # valida, ejecuta las puertas y escribe los seis archivos
```

El comando deja el árbol con seis archivos modificados y nada más: revisa el
diff, en especial el CHANGELOG, antes de publicar.

`cut` **no** crea commits, tags ni pushes. Valida en memoria los seis archivos
antes de tocar el disco: la versión canónica `X.Y.Z`, mayor que el último tag
alcanzable; el árbol y el índice limpios, archivos no rastreados incluidos;
commits en `vLAST..HEAD`; la curación del CHANGELOG (`## [No publicado]` una sola
vez y ningún `<!-- TODO: curar -->`); y la coherencia de los portadores de versión (los
cinco que llevan la versión; el sexto archivo de `VERSION_HOLDERS`, el CHANGELOG, se valida
con su curación). Solo si todo es válido ejecuta las puertas, una vez cada una y en este
orden:

1. La disponibilidad de las descargas externas: una petición `HEAD` a cada una
   de las que consume el empaquetado o promete la oferta de fuentes (los
   binarios de FFmpeg de los cuatro targets y sus fuentes, el paquete de ONNX
   Runtime y el motor de los cuatro targets con su archivo de fuentes). Si un
   proveedor retiró un build, el corte falla aquí, con la lista de las que no
   responden, antes de escribir nada y no con el tag ya empujado. Después
   descarga el archivo de fuentes del motor y verifica su SHA-256 contra el
   fijado en `packaging/pins.json`, que es el que anuncia `SOURCE-OFFER.md`.
2. `cargo xtask licenses --check` (inventario y avisos de
   `THIRD-PARTY-LICENSES.md` en sincronía con las dependencias distribuidas).
3. `cargo fmt --all --check` y `cargo clippy --all-targets -- -D warnings`, sin
   features y con `--features full`.
4. La puerta más lenta, en dos fases. Primero las pruebas ordinarias con
   `cargo nextest run --workspace --features full --locked`, en paralelo y sin
   variables de recursos. Los tiempos de los comandos cortos son diagnósticos;
   sus contratos se comprueban sobre el ejecutable real. Después solo las que
   requieren recursos, con
   `cargo test --workspace --features full --locked -- --ignored --skip live_session_gate_ --test-threads 1`:
   en serie, porque comparten el motor y en paralelo agotan el presupuesto de
   síntesis. Quedan fuera las [mediciones del doblaje en
   vivo](CI.md#mediciones-del-doblaje-en-vivo). La fase de recursos prepara su propio entorno: asegura
   `ort-bundle/` en la versión fijada y lo impone con `ORT_DYLIB_PATH`; asegura
   el FFmpeg fijado en `ffmpeg-bundle/`, lo copia junto al binario de prueba y
   antepone su carpeta al `PATH`; y asegura el motor en `engine-bundle/` con
   `QWEN3_TTS_BIN`. El corte comprueba antes que el `cargo-nextest` instalado
   coincide con el pin de `packaging/pins.json`. Solo exige los modelos aprovisionados
   con `cargo xtask bootstrap --models --yes`. Antes de ejecutarla, `cut`
   comprueba que el `cargo-nextest` instalado coincide con el pin de
   `packaging/pins.json` y aborta con la orden de instalación exacta si no.

La asignación de cada combinación de ejecución a su entorno está en la tabla de [Modos de ejecución de la suite](CI.md#modos-de-ejecución-de-la-suite).

Un fallo de validación no escribe ni un byte: `git status` queda vacío y
`git diff --cached`, también. Un fallo de escritura o una interrupción deja un
registro en la ruta Git del worktree; el siguiente `cut` clasifica cada archivo
como «original reconocido», «resultado esperado» o «bytes ajenos» y completa, o
deshace, solo lo que reconoce como propio. Con bytes ajenos se detiene sin
sobrescribir y conserva el registro.

`cut` no exige la rama `main`: esa precondición pertenece a la publicación.

Los seis archivos escritos son `src/main.rs` (`VERSION`), `Cargo.toml`
(`package.version`), `Cargo.lock` (registro de `ai-voice-interconnector`),
`tests/golden/cli_version.json`, `SOURCE-OFFER.md` (cláusula de versión del aviso
MPL-2.0 §3.2) y `CHANGELOG.md` (sección promovida desde `## [No publicado]`, más
su entrada en el índice y su enlace de comparación). `git diff --name-only` debe
devolver exactamente esos seis y `git diff --cached` debe estar vacío.

Antes del commit, revisa el diff, en especial el CHANGELOG: la fecha debe
aparecer en `## [X.Y.Z] — AAAA-MM-DD`, el índice debe apuntar al ancla de GitHub
y debe existir el enlace de comparación con el tag anterior. No vuelvas a
ejecutar `fmt`, `clippy`, la suite ni `cargo xtask changelog --check` después del
corte: las tres primeras ya corrieron dentro del comando, junto con la
comprobación de disponibilidad de las descargas externas, y la última exige que
`[No publicado]` haya desaparecido, condición que solo se cumple en el tag.

Para reproducir un fallo de la puerta sin cortar versión, ejecuta
`cargo xtask resource-gate`, que corre la misma función con el mismo entorno.

### Publicación: `cargo xtask publish X.Y.Z`

Publicar es commitear el corte, crear el tag anotado y empujar rama y tag. Lo hace
`cargo xtask publish X.Y.Z --message-file <ruta>`, que la skill `release` invoca
tras la confirmación explícita del usuario; ninguno de sus pasos se ejecuta de
forma autónoma. El fichero del mensaje va fuera del árbol de trabajo, con la
primera línea exactamente `release: vX.Y.Z`, una línea vacía y las cabeceras
`Propósito`, `Objetivos` y `Resumen de cambios` en ese orden.

Antes de tocar nada comprueba la versión, el formato del mensaje, que la rama sea
`main`, que `VERSION` de `src/main.rs` sea `X.Y.Z` y que el CHANGELOG ya esté
promovido. Después ejecuta, siempre en este orden:

1. Commit de los seis archivos del corte. Aborta si los cambios pendientes no son
   exactamente esos seis, si hay algo preparado en el índice o si hay archivos sin
   rastrear.
2. Tag anotado `vX.Y.Z` sobre `HEAD`. Aborta si el tag local apunta a otro commit.
3. Push de `main`. Si `publish-metadata` de una versión anterior adelantó `main`
   en el remoto, git lo rechaza: ejecuta `git pull --ff-only` y repite.
4. Push del tag, nunca con `--tags`. Aborta si el tag remoto apunta a otro commit.

Cada paso consulta a git si ya ocurrió y, en ese caso, se omite: tras una
interrupción se repite el mismo comando. El workflow `build-all` de ese tag es el
que publica.

Después del push, localiza el pipeline del tag exacto —nunca `.items[0]`— y
sigue el workflow `build-all` de ese pipeline:

```bash
curl -s -H "Circle-Token: $CIRCLE_TOKEN"   https://circleci.com/api/v2/project/gh/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/pipeline   | jq '[.items[] | select(.vcs.tag == "vX.Y.Z") | {id, vcs}]'

curl -s -H "Circle-Token: $CIRCLE_TOKEN"   https://circleci.com/api/v2/pipeline/{pipeline-id}/workflow | jq '.items[] | {name, status}'
```

Selecciona por `vcs.tag` exacto y por la revisión etiquetada: el primer pipeline
puede ser el intento de otro tag o uno de `main`. Que `build-all` termine en éxito
implica que `publish-release` verificó los trece assets, antes y después de publicar.

Recuperación:

- **Falla una puerta o un build sin publicar:** el número se reutiliza. Borra el
  Release si llegó a existir y el tag local y remoto, corrige en commits nuevos,
  integra la corrección en la sección `[X.Y.Z]` del CHANGELOG y vuelve a ejecutar
  `cargo xtask publish X.Y.Z --message-file <ruta>` con el árbol limpio, que
  recrea y empuja el tag sobre el commit corregido.
  ```bash
  gh release delete vX.Y.Z --yes   # solo si CircleCI llegó a publicarlo
  git tag -d vX.Y.Z && git push origin :refs/tags/vX.Y.Z
  ```
- **El Release publicado tiene un defecto:** solo se corrige en commits nuevos
  con un tag nuevo; no se reetiqueta la misma revisión. Un tag empujado no se
  puede deshacer sin consecuencias visibles: es la razón de la frontera dura
  entre corte y publicación.


## 2. Automático: lo que hace el CI

`build-all` corre solo en tags `v*` (`branches: ignore: /.*/`). La justificación
del diseño y las cachés está en [docs/CI.md](CI.md), y la definición ejecutable
en `.circleci/config.yml`. Con el tag publicado, ejecuta sin intervención:

1. **Puertas.** Todas son requisito de `publish-release`, junto con los builds y
   las verificaciones de portabilidad; si alguna falla, no se publica. Los
   builds no las esperan y corren en paralelo con ellas.

   | Puerta | Qué comprueba |
   |---|---|
   | `test-shared-process` | Modo `cargo test` con instrumentación LLVM y lcov; todas las pruebas de un binario en un mismo proceso |
   | `test-macos` | Suite del workspace sin features en macOS con `cargo nextest`, que compila y prueba el código exclusivo de macOS |
   | `test-bootstrap-linux`, `test-bootstrap-windows`, `test-bootstrap-macos` | Suites de `tests/bootstrap/`: bats contra `openssl s_server` y Pester contra `Serve.ps1` |
   | `validate-policy` | El commit etiquetado sigue cumpliendo lo que el corte validó: todo archivo propio lleva la cabecera MPL-2.0 (`headers --check`), los comentarios cumplen su política (`comments --check`) y `CHANGELOG.md` tiene la sección `[X.Y.Z]`, su entrada del índice/ancla y su enlace de comparación, sin `TODO: curar` ni `[No publicado]` (`changelog --check`). No aprovisiona el motor ni descarga recursos |

2. **Builds.** `build-windows-x64`, `build-linux-x64`, `build-linux-arm64` y
   `build-darwin-arm64`:
   - compilan y empaquetan con
     `cargo xtask package --expect-version X.Y.Z -- --verbose --timings`, que
     falla si el `Cargo.toml` no es la versión del tag, compila el binario con
     `--features full` desde el árbol del tag, le pasa el único humo del
     binario (versión igual a la del `Cargo.toml`, contrato de
     `version --json`, `voice list` con `default`, `speech denoise` y el
     rechazo de `denoise`, en un estado temporal), descarga ORT y el motor TTS
     fijado validando su SHA-256 y audita dependencias/ABI del target. El
     informe de tiempos de la compilación se publica como artefacto;
   - ejecutan `qwen_tts --self-test` sobre el motor descargado en `engine-bundle/`;
   - ejecutan el smoke de instalación `self install --no-setup --no-modify-path`
     en sandbox, que además exige las comprobaciones `onnx_runtime` y `ffmpeg`
     de `doctor --json` del binario instalado, y persisten el artefacto en el
     workspace.

   Los cuatro artefactos son Windows x64, Linux x64, Linux arm64 y macOS arm64.
   Cada build persiste además la configuración de build de su FFmpeg
   (`ffmpeg-<versión>-buildconf-<triple>.txt`). Se añaden `install.sh`,
   `install.ps1` y `SHA256SUMS.txt` al Release.

3. **`publish-release`** (imagen con Rust) estampa la versión en ambos
   bootstrap, descarga y verifica las fuentes de FFmpeg
   (`cargo xtask ffmpeg --sources`), genera los checksums, verifica los trece
   assets de `artifacts/` (`cargo xtask release-assets --dir artifacts`) antes de
   publicar, publica las notas extraídas del CHANGELOG con el pie de fuentes que
   genera `cargo xtask source-offer --notes` (MPL-2.0 §3.2) y vuelve a verificar
   los trece assets del Release publicado (`gh release view` y
   `cargo xtask release-assets --check`). Si la primera verificación falla, no
   se publica nada; si falla la segunda, el job falla y `publish-metadata` no se
   ejecuta, así que el Cask no apunta a un Release defectuoso.
4. **`publish-metadata`** obtiene los checksums, actualiza el Cask de Homebrew y
   lo empuja al tap. Si el Cask no cambió, no empuja nada.

## 3. Verificación post-publicación

El contrato de los trece assets lo comprueba `publish-release`, antes y después
de publicar. `cargo xtask release-assets` contrasta el conjunto de assets contra
el contrato que `crates/xtask` deriva de los pines y de las funciones que
empaquetan, ya sea desde un directorio (`--dir`) o desde el JSON de
`gh release view --json tagName,assets` (`--check`): falla con código distinto
de cero y nombra cada asset esperado que falte, cada asset que sobre y cada
nombre repetido. La red y la autenticación quedan en `gh`; el código no las
incorpora. Confirma que el job `publish-release` terminó en éxito.

Verifica además que el Release `vX.Y.Z` esté publicado y marcado como *latest*:

- Las notas coinciden con la sección `[X.Y.Z]` del CHANGELOG e incluyen el
  enlace al tarball fuente `archive/refs/tags/vX.Y.Z.tar.gz`.
- Opcionalmente, compara los hashes con los emitidos por los builds.

**Recuperación ante fallas:**

- Si falla una puerta/build y no hubo publicación, el número se reutiliza.
  Corrige con commits nuevos, integra la corrección en la sección `[X.Y.Z]` del
  CHANGELOG (el corte no puede repetirse sobre un CHANGELOG ya promovido),
  borra el tag local y remoto con
  `git tag -d vX.Y.Z && git push origin :refs/tags/vX.Y.Z` y vuelve a ejecutar
  `cargo xtask publish X.Y.Z --message-file <ruta>` con el árbol limpio: reconoce
  el commit de release ya presente, lo omite y recrea y empuja el tag sobre el
  commit corregido.
- Si el Release publicado tiene un defecto, solo se corrige en commits nuevos y
  con un tag nuevo: no se reetiqueta la misma revisión.

**Cierre:** después de verificar el Release, cierra daemon, `rust-analyzer` y
otros procesos que retengan archivos. Revisa y ejecuta la capa repo oficial:

```bash
cargo xtask clean --repo --dry-run
cargo xtask clean --repo --yes
```

Si el cierre es «Limpieza programada», comprueba que `target/` desapareció y
que no queda `target.removal-failed.log`. El corte es un commit directo en `main`, así que no
dispara `post-merge`; esta limpieza limita los artefactos acumulados al ciclo
entre releases.

## 4. Verificación del usuario final

El usuario final verifica la integridad de su descarga contra
`SHA256SUMS.txt`, publicado en el Release, con los comandos de
[Descargar binario pre-compilado](../README.md#descargar-binario-pre-compilado).
El modelo de amenaza y la nota sobre binarios sin firmar están en
[SECURITY.md](../SECURITY.md).
