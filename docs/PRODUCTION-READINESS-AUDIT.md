# Revisión: preparación para el siguiente release público de ai-voice-interconnector

Auditoría del 2026-12-04 sobre el commit `4b6cd47d` (última versión publicada: `v0.51.0`, con 9 commits posteriores). Lente: release readiness con el preset de diez dimensiones de `docs/audit/production-readiness.md`. Perfil de mantenimiento: preventivo.

## Resumen ejecutivo

El proyecto tiene una base sólida: contrato de salida estable, ciclo de vida transaccional, verificación SHA-256 de los binarios externos y humo post-build por plataforma. El único hallazgo S3, que el instalador no configuraba el `PATH` en macOS con zsh (ni en fish ni en bash con `~/.bash_profile`), ya está resuelto. Quedan debilidades de robustez ante fallos del entorno, de seguridad y de cumplimiento, ninguna crítica. Diez hallazgos no esconden ninguna decisión de diseño y tienen una única corrección estructural (los marcados «No» en el índice); el resto exige elegir entre alternativas reales.

Conteo por severidad (filas del índice, con los hallazgos mixtos divididos en partes): 0 S4, 1 S3, 13 S2, 19 S1, 2 S0. Por estado: 33 resueltos, 1 descartado (S1-06, con su evidencia) y 1 diferido (S1-04d, con su condición de reapertura); no queda ningún pendiente.

Alcance y límites: la investigación fue de solo lectura, sin ejecutar `cargo`, `xtask` ni CI. Cada hecho sale de la lectura del código. Las hipótesis no promovidas a hallazgo figuran al final, en «Confirmación en CI». Quedó sin hacer el contraste exhaustivo de comandos y flags documentados frente a `clap` fuera de `self` y `cleanup` (`docs/CLI/CONTRACT.md`, `docs/BUILD.md` y la mayoría de `docs/CLI/commands/*.md`). Esta es la primera auditoría registrada con este preset, así que no hay historial previo.

### Índice de hallazgos

| ID | Título | Severidad | Prioridad | Área/plataforma | Decisión requerida | Estado |
|----|--------|-----------|-----------|-----------------|--------------------|--------|
| S3-01 | El instalador no configura el `PATH` en zsh, fish ni en bash con `~/.bash_profile` | S3 — Alto | P0 | Instalación, macOS/Linux | Sí | Resuelto |
| S2-01 | La suite Rust solo corre en Linux x86_64 y solo al empujar un tag | S2 — Medio | P1 | CI, Windows/macOS | Sí | Resuelto |
| S2-02 | Las pruebas no activan las features `full` que se distribuyen | S2 — Medio | P1 | CI | Sí | Resuelto |
| S2-03 | El contrato de 13 assets del Release no se verifica en CI | S2 — Medio | P1 | Publicación | Sí | Resuelto |
| S2-04 | Salidas con código 101 y errores de `clap` fuera del contrato | S2 — Medio | P1 | CLI, todas | No | Resuelto |
| S2-05 | `self update` descarga el bundle con un plazo total de 30 s | S2 — Medio | P1 | Actualización | No | Resuelto |
| S2-06a | Los fallos de descarga se clasifican por descarte y salen como `network_error` | S2 — Medio | P1 | `setup`, `self` | No | Resuelto |
| S2-06b | No se comprueba el espacio libre antes de descargar | S2 — Medio | P2 | `setup`, `self` | Sí | Resuelto |
| S2-06c | El contrato no distingue «sin espacio» de «sin permisos» | S2 — Medio | P2 | `setup`, `self` | Sí | Resuelto |
| S2-07 | La integridad de los modelos se reduce a «tamaño mayor que 0» | S2 — Medio | P2 | Modelos | Sí | Resuelto |
| S2-08 | `setup --force-update` purga los modelos antes de descargar | S2 — Medio | P2 | `setup` | Sí | Resuelto |
| S2-09 | El daemon no valida `Host` ni `Origin` | S2 — Medio | P2 | Daemon | Sí | Resuelto |
| S2-10 | Herramientas de CI descargadas sin hash | S2 — Medio | P2 | Cadena de suministro | Sí | Resuelto |
| S2-11 | Artefactos sin firmar ni notarizar | S2 — Medio | P2 | Distribución | Sí | Resuelto |
| S1-01 | SIGTERM no se maneja en la CLI | S1 — Bajo | P3 | CLI, Unix | Sí | Resuelto |
| S1-02 | `CHANGELOG.md` sin sección `## [No publicado]` | S1 — Bajo | P2 | Gobernanza | No | Resuelto |
| S1-03 | `setup --force-update` toma el lock compartido con el daemon activo | S1 — Bajo | P3 | `setup` | No | Resuelto |
| S1-04a | La sonda del daemon acepta cualquier respuesta 2xx | S1 — Bajo | P3 | Daemon | No | Resuelto |
| S1-04b | Un pidfile ilegible aborta el arranque del daemon | S1 — Bajo | P3 | Daemon | Sí | Resuelto |
| S1-04c | El daemon no recicla los modelos cargados | S1 — Bajo | P3 | Daemon | Sí | Resuelto |
| S1-04d | La espera de síntesis del daemon no tiene tope | S1 — Bajo | P3 | Daemon | Sí | Diferido |
| S1-05 | `speech`: el guardado de una locución no es atómico | S1 — Bajo | P3 | `speech` | No | Resuelto |
| S1-06 | La descarga de modelos no se reanuda (función no implementada) | S1 — Bajo | P3 | `setup` | Sí | Descartado |
| S1-07 | `install.sh` culpa a glibc cuando `/tmp` está montado `noexec` | S1 — Bajo | P3 | Instalación, Linux | No | Resuelto |
| S1-08 | El mínimo de Windows 10 1903 nunca se ejecuta en CI | S1 — Bajo | P3 | CI, Windows | Sí | Resuelto |
| S1-09 | El empaquetado compila sin `--locked` | S1 — Bajo | P3 | Build | No | Resuelto |
| S1-10 | El FFmpeg de macOS viene de una URL de tercero no inmutable | S1 — Bajo | P3 | Cadena de suministro | Sí | Resuelto |
| S1-11 | `licenses --check` y `source-offer --check` no corren en CI | S1 — Bajo | P3 | Cumplimiento | Sí | Resuelto |
| S1-12 | La oferta de fuentes GPL de FFmpeg en Windows y macOS es débil | S1 — Bajo | P2 | Licencias | Sí | Resuelto |
| S1-13 | `Voice Sampler.wav` sin procedencia ni licencia documentadas | S1 — Bajo | P3 | Licencias | Sí | Resuelto |
| S1-14 | El aviso de uso responsable de la clonación solo está en el README | S1 — Bajo | P3 | Documentación | Sí | Resuelto |
| S1-15 | El README no declara que Linux y macOS no están validados de extremo a extremo | S1 — Bajo | P3 | Documentación | No | Resuelto |
| S1-16 | Cuatro lecturas del directorio de usuario y `AVI_INSTALL_DIR` sin recordar | S1 — Bajo | P3 | Instalación | Sí | Resuelto |
| S0-01 | Sin canal de soporte distinto de los issues | S0 — Informativo | P3 | Gobernanza | Sí | Resuelto |
| S0-02 | `init_console` y `enable_vt` cambian el estado de la consola de Windows sin restaurarlo | S0 — Informativo | P3 | Windows | Sí | Resuelto |

## Veredicto por dimensión

**1. Robustez de la CLI y manejo de errores.** [LISTO] en lo esencial:
- La tabla `reason` a código de salida tiene un oráculo literal con pruebas (`crates/avi-core/src/exit_codes.rs:120-191`, `:471-553`, `:544-575`), y un `reason` desconocido degrada a 1 (`:103-108`).
- Toda salida del proceso con código explícito pasa por `terminate` (único `process::exit` del producto, impuesto por `clippy.toml`); `exit_with_error` es uno de sus llamantes, y también `stdout_write_failed`, la política de fallo del sumidero de stdout. Quedan fuera la vuelta normal de `main` y los pánicos.
- Todo rechazo de `clap` se traduce a español: la función pura `clap_rejection` decide el `reason` y el texto de cada `ErrorKind` (`usage_error` para los de uso, `io_error` para `Io`, y la rama final obligada por `#[non_exhaustive]`), y con `--json` sale como envelope por stdout.
- Ctrl+C sale con 130 (`src/main.rs`, `install_termination_handler`, y `tests/cli_golden.rs` en la prueba de interrupción de `speech synthesize`); con `--json` emite además el envelope `interrupted`. Un lote `denoise` cancela primero de forma cooperativa y sale en la segunda pulsación. En Unix, SIGTERM y SIGHUP siguen la misma ruta y salen con 130 (S1-01); `daemon serve` queda fuera de ese handler y se apaga de forma ordenada por su cuenta.
- Las fichas y los audios de `speech`, y la publicación de voces, se preparan en temporales y se publican con `rename`; no hay `fsync`. El orden es WAV y después ficha, de modo que el peor estado intermedio es un WAV sin ficha.
- Abiertos: ninguno.

**2. Contrato programático.** [LISTO]:
- Hay un único envelope por proceso de la CLI (`crates/avi-core/src/json_emitter.rs:165-169`, `:185-188`); el daemon emite NDJSON, que es otro protocolo.
- stdout y stderr están separados (`src/main.rs:1507-1526`, `:1684-1696`); `daemon serve` imprime su aviso de escucha por stdout, por diseño (`crates/avi-daemon/src/lib.rs:2956`).
- `CLI_SCHEMA_VERSION = "7"` y `DAEMON_SCHEMA_VERSION = "8"` son constantes independientes (`json_emitter.rs:23`, `:34`), cuyos valores fija una prueba (`crates/avi-core/src/lib.rs:164-165`).
- Las respuestas de `/transcribe`, `/translate`, `/synthesize`, `/voices/clone` y `/dub` se validan con `x-schema-version` (`src/main.rs:7458-7475`; llamadas en `:7064`, `:7108`, `:7200`, `:7879` y `:8096`); `/health` y `/shutdown` no se validan.
- Las pruebas de conformidad comprueban que los `reason` emitidos están en la tabla, que los de la tabla se emiten y que el contrato los nombra (`tests/contract_conformance.rs:487-544`); cubren la presencia del literal, no que cada sitio use el código de la tabla.
- Abiertos: ninguno.

**3. Daemon.** [LISTO]:
- Escucha solo en loopback: `DEFAULT_ADDR` fija `127.0.0.1:8765` y `addr_for_port_env` solo cambia el puerto (`crates/avi-lifecycle/src/daemon_stop.rs:59`, `:150-155`; `src/main.rs:43-46`). El `bind` (`crates/avi-daemon/src/lib.rs:2882`) enlaza el `addr` que recibe, de modo que la garantía viene del llamante.
- El puerto ocupado se tipa, incluido WSAEACCES en Windows (`lib.rs:2882-2891`).
- La identidad de proceso evita matar PIDs reutilizados (`crates/avi-process/src/registry.rs:100-117`).
- Dos barreras impiden dos daemons a la vez: el `bind` del puerto (`lib.rs:2882`), que solo actúa con el mismo puerto, y `register_daemon` → `ensure_no_live_peer`, que rechaza el arranque si `daemon.pid` registra a otro daemon vivo (`lib.rs:2947-2953`; `crates/avi-daemon/src/registry.rs:56-109`). El bloqueo de ciclo de vida es compartido entre comandos de uso y no excluye a un segundo daemon: protege frente a `install`, `update`, `uninstall` y `cleanup`.
- La síntesis se serializa con `synthesis_lock` (`lib.rs:80`, `:524`) y se cancela de forma cooperativa al desconectarse el cliente (`CancelOnDrop`, `:415-421`, `:559`); el hilo de trabajo termina por su cuenta (`:474-476`).
- Los comandos de uso toman el lock compartido y `cleanup`, `uninstall`, `install`, `self update`, `doctor --repair` y `setup --force-update` el exclusivo (`src/main.rs:1549-1560`, `:1725-1735`, `crates/avi-lifecycle/src/cleanup.rs:767`, `crates/avi-lifecycle/src/setup.rs:514`). No toman lock `daemon status`, `daemon stop`, `doctor` sin `--repair`, `version`, `devices` ni los `--dry-run`.
- Abiertos: ninguno.

**4. Modelos y estado en disco.** [LISTO]:
- Los cinco modelos se fijan por revisión de 40 caracteres hexadecimales (`crates/avi-shared/src/paths.rs`, `MODEL_REVISIONS`); el código propio no valida su longitud, la valida el `hf-hub` vendorizado (`vendor/hf-hub-1.0.0/src/cache/storage.rs:114`).
- `setup` es idempotente sin `--force-update` (`crates/avi-lifecycle/src/setup.rs:531-549`); con `--force-update` vuelve a descargar sobre la copia existente, sin borrar antes, con el lock exclusivo y el daemon detenido.
- Un pin nuevo se detecta como no provisionado y `prune_obsolete` retira lo obsoleto (`crates/avi-store/src/lib.rs:1159-1190`, `:1200-1206`; `setup.rs:195-252`). La presencia es «cada fichero de `ModelPin.files` con tamaño mayor que 0» (`provisioning_status`) y la integridad la acredita `verify_integrity`, que compara cada fichero con el nombre de su blob tras cada descarga, en `doctor` y en `speech denoise` (S2-07).
- Un snapshot sin ficheros críticos se borra y falla (`lib.rs:1396-1424`).
- Hay recuperación transaccional con diario (`crates/avi-lifecycle/src/transaction.rs:7-34`, `recovery.rs:173`).
- Existe una ruta de desaprovisionamiento con `cleanup` y `self uninstall` (`cleanup.rs:722-1000`, `uninstall.rs:296-584`).
- Abiertos: ninguno.

**5. Compatibilidad multiplataforma real.** [LISTO]:
- Instalación por usuario, con aborto bajo `sudo` (`crates/avi-lifecycle/src/privileges.rs:60-81`): uid 0 con `SUDO_USER` no vacío; root sin `SUDO_USER` (contenedores) se permite, y `su` o `doas` no abortan. En Windows solo avisa (`:94-106`).
- `PATH` de Windows en `HKCU` con `REG_EXPAND_SZ` conservado (`crates/avi-lifecycle/src/path_windows.rs:84`, `:94`, `:161-196`, `:268`).
- Rutas con `join`, no concatenadas (`crates/avi-shared/src/paths.rs:148-157`).
- Se respeta `XDG_CACHE_HOME` para la caché (`crates/avi-shared/src/paths.rs:68-75`, `:479-490`) y `XDG_DATA_HOME` para los datos en Linux, a través de `directories` (`:113-129`). El directorio de programa y el del enlace quedan fijos en `~/.local/opt` y `~/.local/bin` (`:155`, `:192`).
- El mínimo real de glibc es **2.28, no 2.35**: se compila en `manylinux_2_28` (`.circleci/config.yml:1357-1362`, `:1460-1463`) y `cargo xtask package` audita todos los ELF contra los techos `GLIBC_2.28` y `GLIBCXX_3.4.21` (`crates/xtask/src/deps.rs:255-317`, `crates/xtask/src/package.rs:1661`, `packaging/bundle-manifest.json:49`, `:69`); las familias `CXXABI_` y `GCC_` no tienen techo. `docs/audit/production-readiness.md:48` todavía dice «glibc ≥ 2.35».
- Apple Silicon se detecta con `sysctl -n hw.optional.arm64` y Intel se rechaza (`packaging/bootstrap/install.sh:140-146`); si `sysctl` falla, cae al mensaje de «Mac Intel no soportado» (`:141`), un diagnóstico erróneo.
- Abiertos: ninguno.

**6. UX de instalación y desinstalación de extremo a extremo.** [LISTO] parcial:
- El instalador comprueba el checksum por nombre exacto (`install.sh:185-198`, `install.ps1:259-265`); es integridad, no autenticidad, porque `SHA256SUMS.txt` viene del mismo Release (`install.sh:182`).
- Ejecuta `--version` antes de instalar (`install.sh:211-220`, `install.ps1:284-290`).
- `self update` reemplaza el directorio de programa por transacción con diario y rollback (`crates/avi-lifecycle/src/transaction.rs:7-34`, `:138-171`). No toca las voces de usuario ni los modelos vigentes, que viven fuera de ese directorio (`docs/CLI/commands/SELF.md:135-136`). Después ejecuta `setup`, salvo con `--no-setup`: provisiona lo que el pin nuevo exija y `prune_obsolete` retira los modelos que ya no se fijan (`setup.rs:195-204`, `:556-559`).
- La desinstalación opera sobre el recibo (`uninstall.rs:22-26`) y solo quita el bloque de perfil si el final del archivo coincide exactamente con lo que se añadió (`path_unix.rs:162-189`). Si el usuario editó dentro o después del bloque, no lo toca; un perfil creado por el instalador queda vacío, no borrado.
- Abiertos: ninguno.

