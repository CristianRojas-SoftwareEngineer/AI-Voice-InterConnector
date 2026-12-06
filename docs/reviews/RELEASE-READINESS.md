# Revisión: preparación para el próximo release público

> Auditoría del 2026-12-05 sobre el commit `8f0e459b`. Método: `docs/PRODUCTION-READINESS.md` (diez dimensiones, alcance completo). Perfil de mantenimiento: preventivo.

## Resumen ejecutivo

Se auditaron las diez dimensiones de preparación para release de `ai-voice-interconnector` bajo el lente de release readiness y el perfil preventivo, leyendo el estado actual del código, la CI, el empaquetado y la documentación. **Veredicto: listo-con-reservas.** No hay ningún hallazgo S4 ni S3, así que la puerta de release está vacía. Quedan cinco debilidades S2:
- dos de cobertura de plataforma en la CI;
- una del contrato de códigos de salida de `speech denoise`;
- dos de cumplimiento de licencias de FFmpeg (la fuente y los avisos de sus bibliotecas), diferidas hasta antes de la versión 1.0 con sus condiciones de reapertura.

A eso se suma deuda S1 y S0 de documentación, distribución y robustez periférica. Conteo por severidad: 0 S4, 0 S3, 5 S2, 13 S1, 3 S0.

**Estado tras la corrección del contrato de la CLI y de los riesgos de release.** De los 21 hallazgos, 14 están resueltos (S2-01, S2-03, S1-01, S1-02, S1-03, S1-04, S1-05, S1-06, S1-07, S1-08, S1-09, S1-10, S0-01 y S0-02), 4 descartados con su evidencia (S2-02, S1-12, S1-13 y S0-03) y 3 diferidos con su condición de reapertura (S2-04, S2-05 y S1-11). No queda ningún hallazgo abierto. Los hallazgos que dependen del pipeline del próximo tag (S2-01 y S0-01) están resueltos en el código y la configuración, y su confirmación en CI está en la última sección.

Los cinco barridos de la investigación propusieron 31 candidatos. Se contrastaron con el código, y 11 se descartaron porque la fuente los contradice o porque eran hipótesis sin evidencia:

- La comprobación de espacio libre ya existe (`crates/avi-lifecycle/src/setup.rs:371-502`).
- `awk` no aborta el bootstrap, porque sin `pipefail` el estado del pipeline es el de `tr` (`packaging/bootstrap/install.sh:216`).
- `invalid_pidfile` está documentado (`docs/CLI/commands/DAEMON.md:146`).
- Un residente sin `resident_pid` no bloquea `start`, porque `observe` devuelve `Stopped` (`crates/avi-lifecycle/src/daemon_stop.rs:645-660`).
- El `set_var` de las pruebas del daemon está protegido por `Once` (`crates/avi-daemon/tests/golden.rs:120-125`).
- `translate` no tiene tope de longitud, porque `MAX_TEXT_LENGTH` solo rige la síntesis (`crates/avi-core/src/limits.rs:16,70`).
- Se descartaron por especulativos los riesgos de memoria del motor, de rutas de más de 260 caracteres, de `%` en el nombre de usuario, del fallback de `id -u` y de presupuestos de tiempo de las pruebas, porque no había evidencia observable.

El análisis posterior de las licencias de FFmpeg reclasificó la oferta de fuente de S1 a S2 (S2-04) y añadió la falta de avisos de las bibliotecas enlazadas (S2-05).

### Índice de hallazgos

| ID | Título | Severidad | Prioridad | Área/plataforma | Decisión requerida | Estado |
|----|--------|-----------|-----------|-----------------|--------------------|--------|
| S2-01 | Sin sala limpia en Windows ni macOS para el artefacto publicado | S2 — Medio | P1 | CI · Windows/macOS | No | Resuelto |
| S2-02 | La suite Rust de Windows no corre en ningún job de CI | S2 — Medio | P2 | CI · Windows | Sí | Descartado |
| S2-03 | Los códigos de salida documentados de `speech denoise` contradicen al código y al resto de comandos | S2 — Medio | P1 | Contrato CLI | Sí | Resuelto |
| S2-04 | La fuente GPL de FFmpeg para macOS y Windows solo se ofrece bajo petición | S2 — Medio | P2 | Licencias · macOS y Windows | No | Diferido |
| S2-05 | `THIRD-PARTY-LICENSES.md` no reproduce los avisos de las bibliotecas enlazadas en FFmpeg | S2 — Medio | P2 | Licencias · todos | No | Diferido |
| S1-01 | `--json speech denoise --version` escribe texto plano | S1 — Bajo | P2 | Contrato CLI | No | Resuelto |
| S1-02 | `daemon status` no sale siempre con 0, contra lo documentado | S1 — Bajo | P2 | Contrato CLI · daemon | No | Resuelto |
| S1-03 | El contrato afirma un test sobre el parser que no existe | S1 — Bajo | P2 | Documentación · pruebas | No | Resuelto |
| S1-04 | `USAGE.md` omite `--denoise` en `speech transcribe` y `speech dub` | S1 — Bajo | P2 | Documentación | No | Resuelto |
| S1-05 | La tabla de variables de entorno de `USAGE.md` está incompleta | S1 — Bajo | P3 | Documentación | No | Resuelto |
| S1-06 | No hay política de versionado escrita | S1 — Bajo | P2 | Gobernanza de release | Sí | Resuelto |
| S1-07 | El SHA-256 fijado del tarball de fuentes del motor nunca se verifica | S1 — Bajo | P2 | Cadena de suministro | No | Resuelto |
| S1-08 | `--duration 0` no se valida en `speech transcribe` ni `speech dub` | S1 — Bajo | P3 | CLI | No | Resuelto |
| S1-09 | Los bootstrap no comprueban el espacio libre antes de descargar | S1 — Bajo | P3 | Instalación · todos | No | Resuelto |
| S1-10 | Un modelo corrupto pasa por provisionado en `setup` y en `daemon start` | S1 — Bajo | P3 | Modelos · todos | Sí | Resuelto |
| S1-11 | Artefactos sin firmar: el Cask y la descarga por navegador quedan sin cobertura | S1 — Bajo | P3 | Distribución · Windows/macOS | Sí | Diferido |
| S1-12 | El daemon no autentica: denegación de servicio local en un host multiusuario | S1 — Bajo | P3 | Daemon · seguridad | Sí | Descartado |
| S1-13 | El borrado diferido en Windows depende de `powershell.exe` bajo `SystemRoot` | S1 — Bajo | P3 | Desinstalación · Windows | No | Descartado |
| S0-01 | La cobertura se mide pero no tiene umbral | S0 — Informativo | P3 | CI | No | Resuelto |
| S0-02 | La tabla de flags del contrato no lista `speech denoise --version` | S0 — Informativo | P3 | Documentación | No | Resuelto |
| S0-03 | Los mínimos de SO declarados no tienen una ejecución que los respalde | S0 — Informativo | P3 | Plataformas | No | Descartado |

## Veredicto por dimensión

