---
name: release
description: Corte y publicación manual de release con nuevo tag v* (cargo xtask cut + commit/tag/push + CHANGELOG + SOURCE-OFFER + build-all). Activar ante bump/release/publish, crear tag v*, cortar changelog/source-offer, publicar versión minor/patch, pipeline de tag fallido o tag sin pipeline. Requiere confirmación explícita del usuario; no iniciar de forma autónoma. Palabras clave: release, bump, publish, tag, changelog, source-offer, build-all, vX.Y.Z.
---

# Release — Corte y publicación de versión

<!-- <overview> -->
Skill para el corte y la publicación de release de `AI-Voice-InterConnector`.
Son dos operaciones con riesgos distintos y las ejecutan comandos distintos:

- `cargo xtask cut X.Y.Z` **corta**: valida en memoria, ejecuta las puertas y
  escribe la versión en seis archivos. No crea commits, tags ni pushes.
- La **publicación** es manual y la dirige esta skill: commit, tag anotado,
  push de `main`, push del tag y seguimiento de `build-all` hasta el Release.

El corte:
- pre-valida el estado del repositorio antes de ejecutar ninguna puerta;
- calcula los seis contenidos en memoria y aborta sin escribir si algo no cuadra;
- escribe la versión en 5 portadores (el inventario y los avisos de
  `THIRD-PARTY-LICENSES.md` no dependen de la versión del propio crate: ya
  vienen verificados como puerta previa);
- **promueve** la sección curada `## [No publicado]` del CHANGELOG a
  `## [X.Y.Z] — fecha`, sin generar contenido desde `git log`;
- deja un registro en el directorio git que permite reanudar o deshacer un corte
  interrumpido, distinguiendo sus propios bytes de los ajenos.

Esta skill orquesta el proceso completo: confirmar con el usuario, comprobar el
entorno, ejecutar el corte, crear el commit y el tag, empujar `main` y el tag, y
seguir `build-all` hasta el Release publicado. La limpieza de `target/` ocurre
solo tras verificar el Release.
La referencia canónica de comandos, alcance y criterios es `docs/RELEASING.md`;
ambos documentos deben mantenerse coherentes. Si el usuario exige comprobar el
proceso desde cero, el paso de limpieza y aprovisionamiento es obligatorio antes
del corte, aunque ya haya ocurrido una provisión en esta sesión.

**Modelo de ramas:** trunk-based sobre `main`. El corte ocurre en `main`;
`build-all` corre solo en tags `v*`. No hay gate remoto previo: la validación
local del corte es la puerta.
<!-- </overview> -->

<!-- <user_communication> -->
Preguntar, confirmar y responder al usuario en español.
<!-- </user_communication> -->

<!-- <activation> -->
## When to activate

- El usuario pide `bump`, `release`, `cortar changelog`, `crear tag v*`,
  `publicar versión`, o menciona una versión `X.Y.Z`.
- El usuario quiere publicar un minor o un patch.
<!-- </activation> -->

<!-- <workflow> -->
## Workflow

### 0. Confirmación explícita (gate obligatorio)

Pedir confirmación explícita con la versión `X.Y.Z` y la autorización del push
de `main` y del push del tag. No ejecutar el corte, `commit`, `tag` ni `push`
sin un `sí` explícito.

Si el usuario solo menciona un tag fallido, pide investigar o pregunta por el
release, no iniciar el corte: ofrecer la skill solo cuando confirme que quiere un
nuevo tag.

### 1. Validar versión

- Verificar el formato `X.Y.Z`. Si no se indicó versión, preguntar con opciones:
  patch, minor o major.
- Obtener el último tag con `git describe --tags --abbrev=0`. Sirve para
  anticipar el enlace de comparación de la promoción.

### 2. Verificar la curación y el estado del árbol

Abrir `CHANGELOG.md` y confirmar que `## [No publicado]`:
- existe y refleja todos los cambios notables desde el último tag;
- tiene un párrafo introductorio (necesidad observada → propuesta y valor) y
  bullets agrupados: `feat→Añadido`, `fix→Corregido`,
  `refactor/perf/build/docs→Cambiado`, `!→Notas de release`;
- no conserva marcadores `<!-- TODO: curar -->`.

