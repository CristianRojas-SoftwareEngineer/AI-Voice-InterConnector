# Revisión: preparación para el siguiente release público de ai-voice-interconnector

Auditoría del 2026-12-04 sobre el commit `4b6cd47d` (última versión publicada: `v0.51.0`, con 9 commits posteriores). Lente: release readiness con el preset de diez dimensiones de `docs/audit/production-readiness.md`. Perfil de mantenimiento: preventivo.

## Resumen ejecutivo

El proyecto tiene una base sólida: contrato de salida estable, ciclo de vida transaccional, verificación SHA-256 de los binarios externos y humo post-build por plataforma. Pero no está listo para publicar mientras siga abierto un hallazgo S3: el instalador no configura el `PATH` en macOS con zsh (ni en fish), así que tras instalar el comando no existe en una terminal nueva. El resto son debilidades de CI, robustez ante fallos del entorno y cumplimiento, ninguna crítica.

Conteo por severidad: 0 S4, 1 S3, 11 S2, 15 S1, 5 S0.

Alcance y límites: la investigación fue de solo lectura, sin ejecutar `cargo`, `xtask` ni CI. Cada hecho sale de la lectura del código. Las hipótesis no promovidas a hallazgo figuran al final, en «Confirmación en CI». Quedó sin hacer el contraste exhaustivo de comandos y flags documentados frente a `clap` fuera de `self` y `cleanup` (`docs/CLI/CONTRACT.md`, `docs/BUILD.md` y la mayoría de `docs/CLI/commands/*.md`). Esta es la primera auditoría registrada con este preset, así que no hay historial previo.

### Índice de hallazgos

| ID | Título | Severidad | Prioridad | Área/plataforma | Decisión requerida | Estado |
|----|--------|-----------|-----------|-----------------|--------------------|--------|
| S3-01 | El instalador no configura el `PATH` en zsh (macOS) ni en fish | S3 — Alto | P0 | Instalación, macOS/Linux | Sí | Pendiente |
| S2-01 | La suite Rust solo corre en Linux x86_64 y solo al empujar un tag | S2 — Medio | P1 | CI, Windows/macOS | Sí | Pendiente |
| S2-02 | Las pruebas no activan las features `full` que se distribuyen | S2 — Medio | P1 | CI | Sí | Pendiente |
| S2-03 | El contrato de 13 assets del Release no se verifica en CI | S2 — Medio | P1 | Publicación | No | Pendiente |
| S2-04 | Salidas con código 101 fuera del contrato (argumentos no UTF-8, stdout cerrado) | S2 — Medio | P1 | CLI, todas | No | Pendiente |
| S2-05 | `self update` descarga el bundle con un plazo total de 30 s | S2 — Medio | P1 | Actualización | No | Pendiente |
| S2-06 | Fallos de disco o permisos se informan como `network_error`, sin preflight de espacio | S2 — Medio | P1 | `setup`, `self` | No | Pendiente |
| S2-07 | La integridad de los modelos se reduce a «tamaño mayor que 0» (4 de 5 sin hash) | S2 — Medio | P2 | Modelos | No | Pendiente |
| S2-08 | `setup --force-update` purga los modelos antes de descargar | S2 — Medio | P2 | `setup` | No | Pendiente |
| S2-09 | El daemon no valida `Host` ni `Origin`; `POST /shutdown` abierto a cualquier página | S2 — Medio | P2 | Daemon | Sí | Pendiente |
| S2-10 | Herramientas de CI descargadas sin hash (sccache, Ninja, PowerShell, rustup) | S2 — Medio | P2 | Cadena de suministro | No | Pendiente |
| S2-11 | Artefactos sin firmar ni notarizar; la mitigación no cubre todos los canales | S2 — Medio | P2 | Distribución | Sí | Pendiente |
| S1-01 | SIGTERM no se maneja en la CLI | S1 — Bajo | P3 | CLI, Unix | No | Pendiente |
| S1-02 | `CHANGELOG.md` sin sección `## [No publicado]` con 9 commits posteriores a `v0.51.0` | S1 — Bajo | P2 | Gobernanza | No | Pendiente |
| S1-03 | `setup --force-update` toma el lock compartido con el daemon activo | S1 — Bajo | P3 | `setup` | No | Pendiente |
| S1-04 | Daemon: estados degradados poco robustos (sonda, pidfile, reciclado, cola) | S1 — Bajo | P3 | Daemon | No | Pendiente |
| S1-05 | `speech`: orden de guardado inseguro y un sidecar corrupto bloquea el listado | S1 — Bajo | P3 | `speech` | No | Pendiente |
| S1-06 | La descarga de modelos no se reanuda | S1 — Bajo | P3 | `setup` | No | Pendiente |
| S1-07 | `install.sh` culpa a glibc cuando `/tmp` está montado `noexec` | S1 — Bajo | P3 | Instalación, Linux | No | Pendiente |
| S1-08 | El mínimo de Windows 10 1903 nunca se ejecuta en CI | S1 — Bajo | P3 | CI, Windows | No | Pendiente |
| S1-09 | El empaquetado compila sin `--locked` | S1 — Bajo | P3 | Build | No | Pendiente |
| S1-10 | El FFmpeg de macOS viene de una URL de tercero no inmutable | S1 — Bajo | P3 | Cadena de suministro | No | Pendiente |
| S1-11 | `licenses --check` y `source-offer --check` no corren en CI | S1 — Bajo | P3 | Cumplimiento | No | Pendiente |
| S1-12 | La oferta de fuentes GPL de FFmpeg en Windows y macOS es débil | S1 — Bajo | P2 | Licencias | Sí | Pendiente |
| S1-13 | `assets/audios/Voice Sampler.wav` sin procedencia ni licencia documentadas | S1 — Bajo | P3 | Licencias | Sí | Pendiente |
| S1-14 | El aviso de uso responsable de la clonación solo está en el README | S1 — Bajo | P3 | Documentación | No | Pendiente |
| S1-15 | El README no declara que Linux y macOS no están validados de extremo a extremo | S1 — Bajo | P3 | Documentación | No | Pendiente |
| S0-01 | Sin umbral de cobertura en CI (decisión de diseño declarada) | S0 — Informativo | P3 | CI | No | Pendiente |
| S0-02 | Errores de `clap` sin mapear saldrían en inglés y sin envelope (latente) | S0 — Informativo | P3 | CLI | No | Pendiente |
| S0-03 | Sin canal de soporte distinto de los issues; `SECURITY.md` sin plazo medible | S0 — Informativo | P3 | Gobernanza | No | Pendiente |
| S0-04 | `HOME` frente a `directories::UserDirs` y `AVI_INSTALL_DIR` sin recordar | S0 — Informativo | P3 | Instalación | No | Pendiente |
| S0-05 | `init_console` fija UTF-8 en la consola de Windows y no lo restaura | S0 — Informativo | P3 | Windows | No | Pendiente |