**7. Calidad y cobertura de pruebas.** [LISTO] en disciplina, no en alcance:
- `tests/test_classes.rs` prohíbe tres patrones concretos de omisión silenciosa en las fuentes Rust: el aviso `skip:` por stderr, `#[ignore]` sin «requiere» y `return` injustificado en puertas `require_*` (`:14-20`, `:306-336`); no detecta otras formas de omitir una prueba.
- `crates/xtask/src/cut.rs:882-932` cubre la recuperación ante escritura parcial (`cut_recovers_after_partial_write`, `cut_recovery_preserves_external_edits` y `cut_recovery_restores_when_everything_is_original`).
- El contrato de 13 assets lo verifican pruebas unitarias y `publish-release`, que lo comprueba sobre `artifacts/` antes de publicar y sobre el Release publicado después.
- El código exclusivo de macOS lo compila y prueba `test-macos`, y `clippy` con `--features full` lo ejecuta el corte.
- Abiertos: ninguno.

**8. Documentación como producto.** [LISTO] parcial:
- No hay enlaces relativos rotos en README, USAGE, CONTRIBUTING, SECURITY, `docs/*.md` ni `docs/CLI/**` (solo se comprobaron los enlaces relativos, no anclas ni URLs).
- Los flags de `self` coinciden con `clap` (`docs/CLI/commands/SELF.md:17-19`, `src/main.rs:1043-1090`); de `cleanup` (`docs/CLI/commands/CLEANUP.md:18-21`) solo se compararon `--all` y `--dry-run` (`src/main.rs:1009-1021`).
- `docs/GOAL.md` declara sus criterios pendientes con honestidad.
- Existen plantillas de issue, `SECURITY.md` y `CONTRIBUTING.md`.
- Abiertos: ninguno. Contraste exhaustivo con `clap` pendiente.

**9. Licencias y cumplimiento.** [LISTO] con reservas:
- `LICENSE` (MPL-2.0) y `NOTICE` son coherentes.
- El empaquetado exige que existan `LICENSE`, `NOTICE`, `THIRD-PARTY-LICENSES.md`, `SOURCE-OFFER.md` y `README.md` (`crates/xtask/src/package.rs:1333-1339`); no valida su contenido.
- Los avisos de ONNX Runtime se verifican contra `packaging/notices/` (`package.rs:583-668`).
- Las fuentes GPL de FFmpeg se descargan con SHA-256 y se publican como assets (`package.rs:308-348`; `.circleci/config.yml:1808` para la descarga verificada y `:1852-1853` para la publicación; `SOURCE-OFFER.md`, sección «FFmpeg 9.0.2»). La oferta declara su alcance por plataforma (S1-12): los scripts de build solo se ofrecen para los binarios de BtbN.
- El aviso de uso responsable existe (`README.md:31-40`).
- Abiertos: ninguno. La oferta para Windows y macOS sigue apoyada en un contacto manual (S1-12); si eso basta es un juicio legal del propietario.

**10. Cadena de suministro y CI.** [LISTO] en lo central:
- `Cargo.lock` está versionado y `cargo fetch --locked` (`.circleci/config.yml:738-748`) falla si el lockfile está desactualizado; la compilación posterior no repite `--locked` (`crates/xtask/src/package.rs:1285-1298`, S1-09).
- Toolchain y pines validados con `pins --check` (`config.yml:532-543`, usado en siete jobs; `crates/xtask/src/pins.rs:7-30`).
- Todas las imágenes Docker están fijadas por digest (`config.yml:895`, `:992`, `:1038`, `:1362`, `:1463`, `:1766`, `:1865`); los executors macOS y Windows se fijan por versión de imagen, no por digest.
- SHA-256 verificado para ONNX Runtime, FFmpeg, qwen-tts-engine y las fuentes de FFmpeg (`package.rs:448-458`, `:834`, `:1086`, `:1132`, `:348`); un bundle en caché con marcador igual al pin se reutiliza sin volver a hashearse (`:501`, `:859`, `:878`).
- Humo post-build por plataforma (`config.yml:850-879`, `:1309-1338`) y portabilidad en glibc 2.28 solo en Linux (`:1680-1754`); los humos de sandbox usan `--no-setup --no-modify-path`, así que no ejercitan modelos ni síntesis.
- `publish-release` exige los 14 jobs previos, incluido `test-macos`.
- Cada descarga de herramienta de la CI se verifica contra `packaging/pins.json` (`ci_tool_sha256`, `bats_commit`, `gh_keyring_fingerprint`) antes de usarse, y `pins --check` exige los hashes (S2-10).
- Abiertos: ninguno.

## Hallazgos por severidad

### S3 — Altos

#### S3-01 — El instalador no configura el `PATH` en zsh (macOS) ni en fish
- **Categoría**: Fiabilidad
- **Área/plataforma**: instalación; macOS (shell por defecto zsh), Linux con zsh o fish
- **Evidencia**: `crates/avi-lifecycle/src/install.rs:970` (`PathPlan.block_file` es un `Option<PathBuf>`; su comentario de `:966-969` justifica registrar solo el primero), `:992-996` (`plan_path` encadena `.into_iter().next()`), `:1035-1048` (`apply_path` escribe ese único bloque y construye `PathIntegration::unix(link, blocks)`), `crates/avi-lifecycle/src/path_unix.rs:92-112` (`profile_targets` devuelve `~/.profile` siempre y en primer lugar, `:101`; `.bashrc` solo si existe, `:102-105`), `:52-58` (`block_text` genera solo sintaxis POSIX con `case ... esac`). El único uso de `write_block` fuera de las pruebas es `install.rs:1036`. Verificado leyendo el código.
- **Confianza**: Alta en el comportamiento del código; Media en el efecto exacto en cada shell, que no se ejecutó (qué archivo lee cada shell es conocimiento externo, no verificado en el repositorio).
- **Causa**: el diseño del plan solo admite un archivo: `plan_path` se queda con el primer destino de `profile_targets`, que es siempre `~/.profile`, y `apply_path` solo escribe ese. `.zshrc` y el archivo de fish nunca se escriben, porque ninguna otra ruta llama a `write_block`. Además, `profile_targets` no conoce `~/.bash_profile` ni `~/.bash_login`, que en un bash de login ocultan `~/.profile`, y `block_text` es inválido en fish. zsh no lee `~/.profile`, y fish solo lee `conf.d`.
- **Impacto**: en un Mac con zsh (shell por defecto), `~/.local/bin` no está en el `PATH` por defecto y tras `curl | sh` una terminal nueva responde «command not found»; el mismo síntoma ocurre en bash de macOS con `~/.bash_profile` y en fish. El resumen previo nombra un solo archivo (`install.rs:1193-1198`) y el aviso final solo advierte de que las terminales ya abiertas no verán el `PATH` (`install.rs:840-843`), así que el usuario no tiene pista de qué falla. Bloquea el primer uso en la plataforma por defecto del público macOS.
- **Corrección(es) propuesta(s)**: no basta con «escribir en todos los destinos que `profile_targets` ya calcula». La corrección completa es:
  1. `PathPlan.block_file` pasa a una lista y `apply_path` escribe en todos los destinos.
  2. `profile_targets` incluye, para zsh, `${ZDOTDIR:-$HOME}/.zshrc`, y, para bash, el primero que exista entre `.bash_profile` y `.bash_login`, o `.profile` si no hay ninguno.
  3. `block_text`, `write_block`, `remove_block` y `block_would_be_removed` reciben la sintaxis del destino. En fish, `contains -- "$HOME/.local/bin" $PATH; or set -gx PATH "$HOME/.local/bin" $PATH` vale en cualquier versión; `fish_add_path -g` exige fish 3.2 o posterior.
  4. El resumen previo lista todos los archivos y el recibo los registra, para lo que ya admite una lista (`docs/specs/LIFECYCLE.md:310`).
  5. `self uninstall` revierte cada bloque según su sintaxis y borra el archivo propio de fish si queda vacío; hoy `remove_block` reconstruye el texto POSIX (`uninstall.rs:1021`, `path_unix.rs:175`) y, contra un archivo de fish, no lo encontraría y dejaría el bloque en disco sin error (inferencia por lectura, no ejecutada), y el simulacro dice «sin borrar el archivo» (`uninstall.rs:785`).
  6. Ajustar las pruebas que asumen un único `.profile` y la que fija la tabla de shells (`profile_targets_follow_the_shell_table`).
  - Decisiones, con la recomendación del análisis: (A) archivo de zsh: `.zshrc`, que cumple la spec y cubre el uso interactivo, frente a `.zprofile` (Terminal.app, pero no las interactivas de Linux sin login) o `.zshenv` (todas las invocaciones, pero lo usan muchos para otras cosas); (B) bash en macOS: el primero que exista entre `.bash_profile` y `.bash_login`, y `.profile` si no hay ninguno, en lugar de crear siempre `.bash_profile`; (C) sintaxis de fish: `contains || set -gx`; (D) dónde escribir: el de `$SHELL` más los archivos de arranque que ya existan, como dice la spec (`docs/specs/LIFECYCLE.md:502`), sin crear los de shells no detectadas; (E) fuente de la sintaxis al revertir: inferirla de la ruta (`conf.d/*.fish`) o registrarla en el recibo, lo que cambia el contrato de `LIFECYCLE.md:310`; (F) archivo de fish vacío tras desinstalar: borrarlo; (G) recibo ante un fallo parcial: registrar los bloques a medida que se escriben o revertir los ya escritos.
- **Comprobaciones**: instancias hermanas: bash en macOS con `~/.bash_profile` o `~/.bash_login`, que `profile_targets` nunca considera (`path_unix.rs:101-111`); el resumen previo con un solo archivo (`install.rs:1193-1198`) frente al ejemplo de dos de la spec (`docs/specs/LIFECYCLE.md:468`); el cierre no indica la línea para la sesión actual aunque la spec lo promete (`LIFECYCLE.md:516`; `install.rs:840-843` solo avisa); `install.sh` no tiene un mensaje de `PATH` propio, porque delega en `self install` (`packaging/bootstrap/install.sh:222-234`). Windows no es una instancia hermana: el `PATH` va al registro (`install.rs:1050-1064`). Con varios destinos aparece un riesgo nuevo, inferido por lectura del flujo y no probado: si fallan los destinos posteriores al primero, los bloques ya escritos quedan sin recibo y `self uninstall` no los revierte. Decisiones ocultas: A a G.
- **Decisión requerida**: Sí — elegir los archivos por shell (A, B y D), la sintaxis de fish (C), la fuente de la sintaxis al revertir (E), el destino del archivo de fish vacío (F) y el tratamiento de un fallo parcial (G).
- **Prioridad**: P0

### S2 — Medios

#### S2-01 — La suite Rust solo corre en Linux x86_64 y solo al empujar un tag
- **Categoría**: Testing
- **Área/plataforma**: CI; Windows y macOS
- **Evidencia**: `.circleci/config.yml:885-971` (`test-shared-process`, único job de pruebas Rust, `cimg/rust` en Linux x86_64, con `cargo llvm-cov --workspace` sin features en `:955`), `:888` (comentario «Corre solo en Linux x86_64: no depende del SO, duplicarlo triplicaría coste»), `:1963-1968` y los `branches: ignore /.*/` de `:1976` en adelante (`build-all` solo en tags, sin workflow de rama ni PR). `test-bootstrap-windows` (`:1050`) y `test-bootstrap-macos` (`:1121`) ejecutan solo Pester y bats. La suite completa con `--features full` solo corre en `cargo xtask cut` (`crates/xtask/src/gates.rs:22-27`, `:106-110`; `crates/xtask/src/cut.rs:535`), en el equipo del mantenedor (`docs/CI.md:61-62` documenta la suite completa de Windows como local). Hay 286 atributos externos `#[cfg(windows|unix|target_os)]` en código propio (146 `cfg(windows)`, 69 `cfg(unix)` y 30 `cfg(not(windows))`; recuento propio). Pruebas solo de Windows que ningún job de CI ejecuta: `crates/avi-process/tests/cleaner_windows.rs:7`, `crates/avi-lifecycle/tests/windows_path.rs:21` y la rama Windows de `crates/xtask/src/test_registry.rs:32`, `:90` y `:144-154`.
- **Confianza**: Alta en el estado actual. El recuento de bloques `cfg` es propio. El coste de los runners es hipótesis: el repositorio no lo cuantifica.
- **Causa**: los jobs `test-linux`, `test-windows` y `test-macos` que describía un diseño anterior ya no existían; quedaba una sola suite Rust en Linux sin features y el resto vivía en el corte local. La justificación del comentario («no depende del SO») no se sostenía con 286 bloques `cfg` por SO, y la documentación seguía describiendo las tres suites.
- **Impacto**: una regresión en las ramas Windows o macOS (rutas, `PATH`, registro, limpieza de procesos) pasaba la CI. El corte local solo cubre el SO del mantenedor y ningún entorno ejecutaba la suite Rust en macOS.
- **Corrección aplicada**: se eligió una combinación de las alternativas propuestas, con un único job nuevo.
  - `test-macos` ejecuta en cada tag la suite del workspace sin features con `nextest` y es requisito de `publish-release`, de modo que el código exclusivo de macOS se compila y se prueba antes de publicar.
  - Windows queda cubierto por el corte local, que ahora imprime al terminar el SO en el que ejecutó las pruebas; `docs/CI.md` declara esa dependencia como riesgo aceptado, junto con el de ARM64.
  - Se retiraron las descripciones de las tres suites de `CONTRIBUTING.md`, de `.circleci/config.yml` y de `docs/CI.md`.
- **Comprobaciones**: instancias hermanas corregidas: la documentación y los parámetros de la configuración que describían las tres suites, y la puerta de calidad local, que se trata en S2-02. La ausencia de un umbral de cobertura es una decisión de diseño declarada, no un defecto: no se propone ningún umbral. Queda pendiente confirmar en el siguiente tag la primera ejecución de `test-macos` y su tiempo frente a la ruta crítica.
- **Decisión requerida**: No — resuelta con `test-macos` y el corte local como dueño de Windows.
- **Prioridad**: P1

#### S2-02 — Las pruebas no activan las features `full` que se distribuyen
- **Categoría**: Testing
- **Área/plataforma**: CI
- **Evidencia**: `Cargo.toml:59-68` (features nativas apagadas por defecto; `full` las encadena), `.circleci/config.yml:955` (`cargo llvm-cov --workspace` sin `--features full`) y `:906-909` (la suite de CI no instala paquetes de sistema porque con las features nativas apagadas no compila los stacks C++), `crates/xtask/src/package.rs:1287-1293` (los cuatro builds de distribución usan `--features full`), `crates/xtask/src/gates.rs:51` (`cargo clippy --all-targets -- -D warnings`, también sin `--features full`) y `:133-153` (las dos fases de pruebas del corte local sí usan `--features full`), `docs/CI.md:61-62` (la suite completa de Windows con `full` es local). Hay 84 atributos `#[ignore]` (recuento propio; la cifra anterior de 96 era un recuento de texto que incluía comentarios), repartidos en `tests/cli_golden.rs` (45), `crates/avi-daemon/tests/golden.rs` (18), `avi-translation` (6), `avi-tts` (3), `avi-stt` (3), `denoise` (7), `src/main.rs` (1) y `crates/avi-stt/tests/benchmark_latency.rs` (1). Las líneas que mencionan `feature = "native-…"` son 64 en `crates/avi-daemon/src/lib.rs`, 41 en `src/main.rs`, 40 en `tests/cli_golden.rs`, 29 en `crates/avi-daemon/tests/golden.rs`, 22 en `avi-translation` y 9 en `avi-stt`.
- **Confianza**: Alta. Los recuentos son propios. Que `full` compile en la imagen `cimg/rust` sin un toolchain C++ adicional es hipótesis.
- **Causa**: `full` es el único conjunto que se distribuye, pero ningún job de CI lo compilaba en modo prueba ni lo lintaba: la suite de CI corre sin features por diseño. Solo `cargo xtask cut` ejecuta pruebas con `full`, en un SO, y su `clippy` tampoco lo incluía.
- **Impacto**: un error de lint en el código nativo bajo esas features solo se habría descubierto en los cuatro builds de release, que corren tras empujar el tag y compilan código de producción sin pruebas.
- **Corrección aplicada**: la alternativa D con una mejora local. `full` sigue siendo del corte local, que ya lo prueba, y `check_code_quality_gate` ejecuta ahora `clippy --all-targets` sin features y con `--features full`, con una función pura por variante y su prueba. La primera ejecución destapó solo deriva de formato en 12 archivos y ningún aviso de `clippy`, y se corrigió. No se añadió ningún job de CI con `full`, para no arrastrar la compilación C++ a la ruta del tag.
- **Comprobaciones**: instancias hermanas: las puertas solo locales de S2-01 y S1-11. Queda como divergencia aceptada, declarada en `docs/CI.md`, que las pruebas bajo `cfg(unix)` que además requieren `full` no las compila ningún entorno.
- **Decisión requerida**: No — resuelta; `full` queda en el corte local con `clippy` incluido.
- **Prioridad**: P1