Si falta curación, completarla y **commitearla** antes del corte. El propio
`cargo xtask cut` también requiere árbol limpio y al menos un commit desde
el último tag; los cambios previos al bump deben estar commiteados antes de
invocarlo.

**Lo que comprueba el comando del paso 4.** `cargo xtask cut` aborta, sin
tocar archivos, en cualquiera de estos casos. Los comprueba él, y cada uno
recibe el entorno que necesita; **no los repitas a mano**.
- el árbol tiene cambios sin commitear, incluidos los no rastreados;
- no hay commits desde el último tag;
- la versión no es mayor que el último tag o no es `X.Y.Z` canónico;
- la sección `## [No publicado]` falta, se repite o conserva `<!-- TODO: curar -->`;
- el inventario o los avisos de `THIRD-PARTY-LICENSES.md` no están en
  sincronía con las dependencias distribuidas (se regeneran con
  `cargo xtask licenses`);
- el código no pasa `cargo fmt --all --check`;
- `cargo clippy --all-targets -- -D warnings` reporta avisos;
- `cargo nextest` falta o su versión no coincide con el pin de `packaging/pins.json`;
- falla la puerta de pruebas con recursos: la última y la más lenta, la que
  ejecuta también las pruebas marcadas `#[ignore]` (modelos, motor,
  instalación real) con `nextest`. Requiere los modelos aprovisionados con
  `cargo xtask bootstrap --models --yes`; la puerta vuelve a asegurar
  ONNX Runtime y FFmpeg con la misma función que `bootstrap`, así que tras él
  no descarga nada.

Las prevalidaciones y la validación del plan corren antes de cualquier puerta:
un error de versión, de curación o de portadores aparece en segundos y no
ejecuta la suite. Si el corte se interrumpe a mitad de escritura, la siguiente
invocación reconoce el estado y lo completa o lo deshace; no lo deshagas a mano.

**Solo para reproducir un fallo de la puerta de recursos**, ejecuta
`cargo xtask resource-gate`: corre la misma puerta, con el mismo entorno, sin
prevalidar el árbol ni cortar versión. Nunca la ejecutes como paso previo al
corte: el corte ya ejecuta la puerta y repetirla duplica la suite más lenta. No
la reconstruyas con un `cargo test` y variables a mano: un entorno incompleto
hace fallar la puerta por motivos de entorno, no de producto.

### 3. Preflight y recursos

Antes de cualquier puerta pesada, verifica y corrige:

- árbol limpio, último tag y formato `X.Y.Z`;
- CHANGELOG curado: `[No publicado]`, ToC con `—`, enlace de comparación;
- bundles `ort-bundle/`, `ffmpeg-bundle/`, `engine-bundle/` con su `LICENSE`;
- modelos provisionados;
- toolchain y espacio en disco.

Si falta algo, provisiona con `cargo xtask bootstrap --models --yes` y reintenta; no lances la suite.

Si el usuario exige comprobar el bootstrap desde cero, no afirmes que
`clean --all` arranca sin un binario del producto: su capa app delega en
`self uninstall` y necesita ese binario. Usa esta secuencia para probar la
limpieza de app y luego el aprovisionamiento verdaderamente en frío. Si el primer
`clean --repo` cierra con «Limpieza programada» en Windows, espera a que el proceso salga,
comprueba que `target/` y `target.removal-failed.log` desaparecieron y solo
entonces continúa:

```bash
cargo xtask clean --repo --dry-run
cargo xtask clean --repo --yes
cargo build --package ai-voice-interconnector  # binario semilla para self uninstall
cargo xtask clean --app --dry-run
cargo xtask clean --app --yes
cargo xtask clean --repo --dry-run
cargo xtask clean --repo --yes                 # retira la semilla antes del bootstrap frío
```

Cierra `rust-analyzer` y procesos de producto/xtask antes de cada limpieza de
repo. No continúes en Windows hasta comprobar que `target/` y
`target.removal-failed.log` desaparecieron. La limpieza de repo puede compilar y
eliminar el `xtask` que está ejecutando; la semilla posterior es solo para que
`--app` invoque `self uninstall`. `xtask` deberá recompilarse al ejecutar cada
orden Cargo posterior. Las dos capas `--repo` no tocan cachés globales
de Cargo, `rustup`, MSYS2 ni `CARGO_HOME/bin`.