## Veredicto por dimensión

**1. Robustez de la CLI y manejo de errores.** [LISTO] en lo esencial:
- La tabla `reason` a código de salida tiene un oráculo literal con pruebas (`crates/avi-core/src/exit_codes.rs:120-191`, `:471-553`).
- Existe una única puerta de salida (`src/main.rs:1687`, `crates/avi-process/src/scratch.rs:166`).
- Los errores de `clap` se traducen a español con envelope (`src/main.rs:766-926`).
- Ctrl+C emite `interrupted` y sale con 130 (`src/main.rs:1374-1400`, `tests/cli_golden.rs:11145`).
- Las escrituras son atómicas con temporal y rename (`crates/avi-store/src/lib.rs:785-828`).
- Abiertos: S2-04, S2-06, S2-07, S1-01, S1-05, S1-06, S0-02.

**2. Contrato programático.** [LISTO]:
- Hay un único envelope por proceso (`crates/avi-core/src/json_emitter.rs:165-169`).
- stdout y stderr están separados (`src/main.rs:1507-1526`, `:1684-1696`).
- `CLI_SCHEMA_VERSION = "7"` y `DAEMON_SCHEMA_VERSION = "8"` se mantienen separadas y con pruebas de igualdad (`json_emitter.rs:23`, `:34`).
- Las respuestas del daemon se validan con `x-schema-version` (`src/main.rs:7458-7478`).
- Las pruebas de conformidad cubren los `reason` (`tests/contract_conformance.rs:501-535`).
- Abiertos: S2-04, S0-02, S0-05.

**3. Daemon.** [LISTO]:
- Escucha solo en loopback (`crates/avi-lifecycle/src/daemon_stop.rs:59`, `:150-155`; bind en `crates/avi-daemon/src/lib.rs:2882`).
- El puerto ocupado se tipa (`lib.rs:2882-2891`).
- La identidad de proceso evita matar PIDs reutilizados (`crates/avi-process/src/registry.rs:100`).
- Tres barreras impiden dos daemons a la vez: bind, `ensure_no_live_peer` y lock (`lib.rs:2945-2950`).
- La síntesis se serializa y se cancela al desconectar el cliente (`lib.rs:80`, `:524`).
- Los comandos de uso toman el lock compartido y `cleanup`/`uninstall` el exclusivo (`src/main.rs:1536-1548`, `crates/avi-lifecycle/src/cleanup.rs:767`).
- Abiertos: S2-09, S1-03, S1-04.

**4. Modelos y estado en disco.** [LISTO]:
- Los modelos se fijan por revisión de 40 caracteres (`crates/avi-shared/src/paths.rs:240-280`).
- `setup` es idempotente (`crates/avi-lifecycle/src/setup.rs:556-570`).
- Un pin nuevo se detecta como no provisionado y `prune_obsolete` retira lo obsoleto (`crates/avi-store/src/lib.rs:1159-1195`, `setup.rs:196-250`).
- Un snapshot sin ficheros críticos se borra y falla (`lib.rs:1395-1425`).
- Hay recuperación transaccional con diario (`crates/avi-lifecycle/src/transaction.rs`, `recovery.rs`).
- Existe una ruta de desaprovisionamiento con `cleanup` y `self uninstall` (`cleanup.rs:722-1000`, `uninstall.rs:296-470`).
- Abiertos: S2-06, S2-07, S2-08, S1-03, S1-06.

**5. Compatibilidad multiplataforma real.** [LISTO] salvo S3-01:
- Instalación por usuario, con aborto bajo `sudo` (`crates/avi-lifecycle/src/privileges.rs:60-81`).
- `PATH` de Windows en `HKCU` con `REG_EXPAND_SZ` conservado (`crates/avi-lifecycle/src/path_windows.rs:84`, `:162-175`).
- Rutas con `join`, no concatenadas (`crates/avi-shared/src/paths.rs:148-157`).
- XDG respetado (`paths.rs:68-75`, `:120`).
- El mínimo real de glibc es **2.28, no 2.35**: se compila en `manylinux_2_28` y se audita (`.circleci/config.yml:1357-1362`, `crates/xtask/src/deps.rs`, `packaging/bundle-manifest.json`).
- Apple Silicon se detecta con `sysctl` (`packaging/bootstrap/install.sh:141-145`).
- Abiertos: S3-01, S1-07, S1-08, S0-04.

**6. UX de instalación y desinstalación de extremo a extremo.** [LISTO] parcial:
- El instalador comprueba el checksum por nombre exacto (`install.sh:186-198`, `install.ps1:259-265`).
- Ejecuta `--version` antes de instalar (`install.sh:211-219`).
- `self update` no toca voces ni modelos: solo reemplaza el directorio de programa, con rollback por diario (`transaction.rs:1-30`).
- La desinstalación opera sobre el recibo y solo revierte lo propio (`uninstall.rs:12-25`, `path_unix.rs:169-189`).
- Abiertos: S3-01, S2-05, S2-06, S1-07, S0-04.

**7. Calidad y cobertura de pruebas.** [LISTO] en disciplina, no en alcance:
- `tests/test_classes.rs` prohíbe omisiones silenciosas.
- `crates/xtask/src/cut.rs:575-923` cubre la recuperación ante escritura parcial.
- El contrato de assets tiene pruebas (`crates/xtask/src/main.rs:1874-1920`).
- Abiertos: S2-01, S2-02, S1-08, S0-01.

**8. Documentación como producto.** [LISTO] parcial:
- No hay enlaces relativos rotos en README, USAGE, CONTRIBUTING, SECURITY, `docs/*.md` ni `docs/CLI/**` (solo se comprobaron los enlaces relativos, no anclas ni URLs).
- Los flags de `self` y `cleanup` coinciden con `clap` (`docs/CLI/commands/SELF.md:17-19`).
- `docs/GOAL.md` declara sus criterios pendientes con honestidad.
- Existen plantillas de issue, `SECURITY.md` y `CONTRIBUTING.md`.
- Abiertos: S1-02, S1-14, S1-15, S0-03. Contraste exhaustivo con `clap` pendiente.

**9. Licencias y cumplimiento.** [LISTO] con reservas:
- `LICENSE` (MPL-2.0) y `NOTICE` son coherentes.
- El empaquetado exige los cinco documentos de licencia (`crates/xtask/src/package.rs:1333-1337`).
- Los avisos de ONNX Runtime se verifican contra `packaging/notices/` (`package.rs:583-668`).
- Las fuentes GPL de FFmpeg se descargan con SHA-256 y se publican como assets (`package.rs:308-348`, `.circleci/config.yml:1350`, `:1845`; `SOURCE-OFFER.md:27-52`).
- El aviso de uso responsable existe (`README.md:31-40`).
- Abiertos: S1-11, S1-12, S1-13, S1-14.