#### S2-03 — El contrato de 13 assets del Release no se verifica en CI
- **Categoría**: DevOps
- **Área/plataforma**: publicación
- **Evidencia**: `crates/xtask/src/main.rs:692-707` (`expected_release_assets`) y `:713-766` (`compare_release_assets`), con pruebas en `:1874-1971`; `.circleci/config.yml:1851-1855` (`publish-release` ejecuta `gh release create` con `artifacts/ai-voice-interconnector-* artifacts/ffmpeg-* artifacts/install.sh artifacts/install.ps1 artifacts/SHA256SUMS.txt`). `release-assets` no aparece en `.circleci/config.yml` (comprobado con búsqueda: 0 coincidencias) y sí en `docs/RELEASING.md:297` y `:368`, como paso manual. El principio de publicar sin borrador está en `docs/DISTRIBUTION.md:117-120` y `docs/RELEASING.md:8`.
- **Confianza**: Alta
- **Causa**: la comprobación determinista del conjunto exacto de assets era un paso manual posterior a la publicación, no un paso de la pipeline, y `gh release create` publica directamente sin borrador.
- **Impacto**: si faltaba un `ffmpeg-*buildconf` o una fuente, el Release se publicaba sin ese asset y nada lo detectaba, mientras `install.sh` resuelve `releases/latest` y `publish-metadata` genera el Cask a partir de `SHA256SUMS.txt`, que solo lista lo recolectado. Es una obligación de cumplimiento (fuentes GPL) y de instalación.
- **Corrección aplicada**: la alternativa B. `release-assets` acepta `--dir` además de `--check`, y `publish-release` verifica los trece assets de `artifacts/` antes de `gh release create` y los del Release publicado después. Si falla la segunda verificación, el job falla y `publish-metadata`, que depende de él, no actualiza el Cask. Una prueba de contrato fija las dos verificaciones y su orden. Se respeta «sin borrador». La comprobación previa no valida lo que GitHub guarda finalmente, y de eso se encarga la posterior.
- **Comprobaciones**: instancias hermanas corregidas: `docs/RELEASING.md` y la skill `release` describen la comprobación como una confirmación de que `publish-release` pasó. Queda pendiente confirmar en el siguiente tag la primera ejecución de las dos verificaciones.
- **Decisión requerida**: No — resuelta con la alternativa B.
- **Prioridad**: P1

#### S2-04 — Salidas con código 101 y errores de `clap` fuera del contrato
- **Categoría**: Fiabilidad
- **Área/plataforma**: CLI; todas (argumentos no UTF-8, variables de entorno no UTF-8 y errores de `clap`) y Windows (stdout cerrado)
- **Evidencia**: el pre-análisis de `--json` se hacía con `std::env::args()`, que hace pánico al iterar si un argumento no es Unicode válido; el sumidero de stdout era `println!` directo, con un `expect` en el emisor de envelopes y una restauración de `SIGPIPE` solo en Unix; quedaban un `expect` al instalar el handler de Ctrl+C y otro al construir el cliente HTTP del daemon. El conjunto de `ErrorKind` mapeados excluía `TooFewValues`, `InvalidUtf8`, `Io` y `Format`, y el resto caía en un `unreachable!`.
- **Confianza**: Alta para `env::args()` y para los errores de `clap` sin mapear; Media para el pánico con stdout cerrado en Windows (hecho en el código, no ejecutado).
- **Causa**: no hay un punto único de lectura de argumentos ni de escritura a stdout, y cada sitio asume por su cuenta que la entrada es UTF-8 y que stdout acepta escrituras. Corregir solo el pre-análisis no basta: el argumento no UTF-8 llegaría a `clap`, que lo rechaza con `ErrorKind::InvalidUtf8`, un tipo fuera del conjunto mapeado, y la salida sería texto de `clap` sin envelope.
- **Impacto**: el caso de uso central son integradores por subproceso. `speech transcribe --audio "caf\xe9.wav" --json` en Linux, o `voice list | Select-Object -First 1` en PowerShell, salen con 101, sin envelope y con mensaje de pánico en inglés. 101 no figura en `crates/avi-core/src/exit_codes.rs`.
- **Corrección(es) propuesta(s)**: una única corrección estructural.
  1. Calcular `json_hint` con `args_os()` (un argumento no UTF-8 no puede ser `--json`).
  2. Crear un único sumidero de stdout fallible en `avi-term` y enrutar por él todos los `println!` de producción (17 en `src/main.rs`, más los de `avi-daemon` y `denoise`) y el emisor de envelopes. Ante cualquier error de escritura (también `ERROR_NO_DATA` en Windows, no solo `BrokenPipe`) termina por `scratch::terminate` con `io_error` (código 1, ya existente y sin reason ni código nuevos) y un aviso por stderr; no hay envelope posible porque stdout está muerto. Ignorar los errores de escritura de los `eprintln!`, siguiendo el patrón de `avi_term::line::write_err`.
  3. Hacer fallible `daemon_client` y devolver un error tipado en `ctrlc::set_handler`, en lugar de `expect`.
  4. Devolver error ante un valor no Unicode en las variables de entorno de ruta, dirección o URL, validadas una sola vez al arrancar.
  5. En `render_clap_error`, una función pura que dé `reason` y texto en español para cada `ErrorKind`, con `io_error` para `Io` y una rama final obligada por `#[non_exhaustive]`, que sustituya al `unreachable!` sin capturar `DisplayHelp` ni `DisplayVersion`.
  - Sin alternativas viables: salir en silencio ante stdout cerrado degradaría en silencio.
- **Comprobaciones**: instancias hermanas confirmadas por lectura. Escrituras a stderr con `eprintln!` en `src/main.rs:924` y `crates/avi-lifecycle/src/setup.rs:561`. Variables de entorno no UTF-8 convertidas en ausentes con `.ok()` o `unwrap_or_default` en `crates/avi-lifecycle/src/doctor.rs:80`, `install.rs:174-176`, `daemon_stop.rs:137` y `:161`, y `update_resolve.rs:117`. Decisión oculta: ninguna, porque `usage_error` (código 2) e `io_error` (código 1) ya existen en el contrato.
- **Decisión requerida**: No
- **Prioridad**: P1

#### S2-05 — `self update` descarga el bundle con un plazo total de 30 s
- **Categoría**: Fiabilidad
- **Área/plataforma**: `self update`; todas
- **Evidencia**: `crates/avi-lifecycle/src/update_fetch.rs:36` (`REQUEST_TIMEOUT_SECS = 30`, documentado como «plazo máximo de una petición HTTP completa»), `:66-70` (`.timeout(...)`), `src/main.rs:5771` (la actualización usa ese cliente) y `crates/avi-lifecycle/src/update_resolve.rs:141` (`latest_stable` recibe el mismo cliente). Los modelos usan otro cliente con plazo de silencio (`crates/avi-store/src/lib.rs:1054-1067`), con `DOWNLOAD_READ_TIMEOUT` pública (`:1044`) y `DOWNLOAD_CONNECT_TIMEOUT` privada (`:1049`). `crates/avi-lifecycle/Cargo.toml:44` declara reqwest 0.12 y `crates/avi-store/Cargo.toml:34` reqwest 0.13.
- **Confianza**: Media. El código es un hecho; que reqwest aplique `timeout` al cuerpo completo es su semántica documentada, no la ejecuté. El tamaño del bundle (150 a 320 MB) viene de `README.md:56` y no lo comprobé.
- **Causa**: un único cliente para resolver la versión y descargar el asset, con plazo de petición completa.
- **Impacto**: con el tamaño declarado hacen falta entre unos 5 y 11 MB/s sostenidos. En una conexión más lenta, `self update` falla con `network_error` y el mensaje no apunta a la causa; el reintento (`get_with_retry`, `:86-120`) solo cubre el envío y los 5xx. El bootstrap por `curl` o `Invoke-WebRequest` no tiene ese límite.
- **Corrección(es) propuesta(s)**:
  1. Construir en `update_fetch.rs` el cliente de la descarga con reqwest 0.12, con `connect_timeout` y `read_timeout` y sin plazo total. Reutilizar los valores de `avi-store` como única fuente haciendo pública `DOWNLOAD_CONNECT_TIMEOUT`, ya que `Duration` no depende de la versión de reqwest. No se puede reutilizar `avi_store::download_http_client`: devuelve un `reqwest::Client` de la versión 0.13 y `avi-lifecycle` usa la 0.12, así que son tipos distintos.
  2. Mantener un plazo total corto solo para las peticiones pequeñas (`latest_stable` y `SHA256SUMS.txt`) con un plazo por petición, lo que obliga a que `get_with_retry` reciba ese plazo como parámetro.
  3. Pruebas: un servidor local que sirve el cuerpo con pausas menores que el plazo de silencio y un total mayor que el plazo antiguo debe completar; uno que envía las cabeceras y calla debe fallar con `network_error` dentro del plazo de silencio; la resolución de la versión sigue acotada por su plazo total.
  - Descartada: subir `REQUEST_TIMEOUT_SECS`, porque sigue siendo un tope arbitrario sobre una descarga de tamaño variable.
- **Comprobaciones**: instancia hermana: un corte a mitad de cuerpo (`update_fetch.rs:412-414`) tampoco se reintenta ni se reanuda, de la misma clase que S1-06. Decisión oculta: ninguna, porque los plazos tienen precedente en `avi-store` (30 s de conexión y 60 s de silencio) y no hay reason ni dependencia nuevos.
- **Decisión requerida**: No
- **Prioridad**: P1

#### S2-06a — Los fallos de descarga se clasifican por descarte y salen como `network_error`
- **Categoría**: Fiabilidad
- **Área/plataforma**: `setup`, `self install`, `self update`
- **Evidencia**: `map_download_failure` solo distinguía el rechazo del Hub de todo lo demás, y `retry_advice` repetía el descarte en su brazo por defecto; el clasificador de `avi-store` era un `is_download_rejected` binario, el snapshot incompleto y el hash distinto salían por `bail!` sin tipo, y el contrato ya reservaba `network_error` al transporte y documentaba `io_error` y `checksum_mismatch` para estos casos.
- **Confianza**: Alta.
- **Causa**: clasificación por descarte. Todo error que no sea un rechazo del Hub sale como `network_error` con el consejo «reintentar puede resolverlo», aunque el contrato ya reserva ese `reason` al transporte y documenta `io_error` y `checksum_mismatch` para estos casos. El código incumple el contrato existente.
- **Impacto**: un disco lleno, un permiso denegado o un hash distinto durante `setup` produce «comprueba tu conexión» (código 20), y un integrador que hace backoff por ese código reintenta algo que los reintentos no arreglan.
- **Corrección(es) propuesta(s)**: errores tipados en `avi-store`, con el patrón de `avi_tts::ModelMissing` (se recupera con `downcast_ref`), y mapeo positivo en `map_download_failure` y en `retry_advice`: un hash distinto sale como `checksum_mismatch` (21), un fallo de E/S como `io_error` (1) y `network_error` queda solo para el transporte. Pruebas: E/S y permiso denegado → `io_error`; transporte → `network_error`; hash → `checksum_mismatch`; E/S en la extracción de `self update` → `io_error`.
- **Corrección aplicada**: `classify_download_failure` reconoce cada clase por su tipo, y para xet reconoce el `XetError` que `hf-hub` guarda en `HFError::Xet` y lo clasifica por su categoría: `Io` es `io_error`, `Network` y `Timeout` son `network_error` y `DataIntegrity` es `checksum_mismatch`. La hipótesis de la precondición era falsa: el error de disco de xet no es accesible por `source()`, porque `XetError::Io` guarda solo el texto. Se verificó con la CLI real y una carpeta de modelos sin permiso de escritura, en un directorio temporal aislado con las cuatro raíces reubicadas: antes salía `download_failed`, y ahora sale `io_error` (código 1); sin red sale `network_error` (código 20). No se probó un disco lleno, que exige un disco virtual y privilegios de administrador; la clase `Io` es la misma.
- **Comprobaciones**: instancias hermanas: errores de E/S de la extracción de `self update` informados como `bundle_invalid`; fallo al resolver la raíz de modelos informado como `setup_failed`; `direct_tts_engine` convierte cualquier error en `model_missing`; el brazo final `synthesis_failed` de `synthesis_cli_error` (otro contrato, no la clasificación de descargas). Decisión oculta: ninguna en esta parte, porque `io_error` ya está documentado.
- **Decisión requerida**: No
- **Prioridad**: P1

#### S2-06b — No se comprueba el espacio libre antes de descargar
- **Categoría**: Fiabilidad
- **Área/plataforma**: `setup`, `self install`, `self update`
- **Evidencia**: una búsqueda de `available_space`, `statvfs`, `GetDiskFreeSpace`, `fs2` y `fs4` en `crates` y `src` no devolvió resultados antes de la corrección. La selección completa se fija en 3 366 655 994 bytes (prueba `opening_paragraph_announces_the_total_of_the_selection` de `crates/avi-lifecycle/src/setup.rs`). `crates/avi-lifecycle/Cargo.toml` ya declaraba `libc` y `windows-sys`, este sin `Win32_Storage_FileSystem`, feature que sí activaba `crates/avi-process/Cargo.toml`.
- **Confianza**: Alta
- **Causa**: los bytes aproximados de cada modelo (`approx_bytes`) solo alimentan el aviso de tamaño; no hay ninguna comprobación previa del volumen de destino.
- **Impacto**: un disco lleno hace fallar la descarga a mitad, tras haber transferido varios GB.
- **Corrección aplicada**: alternativa A con una cota inferior y sin margen. `provision` (`crates/avi-lifecycle/src/setup.rs`), que comparten `setup`, `self install` y, a través de este, `self update`, calcula con `required_bytes` lo necesario (la suma de `approx_bytes` de los modelos pendientes no presentes y, con `--force-update`, además el mayor fichero presente de la selección) y lo compara con `free_bytes` del volumen de modelos (`libc::statvfs` en Unix y `GetDiskFreeSpaceExW` en Windows, con la feature `Win32_Storage_FileSystem` de `windows-sys`, sin dependencias nuevas). Si no cabe, devuelve `ProvisionError::InsufficientSpace` antes de transferir nada, y `setup` sale con `io_error` y `self install` con `setup_failed` de causa `io_error`, con un mensaje que nombra el volumen, el espacio necesario y el disponible. Sin `reason` nuevo, como fijó S2-06c. Pruebas: `space_shortfall_rejects_only_what_does_not_fit` (lo disponible igual a lo necesario no se rechaza), `required_bytes_counts_missing_models_and_the_largest_present_file_on_force`, `free_bytes_measures_the_nearest_existing_ancestor` e `insufficient_space_message_names_the_volume_and_both_figures`.
- **Decisión descartada**: un margen fijo. Una cota inferior solo rechaza lo que fallaría de todos modos, así que no produce falsos positivos y no obliga a fijar un número arbitrario.
- **Limitación declarada**: la cota no cubre el sobrecoste temporal de `xet`, que sigue saliendo como `io_error` a mitad de la descarga; tampoco mide el staging de `self update`, cuyo tamaño extraído no se conoce de antemano. Con `setup --force-update` la comprobación ocurre dentro de `provision`, después de la confirmación y de la parada del daemon.
- **Comprobaciones**: instancias hermanas: ninguna fuera de las rutas de `setup`, `self install` y `self update`, que pasan todas por `provision`.
- **Decisión requerida**: No — resuelta con la alternativa A, una cota inferior sin margen.
- **Prioridad**: P2