### 1. Robustez del CLI y manejo de errores

**[LISTO]**
- **Tabla de códigos de salida.** La tabla cerrada `reason`→código tiene un oráculo literal y pruebas de paridad (`crates/avi-core/src/exit_codes.rs:120,478,554,567`).
- **Traducción de errores.** Hay un único punto que convierte `CliError` en texto, JSON y código de salida (`src/main.rs:1725`).
- **Errores de `clap`.** Sus rechazos se traducen a `usage_error` con salida 2 (`src/main.rs:777,869,942`).
- **Señales.** Ctrl+C, SIGTERM y SIGHUP salen con 130 tras liquidar el árbol propio (`src/main.rs:1426,1455`).
- **Descargas.** Sus fallos se clasifican por tipo (`crates/avi-store/src/lib.rs:1127,1168`).
- **Publicación de ficheros.** Es atómica, con un temporal y un rename (`crates/avi-store/src/lib.rs:456,523,813`).
- **Entorno.** Un entorno no UTF-8 se rechaza al arrancar (`crates/avi-shared/src/paths.rs:63-75`).
- **Confirmaciones.** Una confirmación destructiva sin TTY falla con `confirmation_required` (`crates/avi-lifecycle/src/confirm.rs:145`).

**Abiertos:** ninguno. **Resueltos:** S2-03, S1-02, S1-08.

### 2. Contrato programático

**[LISTO]**
- **Versiones de esquema.** `CLI_SCHEMA_VERSION` y `DAEMON_SCHEMA_VERSION` son explícitas y están separadas (`crates/avi-core/src/json_emitter.rs:22,33,40`).
- **Un único envelope.** Cada proceso emite uno solo, gracias a una reserva atómica (`json_emitter.rs:164,184`).
- **`--json` global.** Se declara en la raíz (`src/main.rs:673`) y solo altera stdout (`crates/avi-term/src/line.rs:335`).
- **Codificación y color.** stdout se escribe en UTF-8 sin tocar la página de códigos (`line.rs:137,599`), y el color solo se emite en TTY y respeta `NO_COLOR` (`crates/avi-term/src/style.rs:78`).
- **Respuestas del daemon.** Todas llevan `x-schema-version` (`crates/avi-daemon/src/lib.rs:2661`).
- **Conformidad.** Hay pruebas derivadas del código (`tests/contract_conformance.rs:134,488,509,531`).

**Abiertos:** ninguno. **Resueltos:** S1-01, S1-03, S0-02.

### 3. Daemon

**[LISTO]**
- **Solo loopback.** Escucha en `127.0.0.1`, y `AVI_DAEMON_PORT` solo cambia el puerto (`crates/avi-lifecycle/src/daemon_stop.rs:72,152-177`).
- **Peticiones de otro origen.** Un filtro de `Host` y `Origin` las rechaza con 403 (`crates/avi-daemon/src/lib.rs:2591-2658`).
- **Puerto ocupado.** Se detecta antes de cargar los modelos (`lib.rs:2972-2997`).
- **Pidfile.** Lo escribe de forma atómica un solo proceso (`crates/avi-daemon/src/registry.rs:56-109`).
- **Parada unificada.** Tiene un plazo global y verificación por PID (`daemon_stop.rs:292-462`).
- **Concurrencia.** La síntesis se serializa con latidos de cola (`lib.rs:450-610`).
- **Bloqueo de ciclo de vida.** Lo da el sistema operativo y no espera (`crates/avi-lifecycle/src/lock.rs:17-61`).
- **Caídas repetidas.** Un watchdog corta los bucles de caída (`lib.rs:3209-3320`).

**Abiertos:** ninguno. **Descartados:** S1-12.

### 4. Modelos y estado en disco

**[LISTO]**
- **Pines inmutables.** Cada modelo fija su lista de ficheros (`crates/avi-shared/src/paths.rs:279-362`).
- **Provisión idempotente.** Si no falta nada, termina sin tocar la red (`crates/avi-lifecycle/src/setup.rs:107-115,468-486`).
- **Integridad tras cada descarga.** Se verifica por nombre de blob, y un repo corrupto se borra (`crates/avi-store/src/lib.rs:1374-1391,1458-1528`).
- **Espacio libre.** Se comprueba antes de descargar (`setup.rs:371-502`).
- **Revisiones obsoletas.** Se podan (`setup.rs:148-224`).
- **Diagnóstico.** `doctor` informa los modelos corruptos (`crates/avi-lifecycle/src/doctor.rs:681-702`).
- **Deprovisioning.** Está documentado con `cleanup --model` y `self uninstall` (`crates/avi-lifecycle/src/cleanup.rs:486-532`; `uninstall.rs:296-425`).

**Abiertos:** ninguno. **Resueltos:** S1-10.

### 5. Compatibilidad multiplataforma real

**[LISTO]**
- **Rutas base.** `HOME` y `LOCALAPPDATA` tienen una sola autoridad, y XDG se respeta (`crates/avi-shared/src/paths.rs:94-129,167-183`).
- **Espacios y acentos.** Los bootstrap citan todas las rutas (`packaging/bootstrap/install.sh:171,195,208`; `install.ps1:224,240,247`).
- **Registro de Windows.** `HKCU\Environment` se edita sin expandir los valores y conservando su tipo (`crates/avi-lifecycle/src/path_windows.rs:76-132,235-257`).
- **Privilegios.** Se instala por usuario y `sudo` aborta (`crates/avi-lifecycle/src/privileges.rs:60-81`).
- **ABI mínima.** Se declara por target (`packaging/bundle-manifest.json:49,69,84`) y se exige al empaquetar (`crates/xtask/src/deps.rs:264-311`).

**Abiertos:** ninguno. **Descartados:** S0-03.

### 6. UX de instalación y desinstalación de extremo a extremo

**[LISTO]**
- **Binario descargado.** El bootstrap lo ejecuta antes de instalar (`install.sh:225-234`; `install.ps1:285-290`).
- **Recorrido encadenado.** El bootstrap, `self install` y `setup` se suceden con consejos por estado (`crates/avi-lifecycle/src/install.rs:578-917,1134-1180`).
- **PATH.** Su modificación es reversible y se anuncia por SO (`install.rs:810-850`).
- **`self update`.** Reemplaza solo `program_dir`, así que el modelo y las voces sobreviven (`install.rs:774-793`; `crates/avi-lifecycle/src/update.rs:110-127`).
- **Desinstalación.** Es idempotente, admite `--keep-data` y revierte el PATH con exactitud (`crates/avi-lifecycle/src/uninstall.rs:296-580,1044-1101`).

**Abiertos:** ninguno. **Descartados:** S1-13.

### 7. Calidad y cobertura de las pruebas

**[LISTO]**
- **Omisiones.** Ninguna prueba se omite en silencio: `tests/test_classes.rs:1-46` falla ante un `#[ignore]` sin justificación.
- **Aislamiento.** Las pruebas usan puertos efímeros y pidfiles señuelo (`tests/cli_golden.rs:759-780,1425`).
- **Contrato.** Se deriva del código (`tests/contract_conformance.rs:24-60`).
- **Configuración de CI.** `xtask` la vigila (`crates/xtask/src/main.rs:1934,1954,2137`).
- **Motor real.** Las pruebas con el motor real corren en la fase 2 del corte local (`crates/xtask/src/gates.rs:154-175`).