**10. Cadena de suministro y CI.** [LISTO] en lo central:
- `Cargo.lock` versionado y `cargo fetch --locked` (`.circleci/config.yml:747`).
- Toolchain y pines validados con `pins --check` (`config.yml:532-543`).
- Imágenes Docker fijadas por digest.
- SHA-256 verificado para ONNX Runtime, FFmpeg, qwen-tts-engine y las fuentes de FFmpeg (`package.rs:448-460`, `:833`, `:1085`, `:1131`, `:348`).
- Humo post-build por plataforma y portabilidad en glibc 2.28 (`config.yml:850-879`, `:1309-1338`, `:1680-1750`).
- `publish-release` exige los 13 jobs previos (`config.yml:2092-2105`).
- Abiertos: S2-03, S2-10, S2-11, S1-09, S1-10, S1-11.

## Hallazgos por severidad

### S3 — Altos

#### S3-01 — El instalador no configura el `PATH` en zsh (macOS) ni en fish
- **Categoría**: Fiabilidad
- **Área/plataforma**: instalación; macOS (shell por defecto zsh), Linux con zsh o fish
- **Evidencia**: `crates/avi-lifecycle/src/install.rs:992-996` (`plan_path` encadena `.into_iter().next()`), `:1035-1047` (`apply_path` escribe solo ese bloque), `crates/avi-lifecycle/src/path_unix.rs:101-110` (`profile_targets` devuelve `~/.profile` primero y siempre, luego `.zshrc` o el archivo de fish). Verificado leyendo el código.
- **Confianza**: Alta en el comportamiento del código; Media en el efecto exacto en cada shell, que no se ejecutó.
- **Causa**: `plan_path` calcula la lista completa de destinos pero se queda solo con el primero, que es siempre `~/.profile`. `.zshrc`, `.bashrc` y el archivo de fish nunca se escriben, porque ninguna otra ruta llama a `write_block`. zsh no lee `~/.profile` en sesiones interactivas.
- **Impacto**: en un Mac, `~/.local/bin` no está en el `PATH` por defecto. Tras `curl | sh`, una terminal nueva responde «command not found». El instalador ya avisó de que se añadió el bloque (`install.rs:840-843`), así que el usuario no tiene pista de qué falla. Bloquea el primer uso en la plataforma por defecto del público macOS.
- **Corrección(es) propuesta(s)**:
  1. (Recomendada) Escribir el bloque en todos los destinos que `profile_targets` ya calcula y registrar cada uno en el recibo, que ya admite una lista (`PathIntegration::unix(link, blocks)`). Para fish, generar sintaxis propia: el texto de `block_text` (`path_unix.rs:52-58`) usa `case ... esac`, que fish rechaza (`path_unix.rs:108`), así que escribirlo tal cual rompería cada arranque de fish.
  2. Documentar el paso manual en el resumen de instalación. Es más barata, pero deja varado al usuario y contradice el objetivo de instalación en un comando.
- **Decisión requerida**: Sí. Hay que decidir qué archivos escribir por shell (`.zshrc` frente a `.zprofile`) y cómo expresar la ruta en fish.
- **Prioridad**: P0

### S2 — Medios

#### S2-01 — La suite Rust solo corre en Linux x86_64 y solo al empujar un tag
- **Categoría**: Testing
- **Área/plataforma**: CI; Windows y macOS
- **Evidencia**: `.circleci/config.yml:885-975` (único job de pruebas Rust, `test-shared-process`, sobre `cimg/rust`), `:889` (comentario «Corre solo en Linux x86_64»), `:1955` en adelante (`branches: ignore /.*/`). Existen unos 234 bloques `#[cfg(windows|unix|target_os)]`. Pruebas solo de Windows sin ejecución en CI: `crates/avi-process/tests/cleaner_windows.rs:7` y `crates/avi-lifecycle/tests/windows_path.rs:21`.
- **Confianza**: Alta
- **Causa**: no hay jobs `test-windows` ni `test-macos` de Rust, y el workflow no se dispara en ramas ni PR. Los jobs de Windows y macOS ejecutan solo Pester y bats sobre los instaladores.
- **Impacto**: una regresión en las ramas Windows o macOS (rutas, `PATH`, registro, limpieza de procesos) pasa la CI y solo la detectan los gates del corte local. Los binarios de esas plataformas se publican habiendo pasado compilación, auditoría de dependencias, `--version` y el humo de `self install`. Atenúa que el corte local ejecuta `run_gate_set` (`crates/xtask/src/gates.rs:32`).
- **Corrección(es) propuesta(s)**:
  1. (Recomendada) Añadir jobs de pruebas Rust para Windows y macOS al workflow de tag, con el mismo conjunto de la suite.
  2. Añadir además un workflow en ramas o PR que corra al menos la suite en Linux, para que el tag no sea la primera ejecución.
- **Decisión requerida**: Sí. Hay que decidir el coste de CI aceptable (runners de Windows y macOS son caros) y si se corre en ramas.
- **Prioridad**: P1

#### S2-02 — Las pruebas no activan las features `full` que se distribuyen
- **Categoría**: Testing
- **Área/plataforma**: CI
- **Evidencia**: `Cargo.toml:59-68` (features nativas apagadas por defecto), `.circleci/config.yml:~950` (`cargo llvm-cov --workspace` sin `--features full`), `crates/xtask/src/package.rs:1287-1293` (los builds de distribución usan `--features full`).
- **Confianza**: Alta
- **Causa**: el código bajo `native-stt`, `native-translation` y `native-denoise` se compila por primera vez en los cuatro builds de release. Además hay 96 `#[ignore]` concentrados en `crates/avi-daemon/tests/golden.rs`, `avi-stt` y `avi-translation` que requieren modelos y motor.
- **Impacto**: un error de compilación o de comportamiento en STT, traducción o denoise se descubre al empujar el tag. La cobertura del daemon en CI se reduce a pruebas sin recursos. `cargo xtask resource-gate` y el corte local ejecutan esa matriz, pero es manual y no impide el tag.
- **Corrección(es) propuesta(s)**:
  1. (Recomendada) Añadir a CI un job que compile y pruebe con `--features full` (al menos `cargo check`/`clippy`, y las pruebas que no necesitan modelos).
  2. Hacer del `resource-gate` una condición previa del tag, no solo del corte local.
- **Decisión requerida**: Sí. Hay que decidir cuánto del conjunto con modelos entra en CI y a qué coste.
- **Prioridad**: P1