#### S2-06c — El contrato no distingue «sin espacio» de «sin permisos»
- **Categoría**: Fiabilidad
- **Área/plataforma**: `setup`, `self install`, `self update`
- **Evidencia**: `crates/avi-core/src/exit_codes.rs:28-29`, `docs/CLI/CONTRACT.md:547` (códigos 18 a 24 con variante propia), `:569` (el código 1 agrupa `io_error` con otros reasons) y `:577` (los códigos 11 a 24).
- **Confianza**: Alta
- **Causa**: el contrato solo documenta `io_error` (código 1) para los fallos de E/S, sin separar el disco lleno de los permisos.
- **Impacto**: un integrador no puede decidir por el código de salida si el remedio es liberar espacio o cambiar permisos.
- **Corrección aplicada**: alternativa A, conservar `io_error` (código 1), sin reason ni código nuevos. `docs/CLI/CONTRACT.md` declara ahora que `io_error` cubre el disco lleno y la falta de permisos, con la causa del sistema operativo en el mensaje. No hay cambio de código: S2-06a ya mapea el fallo del disco local a `io_error` (`local_io_failure_maps_to_io_error`, `crates/avi-lifecycle/src/setup.rs`; `crates/avi-store/src/lib.rs:1915`).
- **Decisión descartada**: un reason propio (B o C) quedaría parcial. El error de disco de xet llega como un `XetError` que conserva solo el texto del error de fondo (`crates/avi-store/src/lib.rs:1165-1171`), así que distinguir «lleno» de «sin permisos» exigiría comparar cadenas dependientes del sistema operativo y de su idioma, y las descargas por xet y las que no lo son se clasificarían distinto. Un reason propio solo tiene sentido con una comprobación de espacio previa a la descarga (S2-06b), que sí conoce la causa.
- **Comprobaciones**: instancias hermanas: ninguna. Esta decisión fija el mapeo de S2-06a.
- **Decisión requerida**: No — resuelta con la alternativa A, sin reason nuevo.
- **Prioridad**: P2

#### S2-07 — La integridad de los modelos se reduce a «tamaño mayor que 0»
- **Categoría**: Fiabilidad
- **Área/plataforma**: modelos; todas
- **Evidencia**: `crates/avi-store/src/lib.rs:1195-1237` (`provisioning_status`), `crates/avi-shared/src/paths.rs:231` (un único `artifact_sha256: Option` por `ModelPin`), `:249`, `:257`, `:267`, `:290` (`None`; solo DPDFNet lo declara en `:278`), `:218-220` (el comentario afirma que la integridad de los repos multiarchivo la garantizan «la revisión y el hash LFS que verifica `hf-hub`»), `crates/avi-store/src/lib.rs:1499-1504` (`verify_pinned_artifact` falla si hay más de un patrón), `crates/avi-lifecycle/src/doctor.rs:665` y `:689` (`verify(...).is_ok()` informa un fallo de hash como «falta»), `crates/denoise/src/models.rs:45`, `src/main.rs:124-127` (cualquier error de `Qwen3TtsEngine::new` se mapea a `model_missing`), `crates/avi-daemon/src/lib.rs:1412` y `:2086` (`is_provisioned` en cada petición del daemon) y `crates/avi-lifecycle/src/setup.rs:1052` (la selección completa pesa 3 366 655 994 bytes).
- **Confianza**: Alta en el código; Media en el mensaje exacto ante un blob truncado, que no se ejecutó.
- **Causa**: `is_provisioned` solo comprueba existencia y longitud. El esquema solo admitía un hash por modelo, de modo que Parakeet, los opus-mt y Qwen (multiarchivo) no podían declararlo. La premisa de `paths.rs:218-220` era falsa: el `hf-hub` vendorizado no verifica ningún hash (una búsqueda de `sha256` y `digest` en `vendor/hf-hub-1.0.0/src/repository/download.rs` no devuelve resultados).
- **Impacto**: un safetensors truncado (corte de luz, antivirus) deja `setup` diciendo «nada pendiente» y la síntesis falla de forma opaca. La salida real es `setup --force-update`, que ni el mensaje ni `doctor` mencionan.
- **Corrección aplicada**: origen B y verificación tras cada descarga, en `doctor` y en `denoise`.
  1. Origen del hash: el nombre del blob. La caché de HuggingFace nombra cada blob con el hash que el Hub asignó al contenido: el sha256 en los ficheros LFS y el sha1 de git (`blob <longitud>\0` + contenido) en los demás, como se comprobó en los diez blobs locales. `ModelStore::verify_integrity` hashea cada fichero de `ModelPin.files` del snapshot y exige que exista `blobs/<sha256>` o `blobs/<sha1>`; funciona igual con enlaces simbólicos (Unix), enlaces duros o copias (Windows), porque solo lee el contenido. No hay tabla de hashes que mantener y los cinco modelos quedan cubiertos con un único verificador, que sustituyó al mecanismo especial de DPDFNet (`artifact_sha256`, `verify_pinned_artifact`). La lista de ficheros pasó a ser el campo obligatorio `files` de `ModelPin` y `MODEL_FILE_PATTERNS` desapareció, junto con las ramas «modelo sin lista».
  2. Cuándo verificar: tras cada descarga (`ensure_downloaded`, que ante un fallo descarta el repo y sale con `checksum_mismatch`), en `doctor` y en `speech denoise`; nunca en `setup` ni en `is_provisioned`, que el daemon llama en cada petición y recorrería 3,4 GB. `doctor` informa los modelos presentes que no superan la verificación en `models.corrupt` y en la comprobación `models_intact`, con la indicación `setup --force-update`, que sí los repara; ya no se cuentan como ausentes.
  - Pruebas: `verify_integrity_accepts_a_seeded_model`, `verify_integrity_detects_a_truncated_lfs_file`, `verify_integrity_detects_an_altered_small_file` y `verify_integrity_accepts_a_git_sha1_blob` (`crates/avi-store/src/lib.rs`), `corrupt_model_is_reported_apart_from_missing` (`crates/avi-lifecycle/src/doctor.rs`) y `doctor_reports_corrupt_models_and_hints_force_update` (`tests/cli_golden.rs`). Toda fixture que siembra modelos usa un único sembrador, `avi_store::test_support::seed_model_file`, con la estructura real de la caché (blob más fichero del snapshot).
  - Descartada: que `doctor` solo sugiera `setup --force-update` ante un fallo de carga, porque trata el síntoma.
- **Garantía acotada**: el verificador acredita que el contenido coincide con el nombre del blob que el Hub asignó en la revisión fijada; no protege ante un Hub comprometido que sirva contenido y nombre coherentes (la alternativa A, una tabla embebida de hashes, sí lo haría, a costa de regenerarla en cada subida de revisión). La premisa errónea de que `hf-hub` verifica hashes se retiró del código y de la documentación.
- **Limitación heredada de S2-08**: con `setup --force-update`, un fichero que baja completo pero no coincide con el nombre de su blob se detecta después de haber sustituido la copia previa, porque el renombrado ocurre dentro del `hf-hub` vendorizado, que no se parchea; el repo se descarta y el siguiente `setup` lo descarga de nuevo.
- **Comprobaciones**: instancias hermanas: la rama de `doctor` que hashearía el fichero de DPDFNet para cualquier otro modelo con hash y la que contaba un fallo de hash como ausencia desaparecieron con el verificador único.
- **Decisión requerida**: No — resuelta con el origen B y la verificación tras cada descarga, en `doctor` y en `denoise`.
- **Prioridad**: P2

#### S2-08 — `setup --force-update` purga los modelos antes de descargar
- **Categoría**: Fiabilidad
- **Área/plataforma**: `setup`
- **Evidencia**: `run` confirmaba, purgaba la selección (`purge`, con la caché `xet` y `.locks`) en la etapa `purging` y solo después descargaba; ante un fallo de validación `ensure_downloaded` borra además el snapshot o el repo entero. El `hf-hub` vendorizado escribe cada blob en `.incomplete` y lo renombra sobre el existente al terminar (`vendor/hf-hub-1.0.0/src/repository/download.rs:552-578`, `vendor/hf-hub-1.0.0/src/xet.rs:764-793`), y con `force_download` no resuelve desde la caché (`download.rs:408-410`).
- **Confianza**: Alta.
- **Causa**: el orden confirmar, purgar y descargar no dejaba ningún estado válido si la descarga fallaba. Por la estructura de la caché del Hub, la misma revisión ocupa el mismo directorio `snapshots/<revisión>`, así que no se puede descargar al lado de la copia vieja sin usar otra caché.
- **Impacto**: sin conexión, o con el Hub rechazando un modelo, el usuario se quedaba sin modelos y el daemon quedaba inutilizable (`MissingModel`) hasta recuperar la red. La acción es voluntaria y requiere confirmación, y los modelos son re-descargables, de ahí la severidad media.
- **Corrección aplicada**: diseño A, reemplazo in situ. `setup --force-update` ya no borra nada antes de descargar: `provision` toma toda la selección como pendiente y pasa el forzado a `ModelStore::ensure_downloaded(name, force, observer)`, que lo encadena a `snapshot_download().force_download(force)` (`crates/avi-store/src/lib.rs:1402`, `crates/avi-lifecycle/src/setup.rs:348`). Desaparecen `purge`, `PurgeOutcome`, `Outcome.purge` y la etapa `purging`, y con ellos el borrado de `xet` y `.locks`, que queda para `cleanup --model`. La confirmación sigue siendo destructiva, con el párrafo «Se volverán a descargar los N modelos y se detendrá el daemon si está en marcha;». `self install` provisiona sin forzar. La prueba `forced_download_cut_midway_keeps_the_previous_file` (`crates/avi-store/tests/hf_cache_layout.rs`) corta una descarga forzada a mitad del cuerpo contra un servidor local y comprueba que el blob y el puntero previos quedan intactos; `force_update_redownloads_every_model_without_deleting_any` comprueba que cada modelo sigue en disco al empezar su descarga forzada. Con la CLI real y sin red, en un directorio temporal aislado, `setup --force-update --yes` sale con `network_error` (20) sin etapa de borrado.
- **Limitación declarada**: la garantía cubre los fallos de transporte o del disco durante la descarga, que ocurren antes del renombrado. Si un fichero baja completo pero no coincide con su SHA fijado (`checksum_mismatch`), la comprobación ocurre después de sustituir la copia previa y `ensure_downloaded` descarta el repo (`verify_files_against_blobs` en `crates/avi-store/src/lib.rs`). No deja un estado peor, porque el contenido nuevo ya no sirve; S2-07 generalizó la comprobación a todos los ficheros de todos los modelos y mantiene esta limitación, porque el renombrado ocurre dentro del `hf-hub` vendorizado.
- **Comprobaciones**: la instancia hermana, el borrado de `ensure_downloaded` ante un fallo de validación, solo afecta a contenido que ya no supera la validación: un fallo de red corta antes de validar y no borra nada. Queda fuera, con la limitación anterior.
- **Decisión requerida**: No — resuelta con la alternativa A, sin borrado de `xet` ni `.locks` y con la confirmación destructiva conservada.
- **Prioridad**: P2

#### S2-09 — El daemon no valida `Host` ni `Origin`
- **Categoría**: Seguridad
- **Área/plataforma**: daemon; todas
- **Evidencia**: `crates/avi-daemon/src/lib.rs:2516-2560` (`build_router_with_state` registra las rutas `GET /health` y `POST` en `/synthesize`, `/transcribe`, `/translate`, `/voices/clone`, `/dub` y `/shutdown`, con `DefaultBodyLimit` en las que llevan cuerpo; su única capa común es `stamp_schema_version`, `:2557-2560`), `:2491` (`shutdown_handler` solo recibe `State`) y `:2538` (`POST /shutdown`). `crates/avi-daemon/Cargo.toml:50-51` (`tower` solo como dependencia de pruebas, y ningún `Cargo.toml` declara `tower-http` ni CORS), `SECURITY.md:49-58` (acepta el riesgo de un `/shutdown` sin token, y `:56-58` rechaza introducir un secreto) y `:63-69` (el motor residente de TTS tampoco tiene autenticación).
- **Confianza**: Media. Que no hay validación es un hecho; la explotación desde un navegador depende de políticas del navegador (por ejemplo, restricciones sobre redes privadas) que no se probaron.
- **Causa**: el router no tiene ninguna capa que valide `Host` u `Origin`, porque el endpoint asume que loopback equivale a confianza. `SECURITY.md:49-58` solo analiza a otros procesos locales y no a páginas web ni a DNS rebinding.
- **Impacto**: `POST /shutdown` no tiene cuerpo ni extractor, así que una página web podría enviarlo como petición simple y apagar el daemon y el residente, con efecto de denegación de servicio sobre la narración. Las demás rutas usan `Json<Value>`, que exige `Content-Type: application/json` y, por tanto, preflight que sin cabeceras CORS el navegador bloquea (comportamiento de `axum`, no ejecutado aquí). Un ataque de DNS rebinding, sin validación de `Host`, dejaría la página en el mismo origen y podría llegar a las demás rutas, incluidas la síntesis y `/voices/clone` (hipótesis).
- **Corrección aplicada** (commit `8db702fb`): alternativa A. `reject_foreign_origin` (`crates/avi-daemon/src/lib.rs:2627`) es una capa común delante de todas las rutas que responde `403` con `reason` `request_origin_rejected` (código 1) a toda petición sin cabecera `Host`, con un `Host` que no es `127.0.0.1`, `localhost` ni `[::1]` (con cualquier puerto: el router no conoce el suyo, y lo que cierra el DNS rebinding es que el nombre de un sitio ajeno no pase) o con cabecera `Origin`. Va dentro del sello `x-schema-version`, así que sus rechazos también llevan la cabecera. Sin cambio de protocolo ni de `DAEMON_SCHEMA_VERSION`. Pruebas: `loopback_hosts_are_recognised`, `foreign_host_is_rejected_with_403`, `request_with_origin_is_rejected`, `request_without_host_is_rejected`, `loopback_hosts_reach_the_handlers` y `shutdown_from_a_foreign_origin_does_not_stop_the_daemon` (`crates/avi-daemon/src/lib.rs:4445-4529`). `SECURITY.md` documenta la defensa y `docs/CLI/CONTRACT.md` y `docs/CLI/commands/DAEMON.md` el reason; la fila del código 1 del contrato lo lista.
- **Decisión descartada**: un token en `daemon.pid` (B y C) cambiaría el protocolo y revertiría la decisión por escrito de `SECURITY.md`; la defensa frente a otros procesos locales sigue sin cubrirse y está aceptada en el modelo de amenaza.
- **Comprobaciones**: instancias hermanas: el motor residente de TTS escucha en un puerto efímero sin autenticación (`crates/avi-tts/src/lib.rs`); es un binario externo y no se corrige en este repositorio. Los clientes del propio proyecto, `daemon_stop` y el cliente `reqwest` de `src/main.rs`, envían `Host` de loopback y nunca `Origin`.
- **Decisión requerida**: No — resuelta con la alternativa A.
- **Prioridad**: P2