**Abiertos:** ninguno. **Resueltos:** S0-01. **Descartados:** S2-02.

### 8. Documentación como producto

**[LISTO]**
- **Superficie de `clap`.** Está documentada flag a flag, con 10 comandos y 19 subacciones (`src/main.rs:669-1352` frente a `docs/CLI/CONTRACT.md:152-184` y `docs/CLI/commands/`).
- **`version`.** Su salida coincide byte a byte con `docs/CLI/commands/VERSION.md:43-51`.
- **Uso responsable.** El aviso de clonación de voz está en `README.md:31-40` y en el `--help` de `voice clone` (`src/main.rs:1131-1133`).
- **`## [No publicado]`.** Está curada, y su promoción rechaza los marcadores sin curar (`crates/xtask/src/main.rs:1011-1019`).
- **Reporte de errores.** Hay plantilla de bug report y un canal de soporte (`.github/ISSUE_TEMPLATE/bug_report.yml`, `config.yml`).

**Abiertos:** ninguno. **Resueltos:** S1-03, S1-04, S1-05, S1-06, S0-02.

### 9. Licencias y cumplimiento

**[LISTO]**
- **Inventario y avisos.** Se generan desde el grafo distribuido (`--features full`, cuatro targets) (`crates/xtask/src/main.rs:1623-1660`; `crates/xtask/src/notices.rs:1-19`).
- **Comprobaciones del corte.** `headers`, `licenses` y `source-offer` se ejecutan en cada corte (`crates/xtask/src/gates.rs:25-31,64-68`).
- **Documentos del bundle.** Se fijan en una sola fuente (`packaging/bundle-manifest.json:6-20`).
- **FFmpeg.** Se publican el tarball upstream y la configuración de build por target, y además los scripts en Linux (`SOURCE-OFFER.md`, «Alcance de las fuentes por plataforma»).

**Abiertos:** ninguno. **Diferidos:** S2-04 y S2-05.

### 10. Cadena de suministro y CI

**[LISTO]**
- **Pines.** `Cargo.lock` está commiteado, y la toolchain se genera desde `packaging/pins.json`, cuya divergencia detecta `pins --check` (`crates/xtask/src/pins.rs:185-240`).
- **Bundles externos.** ORT, FFmpeg y el motor se verifican por SHA-256 antes de extraerse (`crates/xtask/src/package.rs:928,1180,1226`).
- **Herramientas de CI.** Se verifican por la URL exacta de descarga (`packaging/pins.json`, clave `ci_tool_sha256`).
- **Humo de los binarios.** Corre en los cuatro builds: `smoke_binary`, `qwen_tts --self-test` y `self install` en sandbox (`.circleci/config.yml:1448,1466,1480`).
- **Salas limpias Linux.** Las hay para x64 y arm64 (`.circleci/config.yml:1848-1921`).
- **Assets del Release.** Los 13 se verifican antes y después de publicar (`.circleci/config.yml:1991,2033`).

**Abiertos:** ninguno. **Resueltos:** S2-01, S1-07. **Diferidos:** S1-11.

## Hallazgos por severidad

### S2 — Medios

#### S2-01 — Sin sala limpia en Windows ni macOS para el artefacto publicado
- **Categoría**: DevOps
- **Área/plataforma**: CI · Windows x64 y macOS ARM64
- **Evidencia**: `.circleci/config.yml:1848` (el job `verify-portability` instancia solo targets Linux en `:2220-2256`); el humo de `build-windows-x64` (`.circleci/config.yml:1494-1504`) no ejecuta `doctor` ni la comprobación `onnx_runtime`.
- **Confianza**: Alta
- **Causa**: la verificación en sala limpia, que arranca el binario empaquetado en una máquina sin toolchain y comprueba que ONNX Runtime carga, solo existe para Linux. En Windows y macOS, ORT se carga en tiempo de ejecución y el humo de `--version` no lo ejercita.
- **Impacto**: si el bundle de ORT, o alguna dependencia dinámica, queda mal empaquetado en Windows o macOS, el primer `speech say` o `speech denoise` del usuario falla. Lo detecta el usuario, no el pipeline.
- **Corrección(es) propuesta(s)**: (recomendada) añadir al humo de los builds de Windows y macOS la ejecución de `doctor --json` sobre el árbol staged, exigiendo `onnx_runtime` en verde; (alternativa) un job de sala limpia con el executor de Windows y el de macOS.
- **Decisión requerida**: No
- **Prioridad**: P1
- **Resuelto** con la corrección recomendada, sin job nuevo: el humo de instalación de los cuatro builds ejecuta `--json doctor` sobre el binario instalado en el sandbox y exige que las comprobaciones `onnx_runtime` y `ffmpeg` tengan `ok` verdadero. En los tres builds Unix, macOS incluido, es un único paso compartido; en Windows, el paso propio lo lee con `ConvertFrom-Json`. `doctor` sale con error sin modelos, así que se juzgan sus comprobaciones y no su código de salida. Falta confirmarlo en el pipeline del próximo tag (ver «Confirmación en CI»).

#### S2-02 — La suite Rust de Windows no corre en ningún job de CI
- **Categoría**: Testing
- **Área/plataforma**: CI · Windows
- **Evidencia**: `docs/CI.md:49` («Las pruebas de Windows dependen de que el corte se haga en Windows: ningún job de CI las ejecuta»); `.circleci/config.yml:1212-1287` (el único job de pruebas en Windows es el de Pester del bootstrap); `crates/xtask/src/cut.rs` solo imprime el SO en el que corrieron las pruebas.
- **Confianza**: Alta
- **Causa**: es un diseño deliberado: el corte local es el dueño de Windows. Ninguna puerta exige que ese corte se ejecute en Windows.
- **Impacto**: la lógica exclusiva de Windows queda validada solo si quien corta usa Windows: el lanzamiento con lista de handles, el borrado diferido, el `PATH` en HKCU y WASAPI, que cubren `crates/avi-process/tests/cleaner_windows.rs`, `crates/avi-lifecycle/tests/windows_path.rs` y las ramas `cfg(windows)` de `tests/cli_golden.rs`. Un corte desde otro SO publica una regresión de Windows sin que nada falle.
- **Corrección(es) propuesta(s)**: (recomendada) que `cargo xtask cut` falle si no se ejecuta en Windows, o que pida un flag explícito para aceptar el hueco; (alternativa) un job de Windows en el pipeline del tag que ejecute `cargo test` antes de `publish-release`.
- **Decisión requerida**: Sí. Hay que elegir entre endurecer el corte local y pagar un job de Windows en la CI del tag.
- **Prioridad**: P2
- **Descartado** con la decisión del mantenedor: ni un job de Windows ni una restricción de SO en `cut`. Quien desarrolla y publica es una sola persona, en Windows, y no empuja nada sin haberlo validado íntegramente allí, con el corte local y la skill `test-windows-e2e-as-final-user`; la CI cubre los SO que no puede probar en persona (Linux con `test-shared-process`, macOS con `test-macos`). La cobertura de Windows tiene dueño, así que el hueco que describía la evidencia no se produce en la práctica. Un job de Windows duplicaría esa validación con menos cobertura (sin `--features full` ni las pruebas con recursos, y con un coste alto de executor), y exigir Windows en `cut` impediría cortar desde otro SO sin aportar nada a la premisa. `docs/CI.md` declara el reparto de entornos. Se reabre si cambia esa premisa: otro mantenedor, un corte desde otro SO o la publicación sin validación previa en Windows.