#### S2-03 — El contrato de 13 assets del Release no se verifica en CI
- **Categoría**: DevOps
- **Área/plataforma**: publicación
- **Evidencia**: `crates/xtask/src/main.rs:688-760` (`expected_release_assets` y `compare_release_assets` existen y tienen pruebas en `:1874-1920`); `.circleci/config.yml:1840-1850` (`publish-release` sube por globs `ai-voice-interconnector-* ffmpeg-* install.*`). `release-assets` no aparece en `.circleci/config.yml` (comprobado con búsqueda: 0 coincidencias).
- **Confianza**: Alta
- **Causa**: la comprobación determinista del conjunto exacto de assets es un paso manual de `docs/RELEASING.md`, no un paso de la pipeline.
- **Impacto**: si falta un `ffmpeg-*buildconf` o una fuente, el Release se publica sin ese asset y nada lo detecta. `publish-metadata` genera el Cask a partir de `SHA256SUMS.txt`, que solo lista lo recolectado. Es una obligación de cumplimiento (fuentes GPL) y de instalación.
- **Corrección(es) propuesta(s)**:
  1. (Recomendada) Añadir a `publish-release` un paso final que obtenga la lista del Release publicado (`gh release view --json assets`) y la compare con `cargo xtask release-assets`.
  2. Mantenerlo como paso manual, con el riesgo de olvido que ya existe.
- **Decisión requerida**: No
- **Prioridad**: P1

#### S2-04 — Salidas con código 101 fuera del contrato
- **Categoría**: Fiabilidad
- **Área/plataforma**: CLI; todas (argumentos no UTF-8) y Windows (stdout cerrado)
- **Evidencia**: `src/main.rs:1487-1489` (`std::env::args()` antes de que `clap` vea los argumentos; verificado), `src/main.rs:1430` y `tests/cli_golden.rs:9990-10003` (el manejo de SIGPIPE y su prueba son solo Unix), `crates/avi-core/src/json_emitter.rs:191-193`, residuales `src/main.rs:804`, `:1399`, `:6917` y `crates/avi-core/src/json_emitter.rs:54`.
- **Confianza**: Alta para `env::args()`; Media para el pánico con stdout cerrado en Windows (hecho en el código, no ejecutado).
- **Causa**: `env::args()` hace pánico al iterar si cualquier argumento no es Unicode válido, y el resto del programa sí usa `args_os` (`src/main.rs:1604`, `:1639`). En Windows los `println!` y `emit_raw_json_with` hacen pánico ante un EPIPE, porque `restore_sigpipe_default` es `cfg(unix)`.
- **Impacto**: el caso de uso central son integradores por subproceso. `speech transcribe --audio "caf\xe9.wav" --json` en Linux, o `voice list | Select-Object -First 1` en PowerShell, salen con 101, sin envelope y con mensaje de pánico en inglés. 101 no está en la tabla `REASON_CODES`.
- **Corrección(es) propuesta(s)**:
  1. (Recomendada) Sustituir `std::env::args()` por `args_os()` con `to_str()` en `json_hint`, y manejar el error de escritura ante stdout cerrado también en Windows.
  2. Sustituir los `expect` residuales por salida tipada.
- **Decisión requerida**: No
- **Prioridad**: P1

#### S2-05 — `self update` descarga el bundle con un plazo total de 30 s
- **Categoría**: Fiabilidad
- **Área/plataforma**: `self update`; todas
- **Evidencia**: `crates/avi-lifecycle/src/update_fetch.rs:36` (`REQUEST_TIMEOUT_SECS = 30`, documentado como «plazo máximo de una petición HTTP completa»), `:66-70` (`.timeout(...)`), `src/main.rs:5771` (la actualización usa ese cliente). Los modelos usan otro cliente con plazo de silencio (`crates/avi-store/src/lib.rs:1054-1067`).
- **Confianza**: Media. El código es un hecho; que reqwest aplique `timeout` al cuerpo completo es su semántica documentada, no la ejecuté. El tamaño del bundle (150 a 320 MB) viene del README y no lo comprobé.
- **Causa**: un único cliente para resolver la versión y descargar el asset, con plazo total.
- **Impacto**: con el tamaño declarado hacen falta entre unos 5 y 11 MB/s sostenidos. En una conexión más lenta, `self update` falla con `network_error` y el mensaje no apunta a la causa; el reintento (`get_with_retry`, `:86-120`) solo cubre el envío y los 5xx. El bootstrap por `curl` o `Invoke-WebRequest` no tiene ese límite.
- **Corrección(es) propuesta(s)**:
  1. (Recomendada) Usar para la descarga un cliente con `connect_timeout` y `read_timeout` (plazo de silencio), como `download_http_client`, y dejar el plazo corto solo para la resolución.
  2. Subir `REQUEST_TIMEOUT_SECS`. Es más simple, pero sigue siendo un tope arbitrario.
- **Decisión requerida**: No
- **Prioridad**: P1

#### S2-06 — Fallos de disco o permisos se informan como `network_error`, sin preflight de espacio
- **Categoría**: Fiabilidad
- **Área/plataforma**: `setup`, `self install`, `self update`
- **Evidencia**: `crates/avi-lifecycle/src/setup.rs:315-322` (`map_download_failure` solo distingue rechazo del Hub de todo lo demás; verificado), `crates/avi-store/src/lib.rs:1420` y `:1513`. Una búsqueda de `available_space`, `statvfs` y `GetDiskFreeSpace` en `crates` y `src` no devolvió resultados.
- **Confianza**: Alta
- **Causa**: todo error que no sea 401, 403 o 404 se traduce a `network_error`, con consejo «reintentar puede resolverlo», y no se comprueba el espacio libre antes de descargar. El `reason` `checksum_mismatch` existe pero solo se usa en `self update`.
- **Impacto**: un disco lleno durante `setup` produce «comprueba tu conexión», y un integrador que hace backoff por el código 20 reintenta algo que los reintentos no arreglan. La instalación completa descarga varios GB de modelos.
- **Corrección(es) propuesta(s)**:
  1. (Recomendada) Comprobar el espacio libre antes de descargar y distinguir ENOSPC y permisos denegados con `reason` propio.
  2. Solo ajustar el texto del consejo. Es más barato, pero el código de salida sigue engañando a quien lo consume.
- **Decisión requerida**: No
- **Prioridad**: P1