Si no se pide un ensayo desde cero, conserva los recursos ya verificados. En ambos
casos, aprovisiona con el comando oficial, que asegura ONNX Runtime, FFmpeg,
el motor y los modelos:

```bash
cargo xtask bootstrap --models --yes
```

`bootstrap` puede listar `sccache` como recomendación ausente; sin `--system` no
bloquea el proceso. Exige que el comando termine con código 0. La compilación en
frío del paso de modelos compila solo `ai-voice-interconnector`, no el workspace:
así no intenta reenlazar `xtask.exe` mientras se ejecuta. El watchdog observa los
latidos del `TransferObserver` solo cuando avanzan los bytes por archivo o grupo
xet; no usa el tamaño del árbol, porque hf-hub puede preextender blobs. Un error
al leer stderr del hijo intenta terminarlo y recogerlo, e informa la causa y
cualquier fallo de limpieza. Si falla cualquier
comando durante un ensayo desde cero, detente, corrige la causa y reinicia desde
la limpieza; no repitas parcialmente ni pases al corte. En una preparación normal,
conserva recursos ya verificados y corrige/reintenta el paso fallido antes de
continuar.

Verifica por separado los recursos del bootstrap y el diagnóstico instalado:

```bash
cargo xtask verify-resources --json
```

La gate de recursos debe terminar con exit 0 y emitir un único objeto con
`ok: true`, todos los modelos de `MODEL_REVISIONS` íntegros, FFmpeg y ONNX Runtime correctos, sin
`*.incomplete`, ni residuos pendientes. No uses `doctor` como checker de este
bootstrap: es integral y en `unmanaged` debe fallar por ausencia de receipt/PATH.
`doctor` con exit 0 se exige en la E2E del artefacto publicado, instalado y
lanzado desde una terminal nueva. Si una gate no se cumple, no ejecutes el corte.
Si `verify-resources` da `ok: false` justo después de un `bootstrap` terminado
con código 0, es un defecto de las herramientas de `xtask`: repórtalo al usuario
y detén el corte; no lo rodees con otros comandos (`resource-gate`,
`cargo xtask ffmpeg` u otros).

### 4. Ejecutar el corte

```bash
cargo xtask cut X.Y.Z
```

El comando exige árbol limpio y commits desde el último tag, que es lo que acaba
de verificarse en el paso 2. Prevalida la versión, la curación y los seis
portadores antes de ejecutar una sola puerta, y solo escribe si todo es válido;
las puertas son licencias, formato y clippy, y la suite completa con los
recursos fijados. Revisa el diff al terminar; el commit del release viene en el
paso 5, no antes de ejecutar este comando.

Salida esperada:
```
corte X.Y.Z aplicado en 6 archivos; revisa el diff, commitea y crea el tag en la publicación
```

Los seis archivos son `src/main.rs` (`VERSION`), `Cargo.toml`
(`package.version`), `Cargo.lock` (registro de `ai-voice-interconnector`),
`tests/golden/cli_version.json`, `SOURCE-OFFER.md` (aviso MPL-2.0 §3.2
versionado) y `CHANGELOG.md` (sección promovida desde `[No publicado]` + índice
+ enlace de comparación). `git diff --name-only` debe devolver exactamente esos
seis y `git diff --cached` debe estar vacío.

Si el corte se interrumpe, vuelve a ejecutar el mismo comando: reconoce el
registro, completa lo que falta o lo deshace entero. No reviertas a mano salvo
que el propio comando te lo indique porque detectó bytes ajenos.

Revisar el diff del CHANGELOG. Debe cumplir tres cosas:
- la cabecera quedó como `## [X.Y.Z] — fecha`;
- la entrada del índice apunta al ancla de GitHub, `#XYZ--AAAA-MM-DD`;
- existe la definición del enlace de comparación.

No vuelvas a ejecutar `fmt`, `clippy`, la suite ni `cargo xtask changelog --check`
después del corte: las tres primeras ya corrieron dentro del comando, y el
CHANGELOG promovido deja de cumplir la condición de `[No publicado]` que exige
`changelog --check` hasta que exista el tag.