#### S2-03 — Los códigos de salida documentados de `speech denoise` contradicen al código y al resto de comandos
- **Categoría**: Documentation
- **Área/plataforma**: Contrato CLI · `speech denoise`
- **Evidencia**: `docs/CLI/commands/SPEECH.md:126` («entrada ausente devuelve 3. La cancelación pedida por la biblioteca devuelve 3»). En el código:
  - una ruta inexistente es `EInvalidInput` (`crates/denoise/src/cli.rs:331-334`), que sale como `invalid_audio` con 2 (`crates/denoise/src/errors.rs:51,66`);
  - el código 3 de `ECancelled` es un centinela interno que el lote convierte en `BatchOutcome::Cancelled` (`crates/denoise/src/cli.rs:990-995`), así que la cancelación sale con 130;
  - en `speech transcribe` y `speech dub`, la misma ruta inexistente sale como `audio_not_found` con 3 (`src/main.rs:2902`).
- **Confianza**: Alta
- **Causa**: la página heredó la paridad de códigos del motor de origen y no se actualizó al integrarlo con el contrato común. Además, «entrada ausente» tiene códigos distintos según el comando.
- **Impacto**: el caso de uso central es un integrador que ejecuta el CLI como subproceso. Si sigue la documentación, espera un 3 ante un fichero ausente o una cancelación y recibe un 2 o un 130. Tampoco puede tratar de forma uniforme el mismo hecho, «la entrada no existe», entre `denoise`, `transcribe` y `dub`.
- **Corrección(es) propuesta(s)**: (recomendada) emitir `audio_not_found` (3) para una entrada inexistente en `speech denoise`, igual que el resto de comandos, y corregir `SPEECH.md:126` para que diga que la cancelación sale con 130; (alternativa) conservar el 2 y documentarlo como excepción.
- **Decisión requerida**: Sí. Unificar el código cambia el comportamiento observable y debe ir en el CHANGELOG.
- **Prioridad**: P1
- **Resuelto**. Se aplicó la corrección recomendada y se amplió a todo el subcomando: el enum de errores de `denoise` gana la variante de entrada inexistente (`audio_not_found`, 3), desaparece su mapeo propio de códigos y todo código, también el del lote, sale de `ExitCode::from_reason` sobre el `reason`. El lote sale con el código de su error representativo (el primer fallo que no es de entrada o, si no hay, el primero), así que el modelo ausente sale con 4; la cancelación se detecta por su variante y sale siempre con 130, y se retiró la rama que emitía 3. `docs/CLI/commands/SPEECH.md` y la tabla de salidas de `docs/CLI/CONTRACT.md` lo describen, y `## [No publicado]` lo declara como cambio incompatible. Lo fijan las pruebas del crate (`errors.rs` y `tests/test_errors.rs`, con una de lote).

#### S2-04 — La fuente GPL de FFmpeg para macOS y Windows solo se ofrece bajo petición
- **Categoría**: Dependencies
- **Área/plataforma**: Licencias · macOS ARM64 y Windows x64
- **Evidencia**:
  - `crates/xtask/src/package.rs`, función `ffmpeg_download`: Windows viene de GyanD (`essentials_build`) y macOS de martin-riedl.de.
  - `crates/xtask/src/package.rs`, función `ffmpeg_build_scripts_published`: los targets sin receta publicada caen en una excepción en lugar de hacer fallar el corte.
  - `SOURCE-OFFER.md`, «Alcance de las fuentes por plataforma» y «Solicitud del código fuente»: las bibliotecas enlazadas de forma estática y los scripts de build se ofrecen por un issue, con validez de tres años.
- **Confianza**: Alta sobre los hechos; Media sobre la lectura de la licencia, que no es una opinión legal.
- **Causa**: el proyecto redistribuye binarios GPL-3.0-or-later compilados por terceros que no publican su receta, así que no puede publicar su fuente correspondiente completa.
- **Impacto**:
  - La GPLv3 (§6(b)) limita la oferta escrita a binarios entregados en un producto físico. Para una descarga, §6(d) exige acceso equivalente a la fuente completa desde el mismo sitio.
  - La oferta actual promete una fuente que el proyecto no tiene para entregar.
  - Si un titular reclama y no se subsana en 30 días, se pierde el derecho a distribuir FFmpeg en esos targets, y con él `speech denoise`.
  - El binario GPL-3.0 tampoco figura entre las licencias compatibles que enumera la restricción «Licencia» de `docs/GOAL.md`.
- **Corrección(es) propuesta(s)**:
  - (recomendada) un FFmpeg mínimo propio, LGPL-2.1-or-later, con una sola receta para los cuatro targets: FFmpeg más `lame`, `opus`, `vorbis` y `ogg`. Lo produce un pipeline aparte que publica, en el mismo job, los binarios y su archivo de fuentes.
  - (descartada) la variante LGPL de BtbN en Windows y Linux más una receta propia en macOS, porque obliga a publicar la fuente y los avisos de entre 91 y 110 componentes por target.
  - El diseño completo está en `docs/issues/ffmpeg-distribuido-sin-fuente-ni-avisos-de-sus-bibliotecas.md`.
- **Decisión requerida**: No. La corrección y el calendario ya están decididos.
- **Prioridad**: P2
- **Diferido**. No bloquea la beta pública: el defecto ya existe en `0.51.0` publicada, la GPLv3 (§8) permite subsanarlo en 30 días tras un primer aviso, y la corrección cabe en ese plazo. Se reabre con la primera de estas condiciones:
  1. antes de cortar la versión 1.0;
  2. antes de enviar el paquete a un catálogo que revise licencias, como Homebrew core o winget;
  3. de inmediato, ante una solicitud de fuente por el canal de `SOURCE-OFFER.md` o un aviso de un titular de derechos.