#### S2-10 — Herramientas de CI descargadas sin hash
- **Categoría**: Dependencias
- **Área/plataforma**: CI
- **Evidencia**: `.circleci/config.yml:432` y `:473` (sccache), `:518` (Ninja, solo `--version`), `:1077` (PowerShell, solo versión), `:588` y `:646` (`curl sh.rustup.rs | sh`), `:621` (`rustup-init.exe` por `Invoke-WebRequest`, sin hash), `:808` (llave de `gh` por `wget`), `:835` (bats por `git clone` de un tag mutable), `:1101` (Pester por versión desde PSGallery), `:1138` y `:1585` (`brew install` sin pin) y `:77-84` (el comentario de `nextest_pin` dice que se instala desde el asset oficial, pero ningún paso instala nextest: una búsqueda de `nextest` en el config solo devuelve `:77-83` y `:892-893`). `packaging/pins.json:24-28` fija `sccache`, `ninja`, `bats`, `pwsh` y `pester` solo como versión, y `crates/xtask/src/pins.rs:1-12` declara que `pins --check` solo compara los parámetros `_pin` con el JSON: no verifica ninguna descarga.
- **Confianza**: Alta
- **Causa**: `packaging/pins.json` fija versiones de esas herramientas pero no sus hashes, a diferencia de los bundles de FFmpeg, ONNX Runtime y qwen-tts-engine, y `pins --check` no verifica descargas.
- **Impacto**: esas herramientas corren en los jobs que producen los artefactos publicados. Un tag reescrito en GitHub o un compromiso de `sh.rustup.rs` inyectaría código en el build.
- **Corrección aplicada**: los hashes viven en `packaging/pins.json` y los verifica cada paso de la CI en línea, en el mismo paso que la descarga, porque sccache y rustup se instalan antes de que exista `xtask`.
  1. `Pins` (`crates/avi-shared/src/pins.rs`) ganó `rustup` (versión, con su parámetro espejo `rustup_pin`), `ci_tool_sha256` (SHA-256 indexado por la URL exacta de descarga, el único nombre que identifica el asset sin ambigüedad: `ninja-win.zip` y `rustup-init` no llevan versión en el nombre), `bats_commit` y `gh_keyring_fingerprint`. `cargo xtask pins --check` deriva de las versiones el conjunto exacto de URL y falla ante un hash ausente, sobrante o mal formado, y ante un commit o una huella mal formados.
  2. sccache, Ninja, PowerShell, `cargo-nextest` y `rustup-init` se descargan, se comprueban con `sha256sum -c`, `shasum -a 256 -c` o `Get-FileHash` y solo entonces se extraen o ejecutan. `rustup` se instala con el `rustup-init` verificado de la ruta versionada de `static.rust-lang.org` (Linux x64 y arm64, macOS y Windows), no con `curl | sh`. sccache se instala siempre en la versión fijada: sin atajo de «ya existe» y fuera de `~/.cargo/bin` en Windows, que viaja en la caché del toolchain.
  3. bats se clona por su tag y aborta si `git rev-parse HEAD` difiere de `bats_commit`; la llave de `gh` se descarga a un fichero y solo se instala, y solo esa llave, si contiene la huella `gh_keyring_fingerprint`.
  4. El paso común `cache_root` escribe `.ci-tools-sha256` con los hashes, el commit y la huella, y las claves de caché de toolchain, pwsh y bats incluyen su checksum: ninguna caché permite saltarse un cambio de hash.
  5. Cada hash salió de descargar el asset oficial a un directorio temporal fuera del repositorio y contrastarlo con la suma que publica su proyecto: el `.sha256` de sccache y de rustup, y el `hashes.sha256` de PowerShell, que coincidieron. Ninja y `cargo-nextest` no publican suma, y su hash declara la confianza en el primer uso. La huella de `gh` es la que GitHub CLI publica en `docs/install_linux.md` y coincide con la de la llave descargada; esa llave contiene además una anterior ya caducada, que no se instala. El `bats_commit` es el commit al que apunta el tag `v1.14.0` (desreferenciado con `git ls-remote`).
  - Aceptado sin hash propio: Pester, porque las versiones de PSGallery son inmutables y la importación con `-RequiredVersion` falla en el paso de ejecución si no es la fijada, y `brew`, porque Homebrew verifica los hashes de sus bottles. La descripción de `pester_pin` decía que el paso de instalación abortaba si la importación no coincidía, y no lo hacía; se corrigió.
  - Corrección sobre nextest: el hallazgo afirmaba que ningún paso instala `cargo-nextest`; `test-macos` sí lo instala con el asset oficial `universal-apple-darwin` (`nextest_pin`), que ahora se verifica por hash.
  - Descartada: sustituir `rustup-init` por una imagen Docker fijada por digest, porque los jobs de Windows y macOS no usan imágenes Docker.
- **Confirmación en CI pendiente de ejecución**: los pasos de la CI no se ejecutaron en CircleCI; los hashes, la huella y la lógica de extracción (`sed`, `awk`, `gpg`) se comprobaron localmente contra los assets oficiales. La primera ejecución del pipeline en el próximo tag confirma las descargas verificadas.
- **Comprobaciones**: instancias hermanas: bats, Pester, `gh`, `brew` y el comentario de `nextest_pin`, tratadas arriba. Lo que ya estaba bien: `cargo install cargo-llvm-cov --locked` y los bundles de ORT, FFmpeg y el motor, que se verifican en `crates/xtask/src/package.rs`.
- **Decisión requerida**: No — resuelta con los hashes en `packaging/pins.json`, verificación en línea y el criterio anterior para `gh`, Pester y `brew`.
- **Prioridad**: P2

#### S2-11 — Artefactos sin firmar ni notarizar
- **Categoría**: Seguridad
- **Área/plataforma**: distribución; Windows y macOS
- **Evidencia**: ni `.circleci/config.yml` ni `crates/xtask/src` ni `packaging/` contienen `codesign`, `signtool`, `notariz`, `cosign`, `Zone.Identifier` ni `Unblock-File` (comprobado por búsqueda). `SECURITY.md:147-172` declara la limitación y su mitigación, y `docs/GOAL.md:245` difiere la firma deliberadamente. `crates/avi-lifecycle/src/quarantine.rs:246` (fuera de macOS no hace nada) y `crates/avi-lifecycle/src/install.rs:813` (`quarantine::strip` solo se ejecuta en `self install`). La plantilla del Cask (`crates/xtask/src/main.rs:36-69`, `CASK_TEMPLATE`) no contiene `postflight` ni `xattr` (búsqueda sin resultados en `main.rs`), aunque `README.md:94` y `docs/DISTRIBUTION.md:139` y `:146` afirman que Homebrew quita la cuarentena. `SHA256SUMS.txt` se publica en el mismo Release (`.circleci/config.yml:1852`), los instaladores lo descargan de ahí (`packaging/bootstrap/install.sh:182`, `install.ps1:252`) y el hash del Cask sale del mismo archivo (`crates/xtask/src/main.rs:1203-1208`).
- **Confianza**: Alta en los hechos de código y configuración; Media en el comportamiento de Homebrew y en la propagación de la marca de la web al copiar en Windows, que son hipótesis no verificadas.
- **Causa**: la firma está diferida de forma deliberada (`docs/GOAL.md:245`). La mitigación solo cubre los instaladores `curl` e `irm` (que no aplican MOTW ni cuarentena) y, en macOS, la copia instalada por `self install`. Nada quita la marca de la web en Windows, y el Cask no demuestra en el repositorio que la quite en macOS: la documentación afirma algo que ningún código hace.
- **Impacto**: la descarga manual por navegador sigue disparando las advertencias de Gatekeeper y SmartScreen. El Cask instala un `.tar.gz` sin notarizar y sin limpieza de cuarentena en el repositorio; si Homebrew marca el archivo, el motor y ONNX Runtime heredarían la marca (hipótesis; es comportamiento externo). `SHA256SUMS.txt`, los instaladores y el hash del Cask comparten la misma raíz de confianza, la cuenta de GitHub, así que no protegen ante su compromiso. Es aceptable para un release preventivo si se comunica; pasa a ser bloqueante de UX si Homebrew pasa a ser un canal principal.
- **Corrección(es) propuesta(s)**: dos partes.
  1. Corregir la documentación que afirma que el Cask limpia la cuarentena (`README.md:94`, `docs/DISTRIBUTION.md:139` y `:146`) y declarar los canales no cubiertos (descarga por navegador y Windows).
  2. Decisión del propietario sobre la firma:
     - A: firmar y notarizar ahora (SignPath OSS y una cuenta Apple Developer de pago). Pros: elimina las advertencias. Contras: exige aprobación de SignPath, coste de la cuenta y secretos en CI, y `GOAL.md` ya difiere el trabajo.
     - B (Recomendada): diferir, con la documentación corregida. Pros: sin coste y coherente con `GOAL.md`. Contras: la descarga por navegador sigue advirtiendo.
     - C: añadir un `postflight` al Cask que quite la cuarentena. Pros: cubre Homebrew. Contras: modifica el Cask del tap y la política de Homebrew sobre `xattr` puede restringirlo (hipótesis externa).
     - D: atestaciones o hashes firmados del build como canal de integridad independiente. Pros: no depende de la misma cuenta. Contras: es un artefacto nuevo de CI, requiere aprobación y no sustituye la firma de código.
- **Corrección aplicada**: la alternativa B. La documentación que afirmaba que el Cask limpia la cuarentena se corrigió, `SECURITY.md` y `docs/DISTRIBUTION.md` declaran los canales sin cubrir (descarga por navegador y Cask) y la firma queda diferida de forma deliberada.
- **Comprobaciones**: instancias hermanas: `docs/specs/LIFECYCLE.md` y `docs/DISTRIBUTION.md` repetían la afirmación sobre el Cask; el instalador de Windows no limpia la marca de la web (`quarantine.rs:246`) y si `self install` copia con la API estándar los flujos alternativos de datos viajan con el archivo (hipótesis no verificada).
- **Decisión requerida**: No — resuelta: la firma se difiere y la documentación está corregida.
- **Prioridad**: P2

### S1 — Bajos

#### S1-01 — SIGTERM no se maneja en la CLI
- **Categoría**: Fiabilidad
- **Área/plataforma**: CLI, Unix
- **Evidencia**: `Cargo.toml` (`ctrlc = "3.4"` sin la feature `termination`; resuelto como 3.5.2 en `Cargo.lock`), `src/main.rs` (entonces el handler se llamaba `install_sigint_handler`, instalado en todos los modos, incluido `daemon serve`), `crates/avi-daemon/src/lib.rs` (`run_daemon_server`: `daemon serve` ya escucha Ctrl+C y SIGTERM por su cuenta), `docs/CLI/commands/DAEMON.md` (tabla de señales de `serve`) y `USAGE.md` (tabla «Señales que paran `daemon serve`»).
- **Confianza**: Media. La ausencia de la feature es un hecho; el efecto exacto (exit 143, sin envelope, scratch sin liberar) no se ejecutó.
- **Causa**: no hay una política de señales de terminación para el CLI. El único handler es el de Ctrl+C y se instala también en `daemon serve`, que ya gestiona SIGTERM por su propia ruta.
- **Impacto**: un orquestador que cancela con SIGTERM recibe un código no documentado y stdout sin envelope; el scratch huérfano lo barre un recorrido posterior.
- **Corrección aplicada**: alternativa A, sin código ni `reason` nuevos. `ctrlc` se declara con la feature `termination` (`Cargo.toml`) y `install_termination_handler` (`src/main.rs`) atiende Ctrl+C en todos los sistemas y, en Unix, SIGTERM y SIGHUP: el CLI sale con 130 y el envelope `interrupted`, con la misma limpieza que Ctrl+C (cancelación cooperativa de `denoise`, corte solo del árbol del daemon que lanzó este proceso). El contrato normaliza 143 y 129 a 130 (`docs/CLI/CONTRACT.md`, `docs/CLI/commands/DAEMON.md` y `USAGE.md`).
- **Parte de `daemon serve`**: se verificó en el código que la advertencia original era cierta y que la premisa de que `serve` «gana» con su propia escucha era falsa: `signal-hook-registry`, sobre el que está `tokio::signal`, encadena el handler previo de cada señal, así que el del CLI también se dispararía en `serve` y saldría con `terminate(130)` sin ejecutar ningún `Drop`, en carrera con el cierre del motor residente (el comentario anterior de `run_daemon_server` daba esa carrera por convergente sin comprobarlo). El handler cede mientras se sirve (`SERVING_DAEMON`) y `serve` atiende por sí mismo las tres señales: se añade SIGHUP en Unix para que ceder no la trague. Como consecuencia, Ctrl+C sobre `serve` sale con 0 tras el apagado ordenado, no con 130.
- **Pruebas**: `terminate_signals_end_speech_synthesize_with_the_interrupted_envelope` y `daemon_serve_shuts_down_cleanly_on_sigterm_and_sighup` (`tests/cli_golden.rs`, solo Unix). **Límite declarado**: ambas están compiladas pero no se ejecutaron en Windows, que es donde se hizo el cambio, y el bloque de `avi-daemon` con `cfg(unix)` tampoco se compila allí; su primera ejecución será en el entorno Unix de la CI o del propietario.
- **Comprobaciones**: instancia hermana por lectura: la suscripción de `serve` hace `.expect("suscribir SIGTERM del sistema")` en `crates/avi-daemon/src/lib.rs` (`run_daemon_server`), que hace pánico si falla (misma clase que S2-04), y la de SIGHUP sigue el mismo patrón; no se cambia aquí.
- **Decisión requerida**: No — resuelta con la alternativa A y SIGTERM y SIGHUP tratadas.
- **Prioridad**: P3

#### S1-02 — `CHANGELOG.md` sin sección `## [No publicado]`
- **Categoría**: Documentación
- **Área/plataforma**: gobernanza
- **Evidencia**: `CHANGELOG.md:149` (la primera sección es `## [0.51.0]`), `docs/RELEASING.md:46-50`. `git rev-list --count v0.51.0..4b6cd47d` devuelve 9 commits, entre ellos `feat(xtask)` (`8733554f`). `crates/xtask/src/cut.rs:108-112` (`check_curated` exige un único `## [No publicado]` y ningún marcador pendiente), `crates/xtask/src/main.rs:974-978` (el error pide «cura la sección antes del corte») y `docs/RELEASING.md:220-226` (el corte valida la curación antes de ejecutar las puertas).
- **Confianza**: Alta
- **Causa**: la curación continua de `[No publicado]` que pide `AGENTS.md` es solo procedimental. El corte ya es el gate: valida en memoria y aborta sin tocar nada si la sección falta.
- **Impacto**: el siguiente `cargo xtask cut` aborta antes de escribir un solo byte, sin daño, pero obliga a redactar la sección al cortar, con el riesgo de describir peor los cambios de usuario.
- **Corrección(es) propuesta(s)**: escribir `## [No publicado]` con su entrada en el índice y los cambios desde `v0.51.0` agrupados. Qué commits cuentan como notables lo decide el propietario. No se propone un gate que exija la sección entre releases, porque el corte ya cumple ese papel y cualquier otro sería una puerta nueva.
- **Comprobaciones**: instancias hermanas: ninguna. Decisión oculta: ninguna, salvo el criterio de qué cambios son notables, que corresponde al propietario.
- **Decisión requerida**: No
- **Prioridad**: P2

