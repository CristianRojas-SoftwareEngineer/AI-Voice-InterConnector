# Política de seguridad

## Tabla de contenidos

- [Versiones soportadas](#versiones-soportadas)
- [Cómo reportar una vulnerabilidad](#cómo-reportar-una-vulnerabilidad)
- [Modelo de amenaza](#modelo-de-amenaza)
  - [Daemon local (modo daemon)](#daemon-local-modo-daemon)
  - [Motor TTS residente](#motor-tts-residente)
  - [Modelo y provisión](#modelo-y-provisión)
  - [Contenido generado](#contenido-generado)
  - [Nota sobre los bootstrap de una línea](#nota-sobre-los-bootstrap-de-una-línea)
- [Artefactos sin firmar](#artefactos-sin-firmar)
  - [Runbook: reportar un falso positivo de Defender Antivirus (WDSI)](#runbook-reportar-un-falso-positivo-de-defender-antivirus-wdsi)
  - [Runbook: bloqueo de Gatekeeper en macOS](#runbook-bloqueo-de-gatekeeper-en-macos)

## Versiones soportadas

AI Voice-InterConnector está en desarrollo activo pre-1.0. Solo la última versión publicada
recibe correcciones de seguridad.

| Versión | Soportada |
|---------|-----------|
| Última versión publicada | ✅ |
| Versiones anteriores     | ❌ |

## Cómo reportar una vulnerabilidad

**No** reportes vulnerabilidades de seguridad en Issues públicos.

Usa el canal privado de
[**GitHub Security Advisories**](https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/security/advisories/new)
para reportarlas de forma confidencial. Incluye:

- Una descripción de la vulnerabilidad y su impacto.
- Pasos para reproducirla (versión, SO, comando o entrada).
- Cualquier mitigación conocida.

El proyecto lo mantiene una sola persona y no se compromete un plazo: la
respuesta inicial es de mejor esfuerzo. Te pedimos no divulgar públicamente el
problema hasta que exista una corrección disponible.

## Modelo de amenaza

AI Voice-InterConnector es una herramienta **local y offline**. Su superficie de ataque es
limitada, pero conviene explicitar sus supuestos:

### Daemon local (modo daemon)

- El daemon escucha **únicamente en loopback** (`127.0.0.1:8765`); no se expone a la
  red. **No implementa autenticación**: delega el control de acceso en el sistema
  operativo (cualquier proceso local del mismo usuario puede invocarlo).
- **No ejecutes el daemon en un host multiusuario no confiable** esperando
  aislamiento entre usuarios locales: no lo provee.
- **Las páginas web y el DNS rebinding son una amenaza**: el navegador del usuario
  puede enviar peticiones a `127.0.0.1`, y `POST /shutdown` no lleva cuerpo, así que
  una página cualquiera podría apagar el daemon con una petición simple; con DNS
  rebinding, un nombre ajeno que resuelva a loopback alcanzaría además las demás
  rutas. El daemon lo corta en una capa común delante de todas las rutas: responde
  **403** con `reason` `request_origin_rejected` a toda petición que no traiga
  cabecera `Host`, cuyo `Host` no sea `127.0.0.1`, `localhost` o `[::1]` (con
  cualquier puerto) o que traiga cabecera `Origin`, que los navegadores añaden y los
  clientes del proyecto nunca envían.
- El endpoint de apagado (`POST /shutdown`) **no exige token ni confirmación**:
  cualquier proceso local del mismo usuario puede apagar el daemon. Es una brecha
  de defensa en profundidad de bajo impacto (un DoS local que el mismo usuario ya
  puede provocar matando el proceso por PID), no un fallo de correctness. Se acepta
  ese riesgo residual, limitado a procesos locales, en lugar de introducir un secreto
  que el propio cliente IPC tendría que generar y persistir, sin ganancia real bajo
  un binding exclusivo a loopback y modelo single-user. Un proceso local puede
  falsear las cabeceras, así que el filtro no sustituye al control de acceso del
  sistema operativo.
- El endpoint de síntesis valida la entrada (`text` acotado a 1000 caracteres Unicode, `reason` `text_too_long`)
  antes de procesarla.
- No reenvíes ni expongas el puerto 8765 a interfaces de red externas.

### Motor TTS residente

- El motor de síntesis corre como proceso residente que escucha **únicamente en
  `127.0.0.1`**, en un puerto efímero que reserva cada arranque y el daemon anota en `daemon.pid`. **No implementa
  autenticación**: cualquier proceso local del mismo usuario puede sintetizar con él,
  enumerar las voces y usar las voces clonadas.
- Lo lanzan el daemon (que lo mantiene caliente) y la CLI en modo `--no-daemon`
  (durante la operación).
- La dirección de escucha la fija el lanzador, y el motor exige loopback por defecto:
  solo se expone a la red si alguien arranca el motor a mano con `--host 0.0.0.0`.
  Con loopback comparte el nivel de confianza del daemon.
- No reenvíes ni expongas su puerto a interfaces de red externas.

### Modelo y provisión

- El modelo se descarga desde HuggingFace con `ai-voice-interconnector setup` a la caché local,
  con la **revisión fijada por release** (commit hash auditado, declarado en
  `crates/avi-shared/src/paths.rs`, constante `MODEL_REVISIONS`): un push posterior al repo del modelo —
  malicioso o accidental — no se propaga a los usuarios, y la detección de caché
  solo valida el snapshot de esa revisión en ambos repos (language pack y repo
  base). El alcance del pin es ese: protege contra cambios posteriores a la
  revisión auditada; no es una verificación criptográfica por archivo de los
  pesos descargados (el transporte y el direccionamiento por hash de commit
  corren a cargo de HuggingFace Hub).
- Los builds se producen desde **`Cargo.lock`**; la cadena se verifica con
  `cargo xtask headers --check` (cabecera de licencia en todo archivo propio),
  `licenses --check` (inventario y avisos de `THIRD-PARTY-LICENSES.md` contra
  las dependencias que se distribuyen) y `source-offer --check`
  (`SOURCE-OFFER.md` contra los pines de FFmpeg), y el release publica las
  fuentes de FFmpeg con su hash fijado (ver `docs/RELEASING.md`).

### Contenido generado

- El audio sintetizado **no lleva marca de agua** (el motor Qwen3-TTS no incorpora
  watermarker). Esto es una decisión de diseño con implicaciones de uso responsable,
  no una vulnerabilidad; ver [Uso ético y responsable](README.md#uso-ético-y-responsable).

### Nota sobre los bootstrap de una línea

La primera instalación en cada SO la cubren dos bootstrap **versionados por
release** (`packaging/bootstrap/install.sh` en Linux y macOS, `install.ps1` en
Windows): `publish-release` estampa en ellos la versión del tag y los publica
como assets del release junto a los 4 archivos, con `SHA256SUMS.txt` calculado
sobre los 12 ficheros (ver «Artefactos sin firmar» abajo). Se ejecutan con
`curl | sh` / `irm | iex` desde `releases/latest/download`: nada se sirve
desde `main`. La mitigación de ese patrón —ejecutar contenido remoto sin
inspeccionarlo antes— es común a ambos: **el propio bootstrap verifica el
checksum SHA-256** del artefacto descargado (el `tar.gz` o el `zip`
`ai-voice-interconnector-<ver>-<arch>-<so>.tar.gz/.zip`) contra
`SHA256SUMS.txt` (publicado junto al Release, ver «Artefactos sin firmar»
abajo) **antes** de extraerlo o invocarlo, con comparación exacta del nombre;
un checksum que no coincide aborta la instalación sin ejecutar nada. Ninguno
requiere privilegios elevados ni admite `--check` (sin binario instalado no hay
consulta de versión; con el binario instalado se usa `self update --check`):

- **Linux y macOS** (`install.sh`, POSIX sh): rechaza `sudo`, exige `curl`
  (limita las redirecciones a HTTPS), valida que la versión sea exactamente
  `X.Y.Z` (`usage_error`), ejecuta todo dentro de una función `main` que solo
  se invoca en la última línea, de modo que una descarga cortada no ejecuta
  nada, detecta el target
  del host (`unsupported_platform` antes de descargar), crea un staging hermano
  solo para el usuario, verifica el hash, comprueba que el binario arranca
  (`binary_incompatible` con diagnóstico de glibc ≥ 2.28 o de librerías del
  sistema ausentes en Linux, sin tocar lo
  instalado) y delega en `self install` (que integra el PATH, limpia la
  cuarentena en macOS y encadena `setup`).
- **Windows** (`install.ps1`): instalación per-user
  (`%LOCALAPPDATA%\Programs\ai-voice-interconnector`, PATH en `HKCU\Environment`), sin UAC.
  El navegador sella todo archivo descargado con el Mark-of-the-Web, la marca
  que dispara SmartScreen; la descarga por CLI (`Invoke-WebRequest`) no la
  aplica, por lo que el instalador descargado por el script no dispara
  SmartScreen. Microsoft Defender **Antivirus** es independiente del MOTW y
  puede marcar el binario sin firma — en ese caso aplica el runbook WDSI de
  más abajo. Como `irm | iex` no admite parámetros, toda opción tiene su
  variable `AVI_*` equivalente; su efecto sobre la sesión es añadir el
  programa al PATH en curso (y, solo si el entorno heredado sombrea los
  módulos estándar, cargar los del propio motor), y bajo `irm | iex` nunca usa
  `exit`, así que un error no cierra la consola. La verificación de integridad
  usa los módulos estándar del propio motor, importados desde su directorio de
  instalación, y no los de `PSModulePath`. La alternativa inspeccionable es descargar
  `install.ps1` desde `releases/latest/download` y ejecutarlo como archivo.

## Artefactos sin firmar

Los binarios distribuidos **no están firmados ni notarizados**: Gatekeeper (macOS) y
SmartScreen (Windows) advierten en el primer arranque, y cada release —al ser
un archivo nuevo sin reputación acumulada— vuelve a disparar la advertencia.

Ambos avisos dependen de una marca que **solo añade el navegador** al descargar
un archivo de internet: en Windows es el *Mark-of-the-Web* (MOTW, `ZoneId=3`),
en macOS el atributo extendido `com.apple.quarantine`. Una descarga por línea
de comandos (`curl`, `Invoke-WebRequest`, `gh`) no la aplica, y un binario
generado localmente tampoco la lleva nunca (ver
[docs/DISTRIBUTION.md](docs/DISTRIBUTION.md)); por eso los instaladores de
una línea de este proyecto no disparan la advertencia aunque el binario siga
sin firmar. La firma de código (ver «Ruta prevista» abajo) es el arreglo de
fondo: sustituye la advertencia de reputación por una confirmación de
identidad del editor, independientemente del medio de descarga.

**Canales no cubiertos.** Quedan expuestos a la advertencia, hasta que exista la
firma: la descarga por navegador en Windows (SmartScreen) y en macOS (Gatekeeper), y
el Cask de Homebrew, que instala un binario sin notarizar y no quita la cuarentena.
Solo `self install` limpia `com.apple.quarantine` del programa instalado en macOS.

Sin firma de código, la única verificación de integridad disponible es cotejar
el SHA-256 del artefacto descargado contra el archivo `SHA256SUMS.txt`
publicado junto a cada
[Release](https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases)
— esos hashes, a su vez, deben coincidir con los emitidos en el log del
pipeline de CI que construyó el artefacto. Ver el flujo completo de
publicación y verificación en [docs/RELEASING.md](docs/RELEASING.md), y la
guía de usuario para los diálogos de bloqueo en
[README.md](README.md#primer-arranque-smartscreen--gatekeeper).

**Ruta prevista**: incorporar firma de código vía
[SignPath Foundation](https://signpath.org/), que ofrece firma gratuita a
proyectos open source con licencia OSI (el certificado se emite a nombre de la
fundación y la clave privada reside en su HSM; requiere builds verificables
desde el repositorio, MFA de los mantenedores y una política de firma
publicada). La firma OV no suprime la advertencia de SmartScreen de inmediato
—la reputación se acumula por volumen de descargas— pero reemplaza «editor
desconocido» por un editor verificable.

El artefacto de Windows es un binario Rust `crt-static` (CTranslate2 enlazado
estático; Parakeet vía `ort` `load-dynamic`).

### Runbook: reportar un falso positivo de Defender Antivirus (WDSI)

Si un release de Windows es marcado por **Microsoft Defender Antivirus** (por
ejemplo con una firma como `Trojan:Win32/Wacatac`), reporta el falso positivo
al portal de Microsoft (*Windows Defender Security Intelligence*):

1. Entra a [microsoft.com/wdsi](https://www.microsoft.com/en-us/wdsi/filesubmission)
   y elige **"Submit a file for malware analysis"**.
2. Sube el artefacto marcado (el `tar.gz` o el `zip`
   `ai-voice-interconnector-<ver>-<arch>-<so>.tar.gz/.zip`) tal cual se descargó
   del [Release](https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases);
   el reporte funciona con el binario **sin firmar**, no hace falta esperar a
   tener firma de código.
3. Clasifica la muestra como **"Incorrectly detected as malware / False
   Positive"** e indica la detección exacta que reportó Defender.
4. En el campo de comentarios, aclara que es un binario Rust de código abierto
   (enlaza este repositorio y el commit/tag del que se construyó el artefacto,
   verificable contra `SHA256SUMS.txt` — ver [docs/RELEASING.md](docs/RELEASING.md)).
5. Microsoft revisa la muestra con un analista y, si confirma el falso
   positivo, **borra la detección globalmente** para todos los usuarios de
   Defender (no solo para quien reportó).

Alcance de este runbook: cubre **únicamente** la detección de Defender
Antivirus (ver también el runbook de Gatekeeper abajo). **No**
desactiva ni acelera el paso de SmartScreen — SmartScreen es
reputación de archivo/editor, y solo la resuelve la firma de código (ver la
ruta prevista arriba), no un reporte a WDSI. Firmar el binario tampoco borra
retroactivamente una detección de Defender ya existente: solo el reporte a
WDSI lo hace. Sin firma de código, la reputación se acumula por archivo
individual, así que **cada versión nueva puede requerir un reporte propio**;
con firma de código, la reputación se hereda entre versiones y esa
recurrencia disminuye considerablemente. Ver también la guía de usuario para
los diálogos de bloqueo en
[README.md](README.md#primer-arranque-smartscreen--gatekeeper).

### Runbook: bloqueo de Gatekeeper en macOS

Gatekeeper no es una heurística de malware sino una **puerta de firma y
notarización**: al no estar el binario firmado ni notarizado, macOS lo pone en
cuarentena en el primer arranque. El diálogo típico es «no se puede abrir
porque el desarrollador no puede ser verificado». No existe un portal de
«falso positivo» de Gatekeeper; la solución definitiva es la firma de código
notarizada (ver la *ruta prevista* de SignPath más arriba). Mientras tanto, el
usuario puede desbloquear el binario:

1. En `System Settings → Privacidad y Seguridad`, tras intentar abrir el
   binario aparece **«Permitir de todas formas»**; confírmalo y vuelve a abrir.
2. O bien, desde Terminal, quita la marca de cuarentena del ejecutable (o del
   `.app`):
   `xattr -dr com.apple.quarantine /ruta/a/ai-voice-interconnector`
   (o `xattr -c` sobre el `.app` completo).
3. También funciona hacer clic derecho sobre el binario/`.app` y elegir
   **Abrir**: macOS pide confirmación una vez y luego recuerda la excepción.
4. Verifica siempre la integridad cotejando el SHA-256 del artefacto contra
   `SHA256SUMS.txt` del [Release](https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases)
   antes de desbloquear (ver [docs/RELEASING.md](docs/RELEASING.md) y la guía de
   usuario en [README.md](README.md#primer-arranque-smartscreen--gatekeeper)).