#### S2-05 — `THIRD-PARTY-LICENSES.md` no reproduce los avisos de las bibliotecas enlazadas en FFmpeg
- **Categoría**: Dependencies
- **Área/plataforma**: Licencias · los cuatro targets
- **Evidencia**: `THIRD-PARTY-LICENSES.md` registra FFmpeg como un único componente GPL-3.0-or-later (entrada «FFmpeg» y fila de la tabla de componentes que no vienen de Cargo). `dav1d`, `libvpx`, `LAME` y `harfbuzz` aparecen 0 veces. Con `ffbuild_enabled` evaluada en los scripts de BtbN del commit fijado (`5031c6f1`), la variante LGPL activa entre 91 y 110 componentes por target, y la GPL que se usa hoy en Linux, más.
- **Confianza**: Alta sobre la ausencia de los avisos; Media sobre la lista exacta de bibliotecas de los binarios de Windows y macOS, que hay que contrastar con `ffmpeg -buildconf`.
- **Causa**: el inventario de licencias se genera desde el grafo de Cargo más los componentes declarados a mano, y FFmpeg entra como una sola fila, sin desglosar lo que lleva enlazado.
- **Impacto**: las licencias BSD, MIT, Apache y similares exigen reproducir su aviso al redistribuir. Hoy se incumplen en todos los paquetes publicados, y cualquiera que compare `ffmpeg -buildconf` con `THIRD-PARTY-LICENSES.md` lo ve.
- **Corrección(es) propuesta(s)**: (recomendada) la misma de S2-04. Con la receta mínima, los avisos se reducen a cinco componentes: FFmpeg y `lame` (LGPL), y `opus`, `vorbis` y `ogg` (BSD).
- **Decisión requerida**: No
- **Prioridad**: P2
- **Diferido**, con las mismas condiciones de reapertura que S2-04, porque se corrige con el mismo cambio.

### S1 — Bajos

#### S1-01 — `--json speech denoise --version` escribe texto plano
- **Categoría**: Code Quality
- **Área/plataforma**: Contrato CLI
- **Evidencia**: `crates/denoise/src/cli.rs:646-652` (la rama de `--version` no consulta `json_mode`) y `:621-625` (`print_version` escribe por `write_out_line`).
- **Confianza**: Alta
- **Causa**: la versión del subcomando se imprime antes de cualquier decisión de formato.
- **Impacto**: un integrador que sondea con `--json` recibe en stdout algo que no puede parsear, contra la invariante de «un único envelope».
- **Corrección(es) propuesta(s)**: (recomendada) con `json_mode`, emitir `{ "version", "ffmpeg" }`; (alternativa) rechazar `--json` con `--version` como `usage_error`.
- **Decisión requerida**: No
- **Prioridad**: P2
- **Resuelto**, con una corrección distinta de las propuestas: se retiró el flag. La versión del crate interno no aporta nada al usuario, y la línea de FFmpeg pasa a la comprobación `ffmpeg` de `doctor`, que además exige la versión mínima. `speech denoise --version` sale ahora con `usage_error` (2), y lo fija una prueba golden.

#### S1-02 — `daemon status` no sale siempre con 0, contra lo documentado
- **Categoría**: Documentation
- **Área/plataforma**: Contrato CLI · daemon
- **Evidencia**: `docs/CLI/commands/DAEMON.md:16,146` y el comentario de `src/main.rs:5195` («Siempre exit 0»), frente a `src/main.rs:5196` (`effective_data_dir()?`, que puede salir con 1) y `:5213-5219` (si se agota el plazo al leer el cuerpo de `/health`, sale `daemon_unreachable` con 5).
- **Confianza**: Alta
- **Causa**: la promesa se escribió para el caso de la sonda y no cubre los errores intermedios.
- **Impacto**: un script que trata `status` como una consulta que nunca falla se rompe con un daemon lento.
- **Corrección(es) propuesta(s)**: (recomendada) tratar el plazo agotado del cuerpo como «no responde», clasificado por `observe` y con salida 0; (alternativa) documentar las salidas 1 y 5.
- **Decisión requerida**: No
- **Prioridad**: P2
- **Resuelto** con la corrección recomendada, extendida al cuerpo que no es JSON: los dos casos cuentan como un `GET` fallido. La única salida distinta de 0 es exit 1 por un error de entorno previo a la consulta, y así lo dicen el comentario del código, `docs/CLI/commands/DAEMON.md` y la tabla de salidas de `docs/CLI/CONTRACT.md`. Una prueba golden exige salida 0 y `degraded: "unresponsive"` ante un daemon propio cuyo `/health` no responde JSON.

#### S1-03 — El contrato afirma un test sobre el parser que no existe
- **Categoría**: Documentation
- **Área/plataforma**: Documentación · pruebas
- **Evidencia**: `docs/CLI/CONTRACT.md:165` («un test recorre el parser real para descubrir cuáles lo declaran»), frente a `tests/contract_conformance.rs:220-253`, que lee el texto de `struct Cli` y no recorre `Cli::command()`.
- **Confianza**: Alta
- **Causa**: la garantía real es estructural: `--json` es global en la raíz (`src/main.rs:673`). La prosa describe un mecanismo distinto del que existe.
- **Impacto**: la documentación afirma una red de seguridad mecánica que no hay. El riesgo práctico es bajo, porque la herencia global ya cubre las subacciones nuevas.
- **Corrección(es) propuesta(s)**: (recomendada) reescribir la frase para decir que `--json` es global y que todas las subacciones lo heredan; (alternativa) escribir el test que recorre `Cli::command().get_subcommands()`.
- **Decisión requerida**: No
- **Prioridad**: P2
- **Resuelto** con las dos correcciones: una prueba unitaria de `src/main.rs` construye el parser real y exige `--json` en cada subcomando hoja, y `docs/CLI/CONTRACT.md` declara `--json` global, heredado por todas las subacciones. El contrato y `docs/CLI/commands/DAEMON.md` dejaron además de afirmar que `daemon serve` no acepta `--json`, que una prueba golden ya contradecía: lo acepta y solo emite el envelope de error de un fallo de arranque.

#### S1-04 — `USAGE.md` omite `--denoise` en `speech transcribe` y `speech dub`
- **Categoría**: Documentation
- **Área/plataforma**: Documentación de usuario
- **Evidencia**: `USAGE.md:957-963` y `:1118-1126` (las listas de opciones no lo incluyen), frente a `src/main.rs:1162,1210` (el flag existe en ambos comandos) y `docs/CLI/commands/SPEECH.md:154,448`.
- **Confianza**: Alta
- **Causa**: las listas no se actualizaron al añadir el flag.
- **Impacto**: el usuario final no descubre que puede limpiar el audio antes de transcribir o doblar.
- **Corrección(es) propuesta(s)**: añadir `--denoise` a las dos listas.
- **Decisión requerida**: No
- **Prioridad**: P2
- **Resuelto**: las dos listas de `USAGE.md` incluyen `--denoise` con el texto de `docs/CLI/commands/SPEECH.md`, y la de `speech transcribe` también `--word-timestamps`, que faltaba por la misma causa.