#### S2-07 — La integridad de los modelos se reduce a «tamaño mayor que 0»
- **Categoría**: Fiabilidad
- **Área/plataforma**: modelos; todas
- **Evidencia**: `crates/avi-store/src/lib.rs:1195-1237` (`provisioning_status`), `crates/avi-shared/src/paths.rs:249`, `:257`, `:267`, `:290` (`artifact_sha256: None`; solo DPDFNet lo declara en `:278`), `src/main.rs:124-127` (cualquier error de `Qwen3TtsEngine::new` se mapea a `model_missing`).
- **Confianza**: Alta en el código; Media en el mensaje exacto ante un blob truncado, que no se ejecutó.
- **Causa**: `is_provisioned` solo comprueba existencia y longitud, y la verificación de hash se aplica únicamente a DPDFNet (`doctor.rs:665`, `denoise/src/models.rs:45`). Los modelos se fijan por revisión del Hub, pero la copia local no se revalida.
- **Impacto**: un safetensors truncado (corte de luz, antivirus) deja `setup` diciendo «nada pendiente» y la síntesis falla de forma opaca. La salida real es `setup --force-update`, que ni el mensaje ni `doctor` mencionan.
- **Corrección(es) propuesta(s)**:
  1. (Recomendada) Fijar el SHA-256 de cada artefacto en `MODEL_REVISIONS` y verificarlo en `doctor`, con un mensaje que apunte a la reparación.
  2. Hacer que `doctor` sugiera `setup --force-update` ante un fallo de carga del modelo, sin hashes.
- **Decisión requerida**: No
- **Prioridad**: P2

#### S2-08 — `setup --force-update` purga los modelos antes de descargar
- **Categoría**: Fiabilidad
- **Área/plataforma**: `setup`
- **Evidencia**: `crates/avi-lifecycle/src/setup.rs:604-621` (paso 5 `purge(store)` y paso 6 `provision`; verificado en `:605-607`).
- **Confianza**: Alta
- **Causa**: el orden es confirmar, purgar y después descargar, sin copia de seguridad ni descarga previa a un directorio temporal.
- **Impacto**: sin conexión, o con el Hub rechazando un modelo, el usuario se queda sin modelos y el daemon queda inutilizable (`MissingModel`) hasta recuperar la red. La acción es voluntaria y requiere confirmación, y los modelos son re-descargables, de ahí la severidad media.
- **Corrección(es) propuesta(s)**:
  1. (Recomendada) Descargar primero a un destino temporal y reemplazar al final, o purgar modelo a modelo tras descargar cada uno.
  2. Advertir en la confirmación de que hace falta red. Es más barato, pero no evita el daño.
- **Decisión requerida**: No
- **Prioridad**: P2

#### S2-09 — El daemon no valida `Host` ni `Origin`
- **Categoría**: Seguridad
- **Área/plataforma**: daemon; todas
- **Evidencia**: `crates/avi-daemon/src/lib.rs:2516-2560` (el router solo registra rutas y `stamp_schema_version`; sin capa de autenticación, CORS ni comprobación de `Host`), `:2491` (`shutdown_handler` solo recibe `State`) y `:2538` (`POST /shutdown`). Verificado.
- **Confianza**: Media. Que no hay validación es un hecho; la explotación desde un navegador depende de políticas del navegador (por ejemplo, restricciones sobre redes privadas) que no se probaron.
- **Causa**: el endpoint asume que loopback equivale a confianza.
- **Impacto**: `POST /shutdown` no tiene cuerpo ni extractor, y una página web podría enviarlo como petición simple, con efecto de denegación de servicio sobre la narración. Las demás rutas usan `Json<Value>`, que exige `Content-Type: application/json` y, por tanto, preflight que sin cabeceras CORS el navegador bloquea. Un ataque de DNS rebinding, sin validación de `Host`, podría llegar a las demás rutas (hipótesis).
- **Corrección(es) propuesta(s)**:
  1. (Recomendada) Rechazar las peticiones cuyo `Host` no sea `127.0.0.1:<puerto>` o `localhost:<puerto>` y las que traigan `Origin`, con un middleware común.
  2. Añadir además un token compartido en el pidfile para los clientes del propio proyecto.
- **Decisión requerida**: Sí. Hay que decidir si basta el filtrado de `Host` y `Origin` o si se añade un token (cambio de protocolo, y la política es no mantener retrocompatibilidad).
- **Prioridad**: P2

#### S2-10 — Herramientas de CI descargadas sin hash
- **Categoría**: Dependencias
- **Área/plataforma**: CI
- **Evidencia**: `.circleci/config.yml:432`, `:473` (sccache), `:518` (Ninja, solo `--version`), `:1077` (PowerShell, solo versión), `:588`, `:621`, `:646` (`rustup-init` por `curl | sh`), `:808` (bats y `gh`, con llave GPG del repositorio apt).
- **Confianza**: Alta
- **Causa**: `packaging/pins.json` fija versiones de esas herramientas pero no sus hashes, a diferencia de los bundles de FFmpeg, ONNX Runtime y qwen-tts-engine.
- **Impacto**: esas herramientas corren en los jobs que producen los artefactos publicados. Un tag reescrito en GitHub o un compromiso de `sh.rustup.rs` inyectaría código en el build.
- **Corrección(es) propuesta(s)**:
  1. (Recomendada) Añadir el SHA-256 de cada herramienta a `pins.json` y verificarlo con el mismo mecanismo de `pins --check`.
  2. Sustituir `rustup-init` por la imagen Docker fijada por digest, que ya se usa en otros jobs.
- **Decisión requerida**: No
- **Prioridad**: P2

#### S2-11 — Artefactos sin firmar ni notarizar
- **Categoría**: Seguridad
- **Área/plataforma**: distribución; Windows y macOS
- **Evidencia**: ni `.circleci/config.yml` ni `crates/xtask/src/*.rs` contienen `codesign`, `signtool`, `notariz` ni `cosign` (comprobado por búsqueda). `SECURITY.md:149-160` declara la limitación y su mitigación.
- **Confianza**: Media
- **Causa**: limitación conocida y documentada. La mitigación (los instaladores `curl` e `irm` no aplican MOTW ni cuarentena) solo cubre esos canales.
- **Impacto**: la descarga manual por navegador sigue disparando las advertencias de Gatekeeper y SmartScreen. El Cask de Homebrew instala un `.tar.gz` sin notarizar. `SHA256SUMS.txt` viaja en el mismo Release y no protege ante un compromiso de la cuenta de GitHub. Es aceptable para un release preventivo si se comunica; pasa a ser bloqueante de UX si Homebrew pasa a ser un canal principal.
- **Corrección(es) propuesta(s)**:
  1. (Recomendada) Comunicar la limitación con claridad en README y notas de release, y decidir el plan de firma para un release posterior.
  2. Firmar y notarizar en la pipeline, con coste de certificados y de mantenimiento.
- **Decisión requerida**: Sí. Hay que decidir si se asume el coste de firma ahora o se difiere.
- **Prioridad**: P2

### S1 — Bajos