#### S1-03 — `setup --force-update` toma el lock compartido con el daemon activo
- **Categoría**: Fiabilidad
- **Área/plataforma**: `setup`
- **Evidencia**: `takes_usage_lock` contaba cualquier `Setup` entre los comandos de uso, que toman el lock compartido; el daemon cede el suyo al quedar registrado (`src/main.rs:4895`), y `cleanup` es el precedente de operación que toma el exclusivo y para el daemon (`crates/avi-lifecycle/src/cleanup.rs:767`, `:870-871`). En Windows el puntero de `snapshots/` es un enlace duro y `create_pointer_symlink` ignora el fallo al borrarlo (`vendor/hf-hub-1.0.0/src/cache/storage.rs:80-102`): con el fichero abierto, el puntero seguía en el contenido anterior sin error.
- **Confianza**: Media. Que el lock era compartido es un hecho; el efecto concreto con ficheros abiertos es inferido.
- **Causa**: `setup --force-update` se trataba como comando de uso en lugar de operación de ciclo de vida. Como el daemon suelta su lock al registrarse, un lock exclusivo por sí solo no lo ve: hay que pararlo.
- **Impacto**: reescribir modelos mientras el daemon o un comando de uso los tenían abiertos, o dos `setup` simultáneos sobre la misma caché.
- **Corrección aplicada**: `takes_usage_lock` deja fuera `Setup { force_update: true }` (`src/main.rs:1725`). Con `--force-update`, `setup::run` toma el lock exclusivo antes del plan (`crates/avi-lifecycle/src/setup.rs:514`), mira el daemon antes de declarar el recorrido y declara `stopping` solo si está activo, y tras la confirmación lo detiene con `daemon_stop::stop` y `require_stopped` (`:602`), con el mismo aviso que `cleanup` y sin reiniciarlo. `run` recibe el descargador y el control de procesos inyectados. Contrato: 17 `lifecycle_locked` con otra orden en curso y 16 `daemon_stop_failed` si el daemon no se detiene, sin reason nuevo. Pruebas: `force_update_fails_with_lifecycle_locked_under_a_shared_lock`, `force_update_stops_the_daemon_before_downloading`, `force_update_without_a_stoppable_daemon_fails_without_downloading`, `setup_without_force_update_ignores_the_daemon` y `setup_force_update_is_not_a_usage_command`; y de extremo a extremo `setup_force_update_fails_with_lifecycle_locked_while_a_usage_lock_is_held`, que sale con 17.
- **Comprobaciones**: instancia hermana: `prune_obsolete` borra las revisiones obsoletas también en `setup` sin `--force-update` y con el lock compartido; probablemente inocuo, porque el daemon usa el pin vigente (hipótesis), y queda fuera.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-04a — La sonda del daemon acepta cualquier respuesta 2xx
- **Categoría**: Fiabilidad
- **Área/plataforma**: daemon
- **Evidencia**: `probe` aceptaba cualquier 2xx a partir de una única lectura de 1024 bytes, `stop` enviaba `POST /shutdown` en cuanto la sonda respondía, y el daemon ya estampaba `x-schema-version` en toda respuesta.
- **Confianza**: Media. Son hechos del código; el escenario es hipotético.
- **Causa**: la sonda lee la línea de estado de una única lectura y no comprueba la identidad del servicio.
- **Impacto**: otro servicio local en el puerto 8765 que responda 200 en `/health` bloquea `daemon start`, `cleanup` y `uninstall` con `daemon_stop_failed` y recibe un `POST /shutdown`.
- **Corrección(es) propuesta(s)**: exigir la presencia de `x-schema-version` y leer hasta el final de las cabeceras con un tope de tamaño, en lugar de una única lectura. No exigir igualdad con `DAEMON_SCHEMA_VERSION`: `stop`, `cleanup` y `update` deben detectar también un daemon de una versión anterior. Pruebas: 200 sin la cabecera → falso; con ella → verdadero; cabecera repartida entre segmentos TCP → verdadero; `stop` no envía `POST /shutdown` a un servicio sin la cabecera.
- **Comprobaciones**: instancias hermanas: `daemon status` y `fetch_warm_label` tampoco validaban la cabecera (ambos van precedidos de la sonda, que ahora la exige), y la sonda del motor residente de `avi-tts` acepta 2xx (es un hijo propio). Decisión oculta: ninguna.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-04b — Un pidfile ilegible aborta el arranque del daemon
- **Categoría**: Fiabilidad
- **Área/plataforma**: daemon
- **Evidencia**: `crates/avi-daemon/src/registry.rs:79-95` (`ensure_no_live_peer` hace `bail!` si el pidfile está descartado), `crates/avi-lifecycle/src/daemon_stop.rs:605-617` (`observe` lo clasifica como `Stopped`), `src/main.rs:4863-4876` (`daemon start` solo entra en la parada unificada si el estado es degradado) y `daemon_stop.rs:278-280` y `:396` (la parada avisa del descarte y borra el pidfile tras verificar la muerte).
- **Confianza**: Media
- **Causa**: `observe` no tiene un estado para un pidfile descartado y lo ve como `Stopped`, así que `daemon start` no ejecuta la parada que ya sabe avisar, verificar y limpiar.
- **Impacto**: un `daemon.pid` ilegible con el daemon muerto (por ejemplo, de un esquema antiguo) hace fallar `daemon start` hasta que el usuario lo borra a mano.
- **Corrección aplicada**: el pidfile descartado es un estado degradado explícito, `Degradation::InvalidPidfile` con código `invalid_pidfile` (valor aditivo de `degraded` en `daemon status --json`), y entra en la parada que ya existía. `observe` (`crates/avi-lifecycle/src/daemon_stop.rs`) lo devuelve cuando `observe_pid_file` da `Discarded` y no hay daemon propio vivo, ni respuesta, ni residente; así `daemon start`, `status`, `cleanup` y `setup --force-update` (vía `is_active`) lo ven. La parada avisa del descarte diciendo que el fichero se borra al verificar que no queda nada en marcha, y lo borra solo tras esa verificación. Un daemon propio vivo registrado en `daemon.ready` tiene precedencia: se clasifica por su respuesta (`Running` o `Unresponsive`) y el pidfile roto no lo oculta. Pruebas: `observe_invalid_pidfile_is_degraded`, `observe_prefers_the_ready_daemon_over_an_invalid_pidfile`, `is_active_is_true_with_an_invalid_pidfile`, `stop_removes_an_invalid_pidfile_without_a_live_daemon`, `status_body_maps_daemon_states` y `status_line_describes_warmup_in_spanish`; y de extremo a extremo `daemon_status_reports_an_invalid_pidfile` y `daemon_start_retires_an_invalid_pidfile`.
- **Deuda de la misma clase corregida**: la línea de texto de `daemon status` decía «en marcha, pero no responde» para todo estado degradado mientras su JSON decía `stopped`; ahora dice «Daemon: detenido, con restos que retirará `daemon start`: <motivo>.». El aviso de `daemon start` («no respondía bien») pasa a «Quedaban restos del daemon (<motivo>); se retiran y se arranca de nuevo.».
- **Deriva corregida en la misma pasada**: `USAGE.md` describía el daemon residual degradado sin nombrar el pidfile ilegible; ahora la sección de `daemon start` lo incluye entre los restos que reclama la parada.
- **Comprobaciones**: instancia hermana: `is_active` usa `observe`, y por eso `cleanup` también ve el estado nuevo. `daemon serve` en primer plano sigue abortando con un mensaje claro (`ensure_no_live_peer`).
- **Decisión requerida**: No — resuelta con el estado degradado `invalid_pidfile`.
- **Prioridad**: P3

#### S1-04c — El daemon no recicla los modelos cargados
- **Categoría**: Rendimiento
- **Área/plataforma**: daemon
- **Evidencia**: una búsqueda de `idle`, `unload`, `evict`, `recycl` y `max_requests` en `crates/avi-daemon/src` y `crates/avi-tts/src` no devuelve resultados.
- **Confianza**: Media. La ausencia es un hecho; el consumo real de RAM no se midió.
- **Causa**: no hay una política de descarga o reciclado; es una función ausente, no un defecto del código existente.
- **Impacto**: un daemon de larga vida mantiene en RAM los modelos cargados (Parakeet, CT2 y el residente Qwen). No hay evidencia de fuga, solo de que no hay techo ni reciclado.
- **Decisión tomada**: no fijar una política de reciclado. Sin una medición de RAM no hay umbral con el que diseñarla, y la descarga por inactividad añadiría arranques en frío y nuevos valores de `warm` en `/health` (un cambio de contrato). El daemon se arranca a voluntad y `daemon stop` libera la memoria; un daemon olvidado sigue reteniendo los modelos cargados, y esa es la consecuencia aceptada. Se reabre si una medición real muestra un consumo problemático.
- **Comprobaciones**: instancias hermanas: ninguna.
- **Decisión requerida**: No — resuelta sin política de reciclado, hasta tener una medición.
- **Prioridad**: P3

#### S1-04d — La espera de síntesis del daemon no tiene tope
- **Categoría**: Fiabilidad
- **Área/plataforma**: daemon
- **Evidencia**: `crates/avi-daemon/src/lib.rs:524-545` (espera sobre `synthesis_lock`; se descarta si el cliente cierra), `crates/avi-core/src/limits.rs:89` (`REQUEST_FAILSAFE`: el cliente se rinde a ese plazo), `crates/avi-daemon/src/lib.rs:1235-1241` (`denoise_busy`, precedente de respuesta de ocupado) y `crates/avi-core/src/exit_codes.rs:148`.
- **Confianza**: Media. Es un hecho del código; el abuso es hipotético.
- **Causa**: la espera es un mutex sin tope de longitud; el único límite es el plazo del lado del cliente.
- **Impacto**: un cliente local con errores o abusivo puede acumular tareas y buffers; está ligado a S2-09.
- **Decisión tomada**: diferido, sin tope. La dependencia que lo condicionaba, S2-09, está resuelta: el daemon rechaza con 403 toda petición sin `Host` de loopback o con `Origin` (`crates/avi-daemon/src/lib.rs:2627`), de modo que el riesgo queda reducido a un cliente local con errores. Poner un tope exigiría reutilizar `denoise_busy` con el nombre equivocado o crear un `reason` nuevo, y elegir N y el estado HTTP (409 o 503): un cambio de contrato y de código en el daemon que hoy no se justifica.
- **Condición de reapertura**: si el daemon se expone fuera de loopback, o si aparece un cliente local que acumule peticiones en espera, el hallazgo se reabre con la decisión del tope, la respuesta y el `reason`.
- **Comprobaciones**: instancias hermanas: ninguna.
- **Decisión requerida**: No — diferida con su condición de reapertura.
- **Prioridad**: P3

#### S1-05 — `speech`: el guardado de una locución no es atómico
- **Categoría**: Fiabilidad
- **Área/plataforma**: `speech`
- **Evidencia**: `crates/avi-store/src/lib.rs:822-828` (`save` escribe el sidecar y después copia el WAV), `:936` y `:965` (`CollisionPolicy::Overwrite` sobrescribe la locución existente), `src/main.rs:3677-3682` (`persist_cli_error` convierte el fallo en `synthesis_failed`).
- **Confianza**: Alta en el orden; Media en el resto de efectos.
- **Causa**: `save` publica dos ficheros en dos pasos, y con sobrescritura ningún orden de dos escrituras evita un estado intermedio. Si la copia del WAV falla o llega Ctrl+C entre ambos pasos, queda un `.json` huérfano o, con `--force`, el WAV antiguo con el texto y la duración nuevos.
- **Impacto**: estado inconsistente en una ruta poco probable (disco lleno), informado además como `synthesis_failed`.
- **Corrección(es) propuesta(s)**: preparar todo lo fallible antes de publicar: leer la duración, copiar el WAV a un temporal y escribir el sidecar en otro temporal; después borrar el sidecar viejo (si existe), renombrar el WAV y renombrar el sidecar. Un fallo o una interrupción deja el par anterior o un WAV sin sidecar, estado que ya se lista sin metadatos (`crates/avi-store/src/lib.rs:640-646`). Pruebas: un fallo de la copia deja intacto el par anterior; el estado intermedio se lista con metadatos ausentes; una sobrescritura nunca deja un texto distinto del WAV.
- **Comprobaciones**: que un sidecar corrupto bloquee `speech list` es diseño documentado, no un defecto: `crates/avi-store/src/lib.rs:640-646` y `:677` (`entry_for(...)?` aborta el recorrido a propósito), `docs/CLI/CONTRACT.md:519`, `docs/CLI/commands/SPEECH.md:91` y `:686`, y la prueba `tests/cli_golden.rs:4890-4905`. El error nombra la etiqueta y la voz y `speech remove` borra el WAV y el sidecar sin interpretarlo, así que hay salida. Omitir las entradas corruptas y avisar degradaría en silencio y cambiaría un contrato público. Decisión oculta: ninguna.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-06 — La descarga de modelos no se reanuda (función no implementada)
- **Categoría**: Rendimiento
- **Área/plataforma**: `setup`
- **Evidencia**: `crates/avi-store/src/lib.rs:1313` («No reanuda: ante una descarga interrumpida vuelve a bajar el archivo completo»), `vendor/hf-hub-1.0.0/src/repository/download.rs:985` (la ruta sin xet reabre el destino con `File::create`) y `:552` y `:578` (`.incomplete` y `rename`), `Cargo.toml:98-103` (el repo ya parchea esa copia vendorizada).
- **Confianza**: Alta
- **Causa**: el `hf-hub` 1.0.0 vendorizado no reanuda. No es un defecto del cliente de AVI sino una función ausente. Que los ficheros grandes bajan por xet quedó comprobado (ver la decisión); si xet-core reanuda internamente sigue sin verificarse.
- **Impacto**: en redes inestables cada corte reinicia el fichero desde cero; Parakeet pesa unos 670 MB (`crates/avi-shared/src/paths.rs`, `approx_bytes`). Se desconoce qué modelos se descargan por xet y cuáles por LFS clásico, lo que determina cuánto ayudaría reanudar.
- **Decisión tomada**: descartado, tras el experimento previo (alternativa C) que decidía entre las demás. Una petición `HEAD` a los ficheros de los cinco repos fijados mostró la cabecera `X-Xet-Hash` en los ficheros grandes, que son los que importan: `model.safetensors` de Qwen (1 829 344 272 bytes), `speech_tokenizer/model.safetensors` (682 293 092 bytes) y `encoder-model.int8.onnx` de Parakeet. Esos ficheros bajan por xet, que gestiona sus propios fragmentos y su caché, de modo que un parche de `Range` e `If-Range` sobre `.incomplete` en el `hf-hub` vendorizado (alternativa A) no los alcanzaría, y un descargador propio (B) sustituiría a xet y reescribiría la verificación para ayudar solo a los ficheros pequeños, que se repiten en segundos. La reanudación de los ficheros por xet depende de xet-core, no de este repositorio.
- **Comprobaciones**: instancia hermana: el bundle de `self update` (`crates/avi-lifecycle/src/update_fetch.rs:412-414`) tiene la misma limitación sobre GitHub y se decide con el mismo criterio. La limitación queda declarada en `docs/CLI/commands/SETUP.md` («Descarga interrumpida»), que es documentación de un comportamiento aceptado y no una corrección.
- **Decisión requerida**: No — descartado con la evidencia del experimento; se reabre si xet deja de ser el canal de los ficheros grandes.
- **Prioridad**: P3

#### S1-07 — `install.sh` culpa a glibc cuando `/tmp` está montado `noexec`
- **Categoría**: Fiabilidad
- **Área/plataforma**: instalación, Linux
- **Evidencia**: `packaging/bootstrap/install.sh:171` (staging en `${TMPDIR:-/tmp}`), `:211-219` (si `--version` falla, el mensaje lista causas probables de glibc, musl o 32 bits, y de macOS 26 en Darwin), `:222-232` (`self install` también se ejecuta desde el staging), `packaging/bootstrap/install.ps1:284-290` (mensaje genérico `$incompatible`) y `tests/bootstrap/install.bats:52-53` (las pruebas fijan `TMPDIR`).
- **Confianza**: Alta en la ruta; Media en el mensaje exacto.
- **Causa**: el instalador no separa «no puedo ejecutar nada desde el staging» de «este binario no es compatible»: todo fallo de `--version` cae en la lista de causas probables.
- **Impacto**: con `/tmp` en `noexec` el script atribuye el fallo a glibc, musl o 32 bits, sin mencionar `noexec` ni sugerir `TMPDIR`, y lo descubre tras descargar el bundle de 150 a 320 MB.
- **Corrección(es) propuesta(s)**: tras crear el staging y antes de descargar el bundle, escribir un script `#!/bin/sh` mínimo en él, darle permiso de ejecución y ejecutarlo. Si falla, abortar con un error propio, en la convención `ERROR [reason]` del instalador, que nombre el directorio de staging, mencione `noexec` o una política de seguridad y diga que hay que definir `TMPDIR` en un directorio ejecutable. Si el script corre pero el binario no, el diagnóstico de glibc, musl o 32 bits sigue siendo legítimo. Se conserva `${TMPDIR:-/tmp}`: elegir otro directorio automáticamente degradaría en silencio. Aplicar el mismo probe en `install.ps1`. Pruebas: un caso bats que simule el fallo de ejecución en el staging.
- **Comprobaciones**: instancias hermanas: el mismo diagnóstico adivinado para macOS (`install.sh:214`), el mensaje genérico de `install.ps1:284-290` y `self install` desde el staging (`install.sh:222-232`). Decisión oculta: ninguna, porque conservar `TMPDIR` evita un fallback.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-08 — El mínimo de Windows 10 1903 nunca se ejecuta en CI
- **Categoría**: Testing
- **Área/plataforma**: CI, Windows
- **Evidencia**: `.circleci/config.yml:1057-1058` y `:1169-1170` (executors `win/server-2022` con `windows_image_pin`, en `test-bootstrap-windows` y `build-windows-x64`); `:93` es el parámetro `windows_image_pin` y `:97` solo su descripción. `README.md:46` (fila de Windows 10 1903), `docs/GOAL.md:192` (el mínimo «no se ejercitó») y `CHANGELOG.md:1457` (el suelo de 1903 viene del manifiesto de aplicación UTF-8 que incrusta el motor TTS, que vive en otro repositorio).
- **Confianza**: Alta
- **Causa**: ningún job usa una imagen cercana al mínimo declarado, y el suelo no lo fija el binario de AVI sino el manifiesto del motor: `packaging/bundle-manifest.json` no declara `min_os` para Windows.
- **Impacto**: el mínimo de Windows es una afirmación sin ejecución ni auditoría. En macOS el mínimo se audita con `minos`, y en Linux se ejecuta en glibc 2.28.
- **Decisión tomada**: alternativa C, declararlo como no verificado. `README.md:50` ya dice que el mínimo declarado de Windows 10 1903 no se ha ejercitado y remite a `docs/GOAL.md`, con la misma nota que cubre Linux y macOS (S1-15). La auditoría estática del PE (A) no probaría el comportamiento en ejecución y el suelo lo fija el manifiesto del motor, que vive en otro repositorio; subir el mínimo (B) excluiría usuarios sin una razón de producto. Una imagen antigua no es una opción verificada: que CircleCI solo ofrezca Server 2019 y 2022 es hipótesis, y Server 2019 es la build 1809, anterior a 1903.
- **Comprobaciones**: instancia hermana: la descripción de `windows_image_pin` mencionaba un job `test-windows` que no existe, y se corrigió para nombrar los jobs que la usan.
- **Decisión requerida**: No — resuelta con la alternativa C; la brecha queda declarada, no eliminada.
- **Prioridad**: P3

