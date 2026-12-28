# Especificación funcional: ciclo de vida de la aplicación y del entorno de desarrollo

> **Estado**: implementada

> **Directiva de no retrocompatibilidad.** El proyecto es pre-1.0: sin alias, flags deprecados ni migraciones; las rutas pueden cambiar entre versiones.

Este documento especifica cómo se **instala, actualiza, desinstala y limpia** `ai-voice-interconnector` en el entorno del usuario final, y cómo se **prepara, actualiza y limpia** el entorno del desarrollador, con el mismo comportamiento en los cuatro targets de compilación. Fija la arquitectura y el contrato funcional del motor de ciclo de vida del proyecto.

Es la fuente de verdad funcional del ciclo de vida: la guía de usuario, el contrato de la CLI y la guía de build se derivan de ella y no deben contradecirla.

## Tabla de contenidos

- [1. Alcance](#1-alcance)
- [2. Glosario](#2-glosario)
- [3. Targets soportados](#3-targets-soportados)
- [4. Decisiones de arquitectura y alternativas](#4-decisiones-de-arquitectura-y-alternativas)
- [5. Arquitectura](#5-arquitectura)
- [6. Modelo de rutas y propiedad](#6-modelo-de-rutas-y-propiedad)
- [7. Recibo de instalación y canales](#7-recibo-de-instalación-y-canales)
- [8. Entorno del usuario](#8-entorno-del-usuario)
- [9. Entorno del desarrollador](#9-entorno-del-desarrollador)
- [10. Matriz de paridad por target](#10-matriz-de-paridad-por-target)
- [11. Seguridad](#11-seguridad)
- [12. Estrategia de pruebas](#12-estrategia-de-pruebas)
- [13. Papel de la documentación](#13-papel-de-la-documentación)
- [14. Criterios de aceptación](#14-criterios-de-aceptación)

---

## 1. Alcance

**Dentro del alcance**

- **Entorno del usuario**: primera instalación, reparación, actualización (incluida la consulta de versión disponible), desinstalación y limpieza selectiva del estado de la aplicación.
- **Entorno del desarrollador**: preparación y actualización del entorno de compilación, empaquetado local idéntico al de release, instalación del build local y limpieza de artefactos.
- Los cuatro targets de compilación ([§3](#3-targets-soportados)) y las reglas transversales: confirmación, idempotencia, privilegios, seguridad, salida y códigos de resultado.

**Fuera del alcance**

- Firma de código y notarización (goal a largo plazo; solo se referencia en [§11](#11-seguridad)).
- Actualización automática en segundo plano o comprobación periódica de versiones: la actualización es siempre una acción explícita del usuario.
- Instalación para todos los usuarios del sistema (per-machine) y convivencia de varias versiones instaladas a la vez.
- Canales nuevos de gestores de paquetes (winget, Scoop, apt, AUR). El Cask de Homebrew existente se conserva como canal gestionado externamente ([§7.2](#72-canales)).
- El corte de releases (`xtask cut`, `xtask cask`), salvo el empaquetado, que comparte con el entorno de desarrollo.

## 2. Glosario

| Término | Definición |
|---|---|
| **Bundle** | Contenido completo de un release para un target: ejecutable, motor TTS (`evolutivex-voice-engine`), librería de ONNX Runtime (más las cinco DLL del runtime de VC++ en Windows: las cuatro que necesita ONNX Runtime y `vcomp140.dll`, que importa el ejecutable) y documentos de licencia. Se instala siempre entero. |
| **Archivo de release** | El bundle comprimido (`.tar.gz` o `.zip`) publicado en GitHub Releases y listado en `SHA256SUMS.txt`. |
| **Bootstrap** | Script mínimo de primer contacto (`install.sh`, `install.ps1`) que obtiene y verifica el bundle y delega la instalación en el propio binario. |
| **Directorio de programa** | Directorio donde vive el bundle instalado. Propiedad exclusiva de la aplicación; nunca contiene datos del usuario. |
| **Recibo de instalación** | Archivo JSON dentro del directorio de programa que registra qué se instaló, dónde, por qué canal y qué integración de PATH se aplicó. |
| **Canal** | Vía por la que se instaló la copia: `script`, `homebrew` o `unmanaged` ([§7.2](#72-canales)). |
| **Estado de la aplicación** | Todo lo que la aplicación crea en el perfil del usuario fuera del directorio de programa: modelos, voces de usuario, audios sintetizados, configuración, `daemon.pid`, logs y temporales. |
| **Staging** | Directorio de trabajo, hermano del directorio de programa y con el token de su propietario en el nombre, donde `self update` descarga, verifica y extrae un bundle y desde el que `self install` reemplaza el programa. |
| **Aparcar** | Renombrar un archivo instalado a un subdirectorio `.old-<token>-<único>` en lugar de borrarlo, para poder revertir o para sortear un archivo en uso. |
| **Operación de ciclo de vida** | `self install`, `self update`, `self uninstall`, `cleanup` y las tareas equivalentes de `xtask`. |

## 3. Targets soportados

| Target | Triple de Rust | Archivo de release | Mínimo declarado |
|---|---|---|---|
| Windows x86_64 | `x86_64-pc-windows-msvc` | `ai-voice-interconnector-<ver>-x86_64-windows.zip` | [Windows 10 1903+ x64](../../README.md#requisitos) |
| Linux x86_64 | `x86_64-unknown-linux-gnu` | `ai-voice-interconnector-<ver>-x86_64-linux.tar.gz` | glibc ≥ 2.28 |
| Linux arm64 | `aarch64-unknown-linux-gnu` | `ai-voice-interconnector-<ver>-arm64-linux.tar.gz` | glibc ≥ 2.28, userland de 64 bits |
| macOS arm64 | `aarch64-apple-darwin` | `ai-voice-interconnector-<ver>-arm64-macos.tar.gz` | macOS 26 (Tahoe), cualquier Mac con Apple Silicon |

**Detección del target.** El bootstrap y el binario aplican la misma tabla:

- **Windows**: se usa la arquitectura nativa del SO, no la del proceso de PowerShell (que puede ser x86 de 32 bits, o x64 emulado en un equipo ARM64). `AMD64` → Windows x86_64; `ARM64` → no soportado.
- **Linux**: `uname -m` ∈ {`x86_64`, `amd64`} → x86_64; ∈ {`aarch64`, `arm64`} → arm64; cualquier otro valor → no soportado.
- **macOS**: `sysctl -n hw.optional.arm64` = `1` → arm64, aunque la terminal corra bajo Rosetta (en ese caso `uname -m` devuelve `x86_64`); en otro caso (Mac Intel) → no soportado.

**Plataformas no soportadas**: Windows ARM64, macOS Intel, Linux con musl (Alpine), Linux de 32 bits y userland de 32 bits sobre kernel de 64 bits. Terminan con `unsupported_platform` (o con `binary_incompatible` si la incompatibilidad solo se detecta al ejecutar el binario). Ninguno de los dos mensajes aconseja compilar desde el código fuente: el motor de voz se distribuye ya compilado, solo para estos targets y con sus mismos mínimos.

**Procesador.** En los cuatro targets, el motor de voz y la limpieza de ruido exigen AVX2, FMA y F16C (x86_64) o `dotprod` (arm64). `self install` lo comprueba antes de tocar nada y, si falta alguna, termina con `unsupported_platform` y la nombra. Los comandos que usan los motores hacen la misma comprobación; consultar, limpiar y desinstalar funciona en cualquier procesador.

**Compatibilidad comprobada, no inferida.** No se parsean versiones de glibc para decidir si se instala: se ejecuta el binario descargado (`--version`) y, si no arranca, el mensaje enumera las causas probables de su SO sin averiguar cuál es: en Linux, glibc insuficiente (se requiere glibc ≥ 2.28), musl o userland de 32 bits; en macOS, una versión anterior a la mínima (macOS 26). Una sola comprobación cubre todas las incompatibilidades de ABI, incluidas las que un parseo no detecta.

## 4. Decisiones de arquitectura y alternativas

### 4.1 Criterios de diseño

| Id | Criterio |
|---|---|
| C1 | Una sola implementación de cada regla (sin duplicados por lenguaje ni rutas espejadas). |
| C2 | Comportamiento idéntico en los cuatro targets. |
| C3 | Actualizar y desinstalar sin depender de una copia del repositorio. |
| C4 | Testeable en las puertas de CI (CircleCI). |
| C5 | Superficie mínima en el repositorio y ninguna pieza de ciclo de vida en la raíz. |
| C6 | Encaje con el bundle multiarchivo y con el pipeline de publicación. |
| C7 | Coste de adopción y mantenimiento. |

### 4.2 Modelo de distribución adoptado

El ciclo de vida implementa el patrón de binario autogestionado con bootstrap mínimo:

1. **Usuario final**: el binario del producto gestiona su propio ciclo de vida (`self install`, `self update`, `self uninstall`, `cleanup`, `setup`, `doctor`) a través del crate `avi-lifecycle`.
2. **Desarrollador**: `cargo xtask` (`doctor`, `bootstrap`, `package`, `install`, `clean`) centraliza las tareas de desarrollo y delega en el binario del producto cualquier operación sobre el estado del usuario, evitando duplicación de rutas.
3. **Primer contacto**: dos scripts de bootstrap mínimos (`packaging/bootstrap/install.sh` y `install.ps1`) publicados como assets del release, cuya única responsabilidad es verificar la integridad del bundle descargado y delegar en `self install`.

Este esquema evita mantener instaladores externos separados, elimina duplicaciones de lógica en múltiples lenguajes de scripting y garantiza que las operaciones de instalación y actualización se ejecuten con la lógica del propio binario instalado.

## 5. Arquitectura

### 5.1 Principios

| Id | Principio |
|---|---|
| P1 | **Fuente única.** Cada regla (targets, rutas, formato del bundle, integración de PATH) se implementa una sola vez, en Rust. El bootstrap y `xtask` no conocen rutas de instalación ni de estado. |
| P2 | **El binario se gestiona a sí mismo.** Instalar, actualizar y desinstalar son subcomandos del producto. |
| P3 | **La versión que se instala ejecuta su propia lógica.** El bootstrap y la actualización delegan en el binario nuevo. |
| P4 | **Propiedad exclusiva.** Solo se borra lo que la aplicación posee en exclusiva; los recursos compartidos nunca se borran por defecto ([§6](#6-modelo-de-rutas-y-propiedad)). |
| P5 | **Per-user, sin privilegios.** Ninguna operación del usuario pide `sudo` ni UAC. |
| P6 | **Idempotencia y convergencia.** Repetir una operación deja el mismo estado final; ninguna falla por encontrar el trabajo ya hecho. |
| P7 | **Transaccional.** Una instalación o actualización fallida deja intacta la versión anterior. |
| P8 | **Sin efectos colaterales ocultos.** Lo que se modifica fuera del directorio de programa (PATH, perfiles de shell) se anuncia antes, se registra en el recibo y se revierte exactamente al desinstalar. |
| P9 | **Misma semántica en todas partes.** Mismos verbos, flags, confirmaciones y códigos de resultado en los cuatro targets y en ambas audiencias. |
| P10 | **Seguro por defecto.** HTTPS, verificación de integridad antes de ejecutar nada descargado y confirmación en operaciones destructivas. |
| P11 | **Idioma por capa.** Identificadores en inglés, incluidos los nombres de fichero y los targets de Cargo; comentarios, documentación, mensajes al usuario, textos de ayuda y descripciones de prueba en español; los contratos de máquina —claves JSON, `reason`, flags, variables de entorno y líneas de protocolo— no se traducen. La fuente canónica de esta política es `AGENTS.md` §0. |
| P12 | **Comentario autocontenido.** Un comentario de código, prueba, configuración o script explica la regla en lugar de remitir a una sección de esta especificación o a otro fichero para explicarse, con dos excepciones: los mensajes de error al usuario final sí remiten a la documentación, porque es su único punto de contacto, y el nombre del fichero que una función escribe o lee sí se nombra, porque ahí el nombre es parte de la operación. La fuente canónica de esta política es `AGENTS.md` §0. |

### 5.2 Componentes

```text
Usuario final                                       Desarrollador
─────────────                                       ─────────────
curl -fsSL …/install.sh | sh                        cargo xtask <tarea>
irm …/install.ps1 | iex                                     │
        │                                                   ▼
        ▼                                           crates/xtask
packaging/bootstrap/install.{sh,ps1}                  doctor · bootstrap
  detecta el target, descarga, verifica,              package · install · clean
  extrae en un temporal y delega                            │
        │                                                   │ invocación por proceso
        └──────────────────┐        ┌───────────────────────┘ (sin enlazar el motor)
                           ▼        ▼
          ai-voice-interconnector  self install · self update · self uninstall
                                   cleanup · setup · doctor
                                        │
                                        ▼
                            crates/avi-lifecycle ──► crates/avi-shared (rutas canónicas)
```

- **`crates/avi-lifecycle`** concentra el motor: detección de target, resolución y descarga de releases, verificación SHA-256, extracción, reemplazo transaccional, integración de PATH por SO, recibo, bloqueo, recuperación, plan de desinstalación y de limpieza. La lógica de `uninstall` y `cleanup` vive aquí; el binario principal solo cablea los subcomandos.
- **`crates/avi-shared`** es la fuente única de rutas; `avi-store`, `avi-lifecycle`, `avi-daemon`, `avi-tts` y la CLI la consumen directamente, sin reexportaciones intermedias.
- **`crates/xtask`** delega en el binario del producto por invocación de proceso. Así no arrastra dependencias de red ni TLS (el tiempo de compilación de `xtask` precede a toda tarea de desarrollo) y no replica rutas.

### 5.3 Organización del repositorio

```text
AI-Voice-InterConnector/
├── packaging/
│   └── bootstrap/
│       ├── install.sh            # Linux + macOS (POSIX sh)
│       └── install.ps1           # Windows (PowerShell 5.1+ y 7+)
├── crates/
│   ├── avi-lifecycle/            # motor de ciclo de vida del usuario
│   ├── avi-process/              # flags de creación de procesos y borrado diferido (Windows); sondas de loopback
│   ├── avi-shared/                # rutas canonicas (fuente unica)
│   └── avi-store/                # VoiceStore, SpeechStore, ModelStore
├── src/main.rs                   # cablea `self …`, `cleanup`, `setup`, `doctor`
├── tests/bootstrap/              # pruebas de los dos bootstrap (bats + Pester)
├── rust-toolchain.toml           # versión de Rust fijada para desarrollo y CI
└── .cargo/config.toml            # alias `cargo xtask` = `run -p xtask --`
```

**`rust-toolchain.toml` es el único archivo de la raíz de este diseño.** Es la convención estándar de Rust y rustup solo la reconoce en la raíz; a cambio, instala y actualiza automáticamente la versión de Rust fijada para cualquier desarrollador.

### 5.4 Superficie de comandos

**Usuario final** (binario del producto):

| Comando | Propósito | Flags |
|---|---|---|
| `self install` | Instala el bundle del que forma parte el ejecutable, o repara la instalación si se ejecuta desde ella | `--no-setup`, `--no-modify-path`, `--force`, `--yes`, `--json` |
| `self update` | Actualiza a la última versión estable o a una concreta | `--check`, `--version X.Y.Z`, `--force`/`-f`, `--no-setup`, `--yes`, `--json` |
| `self uninstall` | Elimina el programa, la integración de PATH y (por defecto) el estado | `--keep-data`, `--dry-run`, `--yes`, `--json` |
| `setup` | Provisiona los modelos fijados por la versión | `--force-update`, `--yes`, `--json` |
| `cleanup` | Borra el estado por categorías, sin tocar el programa | `--model`, `--voices`, `--sessions`, `--synthetic-speech`, `--all`, `--dry-run`, `--yes`, `--json` |
| `app` | Arranca o reutiliza el daemon y abre la interfaz gráfica en el navegador | `--json` |
| `doctor` | Diagnóstico, incluido el estado del ciclo de vida | `--json` |

Uso típico:

```sh
curl -fsSL https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/latest/download/install.sh | sh
ai-voice-interconnector self update --check     # ¿hay versión nueva?
ai-voice-interconnector self update             # actualizar
ai-voice-interconnector cleanup --model         # liberar espacio (reintentable con `setup`)
ai-voice-interconnector self uninstall          # desinstalar
```

```powershell
irm https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/latest/download/install.ps1 | iex
```

**Desarrollador** (`cargo xtask`):

| Comando | Propósito | Flags |
|---|---|---|
| `doctor` | Verifica requisitos del host y deriva del entorno, sin modificar nada | `--json` |
| `bootstrap` | Instala o actualiza (convergente) el entorno de desarrollo | `--system`, `--models`, `--yes` |
| `package` | Produce el bundle y el archivo idénticos a los de release | `--out <dir>`, `--no-compress`, `--expect-version X.Y.Z` |
| `install` | Instala el build local por el mismo camino que un release | `--no-setup` |
| `clean` | Limpia por capas | `--repo` (por defecto), `--app`, `--all`, `--global`, `--dry-run`, `--yes` |

`release`, `cask`, `licenses`, `source-offer` y `changelog` se mantienen sin cambios (fuera de alcance).

## 6. Modelo de rutas y propiedad

Las rutas se resuelven con las convenciones de cada SO (XDG en Linux, `~/Library` en macOS, Known Folders en Windows) y se definen unicamente en `avi-shared`. Si no se pueden resolver (sin `HOME`, `USERPROFILE` ni variable de reubicación), el comando falla en vez de usar el directorio de trabajo.

| Recurso | Propiedad | Linux (x86_64, arm64) | macOS arm64 | Windows x86_64 |
|---|---|---|---|---|
| Directorio de programa (bundle + recibo) | Exclusiva | `~/.local/opt/ai-voice-interconnector/` | `~/.local/opt/ai-voice-interconnector/` | `%LOCALAPPDATA%\Programs\ai-voice-interconnector\` |
| Comando en el PATH | Exclusiva (solo el enlace o la entrada) | Enlace `~/.local/bin/ai-voice-interconnector` | Ídem | Entrada en el valor `Path` de `HKCU\Environment` |
| Bloque en perfiles de shell | Exclusiva (solo el bloque delimitado) | [§8.3.1](#831-integración-de-path) | Ídem | — |
| Datos de usuario y estado (voces, audios sintetizados, configuración, `daemon.pid`, logs) | Exclusiva | `$XDG_DATA_HOME/ai-voice-interconnector/` | `~/Library/Application Support/ai-voice-interconnector/` | `%LOCALAPPDATA%\ai-voice-interconnector\data\` |
| Contenedor de caché (solo alberga `models` y `tmp`) | Exclusiva (contenedor) | `$XDG_CACHE_HOME/ai-voice-interconnector/` | `~/Library/Caches/ai-voice-interconnector/` | `%LOCALAPPDATA%\ai-voice-interconnector\cache\` |
| Modelos (hoja `models` del contenedor de caché; regenerable) | Exclusiva | `$XDG_CACHE_HOME/ai-voice-interconnector/models/` | `~/Library/Caches/ai-voice-interconnector/models/` | `%LOCALAPPDATA%\ai-voice-interconnector\cache\models\` |
| Temporales de ejecución (hoja `tmp` del contenedor de caché): un scratch por proceso, `tmp/<token>/` | Exclusiva por token | `$XDG_CACHE_HOME/ai-voice-interconnector/tmp/<token>/` | `~/Library/Caches/ai-voice-interconnector/tmp/<token>/` | `%LOCALAPPDATA%\ai-voice-interconnector\cache\tmp\<token>\` |
| Contenedor raíz de la aplicación (solo Windows; alberga `data` y `cache`) | Exclusiva (contenedor) | — | — | `%LOCALAPPDATA%\ai-voice-interconnector\` |
| Staging de instalación y aparcados (recursos de ciclo de vida) | Exclusiva: dueño es quien tiene el bloqueo exclusivo, y el nombre lleva además su token | `~/.local/opt/.ai-voice-interconnector-staging-<token>-<etiqueta>` y `<programa>/.old-<token>-<nanos>` | Ídem | `%LOCALAPPDATA%\Programs\.ai-voice-interconnector-staging-<token>-<etiqueta>` y `<programa>\.old-<token>-<nanos>` |
| Temporales de destino y staging de voz (recursos de ejecución) | Exclusiva por token | `<destino>.<token>.tmp` junto a su destino y `.staging-<token>-<voz>` en el directorio de datos | Ídem | Ídem |
| Logs | Exclusiva por token | `<datos>/logs/<familia>_<token>_<ms>.log` | Ídem | Ídem |
| Registro de borrado diferido fallido (solo Windows) | Exclusiva | — | — | `<destino>.removal-failed.log`, junto al destino que no se pudo retirar |
| Bloqueo de ciclo de vida | Exclusiva | `~/.local/opt/.ai-voice-interconnector.lock` | Ídem | `%LOCALAPPDATA%\Programs\.ai-voice-interconnector.lock` |
| Compuerta de traspaso (hermana del bloqueo) | Exclusiva | `~/.local/opt/.ai-voice-interconnector.gate` | Ídem | `%LOCALAPPDATA%\Programs\.ai-voice-interconnector.gate` |
| Caché HF elegida por el usuario (`HF_HUB_CACHE` o `HF_HOME`) | **Compartida** | La indicada | Ídem | Ídem |
| Datos del sistema operativo (permisos, reglas del firewall, preferencias de audio) | Del sistema y del usuario: AVI no los borra | Sin firewall por aplicación ni permisos de micrófono; WirePlumber recuerda volúmenes por aplicación | Permiso de micrófono de la aplicación desde la que se ejecuta AVI (normalmente la terminal) y firewall de aplicaciones, si está activado | Permiso de micrófono, reglas del firewall de versiones anteriores a la 0.26.0 y preferencias de audio por aplicación |

**Reubicación.** Cada raíz admite una variable de entorno de reubicación. Además de permitir ubicaciones personalizadas, es lo que hace posibles las pruebas aisladas en CI, porque en Windows las Known Folders ignoran `LOCALAPPDATA`. Los valores efectivos se registran en el recibo, así que la actualización y la desinstalación operan sobre las mismas ubicaciones aunque la variable ya no esté definida.

| Variable | Raíz |
|---|---|
| `AVI_INSTALL_DIR` | Directorio de programa |
| `AVI_BIN_DIR` | Directorio del enlace (Unix) |
| `AVI_DATA_DIR` | Datos de usuario y estado |
| `AVI_CACHE_DIR` | Contenedor de caché: los modelos son `$AVI_CACHE_DIR/models` y los temporales `$AVI_CACHE_DIR/tmp` |
| `HF_HUB_CACHE` / `HF_HOME` | Usa una caché HF compartida elegida por el usuario; su propiedad pasa a ser compartida |
| `AVI_DOWNLOAD_BASE_URL` | Base de descarga de releases (espejos, redes aisladas, pruebas) |

**Reglas de propiedad:**

- **R1.** Las operaciones destructivas solo actúan dentro de raíces de propiedad exclusiva. Una ruta fuera de ellas es un error interno y nunca se borra.
- **R2.** El directorio de programa solo se borra si contiene el recibo o el ejecutable de la aplicación. Nunca se borra `$HOME`, la raíz de una unidad ni un directorio del sistema, aunque una variable de reubicación o un recibo manipulado apunten allí.
- **R3.** En una raíz compartida solo se borran entradas atribuibles a la aplicación (los repos fijados, `models--<org>--<nombre>`, y sus bloqueos). Nunca se borran subdirectorios globales de la caché (`xet`, `.locks` completo).
- **Datos del sistema operativo.** Lo que el SO registra por su cuenta no es una modificación de AVI y queda fuera de P8 y de R1; escuchar solo en `127.0.0.1` evita crear reglas de firewall. Cómo borrar cada uno en cada SO: [`SELF.md`](../CLI/commands/SELF.md#datos-del-sistema-operativo).
- **R4.** Todo recurso nuevo que la aplicación empiece a crear se añade a esta tabla, al árbol de propiedad y a los planes de limpieza y desinstalación en el mismo cambio. Los temporales de trabajo se crean en el scratch del proceso. Tres familias van junto a su destino porque el renombrado final exige el mismo volumen: los temporales de reemplazo atómico y los enlaces temporales (`<destino>.<token>.tmp`), los stagings de voz (junto al almacén de voces) y los stagings de instalación (junto al directorio de programa). El binario no escribe en el directorio temporal del sistema; solo lo hacen los bootstraps, que se ejecutan antes de que el binario exista.

**Árbol de propiedad.** Las raíces de propiedad exclusiva forman un árbol declarado una sola vez en `avi-shared`, con tres papeles de nodo:

- **Contenedor**: directorio de la aplicación que solo alberga nodos suyos (el contenedor raíz en Windows y el contenedor de caché).
- **Hoja**: directorio cuyo contenido es todo de la aplicación (datos, modelos, temporales).
- **Externo**: ubicación que elige y posee el usuario, la caché HF compartida. Es un nodo adicional: la hoja `models` del contenedor de caché registrado es siempre una hoja, aunque el usuario fije la caché compartida después de instalar.

`self uninstall` y `cleanup` borran las hojas seleccionadas y después podan de abajo arriba los contenedores que quedaron vacíos, con `remove_dir` (nunca recursivo). Un contenedor con cualquier entrada ajena se conserva intacto y se informa una vez, y la poda de esa rama se detiene ahí. Un nodo externo no se borra entero ni se poda nunca (regla R3). Los avisos de lo que se conserva (`preserved`) solo incluyen rutas que existen.

**Identidad del propietario.** Todo recurso que un proceso crea y que otro puede encontrar huérfano lleva en su nombre el token `<pid>-<inicio>` del proceso que lo crea, donde `<inicio>` es el instante de arranque observado del proceso (en Linux, precedido del `boot_id` del arranque del sistema, porque el instante se repite tras reiniciar). El token identifica al proceso exacto: un PID reutilizado por otro proceso tiene otro inicio. Quien barre clasifica cada token con un único punto de decisión:

| Estado | Significado | Qué hace el barrido |
|---|---|---|
| `Ours` | El proceso vive con esa identidad | Conserva sin informar |
| `Dead` | El proceso no existe o ya terminó, aunque otro proceso conserve un handle suyo, o su PID lo ocupa otro proceso | Barre |
| `Unknown` | La identidad no se puede observar (acceso denegado) | Conserva e informa; nunca se da por muerto |

**Dos mecanismos de propiedad.** Los recursos de ciclo de vida (stagings de instalación y aparcados) pertenecen a quien tiene el bloqueo exclusivo de ciclo de vida, y además llevan su token en el nombre. Los recursos de ejecución (scratch, temporales de destino, stagings de voz, enlaces temporales y logs) pertenecen únicamente al proceso cuyo token llevan.

**Scratch por proceso.** Cada proceso crea en su primer uso `tmp/<token>/` dentro del contenedor de caché y allí caen todos sus temporales; el motor TTS hijo lo hereda como `TMP`, `TEMP` y `TMPDIR`. Al crearlo, el proceso borra antes los directorios hermanos cuyo dueño está `Dead`. Una única salida del binario, `terminate`, lo libera en todas las rutas de terminación.

**Familias con token.** Cada familia tiene un constructor de nombres y un parser inverso, de modo que quien barre recupera al propietario con el mismo código que produjo el nombre:

| Familia | Forma del nombre | Dónde |
|---|---|---|
| Temporal de destino y enlace temporal | `<destino>.<token>.tmp` | Junto al destino |
| Staging de voz | `.staging-<token>-<voz>` | En el directorio de datos, junto al almacén de voces |
| Staging de instalación | `.ai-voice-interconnector-staging-<token>-<etiqueta>` | Hermano del directorio de programa |
| Aparcado | `.old-<token>-<nanos>` | Dentro del directorio de programa |
| Log | `<familia>_<token>_<ms>.log` | `data/logs/` |

Un nombre sin token no pertenece a este modelo y la recuperación no lo toca.

## 7. Recibo de instalación y canales

### 7.1 Recibo

El recibo `install-receipt.json` vive en el directorio de programa y se escribe de forma atómica (archivo temporal + renombrado).

```json
{
  "schema_version": 2,
  "app": "ai-voice-interconnector",
  "version": "0.24.0",
  "target": "x86_64-unknown-linux-gnu",
  "channel": "script",
  "install_dir": "/home/ana/.local/opt/ai-voice-interconnector",
  "files": [
    "ai-voice-interconnector",
    "libonnxruntime.so",
    "evolutivex-voice-engine",
    "LICENSE",
    "NOTICE",
    "THIRD-PARTY-LICENSES.md",
    "SOURCE-OFFER.md",
    "README.md"
  ],
  "path_integration": {
    "modify_path": true,
    "symlink": "/home/ana/.local/bin/ai-voice-interconnector",
    "profile_blocks": ["/home/ana/.bash_profile", "/home/ana/.bashrc"],
    "registry_entry": null
  },
  "roots": {
    "data_dir": "/home/ana/.local/share/ai-voice-interconnector",
    "cache_dir": "/home/ana/.cache/ai-voice-interconnector"
  },
  "installed_at": "2026-09-25T18:00:00Z"
}
```

- En Windows, `path_integration.registry_entry` guarda la entrada añadida al PATH de usuario, y `symlink`/`profile_blocks` son `null`.
- `roots.cache_dir` registra el contenedor de caché, no la raíz de modelos: los modelos son su hoja `models` y los temporales su hoja `tmp`.
- La lectura es estricta: un campo desconocido, un campo ausente o un `schema_version` distinto del soportado aborta la operación que lo lee, con un error que nombra el fichero.

### 7.2 Canales

| Canal | Cómo se origina | `self install` | `self update` | `self uninstall` | `cleanup` |
|---|---|---|---|---|---|
| `script` | Bootstrap, o `self install` desde un archivo extraído a mano | Instala o repara | ✅ | ✅ | ✅ |
| `homebrew` | Cask de Homebrew (detectado, sin recibo) | `externally_managed` | `externally_managed` → `brew upgrade --cask ai-voice-interconnector` | `externally_managed` → `brew uninstall --cask --zap ai-voice-interconnector` | ✅ |
| `unmanaged` | Binario ejecutado fuera de una instalación (bundle sin instalar, `target/`) | Instala si el bundle es válido; si no, `bundle_invalid` | Actúa sobre la instalación registrada, si existe; si no, `not_installed` | Actúa sobre la instalación registrada, si existe | ✅ |

**Detección del canal:** `homebrew` si el ejecutable resuelto está bajo el prefijo de Homebrew (`Caskroom`); `script` según el recibo; `unmanaged` en cualquier otro caso. `self update` y `self uninstall` siempre actúan sobre la **instalación registrada** (el recibo en su ubicación), independientemente de qué copia del binario ejecute el comando. Si conviven dos instalaciones (Cask y `script`), `doctor` lo informa junto con cuál tiene precedencia en el PATH.

## 8. Entorno del usuario

### 8.1 Reglas transversales

**Confirmación.** "Hay terminal" significa que stdin es una TTY. El bootstrap redirige stdin a la terminal de control cuando existe ([§8.2](#82-bootstrap-primera-instalación)), de modo que `curl | sh` sigue siendo interactivo.

| Tipo de operación | Con terminal | Sin terminal |
|---|---|---|
| No destructiva (`self install`, `self update`, `setup`) | Resumen de cambios y confirmación con la pregunta concreta (`¿Instalar el programa? [S/n] `, `¿Actualizar a la versión X? [S/n] `, `¿Deseas continuar con la descarga? [S/n] `); `--yes` la omite | Procede sin preguntar |
| Destructiva (`self uninstall`, `cleanup`, `setup --force-update`, degradar de versión, `speech remove`, `voice remove`, `xtask clean`) | Plan con cada ruta una vez, su categoría en español y su tamaño, y confirmación con la pregunta concreta (`¿Borrar lo indicado? [s/N] `, `¿Borrar la voz mi_voz? [s/N] `); `--yes` la omite | Exige `--yes`; sin él termina con `confirmation_required` y no borra nada. La línea `Solución:` muestra la orden real repetida con `--yes` |

Los dos prompts terminan con un espacio, para que la respuesta no quede pegada. Cancelar escribe `Cancelado.` (no destructiva) o `Cancelado; no se ha borrado nada.` (destructiva) y sale con 0.

**Simulación.** Toda operación destructiva acepta `--dry-run`: escribe por stdout el mismo plan que mostraría la ejecución (rutas, categorías, tamaños, cambios de PATH) precedido de la cabecera del comando y seguido, una sola vez, de `✓ Simulación completada · no se ha borrado nada` por stderr, sin modificar el disco. Con `--json`, el plan va dentro del envelope `planned`, con `context` y sin `stages`. En `cleanup` y en `self uninstall` el plan va solo en `planned` y `removed` queda vacío: una simulación no borra nada.

**Salida.** El contexto, las etapas, el cierre, los avisos y los errores van a stderr en español; los resultados (incluido el plan de una simulación), a stdout. Con `--json`, stdout contiene únicamente el envelope estándar del contrato de la CLI, con `status`, `reason` y los campos de cada operación.

**Resultados.** Los `reason` son contrato de máquina y se mantienen en inglés. Los códigos de salida numéricos se asignan en el contrato de la CLI respetando las familias existentes (0 éxito, 2 error de uso).

| `reason` | Operaciones | Significado | Resultado |
|---|---|---|---|
| `already_up_to_date` | `self update` | Ya se está en la versión objetivo | Éxito |
| `not_installed` | `self update`, `self uninstall` | No hay instalación registrada: ni recibo en el directorio de programa de la convención (el que `AVI_INSTALL_DIR` desvía) ni junto al ejecutable que corre | `uninstall`: éxito (idempotente); `update`: error, con el one-liner |
| `externally_managed` | `self *` | La copia la gestiona otra herramienta | Error, con el comando correcto |
| `unsupported_platform` | Bootstrap, `self install`, `self update`, `setup` | Target no soportado, o procesador sin las instrucciones exigidas (salvo en el bootstrap, que delega en `self install`); en el bootstrap de Windows, también un entorno de PowerShell sin los cmdlets estándar requeridos | Error (código 18); la versión instalada no cambia |
| `binary_incompatible` | Bootstrap, `self update` | El binario descargado no arranca en este sistema | Error, con diagnóstico |
| `network_error` | Bootstrap, `self update`, `setup` | Fallo de transporte o del servidor en la descarga tras reintentos (sin red, 5xx, límite de peticiones), o asset de `self update` sin longitud declarada | Error (código 20) |
| `io_error` | Bootstrap, `self install`, `self update`, `setup` | Espacio insuficiente o fallo local de E/S; en la provisión de modelos de `self install` y `self update` la causa viaja anidada en `models_cause` | Error (código 1); liberar espacio o corregir el disco |
| `model_unavailable` | `setup` (y anidado en `models_cause` de `self install` y `self update`) | Hugging Face rechaza un modelo fijado (401, 403 o 404): no existe o dejó de ser público | Error genérico (1); reintentar no lo resuelve |
| `release_unavailable` | Bootstrap, `self update` | GitHub responde 404 a la versión o al asset pedido | Error genérico (1); reintentar no lo resuelve |
| `checksum_mismatch` | Bootstrap, `self update` | El hash no coincide o falta en `SHA256SUMS.txt` | Error; nada modificado |
| `bundle_invalid` | `self install` | Falta un archivo obligatorio del bundle | Error; nada modificado |
| `daemon_stop_failed` | `self *`, `cleanup`, `setup --force-update`, `daemon start`, `daemon restart` | No se pudo detener el daemon | Error; nada modificado |
| `path_conflict` | `self install` | En la ruta del enlace hay un archivo ajeno (solo cubre el enlace; un fallo al escribir un archivo de arranque es `io_error`) | Error, salvo `--force` |
| `lifecycle_locked` | Todas | Hay otra operación de ciclo de vida en curso | Error |
| `sudo_not_supported` | `self install`, `self uninstall`, `cleanup` | Unix: la ejecución vino de `sudo` | Error genérico (1); nada modificado |
| `confirmation_required` | Destructivas | Sin terminal y sin `--yes` | Error de uso (2) |
| `usage_error` | Bootstrap, `cleanup` | Opción desconocida o versión que no es exactamente `X.Y.Z` (bootstrap); sin categoría (`cleanup`) | Error de uso (2) |
| `setup_failed` | `self install`, `self update` | Programa instalado, pero la provisión de modelos falló | Éxito parcial (código 11); reintentable con `setup` salvo que la causa sea `model_unavailable`; `self update` conserva la causa original validada del hijo en `models_cause` |
| `rolled_back` | `self install`, `self update` | Fallo durante el reemplazo; versión anterior restaurada | Error |
| `removal_scheduled` | `self uninstall` | Windows: el directorio se borra al terminar el proceso | Éxito |
| `program_dir_kept` | `self uninstall` | Todas: el resto se completó, pero el directorio de programa no se pudo borrar ni programar su borrado | Error con código propio (22) |

**Bloqueo.** El bloqueo es de SO (`flock` o `LockFileEx`) y se toma sobre dos archivos hermanos del directorio de programa registrado, el de bloqueo y la compuerta de traspaso ([§6](#6-modelo-de-rutas-y-propiedad)). El SO lo libera aunque el proceso muera. En vida del proceso, soltarlo es desbloquear de forma explícita y después cerrar el descriptor: un proceso hijo recién lanzado comparte el descriptor hasta su `exec`, y el cierre solo libera el bloqueo cuando se cierra la última copia. Todos los bloqueos son sin espera: la contención o un error del sistema terminan con `lifecycle_locked`, y la ruta es la misma para todas las operaciones (`cleanup` y `doctor --repair` incluidas), porque sale siempre del directorio de programa registrado.

- Las operaciones de ciclo de vida (`self install`, `self update`, `self uninstall`, `cleanup`, `doctor --repair`, `setup --force-update`) toman compuerta y bloqueo en modo **exclusivo**, en ese orden. `setup --force-update` lo es porque reescribe la caché de modelos que leen el daemon y los comandos de uso, y por eso además detiene el daemon antes de descargar.
- Los comandos de uso (los que leen o escriben datos y modelos: `translate`, `voice`, `speech`, `setup` sin `--force-update`, `daemon start`, `daemon restart` y `daemon serve`) toman ambos en modo **compartido** y lo retienen toda su vida: coexisten entre sí y no se cruzan con ninguna operación. `daemon serve` lo suelta al quedar registrado en `daemon.pid`, porque desde entonces lo alcanza la parada de las operaciones. Con una operación en curso terminan con `lifecycle_locked` sin lanzar nada, y por eso no arranca un daemon de la versión saliente en mitad de una actualización. No lo toman `daemon status`, `daemon stop`, `doctor` sin `--repair` ni las simulaciones `--dry-run`.
- `self update` suelta el bloqueo antes de lanzar el `self install` del binario nuevo, que lo necesita, pero **retiene la compuerta** hasta que el traspaso vuelve: ningún comando de uso se cuela en esa ventana. El hijo se reconoce por `AVI_HANDOVER_PARENT_PID` y toma solo el bloqueo; fijar esa variable a mano solo se salta la compuerta, porque el bloqueo exclusivo sigue excluyendo al uso y a las demás operaciones.
- `self install` retiene el bloqueo hasta terminar su provisión de modelos, y `self uninstall` borra el bloqueo y la compuerta como último paso con efectos.
- En Unix, tras bloquear se comprueba que el inodo bloqueado sigue siendo el de la ruta; si no, o si la ruta falta, el resultado es `lifecycle_locked`. Eso hace seguro el borrado final de `self uninstall`: quien abrió el archivo antes de que se desvinculara no cree tener un bloqueo que nadie respeta.

**Recuperación.** Al empezar, toda operación de ciclo de vida (y `doctor`, en modo informe):

1. Si existe un diario de transacción pendiente (`<programa>/.transaction.json`), completa el rollback restaurando lo aparcado, o el commit si la transacción ya estaba confirmada.
2. Barre por identidad exacta en raíces fijas, y solo lo que lleva token: clasifica el token de cada residuo y borra los de dueño `Dead`; conserva sin informar los `Ours`; conserva e informa los `Unknown`. Las raíces son:
   - los scratch `tmp/<token>/` del contenedor de caché;
   - los temporales con token del programa (recibo y diario), de la raíz de datos, del directorio del enlace del comando y de cada entrada de los almacenes de voces, habla y sesiones; el mismo recorrido identifica los stagings de voz;
   - los stagings de instalación hermanos del directorio de programa y los aparcados `.old-<token>-<nanos>` de su interior;
   - los `<destino>.removal-failed.log` junto al directorio de programa y junto a sus aparcados: se retiran cuando el destino ya no existe, y mientras exista se informa como fallo pendiente (el borrado diferido no se completó).

   `doctor` en modo informe y la recuperación comparten una única función de decisión, así que lo que el informe anuncia es lo que el barrido borra.

**Privilegios.** Ninguna operación pide elevación. En Unix, si se detecta ejecución vía `sudo` (uid 0 con `SUDO_USER` definido), se aborta: la instalación es per-user y con `sudo` acabaría en el perfil de root. Root sin `sudo` (contenedores) sí se permite. En Windows, si el proceso está elevado, se avisa de que la instalación se hará en el perfil de la cuenta que ejecuta.

**Red.** Solo HTTPS con TLS ≥ 1.2, reintentos acotados con espera creciente, respeto de las variables de proxy estándar (`HTTPS_PROXY`, `NO_PROXY`) y del proxy del sistema en Windows.

### 8.2 Bootstrap (primera instalación)

El bootstrap es el único código que corre antes de que exista el binario. Su responsabilidad se limita a **obtener, verificar y ejecutar** el bundle correcto. No integra el PATH, no provisiona modelos, no consulta versiones instaladas ni conoce rutas de estado: todo eso lo hace `self install`. Cada script es lo bastante corto para leerse entero antes de ejecutarlo; `install.sh` encierra toda su lógica en una función `main` que se invoca en la última línea, así que una descarga cortada no ejecuta nada.

**Publicación.** `install.sh` e `install.ps1` se publican como **assets de cada release**, con la versión estampada por el pipeline al publicar, y se incluyen en `SHA256SUMS.txt`. Así el bootstrap y el bundle de un release son siempre coherentes y la instalación no depende del estado de `main`.

| Uso | URL |
|---|---|
| Última versión | `https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/latest/download/install.sh` (o `install.ps1`) |
| Versión fijada | `https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/download/vX.Y.Z/install.sh` |
| Alternativa inspeccionable | Descargar el script, leerlo y ejecutarlo como archivo |

**Entradas.** Bajo `irm | iex` no se pueden pasar parámetros, así que toda opción tiene una variable de entorno equivalente.

| `install.sh` | `install.ps1` (como archivo) | Variable de entorno | Efecto |
|---|---|---|---|
| `--version X.Y.Z` | `-Version X.Y.Z` | `AVI_VERSION` | Instala esa versión en lugar de la estampada; debe ser exactamente `X.Y.Z` (si no, `usage_error`) |
| `--no-setup` | `-NoSetup` | `AVI_NO_SETUP=1` | No provisiona modelos |
| `--no-modify-path` | `-NoModifyPath` | `AVI_NO_MODIFY_PATH=1` | No modifica el PATH persistente |
| `--yes` | `-Yes` | `AVI_YES=1` | Acepta la confirmación (modo desatendido) |
| — | — | `AVI_DOWNLOAD_BASE_URL` | Base de descarga alternativa |

Ejemplos: `curl -fsSL <url> | sh -s -- --no-setup` y `$env:AVI_NO_SETUP = "1"; irm <url> | iex`.

**Flujo:**

1. **Detectar el target** según [§3](#3-targets-soportados). Si no está soportado → `unsupported_platform`, antes de descargar nada.
2. **Unix: rechazar `sudo`** ([§8.1](#81-reglas-transversales), privilegios).
3. **Resolver la versión**, por este orden: opción o variable, versión estampada, y (solo si el script se ejecuta sin estampar, desde el repositorio) la última estable, obtenida siguiendo la redirección de `https://github.com/<repo>/releases/latest`. Solo si esa redirección no entrega una etiqueta utilizable, el bootstrap consulta como respaldo `https://api.github.com/repos/<repo>/releases/latest` y extrae únicamente `tag_name`. El respaldo obtiene el mismo valor por otra vía y no degrada nada en silencio: si tampoco resuelve → `network_error`, antes de descargar nada. La versión resuelta debe ser exactamente `X.Y.Z` (solo dígitos y puntos, tres componentes); si no → `usage_error` (código 2), antes de descargar nada.
4. **Crear un directorio temporal propio** bajo el directorio temporal del sistema (`$TMPDIR` o `/tmp` en Unix; `%TEMP%` en Windows), con permisos solo del usuario. Si no se pueden restringir los permisos (`chmod` en Unix; la ACL en Windows) el bootstrap falla cerrado antes de descargar nada: borra el temporal ya creado y termina con error (`permission_error` en Windows). El bootstrap no crea nada junto al programa: el staging junto al programa lo crea después `self install`, con el bloqueo tomado.
5. **Comprobar el temporal antes de descargar.** Exige 512 MiB libres en el volumen de `$TMPDIR` o `%TEMP%`, cota fijada por el pico medido del bundle y su instalación; en Unix se mide con `df -Pk`, en Windows con `DriveInfo` sobre la raíz de unidad. En Windows, si el temporal está en un volumen montado dentro de una carpeta, esta medición puede corresponder a la unidad que lo contiene y no al volumen montado. Si no cabe → `io_error` (salida 1), con el volumen y el espacio libre disponible. En Unix, si `df` no existe o no responde, la comprobación se omite y los fallos de escritura conservan su clasificación de E/S.
6. **Unix: comprobar que el staging permite ejecutar ficheros.** Escribe un `#!/bin/sh` mínimo, le da permiso de ejecución y lo ejecuta. Si falla —el caso de un `$TMPDIR` montado `noexec`— el bootstrap aborta antes de descargar nada con `staging_not_executable` (salida 1), nombrando el directorio de staging y `TMPDIR`. No elige otro directorio en silencio: el diagnóstico de glibc, musl y 32 bits queda solo para un binario que no arranca desde un staging ejecutable.
7. **Descargar** el archivo del target y `SHA256SUMS.txt` por HTTPS. Anuncia `Descargando <archivo>...` antes de empezar; no se dibuja la barra nativa de PowerShell porque ralentiza la descarga en 5.1. Si GitHub responde 404 (la versión pedida no existe o no publica ese archivo) → `release_unavailable`, que reintentar no resuelve; un fallo de escritura reconocido (código 23 de `curl` en Unix o los códigos de disco lleno de Windows) → `io_error`; cualquier otro fallo de la descarga (sin red, 5xx, el 403 del límite de peticiones) → `network_error`.
8. **Verificar y extraer** en el directorio temporal. Localiza en `SHA256SUMS.txt` la línea cuyo nombre coincide exactamente con el archivo y compara el hash en minúsculas. Si el hash no coincide o falta → `checksum_mismatch`. Tras verificar, informa el tamaño descargado y la duración. El archivo y el contenido extraído coexisten en el staging; un fallo de extracción se clasifica como `io_error` y se borra el temporal.
9. **Comprobar el arranque** con `<temporal>/ai-voice-interconnector --version`. Si falla → `binary_incompatible` con diagnóstico ([§3](#3-targets-soportados)); la instalación existente no se toca.
10. **Delegar**: `<temporal>/ai-voice-interconnector self install`, pasando las opciones. En Unix, si stdin no es una terminal y `/dev/tty` está disponible, stdin se redirige desde `/dev/tty`.
11. **Terminar**: borrar el directorio temporal, tanto si hubo éxito como error (en Unix también ante `INT` y `TERM`), y propagar el código de salida de `self install`. Si el borrado falla, avisa con la ruta para que el usuario lo retire a mano y no cambia el código de salida.

**Requisitos de `install.sh`:** POSIX sh (dash, bash, busybox sh, zsh en modo sh); `curl` (exigido, sin `wget`: solo `curl` limita también las redirecciones a HTTPS); `sha256sum` o `shasum -a 256`; `tar` y `mktemp`.

**Requisitos de `install.ps1`:** compatible con PowerShell 5.1 y 7+.

- Todo el script se ejecuta dentro de un bloque con ámbito propio: `$ErrorActionPreference`, `$ProgressPreference` y las funciones no se filtran a la sesión del usuario.
- Bajo `irm | iex` nunca usa `exit` (un error no cierra la consola del usuario); ejecutado como archivo, termina con código ≠ 0 en caso de error.
- Delega en `self install` sin interceptar su salida: el binario escribe directamente en la consola, así que su resumen final llega al usuario, y el código de salida viaja por un canal propio, separado de esa salida. Si PowerShell capturara el stdout del binario, el resumen se perdería y, en PowerShell 5.1, se recodificaría con la página OEM de la consola, corrompiendo las tildes.
- Desactiva la barra de progreso durante las descargas (en PowerShell 5.1 ralentiza mucho `Invoke-WebRequest`) y habilita TLS 1.2 si falta.
- Usa `Invoke-WebRequest -UseBasicParsing`, `Get-FileHash`, `Get-Acl`, `Set-Acl` y `Expand-Archive`. Al arrancar, antes de descargar nada, verifica que esos cmdlets estén disponibles; si el entorno heredado los sombrea (el `PSModulePath` de PowerShell 7 bajo Windows PowerShell 5.1), importa los módulos estándar del propio motor desde su directorio de instalación, sin modificar `PSModulePath`, y si aun así faltan falla con `unsupported_platform` nombrando los cmdlets ausentes.
- Su efecto sobre la sesión es añadir el directorio de programa al PATH de esa sesión, para que el comando funcione sin abrir otra terminal. Tras el éxito informa `El comando ya está disponible en esta ventana.`; solo si hubo que reparar el entorno carga en ella los módulos estándar.
- El archivo es ASCII puro y sin BOM. Bajo `irm | iex` el cuerpo llega como texto sin `charset` (ISO-8859-1 en PowerShell 5.1, UTF-8 que conserva `U+FEFF` en 7): un BOM impide el parseo y un byte no ASCII corrompe los mensajes. Las tildes de los mensajes se componen con variables `[char]` definidas al inicio del bloque de ámbito propio.

### 8.3 `self install`

**Modo, según dónde está el ejecutable que se invoca:**

- **Fuera del directorio de programa** (bundle en staging o extraído a mano): instalación, o reemplazo si ya hay una versión.
- **Dentro del directorio de programa**: reparación. Se vuelven a aplicar la integración de PATH, los permisos, la limpieza de cuarentena y el recibo, sin copiar archivos.
- **Ejecutable sin bundle alrededor** (por ejemplo, `target/release`): `bundle_invalid`, con la indicación de usar `cargo xtask install`.

**Flujo de instalación.** Antes del primer paso se comprueban el target y el procesador ([§3](#3-targets-soportados)); si no son compatibles → `unsupported_platform`, sin tocar nada.

1. **Recuperación y bloqueo** ([§8.1](#81-reglas-transversales)).
2. **Validar el bundle** contra la lista de archivos de su target, fijada en compilación. Es la misma lista que usa `cargo xtask package`, de modo que empaquetado e instalación no pueden divergir. Si falta un archivo → `bundle_invalid`.
3. **Detectar la instalación previa**: registrada (recibo) o ajena (Cask en el PATH, que solo genera un aviso de coexistencia y precedencia).
4. **Resumen y confirmación.** Ejemplo:

   ```text
   Se instalará ai-voice-interconnector 0.24.0 (x86_64-unknown-linux-gnu)
     Programa:  ~/.local/opt/ai-voice-interconnector   (reemplaza 0.23.1)
     Comando:   ~/.local/bin/ai-voice-interconnector
     PATH:      se añadirá ~/.local/bin en ~/.bash_profile y ~/.bashrc
     Modelos:   se descargarán unos 3,7 GB en ~/.cache/ai-voice-interconnector/models
   ¿Instalar el programa? [S/n]
   ```

   La línea del `PATH` nombra todos los archivos de arranque que se van a modificar, separados por comas y con «y» antes del último.

   El prompt termina con un espacio después de `[S/n]`, aunque el bloque de Markdown no lo muestre.

   Con la integración del `PATH` ya hecha (entrada del registro en Windows, enlace del comando en Unix), la línea del `PATH` no anuncia cambios:

   ```text
     PATH:      ya está en el PATH de tu usuario; no se modifica.
   ```

   Con fish como shell y el directorio fuera del `PATH`, no hay archivo que modificar y la línea dice «fish no se modifica; al terminar se indica la línea que debes ejecutar.».

   Instalar una versión menor que la instalada es una degradación y se confirma como operación destructiva.
5. **Parar el daemon** si está activo, incluido el proceso residente del motor, con el protocolo estable entre versiones (`daemon.pid` + `POST /shutdown` + árbol de procesos). Si no se detiene → `daemon_stop_failed`, sin modificar nada.
6. **Reemplazo transaccional**, con el mismo algoritmo en los cuatro targets. Parte siempre de un staging propio, hermano del directorio de programa y con el token de este proceso en el nombre: si el bundle ya está en un staging con el token de este mismo proceso, se usa tal cual; en cualquier otro caso (descarga del bootstrap, staging de `self update`, extracción manual) `self install` lo copia, con el bloqueo ya tomado, a un staging nuevo `.ai-voice-interconnector-staging-<token>-self-install` y lo borra al terminar, con aviso si no puede. Esa copia se escribe en el volumen del programa, así que antes de crearla se comprueba que quepa el bundle completo —la suma de los archivos obligatorios, que es exactamente lo que se copia—: si no cabe → `io_error`, con el volumen y las dos cifras, antes de haber escrito nada.
   1. **Aparcar** el contenido actual del directorio de programa en `<programa>/.old-<token>-<único>/` por renombrado, registrándolo en el diario. En Windows, renombrar un ejecutable en uso está permitido; borrarlo no.
   2. **Colocar** el bundle nuevo. Los archivos se mueven desde el staging (renombrado en el mismo volumen), salvo el ejecutable que está corriendo, que se copia.
   3. **Ajustar permisos**: en Unix, 0755 para ejecutables y 0644 para el resto.
   4. **Confirmar**: marcar el diario como confirmado y borrar `.old-<token>-<único>/`. Si algo de dentro sigue en uso, el aparcado entero queda pendiente y la instalación lo retira como unidad con el borrado diferido ([§8.4](#84-self-update)); un archivo abierto no hace fallar el commit.
   5. **Revertir** si falla el paso 2 o el 3: retirar lo colocado, restaurar lo aparcado, borrar el diario → `rolled_back`.
7. **macOS**: eliminar `com.apple.quarantine` de forma recursiva en todo el directorio de programa, no solo en el ejecutable, porque el motor y la librería de ONNX Runtime también se ejecutan o cargan. Si el archivo se descargó por navegador y se extrajo con el Finder, todos los archivos heredan la cuarentena.
8. **Integración de PATH** ([§8.3.1](#831-integración-de-path)).
9. **Escribir el recibo** (de forma atómica).
10. **Provisionar como `setup`** en el mismo proceso (misma función de provisión: descarga según el estado real del almacén), salvo `--no-setup` ([§8.7](#87-setup-en-el-ciclo-de-vida)). Si falla → `setup_failed`: el programa queda instalado y el consejo depende de la causa anidada en `models_cause`: con `network_error` basta reintentar con `setup`; con `model_unavailable` reintentar no lo resuelve y hace falta una versión que vuelva a fijar el modelo. El bloqueo se retiene hasta aquí y se libera al terminar la provisión. La provisión es una etapa `downloading` por modelo pendiente, con el nombre del modelo en la fila desde que se abre: con terminal, su fila viva muestra en el detalle porcentaje, tamaño y velocidad de los últimos 3 s; sin terminal, se anuncia una vez (`[i/N] ● <modelo> · descargando`) y deja un latido cada 10 s; al terminar deja `[i/N] ✓ <modelo>` con duración, tamaño y velocidad media. La vista no escribe el total: el cierre del comando lo da.
11. **Cierre**: por stderr, tras el separador, `✓ ai-voice-interconnector <versión> instalado en <total>` (o `reparado en`), y nada más: ni detalles de `PATH:` o `Modelos:` ni consejo bajo el cierre. Lo que se hizo con el `PATH` lo dicen la nota de su etapa (`se añadió <bin>`) y, si esta pasada lo reescribió, un aviso `⚠` aparte de que las terminales ya abiertas no lo verán, con la línea que lo activa en la actual (`export PATH="…:$PATH"`; con fish como shell, `fish_add_path …`). Los detalles `PATH: …` y `Modelos: …` viven solo en el resumen previo a la confirmación.

#### 8.3.1 Integración de PATH

**Linux y macOS**

- El enlace simbólico `~/.local/bin/ai-voice-interconnector` apunta al ejecutable del directorio de programa. Se crea de forma atómica (enlace temporal + renombrado). Si en esa ruta hay algo que no es un enlace propio → `path_conflict`, salvo `--force`.
- Si `~/.local/bin` no está en el PATH y no se pasó `--no-modify-path`, se añade un bloque delimitado e idempotente al archivo de arranque del shell de `$SHELL` y a los archivos de arranque de otros shells que ya existen. Nunca se crea el archivo de un shell que no se detecta:

  | Shell de `$SHELL` | Archivo propio (se crea si no existe) |
  |---|---|
  | sh | `~/.profile` |
  | bash | el primero que exista entre `~/.bash_profile` y `~/.bash_login`; si no hay ninguno, `~/.profile` |
  | zsh | `${ZDOTDIR:-$HOME}/.zshrc` |
  | fish | ninguno: el bloque es sintaxis POSIX y fish no lo interpreta |

  Además se escribe en cada uno de estos archivos que ya exista: `~/.profile`, `~/.bash_profile`, `~/.bash_login`, `~/.bashrc` y `${ZDOTDIR:-$HOME}/.zshrc`. Todos los archivos escritos quedan en `profile_blocks` del recibo y `self uninstall` retira el bloque de cada uno.

  ```sh
  # >>> ai-voice-interconnector >>>
  case ":${PATH}:" in *":$HOME/.local/bin:"*) ;; *) export PATH="$HOME/.local/bin:$PATH" ;; esac
  # <<< ai-voice-interconnector <<<
  ```

- La escritura es transaccional: si falla en cualquier archivo, los ya escritos recuperan su contenido original (y el que no existía se borra) y la instalación termina con `io_error`, nombrando el archivo que falló y los que no se pudieron restaurar. Si el enlace del comando lo creó esa misma pasada, también se retira; el de una instalación previa válida se conserva.
- Con fish como shell y el directorio fuera del PATH, la instalación no escribe el bloque y el cierre indica la línea `fish_add_path <directorio>` que el usuario debe ejecutar.
- El proceso que ejecutó `curl | sh` no puede cambiar el PATH de su shell padre. El aviso del cierre trae la línea exacta para la sesión actual, `export PATH="<directorio>:$PATH"`.

**Windows**

- La entrada del directorio de programa se añade al valor `Path` de `HKCU\Environment`:
  - el valor se lee **sin expandir**;
  - la comparación es canónica: sin distinguir mayúsculas, ignorando separadores finales y considerando también la forma expandida de cada entrada;
  - la entrada se añade al final solo si falta;
  - se escribe **conservando el tipo** del valor (`REG_EXPAND_SZ` si no existía) y las entradas `%VAR%` intactas;
  - se difunde `WM_SETTINGCHANGE` ("Environment") con tiempo límite.
- Con `--no-modify-path` no se toca el registro, y el comando se invoca por su ruta completa.

Todo lo modificado queda en el recibo, y `self uninstall` lo revierte exactamente, sin reescribir nada más.

### 8.4 `self update`

```text
ai-voice-interconnector self update [--check] [--version X.Y.Z] [--force] [--no-setup] [--yes] [--json]
```

**Flujo:**

1. **Recuperación y bloqueo.**
2. **Leer el recibo y el canal** ([§7.2](#72-canales)). Si el canal es `homebrew` → `externally_managed` con el comando correcto; si no hay instalación → `not_installed` con el one-liner.
3. **Resolver la versión objetivo**: `--version`, o la última estable obtenida por la redirección de `releases/latest`, sin API. La API REST solo se usa como respaldo. Se respeta `AVI_DOWNLOAD_BASE_URL`.
4. **Comparar las versiones** semánticamente:
   - iguales → `already_up_to_date`, sin descargar nada (`--force` reinstala la misma versión);
   - objetivo menor → solo con `--version` explícito, y se trata como operación destructiva por la compatibilidad de datos.
5. **`--check`**: informa la transición (`0.23.1 → 0.24.0`, o que ya se está en la última) y termina sin cambios. En JSON: `current`, `latest`, `update_available` y `channel`.
6. **Resumen y confirmación.**
7. **Preparar el bundle nuevo**: descargar el archivo y `SHA256SUMS.txt` en un staging hermano del programa (`.ai-voice-interconnector-staging-<token>-update-<versión>`), verificar el SHA-256 (y la firma, cuando exista, [§11](#11-seguridad)), extraer, y comprobar que el binario nuevo arranca y que `--version` coincide con la versión objetivo. Antes de escribir el archivo se comprueba que el volumen tenga libre el doble de la longitud anunciada: si no → `io_error` con el volumen y las dos cifras, y el staging se borra. Es una estimación, no una garantía de que quepa el contenido extraído. Una respuesta sin longitud declarada se rechaza con `network_error`.
8. **Parar el daemon con el binario actual**, que conoce su propio protocolo y la ruta de su `daemon.pid`. Se anota si estaba en ejecución.
9. **Traspaso**: ejecutar `<staging>/ai-voice-interconnector --json self install --yes`, capturando stdout estructurado y dejando que el hijo herede stderr, donde pinta sus etapas anidadas dentro de la etapa `replacing`, sin numerar; se propagan las preferencias registradas en el recibo y `--no-setup` si se pidió. En éxito parcial, se valida y conserva `models_cause` del hijo; stdout inválido o sin causa es un error explícito de handover.

La variable interna `AVI_HANDOVER_PARENT_PID` se pasa exclusivamente al proceso hijo; no se modifica el entorno global del actualizador.
10. **Limpiar**: borrar el staging. El aparcado que siga en uso (en Windows, lo retiene el ejecutable del `self update` que lanzó el traspaso) lo retira el propio `self install` **como unidad**: un único borrado diferido de la carpeta `.old-*` entera, que espera por identidad a que ese proceso termine y borra con reintentos acotados, de modo que no queda una carpeta vacía ni se lanza un limpiador por archivo, y el registro de un fallo queda junto al aparcado, donde la recuperación lo busca. Si no se pudo programar, o el borrado falla, la recuperación de la siguiente operación lo completa.

    El borrado tiene **un solo mecanismo de plataforma** (`avi_lifecycle::removal::PathRemover`, que el binario implementa: `remove_dir_all` en Unix y el limpiador propio en Windows) y **dos políticas del motor con nombre**: `retire` para la basura del ciclo —el staging y el aparcado—, que borra ya, si no puede programa y si tampoco puede deja el artefacto al barrido, sin fallar nunca la operación; y `remove_program_dir` para el programa en uso ([§8.5](#85-self-uninstall)), que con el ejecutable dentro solo programa y, si no puede, falla. El limpiador recibe siempre la carpeta raíz de un artefacto propio, y la decisión es siempre del motor.
11. **Resultado**: `0.23.1 → 0.24.0`. Si el daemon estaba activo, el resumen indica cómo reiniciarlo.

**Garantías.** Un fallo antes del traspaso deja todo intacto. Un fallo durante el traspaso se revierte con la transacción del `self install` nuevo. Una interrupción en cualquier punto se recupera en la siguiente operación de ciclo de vida.

**Modelos.** El `setup` de la versión nueva provisiona los modelos cuyo pin cambió y poda las revisiones propias obsoletas ([§8.7](#87-setup-en-el-ciclo-de-vida)).

### 8.5 `self uninstall`

```text
ai-voice-interconnector self uninstall [--keep-data] [--dry-run] [--yes] [--json]
```

Actúa sobre la instalación registrada, sea cual sea la copia del binario que lo invoque.

1. **Recuperación y bloqueo.** Si el canal es `homebrew` → `externally_managed` con `brew uninstall --cask --zap ai-voice-interconnector`; para el estado, se sugiere `cleanup --all`.
2. **Plan**: rutas con tamaños del directorio de programa, la integración de PATH (enlace, bloques de perfil, entrada de registro) y el estado (salvo con `--keep-data`). También se listan, marcados como "no se tocará", los recursos compartidos. Con recibo, la última línea avisa de los datos que el SO guarda por su cuenta (permisos, reglas del firewall, preferencias de audio) y enlaza su documentación en la versión instalada, [`SELF.md`](../CLI/commands/SELF.md#datos-del-sistema-operativo); no es una ruta y no cuenta en la cabecera ni en el JSON.
3. **`--dry-run`**: imprime el plan y termina.
4. **Confirmación destructiva.**
5. **Parar el daemon.** Si falla → `daemon_stop_failed`, sin borrar nada.
6. **Borrar el estado** (salvo con `--keep-data`):
    - **Sin `--keep-data`: la raíz de datos entera**, y no el plan de `cleanup --all`. El motivo es que al desinstalar **desaparece el programa, y con él las voces de fábrica** (con recibo de instalación, `cleanup --all` las protege porque van embebidas en el binario y el programa sigue instalado, así que `setup` las vuelve a materializar; sin recibo, `cleanup --all` ya no las protege, porque ningún `self uninstall` retirará ese estado). Dejarlas sería residuo dentro de una raíz de propiedad exclusiva, de modo que el destino del estado es la raíz completa —que R1 permite porque es exclusiva— en vez de la lista de categorías. Los modelos siguen el plan de `--model`, con sus reglas de propiedad, y el scratch cae entero. Después, el ejecutor del árbol de propiedad poda los contenedores que quedaron vacíos.
   - **Con `--keep-data`: el plan de `cleanup --all` filtrado** —fuera modelos, voces, sesiones y habla, dentro configuración, logs y estado del daemon—, que es lo coherente con lo que el usuario ha pedido. El directorio de programa se borra igual en los dos casos: la bandera conserva el estado, no el programa.
7. **Revertir el PATH** según el recibo:
   - el enlace, solo si apunta al directorio de programa;
   - los bloques delimitados de los perfiles;
    - la entrada del registro, con comparación canónica, conservando el tipo del valor y difundiendo `WM_SETTINGCHANGE`.
8. **Borrar el directorio de programa** (con la regla R2). En Unix, directamente. En Windows, si el ejecutable en uso está dentro, se programa el borrado diferido → `removal_scheduled`: el Windows PowerShell del sistema, desacoplado del proceso anfitrión cuando este lo permite, espera por identidad a que termine este proceso y borra el destino con reintentos acotados, sin copiar ningún ejecutable. El destino es el contenedor más externo que, retirados el programa y sus archivos de bloqueo, quedaría vacío (o el propio directorio de programa si no hay ninguno). Un borrado correcto no deja registro alguno; si fallan todos los reintentos, deja `<destino>.removal-failed.log` junto al destino. Cuando el borrado es directo (Unix, o Windows con el ejecutable en uso fuera del directorio), una vez retirados el programa y sus archivos de bloqueo se podan los contenedores que solo los retenían. Si el directorio no se puede borrar ni programar → `program_dir_kept`, sin borrado parcial. Que el equipo no tenga Windows PowerShell (una directiva como AppLocker lo bloquea o se retiró) es una causa aceptada de ese `program_dir_kept`, y no tiene alternativa: `cmd.exe` no puede comparar el instante de creación del proceso, y esa comparación es lo que evita borrar con el proceso aún en uso cuando su PID se reutiliza.
9. **Borrar el archivo de bloqueo y la compuerta**, como último paso con efectos. En Unix se borran con el bloqueo aún tomado; en Windows se sueltan primero los descriptores propios, porque los ficheros se abren sin permitir su borrado. Si otro proceso los tiene abiertos en ese instante, el borrado falla, el fichero se queda (sin consecuencias) y se informa en `failed` como cualquier otro resto no borrado.

**Idempotencia:** sin recibo de instalación, termina con éxito y `not_installed` sin adoptar ni borrar raíces convencionales, aunque contengan estado. Con recibo válido, desinstala esa instalación registrada y retira sus raíces según propiedad. **Residuo:** cero dentro de las raíces de propiedad exclusiva. Lo compartido que no se borra se informa explícitamente.

### 8.6 `cleanup`

```text
ai-voice-interconnector cleanup (--model | --voices | --sessions | --synthetic-speech | --all) [--dry-run] [--yes] [--json]
```

| Flag | Borra | Nunca borra |
|---|---|---|
| `--model` | Modelos provisionados: todas las revisiones de los repos propios. La hoja exclusiva de la aplicación se borra entera siempre; de la caché compartida vigente, si la hay, solo los repos fijados | Modelos de otras herramientas en una caché compartida, si el usuario eligió `HF_HUB_CACHE` o `HF_HOME` (regla R3) |
| `--voices` | Voces de usuario (clonadas o importadas) y su registro | Voces de fábrica (van embebidas en el binario) |
| `--sessions` | El directorio de sesiones guardadas de la sesión en vivo (`<datos>/sessions`) | — |
| `--synthetic-speech` | Audio sintetizado guardado | — |
| `--all` | Todo lo anterior, más configuración, logs, `daemon.pid` y la hoja de temporales (`scratch`). **Sin recibo de instalación** (descarga manual, binario de `target/` o Cask de Homebrew, que no deja recibo) deja el estado en cero, como `self uninstall`: la raíz de datos entera (la voz de fábrica incluida, que se regenera en el primer uso), los modelos, los temporales, la poda de los contenedores vacíos y los ficheros de bloqueo y compuerta junto al directorio de programa, que son lo último que se borra | Programa e integración de PATH (eso es `self uninstall`) |

- Sin categoría → `usage_error`, sin borrar nada.
- Antes de borrar recursos que el daemon usa, se detiene el daemon.
- Cualquier invocación barre además los residuos de dueño `Dead` (scratch, temporales con token, stagings de instalación, aparcados y registros de borrado resueltos) y conserva e informa los de dueño `Unknown`.
- Tras borrar, el ejecutor del árbol de propiedad poda de abajo arriba los contenedores que quedaron vacíos (por ejemplo, el contenedor de caché tras `--all`). Un contenedor con entradas ajenas se conserva y se informa. Con recibo, `cleanup --all` no retira el contenedor raíz de la aplicación en Windows, porque conserva los datos de fábrica (las voces embebidas); `self uninstall` sí, y también `cleanup --all` sin recibo.
- Tras `--model`, la aplicación queda reintentable: `setup` descarga de nuevo lo necesario.
- La carpeta Vídeos del usuario (`AI Voice-InterConnector/<id de sesión>/`, desviable con `AVI_VIDEOS_DIR`), donde la interfaz guarda los MP4 exportados, está **fuera de la propiedad del programa**: ninguna categoría la borra, ni siquiera `--all` sin recibo, y `self uninstall` tampoco la toca en ningún caso.

### 8.7 `setup` en el ciclo de vida

Solo se especifican los aspectos de `setup` que afectan al ciclo de vida:

- Provisiona el conjunto de modelos fijado por la versión (pines), todos sin excepción: no hay modelos opcionales ni selección persistida, así que las actualizaciones provisionan siempre el conjunto completo.
- Antes de descargar, calcula el tamaño pendiente y comprueba el espacio disponible en el volumen de modelos; si no cabe, informa `io_error` con las cifras. Con terminal pide confirmación `[S/n]`; la omite con `--yes`. Sin terminal, procede. `self install` y `self update` provisionan sin esa pregunta, porque ya mostraron su propio resumen, y nunca fuerzan la re-descarga.
- `setup --force-update` es una operación de ciclo de vida: toma el bloqueo exclusivo, pide una confirmación destructiva y detiene el daemon antes de volver a descargar la selección sobre la copia existente, sin borrarla antes.
- Tras provisionar con éxito, **poda las revisiones obsoletas** de los repos propios, es decir, las que ya no corresponden al pin vigente, y el contenido de `blobs/` que ya no usa ninguna. `self install` y `self update` podan igual. En la carpeta de modelos **exclusiva** retira además todo repo `models--*` que `MODEL_REVISIONS` ya no fija, con su carpeta de `.locks` (la carpeta es de la aplicación y solo contiene modelos fijados); en una caché compartida no cambia (R3).
- Es idempotente: si todo está provisionado, no descarga nada.
- Al terminar mide la velocidad de la voz y avisa si el doblaje en vivo tendrá pausas, sin cambiar el resultado. `self install` también, salvo en el traspaso de `self update`.
- Las **migraciones de estado** entre versiones son responsabilidad del `setup` de la versión nueva, idempotentes y solo hacia delante.

### 8.8 `doctor`

`doctor` es el diagnóstico integral de la instalación y añade una sección de ciclo de vida (claves JSON entre paréntesis). Cada comprobación fallida entra en `failed` y determina exit 1 sin excepción por canal; en `unmanaged`, receipt ausente o PATH que no resuelve también fallan. No es una gate parcial de recursos para bootstrap.

| Dato | Contenido |
|---|---|
| Versión y target (`version`, `target`) | Los del binario en ejecución |
| Canal (`channel`) | `script`, `homebrew` o `unmanaged` |
| Instalación (`install`) | Directorio de programa y estado del recibo: válido o ausente |
| PATH (`path`) | Si el comando resuelve a esta instalación, si hay duplicados en el PATH (Cask + `script`) y el estado del enlace o de la entrada de registro |
| Pendientes (`pending`) | Diario de transacción, residuos de dueño muerto por familia (aparcados, stagings, scratch, temporales y registros de borrado resueltos), residuos de dueño no observable, borrados diferidos sin completar y directorios que no se pudieron listar |
| Modelos (`models`) | Provisionados, faltantes (evaluados contra el conjunto completo de pines), corruptos (presentes con algún fichero que no coincide con el nombre de su blob; comprobación `models_intact`) y revisiones obsoletas, con tamaños |
| Procesador (comprobación `cpu`) | Si tiene las instrucciones exigidas |
| Velocidad de la voz | Solo en texto: segundos de cálculo por segundo de voz. Es un aviso, no una comprobación |

## 9. Entorno del desarrollador

### 9.1 Requisitos por target

Las versiones fijadas (Rust, ONNX Runtime, FFmpeg y el motor TTS) se declaran **una sola vez, en `packaging/pins.json`**, y de ahí las consumen `cargo xtask doctor`, `cargo xtask bootstrap` y la CI; `cargo xtask doctor` es la fuente de verdad de qué requisitos faltan en una máquina. La tabla siguiente es un resumen de diseño de los requisitos por target: la guía de build no la repite y remite a `cargo xtask doctor`.

| Requisito | Windows x86_64 | Linux x86_64 / arm64 | macOS arm64 | Lo provee |
|---|---|---|---|---|
| Rust (versión fijada) | rustup | rustup | rustup | `rust-toolchain.toml` (rustup la instala sola) |
| Compilador C/C++ del workspace (CTranslate2) | Visual Studio Build Tools (C++) | gcc/g++ y `libgomp` y `libstdc++` estáticas | Xcode Command Line Tools | Sistema |
| CMake ≥ 3.20 | winget | Gestor de la distribución | Homebrew | Sistema |
| ONNX Runtime (runtime de STT, versión fijada) | Descarga del paquete NuGet oficial verificada con el SHA-256 fijado | Ídem | Ídem | `cargo xtask bootstrap` |
| FFmpeg (medios, versión fijada) | Descarga del artefacto fijado verificada con el SHA-256 fijado | Ídem | Ídem | `cargo xtask bootstrap` |
| sccache (opcional) | ✅ | ✅ | ✅ | `cargo install` o gestor |

### 9.2 `cargo xtask doctor`

Solo lectura. Para cada requisito informa si está correcto, falta o tiene una versión distinta de la fijada. Cuando algo falta, da el comando exacto de instalación para el gestor detectado (apt, dnf, pacman o zypper; `xcode-select` o `brew`; winget). Informa de FFmpeg, del ONNX Runtime y del motor TTS en sus versiones fijadas con su propia fila obligatoria. Informa además de la deriva del entorno: versión de ONNX Runtime distinta de la fijada y modelos no provisionados. Termina con éxito solo si están todos los requisitos obligatorios. Admite `--json`.

### 9.3 `cargo xtask bootstrap` (instalar y actualizar el entorno)

Es **convergente**: la misma orden prepara el entorno la primera vez y lo pone al día después de un `git pull`. Si nada cambió, no hace trabajo.

1. Ejecuta `doctor`. Para los requisitos del sistema que falten, imprime los comandos de instalación. Con `--system`, los ejecuta, y es la única operación de toda la especificación que puede pedir `sudo` o UAC, y solo por petición explícita.
2. Asegura los componentes de Rust necesarios (clippy, rustfmt y, si se usa cobertura, las herramientas LLVM). La versión de Rust ya la aplica `rust-toolchain.toml`.
3. Asegura los recursos fijados para el target del host, reutilizando los que ya estén completos y descargando los demás por HTTPS (TLS ≥ 1.2): ONNX Runtime en `ort-bundle/`, cuyo paquete NuGet debe tener el SHA-256 que fija `packaging/pins.json` (clave `ort_nupkg_sha256`) y traer la librería esperada con tamaño mayor que cero, con el marcador `.ort-sha256` con el hash del paquete; y FFmpeg en `ffmpeg-bundle/`, cuyo artefacto debe tener el SHA-256 fijado (clave `ffmpeg_sha256`) y superar la prueba de humo, con el marcador de ese hash; y el motor TTS en `engine-bundle/`, cuyo paquete debe tener el SHA-256 fijado (clave `voice_engine_sha256`), con el marcador `.evolutivex-voice-engine-sha256`. Falla si alguna comprobación no se cumple. La puerta de pruebas con recursos y `package` aseguran los recursos con la misma función, de modo que tras `bootstrap` no vuelven a descargar nada y `cargo xtask verify-resources` los da por completos.
4. Con `--models`, provisiona los modelos ejecutando `setup` con el build local.
5. Imprime un resumen del estado alcanzado.

### 9.4 `cargo xtask package`

Produce el bundle y el archivo de release del target del host. No hay compilación cruzada: cada target se empaqueta en su runner nativo.

1. Valida la versión contra `--expect-version` (en CI, el tag).
2. Compila el binario desde el árbol actual con `cargo build --release --package ai-voice-interconnector --features full`, más los argumentos que reciba tras `--` (en CI, `--verbose --timings`), y exige los documentos de licencia. Es la única fuente del binario del bundle: un `target/release/` de otra compilación nunca llega a empaquetarse, y con el árbol al día Cargo no rehace nada. El motor TTS lo aprovisiona en `engine-bundle/` la misma función que `bootstrap`.
3. Hace la única prueba de humo del binario, con la raíz de datos y el contenedor de caché en un temporal propio para no tocar el estado del usuario: `version --json` con el nombre, la versión del `Cargo.toml` y la `schema_version` vigente; `voice list --json` con `default`; `speech denoise --help` y el rechazo del alias raíz `denoise`.
4. Asegura `ort-bundle/` y `ffmpeg-bundle/` en sus versiones fijadas con la misma función que `bootstrap` (reutiliza cada uno si está completo y su marcador coincide; si no, lo descarga).
5. Monta el bundle con la lista canónica de archivos del target (la misma que valida `self install`): ejecutable, motor TTS, ONNX Runtime (más las DLL del runtime de VC++ en Windows), el ejecutable de FFmpeg y documentos de licencia.
6. Comprime de forma determinista (`.tar.gz` o `.zip`) con el nombre convencional.

Los cuatro jobs de build de CI invocan este comando en lugar de repetir cada uno su propio staging. El job de publicación estampa la versión en los bootstrap, los añade como assets y calcula `SHA256SUMS.txt` sobre todos los assets.

### 9.5 `cargo xtask install`

Ejecuta `package --no-compress`, que compila el binario, en un staging y después `<staging>/ai-voice-interconnector self install` (sin canal: deja una instalación `script`). El build local queda instalado **por el mismo camino que un release**, de modo que cada instalación de desarrollo ejercita el instalador real. `--no-setup` y `--yes` se reenvían a `self install`; con `--yes` se instala sin terminal.

- **Volver al release publicado**: `ai-voice-interconnector self update --force`.
- **Desinstalar**: `ai-voice-interconnector self uninstall`, o `cargo run -- self uninstall` si la copia instalada está rota.

### 9.6 `cargo xtask clean`

| Capa | Flag | Contenido | Mecanismo |
|---|---|---|---|
| Repositorio | `--repo` (por defecto) | `target/`, `ort-bundle/`, `ffmpeg-bundle/`, salidas de `package`, binario y cobertura | `xtask` |
| Aplicación | `--app` | Instalación y estado del usuario | Delegado en `self uninstall --yes` y, si este responde `not_installed` (o si el canal es `homebrew`), en `cleanup --all --yes`, ejecutado con el binario del repositorio |
| Ambas | `--all` | Aplicación y después repositorio | Ídem |
| Global | `--global` (nunca incluida en `--all`) | Cachés regenerables de Cargo bajo `CARGO_HOME` (`registry/{cache,src,index}` y `git/{db,checkouts}`) y, en un Windows con MSYS2 instalado, el contenido del `CacheDir` de pacman declarado en su `pacman.conf` | `xtask` |

- `--global` es explícita y, sola, no limpia el repositorio. Nunca toca `CARGO_HOME/bin`, rustup, la caché de sccache ni la instalación de MSYS2.
- La capa repo retira `target.removal-failed.log` (el registro que deja el borrado diferido de `target/` cuando falla) si `target/` ya no existe, y lo informa mientras siga existiendo.
- **Confinamiento de temporales.** `.cargo/config.toml` fija `TMP`, `TEMP` y `TMPDIR` a `target` para todo lo que lanza Cargo (pruebas, `cargo run`, `cargo xtask`), de modo que los restos de una prueba abortada quedan bajo `target/` y los retira esta orden. Los temporales de `xtask` usan los prefijos de sus pruebas. Antes de guardar la caché de `target/`, la CI retira los temporales `.tmp*` de `tempfile`, los directorios de prueba cuyos prefijos reconoce la poda fina y la raíz `golden-avi-daemon`, también si son recientes; `cargo xtask pins --check` verifica que la orden de la CI cubra todos esos nombres.
- **Sandboxes de prueba huérfanos.** Las pruebas crean su sandbox con `tempfile`, que lo borra al soltarse; si la corrida se interrumpe, el `Drop` no corre y el directorio queda en el temporal. La poda fina los retira del temporal del **sistema** —donde caen las corridas que no pasaron por Cargo— y de `target/`, y solo los que su nombre reconoce como propios del motor. El criterio de borrado depende de la familia: la que lleva el **PID** en el nombre —el sandbox de ciclo de vida— se decide por el proceso, de modo que la carpeta de un PID muerto se borra aunque sea reciente y la de un PID vivo se respeta aunque sea vieja; las demás familias se borran por **antigüedad**, más de un día, porque su nombre no lleva PID y la antigüedad es lo único que distingue el residuo de una corrida viva. La raíz `golden-avi-daemon/<pid>` se barre por PID, por la misma razón que la familia del sandbox de ciclo de vida. En Windows, la capa repo borra también, con o sin `--prune`, las claves de registro de prueba de `HKCU\Software` (`AI-Voice-InterConnector-sandbox-<pid>-…` y `AI-Voice-InterConnector-lifecycle-test-<pid>-…`) cuyo PID ya no vive, porque no están bajo `target/`.
- Detiene primero los daemons lanzados desde `target/`.
- `--prune` modera la capa repo a la poda fina (cachés, cruces ajenos y PDBs viejos) y conserva la compilación vigente; el defecto sin flag no cambia. Ver [CONTRIBUTING.md](../../CONTRIBUTING.md).
- Nunca borra código fuente versionado.
- Aplica las reglas de confirmación de [§8.1](#81-reglas-transversales): `--dry-run`, y `--yes` obligatorio sin terminal.
- En Windows, el `xtask.exe` en ejecución se borra con la misma implementación de borrado diferido que el producto (el crate `avi-process`).

### 9.7 Mapa de operaciones del desarrollador

| Necesidad | Comando |
|---|---|
| Preparar el entorno por primera vez | `cargo xtask bootstrap` |
| Actualizar el entorno tras `git pull` | `cargo xtask bootstrap` |
| Verificar el entorno | `cargo xtask doctor` |
| Reproducir el artefacto de release | `cargo xtask package` |
| Instalar el build local | `cargo xtask install` |
| Desinstalar el build local | `ai-voice-interconnector self uninstall` |
| Limpiar el repositorio / la aplicación / todo | `cargo xtask clean` / `clean --app` / `clean --all` |

## 10. Matriz de paridad por target

| Operación | Windows x86_64 | Linux x86_64 | Linux arm64 | macOS arm64 |
|---|---|---|---|---|
| Primera instalación | `irm …/install.ps1 \| iex` | `curl …/install.sh \| sh` | Ídem | Ídem (o Cask) |
| Directorio de programa | `%LOCALAPPDATA%\Programs\ai-voice-interconnector` | `~/.local/opt/ai-voice-interconnector` | Ídem | Ídem |
| Integración de PATH | `HKCU\Environment\Path` (tipo conservado) + `WM_SETTINGCHANGE` | Enlace en `~/.local/bin` + bloque en los perfiles | Ídem | Ídem |
| Particularidad | Ejecutable en uso: se aparca y se borra de forma diferida | glibc ≥ 2.28 comprobada al arrancar | Ídem + userland de 64 bits | Cuarentena limpiada en todo el bundle; detección correcta bajo Rosetta |
| Actualizar | `ai-voice-interconnector self update` | Ídem | Ídem | Ídem (Cask: `brew upgrade --cask`) |
| Desinstalar | `ai-voice-interconnector self uninstall` | Ídem | Ídem | Ídem (Cask: `brew uninstall --cask --zap`) |
| Limpiar estado | `ai-voice-interconnector cleanup …` | Ídem | Ídem | Ídem |
| Provisión de modelos | `setup` encadenado por `self install` | Ídem | Ídem | `setup` **ofrecido** (Cask): paso explícito, no encadenado |
| Entorno de desarrollo | `cargo xtask bootstrap` (Build Tools + CMake) | `cargo xtask bootstrap` (apt/dnf/pacman/zypper) | Ídem | `cargo xtask bootstrap` (Xcode CLT, Homebrew) |

Las diferencias entre columnas son mecanismos idiomáticos de cada SO. La experiencia (comandos, confirmaciones, resultados, residuo, aviso del plan de `self uninstall` y frontera de los datos del sistema operativo) es la misma.

El uso de la aplicación (CLI, daemon, voces de fábrica y de usuario, esquemas `--json` y códigos de salida) tampoco varía entre SO; solo cambia el backend de audio, una tecnología equivalente y no una diferencia de experiencia.

La provisión es la única fase cuyo **mecanismo** difiere: los canales que invocan `self install` la encadenan, y los que no (el Cask de Homebrew y la descarga manual) la ofrecen como paso explícito. La experiencia buscada —el modelo disponible al terminar de instalar, o con un paso explícito y visible que el usuario puede lanzar cuando quiera— se mantiene en los tres sistemas.

### Brechas conocidas

Son las únicas asimetrías que permanecen abiertas, por decisión y no por olvido. Cada una se clasifica según el [criterio de clasificación del goal](../GOAL.md#clasificación-de-specs): las de **código** se cierran en el goal inmediato; las de **experiencia** que dependen de un tercero o del canal de instalación quedan diferidas al [goal a largo plazo](../GOAL.md#goal-a-largo-plazo).

| Brecha | Targets | Situación |
|---|---|---|
| **Firma de código** | Windows y macOS | Los binarios no van firmados ni notarizados. Los one-liners descargan por CLI (sin Mark-of-the-Web) y `self install` limpia la cuarentena de macOS; un archivo descargado por navegador y el Cask de Homebrew, que no la limpia, sí disparan SmartScreen o Gatekeeper. Es cross-SO y está diferida al goal a largo plazo porque depende de terceros (el proveedor del certificado de Windows y Apple Developer). Ver [§11](#11-seguridad) y [SECURITY.md](../../SECURITY.md#artefactos-sin-firmar) |
| **Cobertura de arquitecturas** | Todos | Solo los cuatro targets de [§3](#3-targets-soportados); no hay Windows ARM64 ni macOS Intel. Es una limitación de toolchain aceptada |
| **Provisión de modelos en los canales que no invocan `self install`** | macOS (Homebrew) y descarga manual | Estos canales no encadenan la provisión: el `setup` queda como paso explícito que el canal ofrece (el `caveat` del Cask remite a `ai-voice-interconnector setup`; el README, en la descarga manual). La diferencia es de mecanismo y la paridad ideal la tolera («`setup` encadenado u ofrecido»). El Cask no la encadena porque un hook de post-instalación congelaría `brew install` durante los 3,37 GB de la descarga, sin barra de progreso propia, sin timeout y sin estado reanudable. Además, el canal Cask exige tener Homebrew, un prerrequisito que el one-liner no tiene: eso es un prerrequisito de canal, no una diferencia de experiencia. Diferida al [goal a largo plazo](../GOAL.md#goal-a-largo-plazo) |

Al abrir o cerrar una brecha se actualiza esta tabla. El historial de las ya cerradas queda en `CHANGELOG.md`.

## 11. Seguridad

- **Transporte**: solo HTTPS (en `curl`, `--proto '=https' --tlsv1.2`), sin vuelta atrás a HTTP.
- **Integridad**: el SHA-256 del archivo se verifica contra `SHA256SUMS.txt` antes de extraer o ejecutar nada, buscando el nombre exacto del archivo.
- **Autenticidad (limitación actual)**: `SHA256SUMS.txt` procede del mismo release que el archivo, así que detecta corrupción, pero no un release comprometido. **Mejora aprobada, diferida**:
  - firmar `SHA256SUMS.txt` con una clave ed25519 (formato minisign) en el job de publicación;
  - embeber la clave pública en el binario, para que `self update` verifique la firma sin herramientas externas;
  - en el bootstrap, verificar la firma solo si `minisign` está disponible. La primera instalación sigue confiando en HTTPS y en GitHub, como cualquier `curl | sh`.
- **Código remoto**: lo único que se ejecuta sin verificación previa es el propio bootstrap, algo inherente a `curl | sh` e `irm | iex`. Por eso es mínimo, se publica como asset versionado, figura en `SHA256SUMS.txt` y tiene una alternativa inspeccionable.
- **Privilegios**: nunca se eleva (salvo `cargo xtask bootstrap --system`, por petición explícita); se rechaza `sudo` en Unix y se avisa si el proceso está elevado en Windows ([§8.1](#81-reglas-transversales)).
- **Borrado**: rige por las reglas R1–R3 ([§6](#6-modelo-de-rutas-y-propiedad)). Ni una variable de reubicación ni un recibo manipulado pueden ampliar el alcance del borrado.
- **Staging y temporales**: se crean con permisos exclusivos del usuario.
- **Reputación de binarios sin firmar**: la descarga por CLI no aplica Mark-of-the-Web y `self install` limpia la cuarentena de macOS. Estas medidas mitigan el síntoma; la solución de fondo es la firma de código (goal a largo plazo, [SECURITY.md](../../SECURITY.md#artefactos-sin-firmar)).
- **Sin telemetría**: ninguna operación envía información. Las únicas peticiones de red son las descargas de releases y de modelos.

## 12. Estrategia de pruebas

| Nivel | Qué cubre | Dónde corre |
|---|---|---|
| Unitarias (Rust) | Detección de target, comparación de versiones, lectura y escritura del recibo, edición de PATH (bloques de perfil; lista de PATH de Windows con conservación del tipo), planificador de transacciones y rollback, plan de limpieza (reglas de propiedad) | Las 3 puertas de test |
| Integración (Rust, aislada) | Ciclos completos install → update → update sin cambios → uninstall; checksum inválido; interrupción y recuperación; daemon activo durante la actualización; canal `homebrew`; confirmación sin terminal | Las 3 puertas, con las raíces reubicadas a temporales y un servidor HTTP local que sirve releases falsos (`AVI_DOWNLOAD_BASE_URL`). En Windows, la integración de PATH se prueba sobre una clave de registro de prueba |
| Bootstrap | Detección de target, resolución de versión, checksum inválido, binario incompatible, paso de opciones y ausencia de efectos en la sesión de PowerShell; propagación del cierre y del código de salida de `self install`, con la guarda sobre el AST de que el bootstrap no intercepta su salida; validación `X.Y.Z` de la versión; ejecución real de `irm \| iex` contra el servidor local con PowerShell 5.1 y 7; guarda de codificación ASCII de los `.ps1` | bats (Linux, macOS), contra `openssl s_server` por HTTPS, y Pester (Windows), contra `Serve.ps1` por HTTP |
| Humo del empaquetado | `cargo xtask package`, luego `self install --no-setup --no-modify-path` en un sandbox, luego `--version` | Los 4 jobs de build (cubre Linux arm64, que no tiene puerta de test propia) |
| E2E real | One-liner contra el release publicado, en máquinas reales | Manual, fuera del pipeline, según la política actual de validación E2E |

Las interrupciones se simulan con un punto de inyección de fallos que solo existe en builds de prueba, nunca en el binario distribuido.

## 13. Papel de la documentación

| Documento | Papel tras la implementación |
|---|---|
| `docs/specs/LIFECYCLE.md` (este) | Fuente de verdad funcional del ciclo de vida |
| `README.md` | Portada autosuficiente sin conexión: requisitos, instalación por SO (one-liners, Homebrew, descarga manual con checksum), primer arranque, `setup` inicial, primeros pasos, los tres comandos esenciales del ciclo de vida (`self update`, `self uninstall`, `cleanup`), uso ético, licencia e índice de la documentación |
| `USAGE.md` | Guía de uso con el programa ya instalado: comandos y `--json`, modelos, ciclo de vida completo (`self`), daemon, clonación y solución de problemas; remite al README para instalar |
| `docs/CLI/README.md` | **Índice** de `docs/CLI/`: el árbol de documentos, la tabla de comandos de nivel superior (con `self` y **sin** `uninstall`) y la tabla de códigos de salida, incluidos los del ciclo de vida |
| `docs/CLI/CONTRACT.md` | Contrato normativo de toda la CLI: superficie, despacho al daemon, validación, códigos de salida, canal de error, envelope `--json` y las dos versiones de esquema; incluye el contrato con el plugin de narración |
| `docs/CLI/commands/SELF.md` | Documento del grupo `self`: los tres modos de `self install`, sus once pasos, `setup_failed` como éxito parcial y el alcance real de `self uninstall` sobre el estado |
| `docs/CLI/commands/CLEANUP.md` | Documento de `cleanup` **contra el módulo `cleanup` de `avi-lifecycle`**: el planificador único, las reglas R1 y R3 que aplica `cleanup`, el gate de categoría y la confirmación destructiva |
| `docs/CLI/commands/SETUP.md` | Documento de `setup` **contra el módulo `setup` de `avi-lifecycle`**: selección, idempotencia, caché exclusiva de modelos y la poda que usa `self update` |
| `docs/CLI/commands/DOCTOR.md` | Documento de `doctor` **contra el módulo `doctor` de `avi-lifecycle`**: las nueve claves del envelope, los chequeos y el veredicto de un solo objeto |
| `docs/BUILD.md` | Guía de compilación: comandos de `cargo xtask` para el entorno de desarrollo; los requisitos, vía `cargo xtask doctor`. No contiene análisis de CI |
| `CONTRIBUTING.md` | Guía de contribución: flujo de trabajo, con el flujo de ramas trunk-based sobre `main`, y condiciones para proponer cambios |
| `docs/CI.md` | Análisis de por qué el pipeline de CI tiene la forma que tiene y cómo se comportan sus cachés; la definición ejecutable es la configuración del pipeline |
| `.github/PULL_REQUEST_TEMPLATE.md` | Plantilla de descripción de los pull requests: problema, verificación y comprobaciones previas |
| `docs/DISTRIBUTION.md` | Canales (script, Cask), antivirus y runbook de reporte a Microsoft |
| `docs/DESIGN.md` | Arquitectura, motor TTS, estructura del proyecto, comandos y UX de audio interactivo; su árbol describe las piezas vigentes |
| `docs/GOAL.md` | Especificación ideal del producto y clasificación de specs, con la firma de código en el goal a largo plazo |
| `docs/MANUAL-VALIDATION.md` | Procedimiento operativo de la validación end-to-end manual: la matriz de la CLI que CI no puede ejercitar, con la caché de modelos y la integración de `PATH` vigentes |
| `docs/RELEASING.md` | El corte y la publicación: bump de las cinco versiones, promoción de `[No publicado]` y registro de recuperación por `cargo xtask cut`, publicación manual por tag y los gates del tag |
| `docs/CLI/commands/DAEMON.md` | Documento del grupo `daemon`: ciclo de vida del servidor nativo que mantiene los modelos residentes en memoria y sus subcomandos |
| `docs/CLI/commands/SPEECH.md` | Documento de `speech`: síntesis, transcripción y doblaje voz→voz, y el CRUD de los audios sintetizados persistidos |
| `docs/CLI/commands/VOICE.md` | Documento de `voice`: registro de voces (fábrica y clonadas), con `clone` delegable al daemon y `list`/`remove` siempre locales |
| `docs/CLI/commands/TRANSLATE.md` | Documento de `translate`: traducción de texto es↔en, delegable al daemon o ejecutada con el motor local |
| `docs/CLI/commands/DEVICES.md` | Documento de `devices`: enumeración de los dispositivos de salida de audio y de la entrada y la salida predeterminadas, sin subcomandos, sin estado y sin daemon |
| `docs/CLI/commands/VERSION.md` | Documento de `version`, el único comando de nivel superior sin motor en `avi-lifecycle`: lo resuelve `handle_version` en `src/main.rs`, y por eso el envelope `--json` es toda su superficie |
| `THIRD-PARTY-LICENSES.md` | Inventario y avisos de licencias de terceros: dos regiones generadas por `cargo xtask licenses` desde las dependencias distribuidas (el inventario y los textos de licencia con sus titulares, más la tabla de componentes que no vienen de Cargo) y las secciones curadas; gobierna el aviso de atribución de los pesos de modelo |
| `SECURITY.md` | Política y runbook: Mark-of-the-Web, los dos bootstrap como única ejecución previa al binario, y el aviso de binarios sin firmar diferido al goal a largo plazo |
| `AGENTS.md` | Directrices de trabajo en este repositorio: idioma, surgicalidad, disciplina de versionado y prohibiciones; gobierna a quien modifica el proyecto, no al usuario final |
| `CHANGELOG.md` | Historial de cambios por versión; la sección `[No publicado]` se cura durante el desarrollo y `cargo xtask cut` la promueve |
| `SOURCE-OFFER.md` | Aviso de disponibilidad de la fuente (MPL-2.0 §3.2), generado con `cargo xtask source-offer` desde la versión, los pines y los crates MPL-2.0 de terceros (FFmpeg, sus fuentes y su configuración de build incluidos) y actualizado en el corte de release |
| `docs/dev/CONTEXT-OPTIMIZATION.md` | Guía de desarrollo sobre la optimización de contexto de los agentes de código con Engram y Codebase Memory MCP |
| `docs/issues/README.md` | Índice y convenciones del registro de defectos: estructura común de cada informe transitorio en investigación |
## 14. Criterios de aceptación

**Instalación**

1. En una máquina limpia de cada target, el one-liner deja el comando disponible en una terminal nueva, `doctor --json` en estado correcto y un recibo válido.
2. Repetir el one-liner con la misma versión termina con éxito y deja el mismo estado, sin entradas de PATH ni bloques de perfil duplicados.
3. Un checksum incorrecto termina con `checksum_mismatch` sin modificar nada fuera del staging, y el staging se borra.
4. En un target no soportado, el bootstrap termina con `unsupported_platform` antes de descargar el archivo. En un procesador sin las instrucciones exigidas, `self install` termina igual, sin alterar la versión que ya hubiera.
5. En Linux con glibc < 2.28 o con musl, el bootstrap termina con `binary_incompatible` y un diagnóstico, sin tocar la instalación existente.
6. Con `--no-setup` no se descarga ningún modelo. Sin esa opción, un fallo de `setup` deja el programa instalado y termina con `setup_failed`.
7. En Windows, el tipo del valor `Path` de HKCU y sus entradas `%VAR%` quedan intactos después de instalar y de desinstalar.
8. Bajo `irm | iex`, un error no cierra la consola, y la sesión no conserva variables de preferencia ni funciones del instalador.
9. En macOS, ningún archivo del directorio de programa conserva `com.apple.quarantine`, tampoco cuando el archivo se descargó por navegador.
10. Con `curl | sh` y una terminal disponible, las confirmaciones son interactivas.

**Actualización**

11. `self update` estando en la última versión termina con `already_up_to_date` sin descargar nada.
12. `self update --check` informa la transición y no modifica el disco.
13. Con el daemon activo, la actualización lo detiene antes del reemplazo y termina con éxito en los cuatro targets, incluido Windows con el ejecutable en uso.
14. Interrumpir la actualización en cualquier punto deja operativa la versión anterior, y la siguiente operación de ciclo de vida completa la recuperación.
15. En el canal `homebrew`, `self update` termina con `externally_managed` e indica el comando correcto.
16. Después de actualizar, los modelos cuyo pin cambió quedan provisionados y las revisiones propias obsoletas quedan podadas.

**Desinstalación y limpieza**

17. `self uninstall --yes` elimina el programa, la integración de PATH y el estado, sin residuo dentro de las raíces de propiedad exclusiva. En Windows puede terminar con `removal_scheduled`, y el directorio desaparece cuando el proceso termina. Si el borrado no puede programarse, el comando termina con `program_dir_kept` y nunca con éxito.
18. `self uninstall --keep-data` conserva modelos, voces, sesiones y audios sintetizados.
19. Sin terminal y sin `--yes`, toda operación destructiva termina con `confirmation_required` y no borra nada.
20. `--dry-run` en cualquier operación destructiva lista rutas y tamaños sin modificar el disco.
21. Repetir `self uninstall` en un sistema ya limpio termina con éxito (`not_installed`).
22. Cada categoría de `cleanup` borra solo su alcance, y `cleanup` sin categoría termina con `usage_error`.
23. Ninguna operación borra recursos compartidos: una caché HF configurada por el usuario (salvo los repos propios), `~/.cargo` o sccache.

**Entorno del desarrollador**

24. En una máquina con los requisitos del sistema, `cargo xtask bootstrap` deja el entorno listo para `cargo test` y para `cargo run --features full` con STT. Repetirlo sin cambios en el repositorio no hace trabajo.
25. `cargo xtask package` produce en el host un archivo con el mismo layout que el del release de ese target.
26. `cargo xtask install` instala el build local por el mismo camino que el one-liner, como instalación `script`.
27. `cargo xtask clean` sin flags solo borra la capa del repositorio.

**Organización**

28. La raíz del repositorio no contiene scripts de ciclo de vida, y ninguna ruta de instalación o de estado se define fuera de `avi-shared` —la fuente única, que los crates consumen directamente—. Las rutas se definen únicamente en `avi-shared`, donde son datos que también consume `xtask` sin red ni TLS; la exigencia es **una sola definición de rutas**, y su unicidad se comprueba en el sitio donde vive la definición.