#### S1-01 — SIGTERM no se maneja en la CLI
- **Categoría**: Fiabilidad
- **Área/plataforma**: CLI, Unix
- **Evidencia**: `Cargo.toml:29` (`ctrlc = "3.4"` sin la feature `termination`; verificado), `src/main.rs:1375`.
- **Confianza**: Media. La ausencia de la feature es un hecho; el efecto exacto (exit 143, sin envelope, scratch sin liberar) no se ejecutó.
- **Causa**: el único handler es el de Ctrl+C.
- **Impacto**: un orquestador que cancela con SIGTERM recibe un código no documentado y stdout sin envelope; el scratch huérfano lo barre un recorrido posterior.
- **Corrección(es) propuesta(s)**: (Recomendada) activar la feature `termination` de `ctrlc` para que SIGTERM y SIGHUP sigan el mismo camino que Ctrl+C.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-02 — `CHANGELOG.md` sin sección `## [No publicado]`
- **Categoría**: Documentación
- **Área/plataforma**: gobernanza
- **Evidencia**: `CHANGELOG.md:149` (la primera sección es `## [0.51.0]`), `docs/RELEASING.md:46-50`. `git log v0.51.0..HEAD` devuelve 9 commits, entre ellos `feat(xtask)` (`8733554f`).
- **Confianza**: Alta
- **Causa**: la curación continua de `[No publicado]` es solo procedimental. El gate de CI valida únicamente la sección de la versión ya cortada (`crates/xtask/src/main.rs:1084`, `.circleci/config.yml:1020`).
- **Impacto**: el siguiente `cargo xtask cut` promueve una sección que no existe (el comportamiento exacto no se ejecutó), y los cambios de usuario se escribirían con prisa o se perderían.
- **Corrección(es) propuesta(s)**: (Recomendada) añadir la sección con los cambios desde `v0.51.0` y, si se quiere, un check que la exija entre releases.
- **Decisión requerida**: No
- **Prioridad**: P2

#### S1-03 — `setup --force-update` toma el lock compartido con el daemon activo
- **Categoría**: Fiabilidad
- **Área/plataforma**: `setup`
- **Evidencia**: `src/main.rs:1703-1706` (`Setup` está entre los comandos de uso), `crates/avi-lifecycle/src/cleanup.rs:767` (`cleanup` sí toma el exclusivo y para el daemon).
- **Confianza**: Media. Que el lock es compartido es un hecho; el efecto (en Windows, `remove_dir_all` falla por modelo; en Unix se desvinculan ficheros abiertos) es inferido.
- **Causa**: `setup` se trata como comando de uso en lugar de operación de ciclo de vida.
- **Impacto**: purgar modelos mientras el daemon los tiene abiertos, o dos `setup` simultáneos sobre la misma caché.
- **Corrección(es) propuesta(s)**: (Recomendada) exigir el lock exclusivo y parar el daemon cuando `--force-update` purga.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-04 — Daemon: estados degradados poco robustos
- **Categoría**: Fiabilidad
- **Área/plataforma**: daemon
- **Evidencia**: `crates/avi-lifecycle/src/daemon_stop.rs:671-679`, `:746-752` (la sonda acepta cualquier 2xx de `GET /health`), `crates/avi-daemon/src/registry.rs:79-95` (un pidfile ilegible aborta el arranque), `crates/avi-daemon/src/lib.rs:524-545` (cola de síntesis sin tope). Una búsqueda de reciclado o expulsión de modelos en `crates/avi-daemon/src` y `crates/avi-tts/src` no encontró nada.
- **Confianza**: Media. Son hechos del código; los escenarios son hipotéticos.
- **Causa**: la sonda no comprueba identidad ni `x-schema-version`; no hay política de reciclado ni límite de espera.
- **Impacto**: otro servicio local en el puerto 8765 que responda 200 bloquea `daemon start`, `cleanup` y `uninstall` con `daemon_stop_failed` y un `POST /shutdown` enviado a un servicio ajeno; un `daemon.pid` de un esquema antiguo exige borrado manual; un daemon de larga vida mantiene toda la RAM de los modelos.
- **Corrección(es) propuesta(s)**: (Recomendada) validar `x-schema-version` en la sonda y tratar un pidfile ilegible como ausente con el daemon parado.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-05 — `speech`: orden de guardado inseguro y un sidecar corrupto bloquea el listado
- **Categoría**: Fiabilidad
- **Área/plataforma**: `speech`
- **Evidencia**: `crates/avi-store/src/lib.rs:822-828` (`save` escribe el sidecar y después copia el WAV), `:677` (`entry_for(...)?` aborta el recorrido), `src/main.rs:3677-3682` (`persist_cli_error` convierte el fallo en `synthesis_failed`), `:3775-3780`.
- **Confianza**: Alta en el orden; Media en el resto de efectos.
- **Causa**: si la copia del WAV falla o llega Ctrl+C entre ambos pasos, queda un `.json` huérfano o un WAV antiguo con texto nuevo; un único sidecar corrupto hace fallar `speech list` entero con `speech_metadata_corrupt`.
- **Impacto**: estado inconsistente en una ruta poco probable (disco lleno), y `speech list --json` inservible para un integrador hasta que el usuario intervenga.
- **Corrección(es) propuesta(s)**: (Recomendada) copiar el WAV primero y publicar el sidecar al final, y que el listado omita y avise de las entradas corruptas.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-06 — La descarga de modelos no se reanuda
- **Categoría**: Rendimiento
- **Área/plataforma**: `setup`
- **Evidencia**: `crates/avi-store/src/lib.rs:1313` («No reanuda: ante una descarga interrumpida vuelve a bajar el archivo completo»).
- **Confianza**: Alta
- **Causa**: el cliente no solicita rangos.
- **Impacto**: en redes inestables cada corte reinicia el fichero desde cero; Parakeet pesa unos 670 MB.
- **Corrección(es) propuesta(s)**: (Recomendada) reanudar con `Range`, o documentar la limitación.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-07 — `install.sh` culpa a glibc cuando `/tmp` está montado `noexec`
- **Categoría**: Fiabilidad
- **Área/plataforma**: instalación, Linux
- **Evidencia**: `packaging/bootstrap/install.sh:171`, `:211-219`.
- **Confianza**: Alta en la ruta; Media en el mensaje exacto.
- **Causa**: el bundle se extrae en `${TMPDIR:-/tmp}` y se ejecuta desde ahí para `--version`.
- **Impacto**: con `/tmp` en `noexec` el script atribuye el fallo a glibc, musl o 32 bits, sin mencionar `noexec` ni sugerir `TMPDIR`.
- **Corrección(es) propuesta(s)**: (Recomendada) añadir al mensaje de fallo la comprobación de `noexec` y la sugerencia de `TMPDIR`.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-08 — El mínimo de Windows 10 1903 nunca se ejecuta en CI
- **Categoría**: Testing
- **Área/plataforma**: CI, Windows
- **Evidencia**: `.circleci/config.yml:97` (`windows-server-2022-gui`), `README.md:46`.
- **Confianza**: Alta
- **Causa**: ningún job usa una imagen cercana al mínimo declarado.
- **Impacto**: el mínimo de Windows es una afirmación sin ejecución. En macOS el mínimo se audita con `minos`, y en Linux se ejecuta en glibc 2.28.
- **Corrección(es) propuesta(s)**: (Recomendada) declarar en el README que el mínimo no se prueba, o añadir una imagen antigua al humo.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-09 — El empaquetado compila sin `--locked`
- **Categoría**: DevOps
- **Área/plataforma**: build
- **Evidencia**: `crates/xtask/src/package.rs:1285-1296` (`build_args` sin `--locked`; `crates/xtask/src/main.rs:1591` sí lo usa en `metadata`).
- **Confianza**: Alta en la ausencia; el impacto es hipótesis.
- **Causa**: falta el flag.
- **Impacto**: ante un lock inconsistente, Cargo puede reescribirlo en lugar de fallar. Lo atenúa que `cargo fetch --locked` ya falla antes (`.circleci/config.yml:747`).
- **Corrección(es) propuesta(s)**: (Recomendada) añadir `--locked` a `build_args`.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-10 — El FFmpeg de macOS viene de una URL de tercero no inmutable
- **Categoría**: Dependencias
- **Área/plataforma**: macOS
- **Evidencia**: `crates/xtask/src/package.rs:296`, `SOURCE-OFFER.md:41`.
- **Confianza**: Alta
- **Causa**: se descarga de `ffmpeg.martin-riedl.de`, y el SHA-256 de `pins.json` solo protege la integridad.
- **Impacto**: si el proveedor retira ese build, el empaquetado de macOS falla durante la ventana de release. No es un riesgo de integridad.
- **Corrección(es) propuesta(s)**: (Recomendada) conservar una copia del bundle fijado en un asset propio o en la caché de CI.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-11 — `licenses --check` y `source-offer --check` no corren en CI
- **Categoría**: DevOps
- **Área/plataforma**: cumplimiento
- **Evidencia**: `.circleci/config.yml:1014` (`headers --check`), `:1020` (`changelog --check`), `:542` (`pins --check`), `:1845` (solo `source-offer --notes`); `crates/xtask/src/gates.rs:32` (`licenses` solo dentro de `run_gate_set`, el corte local), `crates/xtask/src/main.rs:567-568`. Búsqueda por texto de `licenses --check` y `source-offer --check` en `.circleci/config.yml`: 0 coincidencias.
- **Confianza**: Media. La búsqueda es textual y el check podría estar dentro de otro paso.
- **Causa**: esos checks solo están en el corte local.
- **Impacto**: un cambio de `Cargo.lock` o de `packaging/notices/` que no pase por el corte local deja `THIRD-PARTY-LICENSES.md` desfasado.
- **Corrección(es) propuesta(s)**: (Recomendada) añadir ambos checks al job de validación.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-12 — La oferta de fuentes GPL de FFmpeg en Windows y macOS es débil
- **Categoría**: Documentación
- **Área/plataforma**: licencias; Windows y macOS
- **Evidencia**: `SOURCE-OFFER.md:27-52` (fuente: el tarball upstream de FFmpeg y los `buildconf` por plataforma; binarios de Windows de Gyan y de macOS de Martin Riedl solo como enlaces a builds), `:69-74` (oferta por issue durante al menos tres años). Solo el build de Linux de BtbN tiene su tarball de fuentes asociado.
- **Confianza**: Baja
- **Causa**: las bibliotecas enlazadas por los builds de Gyan y Riedl (por ejemplo, codecs GPL) no figuran con su fuente exacta.
- **Impacto**: hipótesis de riesgo de cumplimiento: la GPL exige la fuente correspondiente. Lo mitiga la oferta escrita por issue, pero se apoya en un contacto manual. No es una prueba de incumplimiento.
- **Corrección(es) propuesta(s)**:
  1. (Recomendada) Revisar con asesoría legal si la oferta escrita basta, o incluir como asset las fuentes que cada proveedor publique para ese build.
  2. Sustituir los builds de terceros por uno propio y reproducible, con coste de mantenimiento alto.
