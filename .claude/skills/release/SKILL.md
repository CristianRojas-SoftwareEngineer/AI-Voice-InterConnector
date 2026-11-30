---
name: release
description: Corte y publicación de release con nuevo tag v* (xtask + CHANGELOG + SOURCE-OFFER + main-gate + lint + build-all + verify-gate). Activar ante bump/release/publish, crear tag v*, cortar changelog/source-offer, publicar versión minor/patch, pipeline de tag fallido o tag sin pipeline. Requiere confirmación explícita del usuario; no iniciar de forma autónoma. Palabras clave: release, bump, publish, tag, changelog, source-offer, build-all, vX.Y.Z.
---

# Release — Corte atómico de versión

<!-- <overview> -->
Skill para el corte de release de `AI-Voice-InterConnector`. El corte lo hace el
subcomando `release` de `xtask`: `cargo xtask release X.Y.Z`.

El subcomando:
- pre-valida el estado del repositorio;
- escribe la versión en 5 archivos (el inventario y los avisos de
  `THIRD-PARTY-LICENSES.md` no dependen de la versión del propio crate: ya
  vienen verificados como puerta previa);
- **promueve** la sección curada `## [No publicado]` del CHANGELOG a
  `## [X.Y.Z] — fecha`, sin generar contenido desde `git log`;
- verifica el resultado con las mismas comprobaciones que las puertas de CI.

Esta skill orquesta el proceso completo: confirmar con el usuario, validar la
curación, preparar y comprobar el entorno, ejecutar todas las puertas, crear el
commit y tag, hacer el push de `main`, esperar `main-gate` y empujar el tag, y
seguir `build-all` hasta el Release publicado.
La referencia canónica de comandos, alcance y criterios es `docs/RELEASING.md`;
ambos documentos deben mantenerse coherentes. Si el usuario exige comprobar el
proceso desde cero, el paso de limpieza y aprovisionamiento es obligatorio antes
del corte, aunque ya haya ocurrido una provisión en esta sesión.

**Modelo de ramas:** trunk-based sobre `main`. El corte ocurre en `main`;
`main-gate` corre en cada push a `main` (tres tests de SO y `lint`) y `build-all`
solo en tags `v*`. El tag no publica si `verify-gate` no encuentra la centinela
del SHA. El hook `pre-push` corre fmt, clippy y la suite completa antes de empujar.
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
de `main` y del push del tag. No ejecutar `release`, `commit`, `tag` ni `push`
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
`cargo xtask release` también requiere árbol limpio y al menos un commit desde
el último tag; los cambios previos al bump deben estar commiteados antes de
invocarlo.

**Lo que comprueba el comando del paso 4.** `cargo xtask release` aborta, sin
tocar archivos, en cualquiera de estos casos. Los comprueba él, y cada uno
recibe el entorno que necesita; **no los repitas a mano**.
- el árbol tiene cambios sin commitear;
- no hay commits desde el último tag;
- el inventario o los avisos de `THIRD-PARTY-LICENSES.md` no están en
  sincronía con las dependencias distribuidas (se regeneran con
  `cargo xtask licenses`);
- el código no pasa `cargo fmt --all --check`;
- `cargo clippy --all-targets -- -D warnings` reporta avisos;
- falla la puerta de pruebas con recursos: la última y la más lenta, la que
  ejecuta también las pruebas marcadas `#[ignore]` (modelos, motor,
  instalación real). Requiere los modelos aprovisionados con
  `cargo xtask bootstrap --models --yes`; la puerta vuelve a asegurar
  ONNX Runtime y FFmpeg con la misma función que `bootstrap`, así que tras él
  no descarga nada. Aborta antes del bump sin modificar nada.

**Solo para reproducir un fallo de esa puerta tras un corte abortado**,
ejecuta `cargo xtask resource-gate`: corre la misma función que `release`, con
el mismo entorno, sin comprobar árbol ni tag y sin cortar versión. Nunca la
ejecutes como paso previo al corte: el corte ya ejecuta la puerta y repetirla
duplica la suite más lenta. No la reconstruyas con un `cargo test` y variables
a mano: un entorno incompleto hace fallar la puerta por motivos de entorno, no
de producto.

### 3. Preparar y verificar los recursos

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
`ok: true`, los seis modelos íntegros, FFmpeg/ONNX Runtime correctos, sin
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
cargo xtask release X.Y.Z
```

El comando exige árbol limpio y commits desde el último tag, que es lo que acaba
de verificarse en el paso 2. Después del bump, revisa el diff; el commit del
release viene en el paso 6, no antes de ejecutar este comando.

Salida esperada:
```
Release X.Y.Z preparado y verificado:
  - src/main.rs (VERSION)
  - Cargo.toml (package.version)
  - Cargo.lock (ai-voice-interconnector)
  - tests/golden/cli_version.json
  - SOURCE-OFFER.md (aviso MPL-2.0 §3.2 versionado)
  - CHANGELOG.md (sección promovida desde [No publicado] + ToC + enlace)