#### S1-09 — El empaquetado compila sin `--locked`
- **Categoría**: DevOps
- **Área/plataforma**: build
- **Evidencia**: `crates/xtask/src/package.rs:1285-1298` (`build_args` sin `--locked`; `crates/xtask/src/main.rs:1591` sí lo usa en `metadata`), `.cargo/config.toml:67` (el alias `xtask` no lo lleva), `crates/xtask/src/gates.rs:50` (clippy), `:65-66` (`cargo metadata`) y `:133-143` (argumentos de nextest y de `cargo test`), `crates/xtask/src/bootstrap.rs:245-246` (`cargo build`), `.circleci/config.yml:955-956` (`cargo llvm-cov`). Los jobs `publish-release` (`:1756`) y `publish-metadata` (`:1858`) no incluyen el paso `cargo_fetch` (definido en `:738-748`) y `publish-release` ejecuta `cargo xtask` (`:1808`, `:1845`).
- **Confianza**: Alta en la ausencia; el impacto es hipótesis.
- **Causa**: no hay una política única de `--locked`: se aplica en unos sitios y en otros no.
- **Impacto**: ante un lock inconsistente, Cargo puede reescribirlo en lugar de fallar. `cargo fetch --locked` (`.circleci/config.yml:747`) solo lo evita en los jobs que lo ejecutan antes, y `publish-release` y `publish-metadata` no lo hacen.
- **Corrección(es) propuesta(s)**: una política única de `--locked` en el alias `xtask`, en `build_args` (y su prueba), en los comandos `cargo` de `gates.rs` y `bootstrap.rs` y en `cargo llvm-cov`. Una prueba que recorra los `Command::new("cargo")` de `xtask` impide que reaparezca. En `bootstrap.rs`, el build local obliga a actualizar el lock a mano; se aplica igualmente por coherencia.
- **Comprobaciones**: instancias hermanas: las anteriores. Decisión oculta: ninguna.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-10 — El FFmpeg de macOS viene de una URL de tercero no inmutable
- **Categoría**: Dependencias
- **Área/plataforma**: macOS
- **Evidencia**: `crates/xtask/src/package.rs:296` (URL de Martin Riedl con el identificador literal `1789931890_`, fuera de `pins.json`), `:253-262` (el código documenta el riesgo: si un proveedor desapareciera, la descarga de la CI fallaría con un 404 y los paquetes ya instalados no se verían afectados), `SOURCE-OFFER.md:41`.
- **Confianza**: Alta
- **Causa**: el proveedor puede retirar el build y no hay copia propia. El SHA-256 de `pins.json` cubre la integridad; el riesgo es de disponibilidad.
- **Impacto**: si el proveedor retira ese build, el empaquetado de macOS falla durante la ventana de release, con un 404 en la CI y no de forma silenciosa. No es un riesgo de integridad.
- **Corrección aplicada**: alternativa C. `cargo xtask cut` ejecuta como primera puerta (`check_download_sources_gate`, `crates/xtask/src/gates.rs`) una petición `HEAD` (`probe_https`, `crates/xtask/src/package.rs`) a cada descarga externa del empaquetado y de la oferta de fuentes, y falla antes de escribir nada con la lista completa de las que no responden. Cubre la misma clase de riesgo en todos los orígenes, no solo el FFmpeg de macOS: los binarios de FFmpeg de los cuatro targets (Gyan, BtbN y Martin Riedl), sus dos fuentes, el paquete NuGet de ONNX Runtime y el motor de los cuatro targets con su archivo de fuentes. Las URLs salen de una única función, `external_download_urls`, que compone las mismas que usa el empaquetado (`ffmpeg_download`, `ffmpeg_sources`, `ort_nupkg_download`, `engine_download`); la URL del archivo de fuentes del motor, que estaba como literal en la plantilla de `SOURCE-OFFER.md`, ahora la construye `engine_source_download`. Pruebas: `external_download_urls_cover_every_pinned_artifact`, `engine_source_download_follows_the_pinned_version`, `download_sources_gate_lists_every_unavailable_url` y `download_sources_gate_passes_when_all_respond`.
- **Límite declarado**: la puerta avisa pero no evita la pérdida del build; si un proveedor retira un build, hay que sustituir el origen o el pin antes de cortar. Un espejo propio (A) cambiaría el contrato de 13 assets y afectaría a S1-12; la caché de CircleCI (B) no es durable; compilar FFmpeg propio (D) tiene un coste de mantenimiento alto.
- **Deriva corregida en la misma pasada**: la skill `release` (`.claude/skills/release/SKILL.md`, lista de casos que abortan el corte) y `docs/RELEASING.md` (orden de puertas tras el corte) no conocían la puerta de disponibilidad; ambas la nombran ahora.
- **Comprobaciones**: instancias hermanas: Windows (Gyan) y Linux (BtbN) tienen el mismo riesgo y quedan cubiertos por la misma puerta; BtbN lo mitiga además con la prueba del último día del mes (`btbn_tag_is_the_last_day_of_its_month`).
- **Decisión requerida**: No — resuelta con la alternativa C.
- **Prioridad**: P3

#### S1-11 — `licenses --check` y `source-offer --check` no corren en CI
- **Categoría**: DevOps
- **Área/plataforma**: cumplimiento
- **Evidencia**: `.circleci/config.yml:1014` (`headers --check`), `:1020` (`changelog --check`), `:542` (`pins --check`), `:1845` (solo `source-offer --notes`); `crates/xtask/src/gates.rs:22-27` (`run_gate_set`) y `:32` (`check_licenses_gate`, que consume `crates/xtask/src/cut.rs:535`, el corte local), `crates/xtask/src/main.rs:567-568` y `:575-577`. Una búsqueda textual de `licenses --check` y `source-offer --check` en `.circleci/config.yml` devuelve 0 coincidencias. `crates/xtask/src/main.rs:2118-2125` (una prueba que prohíbe `source-offer --check` y `licenses --check` en `validate-policy`), `crates/xtask/src/notices.rs:485-493` (`licenses --check` lee `engine-bundle/LICENSE`, `NOTICE` y `THIRD-PARTY-LICENSES.md`), `.gitignore:28-30` (los directorios de bundles quedan fuera de git) y el commit `ab888d64` («sustituir validate-licenses por validate-policy»).
- **Confianza**: Alta
- **Causa**: la ausencia es deliberada: `ab888d64` sustituyó el job de licencias por `validate-policy` y una prueba prohíbe esos checks ahí. Además, `licenses --check` necesita los bundles descargados, que no están en git.
- **Impacto**: un cambio de `Cargo.lock` o de `packaging/notices/` que no pase por el corte local deja `THIRD-PARTY-LICENSES.md` desfasado hasta el siguiente corte.
- **Decisión tomada**: no añadir los checks a la CI, porque el corte local ya es la puerta y repetirlos sobre el mismo commit no aporta una verificación nueva. `build-all` solo se ejecuta en tags `v*` (`.circleci/config.yml:2051-2057`), y antes de que exista el tag `cargo xtask cut` calcula en memoria `SOURCE-OFFER.md` (`crates/xtask/src/cut.rs:226-228`) y ejecuta `licenses --check` como puerta (`crates/xtask/src/gates.rs`, `run_gate_set`), con los bundles que la CI del tag no tiene en git. Se conserva la decisión de `ab888d64` y su prueba, que prohíbe esos checks en `validate-policy`. Queda un camino sin cubrir: un tag creado a mano sin pasar por `cut`, que la skill de release ya prohíbe.
- **Corrección aplicada**: `docs/RELEASING.md` atribuía a la pipeline una puerta de «licencias» que no existe; ahora dice que la política del commit etiquetado son los comentarios, las cabeceras de licencia y el CHANGELOG, y que el inventario de licencias y la oferta de fuentes los valida el corte local. `docs/CI.md` ya describía esta frontera.
- **Comprobaciones**: instancias hermanas: `fmt` y `clippy` solo corren en el corte local, y `language --check` solo en el pre-commit (`.githooks/pre-commit:28`), por la misma razón.
- **Decisión requerida**: No — resuelta manteniendo los checks en el corte local.
- **Prioridad**: P3

#### S1-12 — La oferta de fuentes GPL de FFmpeg en Windows y macOS es débil
- **Categoría**: Documentación
- **Área/plataforma**: licencias; Windows y macOS
- **Evidencia**: `crates/xtask/src/package.rs:271-319` (FFmpeg viene de tres proveedores: Gyan para Windows, Martin Riedl para macOS y BtbN para Linux x64 y ARM64; `ffmpeg_sources`, `:308-319`, devuelve solo dos assets: el tarball upstream `ffmpeg-<versión>.tar.xz` y `ffmpeg-builds-<tag>.tar.gz`, los scripts de build de BtbN), `packaging/pins.json:12-15` (hashes de esos dos assets; no hay ningún pin de fuentes de bibliotecas ni de scripts de Gyan o Riedl), `SOURCE-OFFER.md:27-52` y `:36` (lista de fuentes y de `buildconf` por plataforma), `:69-74` (oferta por issue de «el árbol de fuentes exacto de un build, incluidas las bibliotecas que enlaza», durante al menos tres años) y `.circleci/config.yml:1350` (persistencia del `buildconf`).
- **Confianza**: Media. Los hechos documentales están verificados en el repositorio. No se pudo comprobar qué bibliotecas enlaza cada build, porque el `buildconf` publicado es un asset del Release y no está en el repositorio, ni qué fuentes publican Gyan y Riedl.
- **Causa**: `ffmpeg_sources` solo modela las fuentes de BtbN, comunes a los dos builds de Linux. Los builds de Gyan y Riedl no tienen asset de fuentes propio: para Windows y macOS solo se publican el tarball upstream y el `buildconf`, y la oferta escrita cubre la diferencia mediante un contacto manual con terceros.
- **Impacto**: hipótesis de riesgo de cumplimiento, no incumplimiento probado. Lo demostrado es que para dos de las cuatro plataformas la fuente de las bibliotecas enlazadas no se publica y depende de que el propietario la consiga de terceros. Si eso satisface la GPL-3.0-or-later es un juicio legal pendiente.
- **Verificación previa**: las páginas de Gyan (`gyan.dev/ffmpeg/builds`) y de Martin Riedl (`ffmpeg.martin-riedl.de`) publican binarios y sumas `.sha256`, y ninguna ofrece un asset de fuentes descargable; solo los scripts de BtbN se publican con una URL estable.
- **Decisión tomada**: alternativa D, mantener la oferta escrita y declarar su alcance por plataforma. Publicar las fuentes de cada proveedor (A) no es posible mientras ellos no las publiquen, sustituir Gyan y Riedl por BtbN (B) no cubre macOS arm64 y compilar un FFmpeg propio (C) tiene un coste de mantenimiento alto.
- **Corrección aplicada**: `SOURCE-OFFER.md` declara ahora, por plataforma, qué se ofrece: en Linux, el tarball upstream, los scripts de build de BtbN y la configuración de build; en Windows y macOS, solo el tarball upstream y la configuración de build, con las bibliotecas enlazadas disponibles mediante la solicitud que el propio documento describe. El texto se genera desde la plantilla de `crates/xtask/src/main.rs` y se deriva de la procedencia de cada binario (`package::ffmpeg_build_scripts_published`, que usa la URL de `ffmpeg_download`), sin una lista de plataformas aparte; `cargo xtask source-offer --check` lo mantiene en sincronía. Prueba: `test_source_offer_declares_the_scope_per_platform`.
- **Límite declarado**: la oferta para Windows y macOS sigue apoyada en un contacto manual con el propietario y en que este consiga las fuentes de las bibliotecas enlazadas. Si eso satisface la GPL-3.0-or-later es un juicio legal pendiente, acción del propietario y no una corrección técnica.
- **Comprobaciones**: instancias hermanas: `THIRD-PARTY-LICENSES.md`, `NOTICE:16-19`, `README.md` y `docs/DISTRIBUTION.md` remiten a `SOURCE-OFFER.md` como fuente única y no repiten su contenido, así que no se tocan.
- **Decisión requerida**: No — resuelta con la alternativa D; la revisión legal queda con el propietario.
- **Prioridad**: P2

#### S1-13 — `Voice Sampler.wav` sin procedencia ni licencia documentadas
- **Categoría**: Documentación
- **Área/plataforma**: licencias
- **Evidencia**: `assets/audios/Voice Sampler.wav` (10 129 148 bytes) está versionado desde el commit `e4a428ca` («versionar el material fuente del proyecto (audios + logo)»), junto a `Speech Sampler.wav`. Ningún fichero del repositorio lo referencia: ni `crates/`, `src/`, `tests/`, `packaging/`, `.circleci/`, `docs/` ni `THIRD-PARTY-LICENSES.md` (búsqueda exhaustiva, sin `target/` ni `.work/`). `crates/avi-store/src/lib.rs:36` solo incrusta `assets/default/reference.qvoice`, generado desde `Speech Sampler.wav`. `NOTICE:14-15` declara únicamente `Speech Sampler.wav`, como grabación propia del autor.
- **Confianza**: Media. La falta de referencias y de declaración es un hecho verificado; la procedencia es desconocida.
- **Causa**: el fichero entró al repositorio como material fuente, sin referencia ni declaración de procedencia, y `NOTICE` solo cubre el audio que genera la voz de fábrica.
- **Impacto**: si el audio es de terceros, el repositorio público redistribuye una grabación sin atribución ni licencia documentadas. No afecta al binario ni a los paquetes, porque el fichero no se empaqueta ni se incrusta. La titularidad es una hipótesis hasta que el propietario la confirme.
- **Corrección(es) propuesta(s)**: decisión del propietario, el único que conoce la procedencia:
  - A: declararlo en `NOTICE` junto a `Speech Sampler.wav` si es propio. Pros: coste mínimo. Contras: si es de terceros, hay que añadir además su licencia.
  - B: retirarlo del árbol, porque nada lo usa. Pros: elimina el riesgo en el árbol actual. Contras: el historial de git lo conserva, y eliminar el rastro exigiría reescribir historia, que es una decisión aparte.
  - C: conservarlo y documentarlo como material de prueba con licencia explícita. Pros: queda cubierto. Contras: hay que documentar un uso que hoy es ninguno.
- **Comprobaciones**: instancia hermana: `assets/images/AI Voice InterConnector - Logo.png` también entró en `e4a428ca` y tampoco figura en `NOTICE` (no se verificó su procedencia; es un riesgo análogo). Decisión oculta: la procedencia, que solo conoce el propietario.
- **Decisión requerida**: Sí — confirmar la procedencia y elegir entre A, B y C.
- **Prioridad**: P3