- **Decisión requerida**: Sí
- **Prioridad**: P2

#### S1-13 — `Voice Sampler.wav` sin procedencia ni licencia documentadas
- **Categoría**: Documentación
- **Área/plataforma**: licencias
- **Evidencia**: `assets/audios/Voice Sampler.wav` existe junto a `Speech Sampler.wav`. Una búsqueda de «Voice Sampler» en `.md`, `.rs`, `.toml`, `.json` y `.yml` (sin `target/` ni `.work`) no devuelve referencias. `NOTICE:15-16` solo declara el origen de `Speech Sampler.wav`.
- **Confianza**: Media
- **Causa**: el fichero está en el repositorio sin referencia ni atribución.
- **Impacto**: si es una voz de terceros, hay un asunto de derechos sin documentar.
- **Corrección(es) propuesta(s)**: (Recomendada) documentar su procedencia en `NOTICE`, o retirarlo si no se usa.
- **Decisión requerida**: Sí. Solo el propietario sabe de dónde viene el fichero.
- **Prioridad**: P3

#### S1-14 — El aviso de uso responsable de la clonación solo está en el README
- **Categoría**: Documentación
- **Área/plataforma**: documentación
- **Evidencia**: `README.md:31-40`. Una búsqueda de `marca de agua` y `consentimiento` en `README.md`, `USAGE.md` y `docs/specs/VOICE_CLONING.md` solo encuentra el README.
- **Confianza**: Media. No verifiqué la salida de `--help` ni de `voice clone`.
- **Causa**: el aviso no se repite donde el usuario clona una voz.
- **Impacto**: el producto se instala con un comando y quien clona una voz puede no haber leído el README.
- **Corrección(es) propuesta(s)**: (Recomendada) repetir el aviso en `USAGE.md`, en `docs/specs/VOICE_CLONING.md` y en el texto de ayuda de `voice clone`.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-15 — El README no declara que Linux y macOS no están validados de extremo a extremo
- **Categoría**: Documentación
- **Área/plataforma**: documentación
- **Evidencia**: `docs/GOAL.md:205-218` reconoce la validación externa de Linux y macOS y deja los criterios 2, 3 y 9 desmarcados; una búsqueda de «validad» en `README.md` solo encuentra el enlace a `docs/MANUAL-VALIDATION.md` (`:274`).
- **Confianza**: Media
- **Causa**: la limitación vive solo en el documento de objetivos.
- **Impacto**: el usuario de Linux o macOS no sabe que esa plataforma no fue validada por el propietario en máquina real.
- **Corrección(es) propuesta(s)**: (Recomendada) declararlo en el README y en las notas del release.
- **Decisión requerida**: No
- **Prioridad**: P3

### S0 — Informativos