Comprobaciones: formato (cargo fmt), clippy sin avisos, pruebas con recursos (--include-ignored); licencias, SOURCE-OFFER.md y CHANGELOG.md en sincronía
```

Si falla una comprobación posterior al bump, los archivos ya quedaron
modificados: corregirlos a mano o revertir con `git checkout .` y reintentar.

Revisar el diff del CHANGELOG. Debe cumplir tres cosas:
- la cabecera quedó como `## [X.Y.Z] — fecha`;
- la entrada del índice apunta al ancla de GitHub, `#XYZ--AAAA-MM-DD`;
- existe la definición del enlace de comparación.

### 5. Validar en local

```bash
cargo test --all
```

Cubre solo las pruebas de contrato, que son las que corre la triple puerta de
CI; las que requieren recursos locales ya las cubrió la puerta de `release`.
`cargo xtask release` ya verificó licencias, `SOURCE-OFFER.md` y CHANGELOG
tras el bump. `cargo test --all` valida los contratos con el binario recién
compilado. No ejecutes `cargo xtask changelog --check` en esta etapa: tras el
bump usa la versión nueva de Cargo y exige que `[No publicado]` ya no exista;
esa condición solo se cumple en la puerta del tag. Si editaste archivos después,
repite las comprobaciones pertinentes:

```bash
cargo xtask source-offer --check
cargo xtask licenses --check
```

Si algo falla, corregir antes de crear el tag; `main-gate` ya validó el commit en
`main`, y el tag solo se empuja cuando el gate está verde.

### 6. Commit, tag y push

```bash
git add -A
git commit -m "release: vX.Y.Z"  # vía skill conventional-commits
git tag -a vX.Y.Z -m "vX.Y.Z"
git push origin main
# esperar a que main-gate termine en success (test-linux/windows/macos + lint + gate-ok)
git push origin vX.Y.Z
```

**Crítico:** no uses `--tags`. Empujaría rama y tag a la vez y los dos pipelines
correrían en paralelo; el tag debe empujarse después de que `main-gate` esté
verde. Si `main-gate` no pasó para el SHA, `verify-gate` falla cerrado y el tag
no publica.

### 7. Verificar pipeline y release

```bash
# El pipeline de main debe existir con el SHA del tag y main-gate en success
curl -s -H "Circle-Token: $CIRCLE_TOKEN" \
  https://circleci.com/api/v2/project/gh/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/pipeline?branch=main \
  | jq '.items[0].vcs'

# El pipeline del tag debe existir con vcs.tag = vX.Y.Z
curl -s -H "Circle-Token: $CIRCLE_TOKEN" \
  https://circleci.com/api/v2/project/gh/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/pipeline \
  | jq '.items[0].vcs'

# El workflow build-all debe terminar en success, con verify-gate incluido
curl -s -H "Circle-Token: $CIRCLE_TOKEN" \
  https://circleci.com/api/v2/pipeline/{pipeline-id}/workflow | jq

# Release publicado con 13 assets (4 bundles + install.sh + install.ps1 + SHA256SUMS.txt
# + 2 fuentes de FFmpeg + 4 configuraciones de build de FFmpeg)
gh release view vX.Y.Z --json tagName,assets
```

Recuperación ante fallas:

- **Falla `main-gate`** (no se creó el tag): corregir y repetir el push a `main`;
  no empujar el tag hasta que el gate esté verde.
- **Falla una puerta o un build** (no se publicó nada): borrar el tag, corregir
  y repetir desde el paso 2.
  ```bash
  git tag -d vX.Y.Z && git push origin :refs/tags/vX.Y.Z
  ```
- **El Release publicado tiene un defecto:** además ejecutar
  `gh release delete vX.Y.Z --yes` antes de volver a crear el tag.

### 8. Limpiar `target/`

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
- ¿`cargo test --all` pasa en local?
- ¿Se empujó `main`, terminó `main-gate` en success, se empujó el tag, `build-all` terminó en success con `verify-gate` y el Release muestra los 13 assets?
- ¿Se retiró `target/` mediante `cargo xtask clean --repo --yes` tras verificar el Release y se comprobó que no queda `target.removal-failed.log`?
<!-- </verification> -->