### 5. Commit, tag y push

```bash
git add -A
git commit -m "release: vX.Y.Z"  # vía skill conventional-commits
git tag -a vX.Y.Z -m "vX.Y.Z"
git push origin main
git push origin vX.Y.Z
```

**Crítico:** no uses `--tags`. Empujaría rama y tag a la vez; empuja primero `main` y luego el tag.

### 6. Verificar pipeline y release

```bash
# Localizar el pipeline del tag exacto, no el último del proyecto
curl -s -H "Circle-Token: $CIRCLE_TOKEN" \
  https://circleci.com/api/v2/project/gh/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/pipeline \
  | jq '[.items[] | select(.vcs.tag == "vX.Y.Z") | {id, vcs}]'

# El workflow build-all de ese pipeline debe terminar en success
curl -s -H "Circle-Token: $CIRCLE_TOKEN" \
  https://circleci.com/api/v2/pipeline/{pipeline-id}/workflow | jq '.items[] | {name, status}'

# Release publicado: contrastar el JSON de assets contra el contrato determinista
gh release view vX.Y.Z --json tagName,assets > actual.json
cargo xtask release-assets --check actual.json --version X.Y.Z
```

Selecciona por `vcs.tag` exacto y por la revisión etiquetada; `.items[0]` puede
ser el intento de un tag distinto o un pipeline de `main`. El subcomando
contrasta el conjunto publicado contra el contrato de los trece assets que
`crates/xtask` deriva de los pines y falla con código distinto de cero nombrando
cada faltante, sobrante o repetido: un asset de más o de menos es un fallo, no un
éxito parcial.

Recuperación ante fallas:

- **Falla una puerta o un build** (no se publicó nada): borrar el tag y el
  Release si existe, corregir en commits nuevos y repetir desde el paso 2.
  ```bash
  gh release delete vX.Y.Z --yes   # solo si CircleCI llegó a publicarlo
  git tag -d vX.Y.Z && git push origin :refs/tags/vX.Y.Z
  ```
- **El Release publicado tiene un defecto:** solo se corrige en commits nuevos
  con un tag nuevo; no se reetiqueta la misma revisión.

### 7. Limpiar `target/`

Solo después de verificar el Release publicado, cierra daemon, `rust-analyzer` y
otros procesos que mantengan archivos abiertos. Revisa y ejecuta la capa de repo
del limpiador oficial:

```bash
cargo xtask clean --repo --dry-run
cargo xtask clean --repo --yes
```

Si el cierre es «Limpieza programada», no cierres el proceso hasta verificar
que `target/` desapareció y no queda `target.removal-failed.log`.

El release cierra un ciclo de trabajo ya validado, así que vaciar `target/`
aquí elimina todo lo acumulado desde el release anterior. Ningún otro
mecanismo cubre este punto: el corte es un commit directo en `main`, no un
merge, así que no dispara `post-merge`, y `cargo xtask clean --prune` conserva
a propósito los artefactos de hashes obsoletos, donde se acumulan las copias.
Va al final para no ralentizar la validación ni los reintentos desde el paso 2.

<!-- </workflow> -->

<!-- <verification> -->
## Verification checklist

- ¿Tienen la misma versión `X.Y.Z` estos archivos: `src/main.rs`
  (`const VERSION`), `Cargo.toml`, `Cargo.lock`, `tests/golden/cli_version.json`,
  `SOURCE-OFFER.md` y `CHANGELOG.md`?
- ¿`CHANGELOG.md` tiene `## [X.Y.Z] — AAAA-MM-DD` sin `TODO: curar`, con su
  entrada en el índice que apunta al ancla de GitHub y con el enlace `compare`?
- ¿`cargo xtask cut` terminó con código 0 y `git diff --name-only` devolvió
  exactamente los seis archivos?
- ¿Se empujó `main`, se empujó el tag, `build-all` terminó en success y `cargo xtask release-assets --check` aceptó el conjunto de assets del Release?
- ¿Se retiró `target/` mediante `cargo xtask clean --repo --yes` tras verificar el Release y se comprobó que no queda `target.removal-failed.log`?
<!-- </verification> -->