#### S1-14 — El aviso de uso responsable de la clonación solo está en el README
- **Categoría**: Documentación
- **Área/plataforma**: documentación
- **Evidencia**: `README.md:31-40`. Una búsqueda de `marca de agua` y `consentimiento` en `README.md`, `USAGE.md` y `docs/specs/VOICE_CLONING.md` solo encuentra el README (`:33` y `:35`). La definición de `voice clone` está en `src/main.rs:1105`.
- **Confianza**: Media. No verifiqué la salida de `--help` ni de `voice clone`.
- **Causa**: el aviso es prosa que vive en un solo documento y no se repite donde el usuario clona una voz; copiarlo a varios sitios haría que derive por separado.
- **Impacto**: el producto se instala con un comando y quien clona una voz puede no haber leído el README.
- **Corrección(es) propuesta(s)**: decisión sobre dónde y cómo aparece el aviso. La redacción y el alcance legal los fija el propietario.
  - A (Recomendada): enlazar al README desde `USAGE.md`, `docs/specs/VOICE_CLONING.md` y el texto de ayuda de `voice clone`. Pros: una fuente única, sin deriva. Contras: el aviso no se ve sin seguir el enlace.
  - B: repetir el texto completo en cada sitio. Pros: visible en cada punto. Contras: riesgo de deriva entre copias.
  - C: un aviso en tiempo de ejecución al clonar. Pros: lo ve quien clona. Contras: cambia el contrato de la CLI y los golden de `tests/cli_golden.rs`, y choca con el principio de «sin barreras técnicas» del README.
- **Comprobaciones**: instancias hermanas: ninguna fuera de `USAGE.md`, `docs/specs/VOICE_CLONING.md` y la ayuda de `voice clone`. Decisión oculta: la redacción, el alcance legal y el mecanismo (A, B o C).
- **Decisión requerida**: Sí — elegir entre A, B y C y fijar la redacción.
- **Prioridad**: P3

#### S1-15 — El README no declara que Linux y macOS no están validados de extremo a extremo
- **Categoría**: Documentación
- **Área/plataforma**: documentación
- **Evidencia**: `docs/GOAL.md:205-218` reconoce la validación externa de Linux y macOS y deja los criterios 2, 3 y 9 desmarcados; una búsqueda de «validad» en `README.md` solo encuentra el enlace a `docs/MANUAL-VALIDATION.md` (`:274`).
- **Confianza**: Media
- **Causa**: la limitación vive solo en el documento de objetivos.
- **Impacto**: el usuario de Linux o macOS no sabe que esa plataforma no fue validada por el propietario en máquina real.
- **Corrección(es) propuesta(s)**: añadir una nota en `README.md`, bajo «Requisitos» (junto a `:46`), que enlace a `docs/GOAL.md` (`:205-218`) y diga que la validación de Linux y macOS depende de feedback de usuarios y que el mínimo de Windows 10 1903 no se ha ejercitado (`docs/GOAL.md:192`). Se enlaza y no se copia el estado, para que no quede obsoleto. Es la única declaración posible: la validación es un acto humano que ningún código puede eliminar. No se propone repetirla en las notas de release, porque añadiría un paso manual recurrente.
- **Comprobaciones**: instancia hermana: el mínimo de Windows (S1-08); una sola declaración debería cubrir ambos. Decisión oculta: ninguna.
- **Decisión requerida**: No
- **Prioridad**: P3

#### S1-16 — Cuatro lecturas del directorio de usuario y `AVI_INSTALL_DIR` sin recordar
- **Categoría**: Fiabilidad
- **Área/plataforma**: instalación
- **Evidencia**: `src/main.rs` (`self uninstall`), `crates/avi-lifecycle/src/install.rs` y `crates/avi-lifecycle/src/cleanup.rs` (`Roots::resolve`) leen `HOME` y luego `USERPROFILE`; `crates/avi-shared/src/paths.rs` (`home_dir`) usa `UserDirs` y su mensaje de error dice «defina HOME (USERPROFILE en Windows)», que no corresponde a su propio comportamiento; `crates/avi-lifecycle/src/channel.rs` (`registered_program_dir`) busca el recibo en `crate::install_dir()`, que respeta `AVI_INSTALL_DIR`.
- **Confianza**: Media
- **Causa**: cuatro lecturas del directorio de usuario con dos autoridades distintas, tres de ellas con un fallback encadenado entre variables; y el directorio de programa registrado se busca con una ruta que depende del entorno.
- **Impacto**: si se instaló con `AVI_INSTALL_DIR` y se ejecuta sin ella, todo comando que resuelve el directorio registrado (`src/main.rs`, y `crates/avi-lifecycle/src/cleanup.rs` en la reversión del `PATH`) busca el recibo en el directorio de la convención y no lo encuentra. `self update` responde `not_installed` y `self uninstall` pasa por el mismo camino. Una vez hallado el recibo, las operaciones sí usan su `install_dir` (`channel.rs`, `registered_install_dir`). Es un defecto menor de una función poco frecuente (instalación reubicada), de ahí la severidad.
- **Corrección aplicada**: dos decisiones independientes, las dos resueltas.
  1. Autoridad del directorio de usuario: `directories::UserDirs`, expuesta como única función pública `avi_shared::paths::home_dir` (`crates/avi-shared/src/paths.rs`). `src/main.rs` (`self uninstall`), `crates/avi-lifecycle/src/install.rs` y `cleanup.rs` la usan y desaparecen sus lecturas propias de `HOME` y `USERPROFILE`; conservan sus `reason` (`self_uninstall_failed`, `self_install_failed`) y su código de salida. El mensaje de error nombra el remedio de cada plataforma (`HOME` en Unix, el perfil del usuario en Windows) y no una variable que en Windows no consulta. Prueba: `home_dir_names_the_platform_remedy`.
  2. Recordar `AVI_INSTALL_DIR`: sin estado nuevo en disco. `registered_program_dir` (`crates/avi-lifecycle/src/channel.rs`) busca el recibo primero en el directorio de la convención —que `AVI_INSTALL_DIR` desvía— y, si ahí no hay ninguno, junto al ejecutable que corre. La convención manda sobre el ejecutable, así que se respeta el principio de operar sobre la instalación registrada aunque se ejecute otra copia. Pruebas: la sección 4 y la 5 de `channels_behave_per_spec` (`crates/avi-lifecycle/tests/channels.rs`) y, de extremo a extremo, `relocated_install_is_recognized_without_the_variable` (`tests/cli_golden.rs`), que sin la corrección responde `not_installed`.
- **Límite declarado**: un recibo junto a un binario que no es la instalación registrada, por ejemplo copiado a mano al directorio de `target/`, se tomaría como instalación cuando la convención no tiene ninguno; es la consecuencia de reconocer una instalación sin recordar la variable.
- **Comprobaciones**: instancia hermana: `AVI_BIN_DIR` se lee igual desde el entorno (`paths.rs`) y no se cambia. La autoridad única se comprobó con el grafo de llamadas: `paths::home_dir` ya era la base de las rutas de datos, y sus tres consumidores nuevos solo la usan para el campo `home` de la reversión del `PATH`.
- **Decisión requerida**: No — resuelta con `UserDirs` y el recibo junto al ejecutable.
- **Prioridad**: P3

### S0 — Informativos

#### S0-01 — Sin canal de soporte distinto de los issues
- **Categoría**: Documentación
- **Área/plataforma**: gobernanza
- **Evidencia**: `README.md:286-289` (solo issues y `SECURITY.md`), `.github/ISSUE_TEMPLATE/config.yml:1-5` (`blank_issues_enabled: false` y un único enlace de contacto, el de seguridad), `SECURITY.md:39` («un plazo razonable»).
- **Confianza**: Alta
- **Causa**: proyecto de un solo mantenedor, sin un plazo de respuesta definido.
- **Impacto**: ninguno funcional.
- **Decisión tomada**: los Issues siguen siendo el canal público, sin activar Discussions (`has_discussions` es `false` en el repositorio), y no se fija un plazo de respuesta numérico, porque sería un compromiso de un mantenedor único. `SECURITY.md` pasa de «un plazo razonable» a declarar que la respuesta es de mejor esfuerzo y que no se compromete un plazo.
- **Comprobaciones**: instancias hermanas: ninguna.
- **Decisión requerida**: No — resuelta sin Discussions y con una respuesta de mejor esfuerzo.
- **Prioridad**: P3

#### S0-02 — `init_console` y `enable_vt` cambian el estado de la consola de Windows sin restaurarlo
- **Categoría**: Mantenibilidad
- **Área/plataforma**: Windows
- **Evidencia**: `init_console` llamaba a `SetConsoleOutputCP` y `SetConsoleCP` con `CP_UTF8`, sin restauración (`crates/avi-term/src/line.rs:560-574`), `crates/avi-term/src/style.rs:166-186` (`enable_vt` activa `ENABLE_VIRTUAL_TERMINAL_PROCESSING` con `SetConsoleMode` y tampoco restaura el modo previo), `crates/avi-process/src/scratch.rs:160-172` (`terminate` sale con `std::process::exit`, que no ejecuta `Drop`), `src/main.rs:1481` y `crates/xtask/src/main.rs:539` (llamadores de `init_console`).
- **Confianza**: Media. Que el cambio persista en la consola tras terminar el proceso es hipótesis.
- **Causa**: no hay un ciclo de vida para el estado global de la consola. Ni la página de códigos ni el modo de la consola se guardan antes de cambiarlos, y la salida única del proceso no deja un punto donde restaurarlos.
- **Impacto**: posible efecto sobre otros programas de la misma consola heredada.
- **Corrección aplicada**: `init_console` (`crates/avi-term/src/line.rs`) dejó de llamar a `SetConsoleOutputCP` y `SetConsoleCP`, y `avi-term` retiró la feature `Win32_Globalization`; el arranque solo activa las secuencias ANSI. La fijación era una herencia del `chcp 65001` del port de Python y no aportaba nada: la biblioteca estándar de Rust escribe y lee la consola con `WriteConsoleW` y `ReadConsoleW` (UTF-16), de modo que las tildes salen bien sin cambiar la página de códigos.
- **Evidencia del experimento**: se comparó el binario con y sin la fijación, con texto acentuado («canción», «ñandú»), según cinco criterios fijados antes de medir: (1) captura con `for /f` en cmd, (2) captura con `ConvertFrom-Json` en PowerShell 5.1, (3) la misma en PowerShell 7, (4) salida interactiva en conhost y en Windows Terminal y (5) entrada con acentos en una confirmación. Las capturas y la E/S interactiva resultaron idénticas con y sin la fijación, así que no hubo regresión que justificara conservarla.
- **Hallazgo adicional**: capturar `--json` desde cmd o PowerShell con una consola que no está en UTF-8 corrompe los acentos, con o sin la fijación del CLI, y no estaba documentado. `docs/CLI/CONTRACT.md` declara ahora que stdout es UTF-8 y da la receta de captura (`[Console]::OutputEncoding = [System.Text.Encoding]::UTF8` en PowerShell y `chcp 65001` en cmd).
- **Comprobaciones**: instancia hermana: `enable_vt` (`crates/avi-term/src/style.rs`) activa `ENABLE_VIRTUAL_TERMINAL_PROCESSING` y no restaura el modo previo; es el estado mínimo que necesitan los colores y el modo de la consola no lo hereda un programa que lee otra consola, así que se acepta sin restauración.
- **Decisión requerida**: No — resuelta con una variante de la alternativa B: no cambiar la página de códigos, porque la biblioteca estándar ya escribe en UTF-16 y no hay capa de salida que reescribir.
- **Prioridad**: P3

## Orden de corrección recomendado

- **Fase 1: puerta de release (P0).** Vacía: S3-01 quedó resuelto.
- **Fase 2: robustez del contrato y de la publicación (P1).**
  - S2-06a (clasificación positiva de los fallos de descarga) quedó resuelto, incluido el brazo de xet.
  - S2-01, S2-02 y S2-03 quedaron resueltos: queda pendiente confirmar en el siguiente tag la primera ejecución de `test-macos` y de las verificaciones de `publish-release`.
- **Fase 3: modelos, seguridad y cumplimiento (P2).**
  - S2-08 quedó resuelto con el reemplazo in situ, junto con S1-03. S2-07 quedó resuelto con el verificador por nombre de blob y hereda la limitación ante `checksum_mismatch` de S2-08, y S2-06b con una cota inferior de espacio libre sin margen. S2-06c quedó resuelto conservando `io_error`: la comprobación de espacio previa de S2-06b tampoco necesitó un reason propio.
  - Seguridad y cadena de suministro: S2-10 quedó resuelto con los hashes de las descargas de la CI en `packaging/pins.json`. S2-09 y S2-11 quedaron resueltos (el filtro de `Host` y `Origin` del daemon; la decisión de diferir la firma, con la documentación corregida).
  - Cumplimiento y gobernanza: S1-12 quedó resuelto con la declaración de alcance por plataforma de la oferta; el juicio legal sobre si basta es del propietario.
- **Fase 4: deuda residual (P3).**
  - Mecánicos de bajo esfuerzo: ninguno; S1-03 quedó resuelto con S2-08, y S1-04b y S1-10 con el estado `invalid_pidfile` y la puerta de disponibilidad del corte.
  - Cerrados por decisión: S1-04c (sin política de reciclado), S1-08 (declarado como no verificado), S1-11 (lo cubre el corte) y S0-01 (Issues como canal, respuesta de mejor esfuerzo).
  - Resueltos después: S1-01 (SIGTERM y SIGHUP salen con 130) y S1-16 (autoridad única del directorio de usuario y recibo junto al ejecutable).
  - Diferido: S1-04d (sin tope en la espera de síntesis), con la evidencia de S2-09 y su condición de reapertura.
  - Resuelto con un experimento: S0-02 (la consola ya no cambia la página de códigos, sin regresión en cinco criterios). Descartado con evidencia: S1-06 (los ficheros grandes bajan por xet).
  - Con decisión pendiente: ninguno.

## Puerta de release

Hallazgos que deben resolverse antes de publicar (S4 y S3):

Ninguno: S3-01 quedó resuelto. No hay hallazgos S4.

## Recomendación global de madurez

**Listo con reservas**: la puerta de release está vacía desde que S3-01 quedó resuelto, y falta confirmar su efecto con un humo en macOS. Las debilidades de CI de S2-01, S2-02 y S2-03 quedaron resueltas con `test-macos`, `clippy` con `--features full` en el corte y la verificación de los 13 assets en `publish-release`; sus primeras ejecuciones, y las de las descargas verificadas de S2-10, están pendientes del siguiente tag. Queda como divergencia aceptada que las pruebas `unix` con `full` no las compila ningún entorno, y que las de Windows dependen de cortar en Windows. Tampoco hay validación de extremo a extremo de Linux y macOS por parte del propietario (S1-15).

## Confirmación en CI

Hallazgos ya probados por lectura de código cuyo efecto en ejecución se confirmará cuando exista el job correspondiente:

- **S2-01 y S2-02**: la primera ejecución de `test-macos` en el próximo tag (resultado y tiempo frente a la ruta crítica) confirmará si hay ramas de macOS rotas que ningún entorno compilaba.
- **S2-03**: la primera ejecución de las dos verificaciones de `publish-release` en el próximo tag confirmará el conjunto exacto de 13 assets antes y después de publicar.
- **S3-01**: un humo en macOS que ejecute el instalador y abra una shell zsh nueva confirmará que el comando queda en el `PATH`.
- **S2-10**: la primera ejecución del pipeline en el próximo tag confirmará las descargas verificadas: los hashes, la huella de la llave de `gh` y el commit de bats se contrastaron localmente con los assets oficiales, pero ningún paso de `.circleci/config.yml` se ha ejecutado en CircleCI.

Hipótesis sin comprobar que no se promueven a hallazgo:

- Que CTranslate2 falle con rutas con acentos en Windows. El binario principal no declara manifiesto UTF-8 (solo el motor TTS lo incrusta, `docs/BUILD.md:90`), pero no se verificó el comportamiento de `ct2rs::Translator::new` (`crates/avi-translation/src/lib.rs:36`).
- Que `prune_unpinned_repos` pode repos ajenos si `HF_HUB_CACHE` cambia entre ejecuciones (`crates/avi-lifecycle/src/setup.rs:254-290`, `cleanup.rs:642`).
- Que el timeout de 1,5 s de `/transcribe` venza con audios largos o con el daemon ocupado (`src/main.rs:7048-7062`).
- Fragilidad por tiempos y puertos en las pruebas con sockets en `127.0.0.1` y los 41 usos de `sleep` y `Duration::from_millis` (`tests/cli_golden.rs`, `crates/avi-daemon/tests`).
- Que un envelope ya emitido siga a un error posterior y este se pierda (`crates/avi-core/src/json_emitter.rs:186-188`). No se encontró un handler concreto que lo provoque.
- Que `ensure_no_live_peer` seguido de la escritura del pidfile no sea atómico y dos arranques simultáneos en puertos distintos pasen ambos (`crates/avi-daemon/src/registry.rs:56-109`). No se probó.