#### S1-05 — La tabla de variables de entorno de `USAGE.md` está incompleta
- **Categoría**: Documentation
- **Área/plataforma**: Documentación de usuario
- **Evidencia**: `USAGE.md:1763-1773` lista `AVI_NO_PROGRESS`, `NO_COLOR`, `AVI_PUSH_TO_TALK_MAX_SECS`, `AVI_DAEMON_PORT`, `AVI_DATA_DIR` y `RUST_LOG`. Faltan `AVI_CACHE_DIR` (`crates/avi-shared/src/paths.rs`), `AVI_INSTALL_DIR` y `AVI_DOWNLOAD_BASE_URL`, que sí documentan `docs/CLI/CONTRACT.md` y `docs/CLI/commands/SELF.md`.
- **Confianza**: Alta
- **Causa**: la tabla de la guía de usuario no se sincronizó con el contrato.
- **Impacto**: quien quiere mover la caché de modelos (unos 3,4 GB) o aislar una instalación no encuentra la variable en la guía principal.
- **Corrección(es) propuesta(s)**: añadir las tres variables con su efecto, o remitir a la tabla del contrato.
- **Decisión requerida**: No
- **Prioridad**: P3
- **Resuelto**: la tabla añade `AVI_INSTALL_DIR`, `AVI_BIN_DIR`, `AVI_CACHE_DIR` y `AVI_DOWNLOAD_BASE_URL`, con el efecto de la tabla de reubicación de `docs/specs/LIFECYCLE.md`. Para que no se repita, una prueba de `tests/contract_conformance.rs` exige que toda variable `AVI_*` citada como literal en el código de producción esté en esa tabla o en una lista explícita de variables internas, cada una con su motivo.

#### S1-06 — No hay política de versionado escrita
- **Categoría**: Documentation
- **Área/plataforma**: Gobernanza de release
- **Evidencia**: la única mención de SemVer del repositorio, sin contar `vendor/`, es la cabecera de `CHANGELOG.md:5-6`. `docs/RELEASING.md` describe el corte, no el criterio de mayor, menor o parche.
- **Confianza**: Alta
- **Causa**: la política nunca se formalizó. El proyecto ya publicó cambios incompatibles en 0.x.
- **Impacto**: un integrador que depende de `schema_version` y de los `reason` no sabe qué cambio se considera incompatible ni cómo se anuncia.
- **Corrección(es) propuesta(s)**: (recomendada) una sección en `docs/RELEASING.md` que relacione SemVer con `CLI_SCHEMA_VERSION`, `DAEMON_SCHEMA_VERSION` y el vocabulario de `reason`.
- **Decisión requerida**: Sí. Hay que fijar qué constituye un cambio incompatible antes de 1.0.
- **Prioridad**: P2
- **Resuelto**: `docs/RELEASING.md` tiene la sección «Política de versionado». En la serie 0.x, un cambio incompatible sube el menor y uno compatible, el parche; es incompatible retirar o renombrar una clave, un flag, un comando o un `reason`, cambiar el significado de una clave y cambiar el código de salida o el `reason` de una situación existente. `schema_version` solo sube cuando cambia la forma del JSON, con el criterio que ya fijaba `docs/CLI/CONTRACT.md`, que ahora remite a la política igual que la cabecera de `CHANGELOG.md`.

#### S1-07 — El SHA-256 fijado del tarball de fuentes del motor nunca se verifica
- **Categoría**: Dependencies
- **Área/plataforma**: Cadena de suministro
- **Evidencia**: `packaging/pins.json` (`qwen_tts_engine_source_sha256`) solo se renderiza en `SOURCE-OFFER.md` (`crates/xtask/src/main.rs:917-924`). `crates/xtask/src/package.rs:446-453` construye la URL, y la puerta del corte solo comprueba que es alcanzable (`crates/xtask/src/gates.rs:35-38`). No hay descarga verificada, al contrario que con las fuentes de FFmpeg (`package.rs:361-385`).
- **Confianza**: Alta
- **Causa**: el pin se añadió para la oferta de fuente sin su verificación.
- **Impacto**: si el asset del motor se republicara con otro contenido, `SOURCE-OFFER.md` anunciaría un hash que ya no coincide y ninguna puerta lo detectaría.
- **Corrección(es) propuesta(s)**: (recomendada) descargar y verificar el tarball en la puerta del corte, con el mismo patrón que `fetch_ffmpeg_sources`.
- **Decisión requerida**: No
- **Prioridad**: P2
- **Resuelto** con la corrección recomendada: la puerta de disponibilidad de `cargo xtask cut` descarga el archivo de fuentes del motor tras la comprobación `HEAD` y verifica su SHA-256 contra `qwen_tts_engine_source_sha256`. El tarball pesa unos 310 KB, así que el corte no se encarece, y el hash fijado coincide hoy con el digest que publica GitHub. Dos pruebas sin red fijan que el contenido esperado pasa y que otro contenido falla.

#### S1-08 — `--duration 0` no se valida en `speech transcribe` ni `speech dub`
- **Categoría**: Code Quality
- **Área/plataforma**: CLI
- **Evidencia**: `src/main.rs:1832-1837` (`mic_max_secs` acepta `Some(0)`), llamado en `:3936` y `:4502`. `voice clone` sí lo rechaza como `usage_error` (`src/main.rs:2364-2368`).
- **Confianza**: Media. No se ejecutó, y el resultado probable es una grabación vacía que sale con `empty_audio`.
- **Causa**: la validación solo existe en la rama de `voice clone`.
- **Impacto**: con un 0 explícito, el mensaje y el `reason` resultan engañosos.
- **Corrección(es) propuesta(s)**: mover el rechazo de `0` a `mic_max_secs`, para que lo compartan los tres comandos.
- **Decisión requerida**: No
- **Prioridad**: P3
- **Resuelto**, un paso antes que la corrección propuesta: los tres argumentos `--duration` usan un `value_parser` común que rechaza el 0 en el parser, antes de abrir el micrófono, con un mensaje en español que `clap_rejection` traduce a `usage_error` (2). Se retiró la comprobación suelta de `voice clone`, que conserva la del tope de 30 s. Tres pruebas golden lo fijan, una por comando.

#### S1-09 — Los bootstrap no comprueban el espacio libre antes de descargar
- **Categoría**: Reliability
- **Área/plataforma**: Instalación · Linux, macOS y Windows
- **Evidencia**: `packaging/bootstrap/install.sh:171-216` y `packaging/bootstrap/install.ps1:220-247` descargan y extraen el archivo de 150 a 320 MB en el directorio temporal sin consultar el espacio. La comprobación de `setup` (`crates/avi-lifecycle/src/setup.rs:371-502`) solo cubre los modelos.
- **Confianza**: Alta
- **Causa**: el bootstrap no reutiliza ninguna sonda de espacio.
- **Impacto**: con el disco o `TEMP` llenos, el fallo llega a mitad de la extracción y el mensaje no señala el disco.
- **Corrección(es) propuesta(s)**: comprobar el espacio libre antes de descargar (`df -Pk` en sh, `DriveInfo` en PowerShell) y exigir el mínimo común de 512 MiB.
- **Decisión requerida**: No
- **Prioridad**: P3
- **Resuelto**, cubriendo también `self install` y `self update`, que escriben el mismo bundle: ambos bootstrap comprueban antes de descargar que el volumen temporal tenga 512 MiB libres, mínimo basado en el pico medido de 479 MB; en Unix, si `df` no está disponible, la guarda se omite. Los fallos de escritura reconocidos en la descarga y los fallos de extracción se clasifican como `io_error`. `self install` comprueba el volumen del programa antes de crear su staging, contra la suma de los archivos obligatorios, y rechaza con `io_error`; `self update` comprueba el doble del tamaño anunciado antes de escribir y rechaza con `io_error`. Ese doble es una estimación y no garantiza que quepa el contenido extraído. La sonda de espacio de `avi-lifecycle` se comparte con `setup`. Las pruebas cubren las guardas y una prueba de `xtask` exige el mismo mínimo en ambos scripts.