#### S0-01 — Sin umbral de cobertura en CI
- **Categoría**: Testing
- **Área/plataforma**: CI
- **Evidencia**: `.circleci/config.yml:~887` («Sin gate de % por diseño»); `lcov.info` se guarda como artefacto.
- **Confianza**: Alta
- **Causa**: decisión de diseño declarada.
- **Impacto**: ninguno inmediato; la cobertura de daemon y rutas de error no se protege de regresiones.
- **Corrección(es) propuesta(s)**: (Recomendada) valorar un umbral solo para los módulos críticos tras S2-01.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S0-02 — Errores de `clap` sin mapear saldrían en inglés y sin envelope
- **Categoría**: Mantenibilidad
- **Área/plataforma**: CLI
- **Evidencia**: `src/main.rs:789-806` (el conjunto `mapped` excluye `TooFewValues`, `InvalidUtf8`, `Io`, `Format`).
- **Confianza**: Media. Hoy ningún argumento declara `num_args(2..)`, así que el riesgo es latente.
- **Causa**: el mapeo es una lista cerrada.
- **Impacto**: aparecería al añadir un argumento de ese tipo.
- **Corrección(es) propuesta(s)**: (Recomendada) añadir un caso por defecto que emita `usage_error` para cualquier error de `clap`.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S0-03 — Sin canal de soporte distinto de los issues
- **Categoría**: Documentación
- **Área/plataforma**: gobernanza
- **Evidencia**: `README.md:286-289`, `.github/ISSUE_TEMPLATE/config.yml:1-5`, `SECURITY.md:35` («un plazo razonable»).
- **Confianza**: Alta
- **Causa**: proyecto de un solo mantenedor.
- **Impacto**: ninguno funcional.
- **Corrección(es) propuesta(s)**: (Recomendada) añadir un canal de soporte (Discussions) y un plazo de respuesta medible.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S0-04 — `HOME` frente a `directories::UserDirs` y `AVI_INSTALL_DIR` sin recordar
- **Categoría**: Mantenibilidad
- **Área/plataforma**: instalación
- **Evidencia**: `crates/avi-lifecycle/src/install.rs:208` (toma `HOME` y luego `USERPROFILE`), `crates/avi-shared/src/paths.rs:42-51` (usa `UserDirs`), `crates/avi-lifecycle/src/channel.rs:121-123` (`self update` sin la variable falla con `not_installed` si se instaló con `AVI_INSTALL_DIR`).
- **Confianza**: Media
- **Causa**: dos fuentes distintas para el directorio de usuario, y la raíz de instalación se lee del entorno.
- **Impacto**: error claro pero engañoso en casos poco frecuentes. `self uninstall` sí usa las raíces del recibo.
- **Corrección(es) propuesta(s)**: (Recomendada) leer la raíz de instalación del recibo en `self update`.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S0-05 — `init_console` fija UTF-8 y no lo restaura
- **Categoría**: Mantenibilidad
- **Área/plataforma**: Windows
- **Evidencia**: `crates/avi-term/src/line.rs:560-574` (`SetConsoleOutputCP` y `SetConsoleCP` a `CP_UTF8`, sin restauración).
- **Confianza**: Media. Que el cambio persista en la consola tras terminar el proceso es hipótesis.
- **Causa**: no se guarda ni se restaura la página de códigos previa.
- **Impacto**: posible efecto sobre otros programas de la misma consola heredada.
- **Corrección(es) propuesta(s)**: (Recomendada) guardar y restaurar la página de códigos al salir.
- **Decisión requerida**: No
- **Prioridad**: P3

## Orden de corrección recomendado

- **Fase 1: puerta de release (P0).** S3-01. Es el único hallazgo que impide recomendar la publicación.
- **Fase 2: robustez del contrato y de la publicación (P1).**
  - S2-03: es la corrección más barata, porque el comando `release-assets` ya existe.
  - S2-04: es un cambio puntual.
  - S2-05: separar el plazo de descarga del de resolución.
  - S2-06: preflight de espacio y `reason` propio.
  - S2-01 y S2-02: ampliar la CI. Son decisiones de coste, y conviene tomarlas antes del siguiente tag.
- **Fase 3: seguridad, integridad y cumplimiento (P2).** S2-07, S2-08, S2-09, S2-10, S2-11, S1-02 y S1-12. S2-07 y S2-08 comparten la zona de `setup` y conviene abordarlas juntas.
- **Fase 4: deuda residual (P3).** El resto de S1 y los S0. S1-01 (SIGTERM) y S1-03 (lock de `setup`) son de bajo esfuerzo.

## Puerta de release

Hallazgos que deben resolverse antes de publicar (S4 y S3):

- **S3-01**: el instalador no configura el `PATH` en zsh (macOS) ni en fish.

No hay hallazgos S4.

## Recomendación global de madurez

**No listo** mientras S3-01 siga abierto, porque la puerta de release no está vacía y el fallo afecta al primer uso en la plataforma por defecto de macOS. Con S3-01 resuelto, la recomendación pasa a **listo con reservas**. Las reservas son las debilidades de CI de S2-01 y S2-02 (Windows y macOS se publican sin la suite Rust) y la falta de comprobación de los 13 assets (S2-03). Tampoco hay validación de extremo a extremo de Linux y macOS por parte del propietario (S1-15).

## Confirmación en CI

Hallazgos ya probados por lectura de código cuyo efecto en ejecución se confirmará cuando exista el job correspondiente:

- **S2-01 y S2-02**: la primera ejecución de la suite Rust en Windows y macOS, y con `--features full`, confirmará si hay ramas rotas que hoy solo el corte local ve.
- **S2-03**: un job `release-assets` sobre el Release publicado confirmará el conjunto exacto de 13 assets.
- **S2-05**: una descarga de `self update` sobre una red limitada confirmará el efecto del plazo total.
- **S3-01**: un humo en macOS que ejecute el instalador y abra una shell zsh nueva confirmará que el comando queda en el `PATH`.

Hipótesis sin comprobar que no se promueven a hallazgo:

- Que CTranslate2 falle con rutas con acentos en Windows. El binario principal no declara manifiesto UTF-8 (solo el motor TTS lo incrusta, `docs/BUILD.md:90`), pero no se verificó el comportamiento de `ct2rs::Translator::new` (`crates/avi-translation/src/lib.rs:36`).
- Que `prune_unpinned_repos` pode repos ajenos si `HF_HUB_CACHE` cambia entre ejecuciones (`crates/avi-lifecycle/src/setup.rs:254-290`, `cleanup.rs:642`).
- Que el timeout de 1,5 s de `/transcribe` venza con audios largos o con el daemon ocupado (`src/main.rs:7048-7062`).
- Fragilidad por tiempos y puertos en las pruebas con sockets en `127.0.0.1` y los 41 usos de `sleep` y `Duration::from_millis` (`tests/cli_golden.rs`, `crates/avi-daemon/tests`).
- Que un envelope ya emitido siga a un error posterior y este se pierda (`crates/avi-core/src/json_emitter.rs:186-188`). No se encontró un handler concreto que lo provoque.