#### S1-10 — Un modelo corrupto pasa por provisionado en `setup` y en `daemon start`
- **Categoría**: Reliability
- **Área/plataforma**: Modelos · todos
- **Evidencia**: `crates/avi-store/src/lib.rs:1272-1303` (`is_provisioned` solo exige presencia y un tamaño mayor que 0); `crates/avi-lifecycle/src/setup.rs:107-115` (sale `already_provisioned`). `verify_integrity` solo la llaman `doctor` (`crates/avi-lifecycle/src/doctor.rs:681-702`) y `denoise` (`crates/denoise/src/models.rs:40-49`).
- **Confianza**: Alta
- **Causa**: es una decisión deliberada: no hashear unos 3,4 GB en cada `setup` ni en cada arranque.
- **Impacto**: si un fichero se corrompe después de descargarse, `setup` dice que no falta nada y `daemon start` falla con `startup_failed`, sin señalar la integridad. El diagnóstico exige ejecutar `doctor`, cuya indicación (`setup --force-update`) sí lo repara.
- **Corrección(es) propuesta(s)**: (recomendada) que el mensaje de `startup_failed` sugiera ejecutar `doctor`; (alternativa) verificar la integridad solo del modelo que falló al cargar.
- **Decisión requerida**: Sí. Se trata de confirmar o revisar la decisión de no hashear en `setup`.
- **Prioridad**: P3
- **Resuelto**, con la decisión de no hashear en `setup` ni en `daemon start` confirmada. La corrección propuesta estaba a medias: el fallo de carga de un motor salía como `daemon_error`, cuya indicación manda a reiniciar el daemon, que no lo repara. Ahora todo fallo de arranque no clasificado previo a estar listo sale con `startup_failed` (mismo código 1), cuya indicación revisa el entorno con `doctor` y repara los modelos corruptos con `setup --force-update`. El cambio de `reason` figura en «Cambios incompatibles» del CHANGELOG, y una prueba fija la traducción.

#### S1-11 — Artefactos sin firmar: el Cask y la descarga por navegador quedan sin cobertura
- **Categoría**: Security
- **Área/plataforma**: Distribución · Windows y macOS
- **Evidencia**: `SECURITY.md:159-186`. Los binarios no están firmados ni notarizados. Los instaladores de una línea no reciben MOTW ni cuarentena, pero «Canales no cubiertos» reconoce que la descarga por navegador y el Cask de Homebrew quedan expuestos.
- **Confianza**: Alta
- **Causa**: es una limitación conocida, sin firma de código.
- **Impacto**: el usuario de Homebrew o quien descarga con el navegador ve la advertencia de SmartScreen o Gatekeeper, y su única verificación es cotejar `SHA256SUMS.txt` a mano. Es aceptable para una versión 0.x y bloquearía una 1.0.
- **Corrección(es) propuesta(s)**: (recomendada) mantenerla para este release y planificar la firma antes de 1.0; (alternativa) retirar el Cask hasta que exista la firma.
- **Decisión requerida**: Sí. Hay que confirmar la aceptación para este release.
- **Prioridad**: P3
- **Diferido**. Se acepta para este release y para la serie 0.x: la firma es la spec «Firma de código y notarización» del goal a largo plazo de `docs/GOAL.md`, diferida porque firmar artefactos que aún cambian obligaría a rehacer el trámite. Se reabre cuando se cumplan sus condiciones de entrada: el goal inmediato cumplido, con el producto cristalizado y sin brechas conocidas de código entre los tres SO; la aprobación del proyecto por el programa SignPath OSS en Windows; y el alta de una cuenta Apple Developer en macOS.

#### S1-12 — El daemon no autentica: denegación de servicio local en un host multiusuario
- **Categoría**: Security
- **Área/plataforma**: Daemon · todos
- **Evidencia**: `crates/avi-daemon/src/lib.rs:2559-2560` (`/synthesize` y `/shutdown` sin token) y `:2627-2645` (el filtro de `Host`/`Origin` solo detiene a los navegadores). Está aceptado en `SECURITY.md:51-81`.
- **Confianza**: Alta
- **Causa**: es un diseño deliberado, que delega el control de acceso en el sistema operativo y en el bind a loopback.
- **Impacto**: en un host multiusuario, otro usuario local puede detener el daemon o consumir su CPU. No hay exposición remota.
- **Corrección(es) propuesta(s)**: (recomendada) mantenerlo documentado para este release; (alternativa) un token por instalación, guardado en un fichero legible solo por su propietario.
- **Decisión requerida**: Sí. Hay que confirmar la aceptación.
- **Prioridad**: P3
- **Descartado**. Es un riesgo aceptado y documentado, no un defecto: `SECURITY.md` («Daemon local (modo daemon)») declara que el daemon no autentica, que no hay que ejecutarlo en un host multiusuario no confiable esperando aislamiento entre usuarios, y que el apagado sin token se acepta como un DoS local de bajo impacto que el mismo usuario ya puede provocar matando el proceso.

#### S1-13 — El borrado diferido en Windows depende de `powershell.exe` bajo `SystemRoot`
- **Categoría**: Reliability
- **Área/plataforma**: Desinstalación · Windows
- **Evidencia**: `crates/avi-process/src/deferred.rs:87-95` (ruta fija `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe`).
- **Confianza**: Alta
- **Causa**: el borrado del directorio del programa, que sigue en uso por el propio proceso, se delega en Windows PowerShell.
- **Impacto**: en una máquina sin Windows PowerShell, por AppLocker o por haberlo retirado, `self uninstall` termina con `program_dir_kept` (22), y el usuario borra el directorio a mano siguiendo el mensaje.
- **Corrección(es) propuesta(s)**: (recomendada) usar `cmd.exe /c` como alternativa; (alternativa) programar el borrado con `MoveFileExW(MOVEFILE_DELAY_UNTIL_REBOOT)`.
- **Decisión requerida**: No
- **Prioridad**: P3
- **Descartado**. Es un riesgo aceptado: sin Windows PowerShell la desinstalación falla de forma explícita con `program_dir_kept` (22), completa el resto y nombra el directorio que se borra a mano, y eso ya estaba documentado en `USAGE.md`. Ninguna alternativa conserva la espera por identidad de proceso (PID más instante de creación) que impide borrar con un PID reutilizado: `cmd.exe` no puede compararla, y `MoveFileExW` solo borraría al reiniciar, con una restricción de permisos y de directorios no vacíos que no se comprobó. El motivo queda escrito en la documentación del módulo `deferred.rs`, en `docs/specs/LIFECYCLE.md` y en `USAGE.md`, para no reabrirlo sin un dato nuevo.

### S0 — Informativos

#### S0-01 — La cobertura se mide pero no tiene umbral
- **Categoría**: Testing
- **Área/plataforma**: CI
- **Evidencia**: `.circleci/config.yml:1038-1048` (`cargo llvm-cov` genera `lcov.info` como artefacto, sin `--fail-under`).
- **Confianza**: Alta
- **Causa**: el número existe y no bloquea nada.
- **Impacto**: una caída de cobertura pasa inadvertida.
- **Corrección(es) propuesta(s)**: fijar un umbral con la línea base actual.
- **Decisión requerida**: No
- **Prioridad**: P3
- **Resuelto**: `cargo llvm-cov` lleva `--fail-under-lines 75`. La línea base es el 76,47 % de líneas (6907 totales, 1625 sin cubrir) que midió `test-shared-process` en el pipeline del tag `v0.51.0`, truncada a entero y menos un punto de margen para la variación entre corridas. Se midió en ese tag porque `build-all` solo corre en tags; la primera corrida del próximo tag confirma que el umbral sigue por debajo de la cobertura real.

#### S0-02 — La tabla de flags del contrato no lista `speech denoise --version`
- **Categoría**: Documentation
- **Área/plataforma**: Documentación
- **Evidencia**: `crates/denoise/src/cli.rs:110-112` declara `-V/--version`, y `docs/CLI/CONTRACT.md:257` y la tabla de `docs/CLI/commands/SPEECH.md:106-122` no lo listan. Solo aparece en prosa, en `SPEECH.md:104`.
- **Confianza**: Alta
- **Causa**: es una omisión en la tabla.
- **Impacto**: quien enumera los flags por la documentación no lo ve.
- **Corrección(es) propuesta(s)**: añadirlo a las dos tablas, junto con la corrección de S1-01.
- **Decisión requerida**: No
- **Prioridad**: P3
- **Resuelto** al retirar el flag con S1-01: las tablas ya listan todos los flags del subcomando, y la prosa de `docs/CLI/commands/SPEECH.md` deja de mencionar `--version` y remite a la comprobación `ffmpeg` de `doctor`.

#### S0-03 — Los mínimos de SO declarados no tienen una ejecución que los respalde
- **Categoría**: Documentation
- **Área/plataforma**: Plataformas
- **Evidencia**: `README.md:46-57` y `docs/BUILD.md:102-103` declaran Windows 10 1903 o posterior y el techo de ABI de glibc, y la CI no ejecuta en esos mínimos. `doctor` no comprueba la CPU ni la RAM.
- **Confianza**: Alta
- **Causa**: los mínimos se derivan de la ABI y del manifiesto, no de una ejecución.
- **Impacto**: no hay expectativa verificada para el peor caso, por ejemplo 4 GB de RAM.
- **Corrección(es) propuesta(s)**: rotular esos mínimos como «declarados por ABI, sin validar en ejecución».
- **Decisión requerida**: No
- **Prioridad**: P3
- **Descartado**. La corrección propuesta ya está hecha: `README.md` («Requisitos») declara que la validación de extremo a extremo se hizo en Windows 11 x64, que el mínimo de Windows 10 1903 no se ha ejercitado y que `doctor` no comprueba la CPU ni la RAM, y `docs/BUILD.md` («Limitación aceptada») declara que los mínimos no se prueban en máquinas con esas versiones exactas y que un reporte de fallo reabriría la decisión.

## Resumen de hallazgos por severidad

| ID | Severidad | Prioridad | Estado |
|----|-----------|-----------|--------|
| S2-01 | S2 | P1 | Resuelto |
| S2-02 | S2 | P2 | Descartado |
| S2-03 | S2 | P1 | Resuelto |
| S2-04 | S2 | P2 | Diferido |
| S2-05 | S2 | P2 | Diferido |
| S1-01, S1-02, S1-03, S1-04 | S1 | P2 | Resuelto |
| S1-05, S1-08, S1-09, S1-10 | S1 | P3 | Resuelto |
| S1-06, S1-07 | S1 | P2 | Resuelto |
| S1-11 | S1 | P3 | Diferido |
| S1-12, S1-13 | S1 | P3 | Descartado |
| S0-01, S0-02 | S0 | P3 | Resuelto |
| S0-03 | S0 | P3 | Descartado |

## Puerta de release

La puerta de release exige resolver todos los hallazgos S4 y S3, y no hay ninguno. **Nada bloquea el release.** No queda ningún S2 pendiente: S2-01 y S2-03 están resueltos y S2-02 está descartado con la validación del mantenedor como evidencia. S2-04 y S2-05 quedan diferidos hasta antes de la versión 1.0, con sus condiciones de reapertura.

## Recomendación global de madurez

**Listo con reservas.** El núcleo es sólido y se puede verificar en el código:
- el contrato de salida está cerrado y tiene oráculos de prueba;
- el daemon solo escucha en loopback y tiene una parada unificada;
- la provisión es idempotente y verifica la integridad de los modelos;
- todas las descargas externas están fijadas por hash;
- los cuatro builds pasan por un humo automatizado.

Las reservas no ponen en riesgo los datos ni la seguridad remota. Son el cumplimiento de licencias de FFmpeg, diferido con una corrección ya decidida (S2-04 y S2-05), y deuda documental de bajo impacto.

## Orden de corrección recomendado

- **Diferidos hasta antes de la versión 1.0, o hasta su condición de reapertura (P2):** S2-04 y S2-05, con una sola corrección, la receta propia de FFmpeg.
- **Diferido hasta las condiciones de entrada de la firma de código (P3):** S1-11.
- **Cerrados:** resueltos S2-03, S1-01, S1-02, S1-03, S1-04, S1-05, S1-08 y S0-02, con la corrección del contrato de la CLI, S2-01, S1-06, S1-07, S1-10 y S0-01, con la corrección de los riesgos de release, y S1-09, con la comprobación de espacio del bundle; descartados S2-02, S1-12, S1-13 y S0-03, con su evidencia en la ficha.

## Confirmación en CI

- **S2-01:** el humo de instalación con `doctor --json` solo corre en CI. Se confirma en los jobs `build-windows-x64` y `build-macos-arm64` del pipeline del próximo tag, donde el paso de Windows (`ConvertFrom-Json`) y el compartido de Unix deben terminar en verde; si `onnx_runtime` o `ffmpeg` fallan ahí, el bundle publicado tiene el defecto que este hallazgo anticipaba.
- **S0-01:** el umbral de 75 % se midió sobre el tag `v0.51.0`, no sobre el código actual. La primera ejecución de `test-shared-process` en el próximo tag confirma que la cobertura real sigue por encima.
- **S1-07:** la puerta del corte (`cargo xtask cut`) confirma la verificación del tarball de fuentes del motor en la primera ejecución tras el cambio.
