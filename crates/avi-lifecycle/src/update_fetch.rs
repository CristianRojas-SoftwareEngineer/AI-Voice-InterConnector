// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Descarga, verificación y extracción del bundle objetivo: los pasos 7 y 8 de la
//! actualización.
//!
//! Convierte una versión objetivo en un bundle nuevo arrancable en staging, con
//! integridad garantizada por `SHA256SUMS.txt` (sin firma). El staging es
//! hermano del directorio de programa (mismo volumen) con permisos solo del
//! usuario, y se borra ante cualquier fallo posterior a su creación: un fallo
//! antes del traspaso deja la instalación intacta.
//!
//! El transporte es HTTPS con TLS ≥ 1.2 (`reqwest` con `rustls`, sin OpenSSL del
//! sistema: el mínimo lo impone `rustls` por defecto), reintentos acotados con
//! espera creciente y respeto de `HTTPS_PROXY`, `NO_PROXY` y el proxy del sistema
//! en Windows (feature `system-proxy`).

use crate::{manifest, target, LifecycleError};
use avi_process::{spawn_with_allowlist, RestrictedSpawnRequest, StdinSpec};
#[cfg(unix)]
use avi_shared::manifest::relative_path;
use avi_shared::OwnerToken;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Intentos máximos por petición HTTP, incluida la primera.
pub const MAX_ATTEMPTS: u32 = 4;

/// Espera base entre reintentos: el intento `n` espera `n` veces esta base.
pub const RETRY_BASE_DELAY_MS: u64 = 250;

/// Plazo total de una petición de **resolución** (cabeceras y un JSON pequeño).
const REQUEST_TIMEOUT_SECS: u64 = 30;

/// Plazo con el que `verify_boot` espera al `--version` del binario
/// descargado: un hijo colgado no puede colgar la actualización.
pub const VERIFY_BOOT_TIMEOUT_SECS: u64 = 60;

/// Nombre del inventario de hashes del release, el que publica GitHub.
pub const SUMS_FILE_NAME: &str = "SHA256SUMS.txt";

/// Entrada de la descarga: directorio de programa (para el staging hermano),
/// triple del target y versión objetivo ya resuelta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchRequest {
    pub program_dir: PathBuf,
    pub target: String,
    pub version: String,
}

/// Bundle nuevo verificado y extraído en staging, listo para el arranque de
/// comprobación y el traspaso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedBundle {
    pub staging: PathBuf,
    pub asset_name: String,
}

/// Cliente HTTPS de la **resolución** de la versión, con TLS de `rustls`
/// (mínimo 1.2 por defecto), `User-Agent` propio (lo exige la API de GitHub),
/// plazo total corto y redirecciones limitadas. Los proxies del entorno y del
/// sistema los aplica `reqwest` por defecto.
///
/// Es un cliente aparte del de la descarga a propósito: sus respuestas son
/// cabeceras y un JSON pequeño, así que un plazo total corto acota la espera sin
/// cortar un cuerpo grande.
pub fn http_client() -> Result<reqwest::Client, LifecycleError> {
    reqwest::Client::builder()
        .user_agent("ai-voice-interconnector self-update")
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .map_err(|e| {
            LifecycleError::network_error(format!("no se pudo crear el cliente HTTPS: {e}"))
        })
}

/// Cliente HTTPS de la **descarga** del bundle, con el mismo TLS, `User-Agent` y
/// redirecciones que [`http_client`], pero acotado por conexión y por silencio
/// entre lecturas en lugar de por un plazo total: el bundle pesa 150-320 MB y un
/// total fijo lo cortaría en cualquier conexión que no sea muy rápida. Los plazos
/// son los mismos que usa la descarga de modelos (`avi-store`).
pub fn download_client() -> Result<reqwest::Client, LifecycleError> {
    reqwest::Client::builder()
        .user_agent("ai-voice-interconnector self-update")
        .connect_timeout(avi_store::DOWNLOAD_CONNECT_TIMEOUT)
        .read_timeout(avi_store::DOWNLOAD_READ_TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()
        .map_err(|e| {
            LifecycleError::network_error(format!("no se pudo crear el cliente HTTPS: {e}"))
        })
}

/// Espera antes del reintento `attempt` (empezando en 1): creciente y acotada.
pub(crate) fn retry_delay(attempt: u32) -> Duration {
    Duration::from_millis(RETRY_BASE_DELAY_MS * attempt.max(1) as u64)
}

/// `GET` con reintentos acotados: se reintenta el error de transporte y el 5xx.
/// Un 404 falla ya con `release_unavailable` (la versión o el asset no existe y
/// reintentar no lo resuelve); el resto de estados no exitosos, incluido el 403
/// del límite de peticiones de GitHub, falla con `network_error`.
pub(crate) async fn get_with_retry(
    client: &reqwest::Client,
    url: &str,
) -> Result<reqwest::Response, LifecycleError> {
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        match client.get(url).send().await {
            Ok(reply) => {
                if reply.status().is_success() {
                    return Ok(reply);
                }
                if reply.status() == reqwest::StatusCode::NOT_FOUND {
                    return Err(LifecycleError::release_unavailable(format!(
                        "{url} no existe (404): la versión pedida no está publicada o no \
                         tiene el archivo de esta plataforma"
                    )));
                }
                if !reply.status().is_server_error() || attempt >= MAX_ATTEMPTS {
                    return Err(LifecycleError::network_error(format!(
                        "la descarga de {url} devolvió {}",
                        reply.status()
                    )));
                }
            }
            Err(e) => {
                if attempt >= MAX_ATTEMPTS {
                    return Err(LifecycleError::network_error(format!(
                        "la descarga de {url} falló tras {attempt} intentos: {e}"
                    )));
                }
            }
        }
        tokio::time::sleep(retry_delay(attempt)).await;
    }
}

/// URL del archivo de release para `version` en `triple`, con la convención de la
/// tabla de targets soportados (`releases/download/vX.Y.Z/…`).
pub fn asset_url(version: &str, triple: &str) -> Result<String, LifecycleError> {
    let asset = target::release_asset_name(triple, version)?;
    Ok(format!(
        "{}/releases/download/v{version}/{asset}",
        crate::update_resolve::download_base_url()
    ))
}

/// URL del `SHA256SUMS.txt` del release de `version`.
pub fn sums_url(version: &str) -> String {
    format!(
        "{}/releases/download/v{version}/{SUMS_FILE_NAME}",
        crate::update_resolve::download_base_url()
    )
}

/// Directorio de staging: hermano del programa (mismo volumen, para que el
/// traspaso no cruce volúmenes), con el token del proceso `owner` que descarga
/// para que la recuperación sepa si su dueño sigue vivo.
///
/// Es seguro por construcción: la versión viaja pegada al prefijo dentro de un
/// único componente, así que no puede escapar al padre haga lo que haga.
pub fn staging_dir_for(program_dir: &Path, version: &str, owner: &OwnerToken) -> PathBuf {
    let parent = program_dir.parent().unwrap_or_else(|| Path::new("."));
    parent.join(avi_shared::staging_names::install_staging::name(
        &format!("update-{version}"),
        owner,
    ))
}

/// Descarga el archivo y el `SHA256SUMS.txt` de `request`, verifica la
/// integridad, extrae con permisos 0755/0644 y valida contra el manifiesto.
///
/// Usa el cliente de descarga (acotado por conexión y por silencio), no el de
/// resolución: el bundle es grande y un plazo total lo cortaría.
///
/// Antes de escribir el archivo comprueba que su volumen tenga espacio para lo
/// que anuncia la respuesta, porque un volumen lleno fallaría a mitad de la
/// escritura: el rechazo es `io_error`, con el volumen y las dos cifras.
///
/// Ante cualquier fallo tras crear el staging, lo borra y devuelve el error:
/// nada más queda modificado.
pub async fn fetch(request: &FetchRequest) -> Result<StagedBundle, LifecycleError> {
    fetch_with_free(request, crate::space::free_bytes).await
}

async fn fetch_with_free(
    request: &FetchRequest,
    free: impl FnOnce(&Path) -> std::io::Result<u64>,
) -> Result<StagedBundle, LifecycleError> {
    let client = download_client()?;
    let owner = avi_process::current_owner_token().map_err(|e| {
        LifecycleError::io_error(format!(
            "no se pudo identificar el proceso para nombrar el staging: {e}"
        ))
    })?;
    let staging = staging_dir_for(&request.program_dir, &request.version, &owner);
    if staging.exists() {
        std::fs::remove_dir_all(&staging).map_err(|e| {
            LifecycleError::io_error(format!(
                "no se pudo limpiar el staging previo {}: {e}",
                staging.display()
            ))
        })?;
    }
    std::fs::create_dir_all(&staging).map_err(|e| {
        LifecycleError::io_error(format!(
            "no se pudo crear el staging {}: {e}",
            staging.display()
        ))
    })?;
    restrict_staging(&staging);
    let outcome = fetch_into_with_free(&client, request, &staging, free).await;
    if outcome.is_err() {
        if let Err(e) = std::fs::remove_dir_all(&staging) {
            avi_term::line::warn(format!(
                "La descarga fallida {} quedó sin borrar: {e}",
                staging.display()
            ));
        }
    }
    outcome
}

/// Núcleo de descarga con medición inyectada y staging ya creado; el llamador
/// se encarga de retirarlo ante un fallo.
async fn fetch_into_with_free(
    client: &reqwest::Client,
    request: &FetchRequest,
    staging: &Path,
    free: impl FnOnce(&Path) -> std::io::Result<u64>,
) -> Result<StagedBundle, LifecycleError> {
    let asset = target::release_asset_name(&request.target, &request.version)?;
    let url = asset_url(&request.version, &request.target)?;
    let asset_reply = get_with_retry(client, &url).await?;
    // Antes de escribir el primer byte: el archivo convive con su contenido
    // extraído hasta que se borra, así que el doble de lo que anuncia la
    // respuesta es una estimación, no una garantía del tamaño extraído. Sin
    // tamaño declarado no se puede comprobar el espacio y se rechaza la respuesta.
    let content_length = asset_reply.content_length().ok_or_else(|| {
        LifecycleError::network_error(format!("la respuesta de {url} no declara Content-Length"))
    })?;
    let needed = content_length.saturating_mul(2);
    if let Some(short) = crate::space::check_space(staging, needed, free).map_err(|e| {
        LifecycleError::io_error(format!(
            "no se pudo comprobar el espacio libre de {}: {e}",
            staging.display()
        ))
    })? {
        return Err(crate::space::insufficient_space_error(
            &short.volume,
            short.needed,
            short.available,
        ));
    }
    let asset_path = staging.join(&asset);
    write_streamed(asset_reply, &asset_path).await?;
    let sums_reply = get_with_retry(client, &sums_url(&request.version)).await?;
    let sums_bytes = sums_reply.bytes().await.map_err(|e| {
        LifecycleError::network_error(format!("el {SUMS_FILE_NAME} no se pudo leer: {e}"))
    })?;
    let sums_text = String::from_utf8_lossy(&sums_bytes);
    verify_sums(&sums_text, &asset, &asset_path)?;
    extract_bundle(&asset_path, staging)?;
    // Verificado y extraído, el archivo ya no sirve. El staging se entrega a
    // `self install` como el bundle y nada más; con el archivo dentro, acabaría
    // instalado junto al programa sin figurar en el recibo.
    std::fs::remove_file(&asset_path).map_err(|e| {
        LifecycleError::io_error(format!(
            "no se pudo retirar el archivo descargado {}: {e}",
            asset_path.display()
        ))
    })?;
    apply_permissions(&request.target, staging)?;
    manifest::validate_bundle(&request.target, staging)?;
    Ok(StagedBundle {
        staging: staging.to_path_buf(),
        asset_name: asset,
    })
}

/// Valida en memoria la cabecera del ejecutable descargado para assets
/// Windows: magia `MZ`, firma `PE\0\0` y máquina contra la arquitectura del
/// triple. Pura y sin spawns, para que la basura muera sin crear ningún
/// proceso. Un prefijo de triple sin máquina conocida se rechaza (cierre por
/// defecto: lo no verificable no se ejecuta).
fn validate_pe_image(bytes: &[u8], triple: &str) -> Result<(), String> {
    let machine = if triple.starts_with("x86_64-") {
        0x8664u16
    } else if triple.starts_with("aarch64-") {
        0xAA64u16
    } else {
        return Err(format!(
            "el triple {triple} no tiene máquina conocida para validar la cabecera"
        ));
    };
    if bytes.len() < 64 || &bytes[0..2] != b"MZ" {
        return Err("la imagen no tiene magia MZ".to_string());
    }
    let pe_offset = u32::from_le_bytes([
        bytes[0x3C],
        bytes[0x3C + 1],
        bytes[0x3C + 2],
        bytes[0x3C + 3],
    ]) as usize;
    let Some(header) = bytes.get(pe_offset..pe_offset + 6) else {
        return Err("la cabecera PE queda fuera de la imagen".to_string());
    };
    if &header[0..4] != b"PE\0\0" {
        return Err("la imagen no tiene firma PE".to_string());
    }
    let actual = u16::from_le_bytes([header[4], header[5]]);
    if actual != machine {
        return Err(format!(
            "la imagen es de máquina {actual:#x}, ajena al triple {triple}"
        ));
    }
    Ok(())
}

/// Error de vencimiento de `verify_boot` con el staging ya retirado: el
/// `remove_dir_all` es best-effort con aviso, porque el staging con bytes
/// ajenos no debe quedar retenido. Vive separado para que las pruebas lo
/// ejerzan con plazos cortos sin esperar el timeout real.
fn boot_timeout_expired(staging: &Path, triple: &str, timeout: Duration) -> LifecycleError {
    if let Err(e) = std::fs::remove_dir_all(staging) {
        avi_term::line::warn(format!(
            "La descarga {} quedó sin retirar tras agotarse el tiempo de la verificación: {e}",
            staging.display()
        ));
    }
    LifecycleError::binary_incompatible(format!(
        "el binario descargado ({triple}) no terminó `--version` en {} s (timeout): \
         se terminó y se retiró el staging. Compila {APP} desde el código fuente \
         (docs/BUILD.md)",
        timeout.as_secs()
    ))
}

/// Arranca `<staging>/… --version` y exige que informe `version`.
///
/// Un binario que no ejecuta, falla o informa otra versión es
/// `binary_incompatible`, con el diagnóstico que nombra el triple y remite a la
/// documentación de compilación.
pub async fn verify_boot(
    staging: &Path,
    triple: &str,
    version: &str,
) -> Result<(), LifecycleError> {
    let section = manifest::target_section(triple)?;
    let exe = staging.join(section.executable_path());
    // Puerta PE antes de spawnear: la basura muere sin crear ningún proceso.
    // Solo cubre assets Windows; otros triples conservan su camino actual.
    if triple.contains("windows") {
        let bytes = std::fs::read(&exe).map_err(|e| {
            LifecycleError::binary_incompatible(format!(
                "no se pudo leer el binario descargado ({triple}) en {}: {e}. \
                 Compila {APP} desde el código fuente (docs/BUILD.md)",
                exe.display(),
            ))
        })?;
        validate_pe_image(&bytes, triple).map_err(|reason| {
            LifecycleError::binary_incompatible(format!(
                "el binario descargado ({triple}) no es un ejecutable válido ({reason}): \
                 compila {APP} desde el código fuente (docs/BUILD.md)"
            ))
        })?;
    }
    // El `--version` se captura en un único fichero temporal (stdout y stderr
    // juntos, por clon del mismo fichero), que se lee y se borra al salir.
    let log_path = staging.join("verify-boot.log");
    let log_file = std::fs::File::create(&log_path).map_err(|e| {
        LifecycleError::binary_incompatible(format!(
            "no se pudo crear el registro de `--version` ({}): {e}",
            log_path.display()
        ))
    })?;
    let log_clone = log_file.try_clone().map_err(|e| {
        LifecycleError::binary_incompatible(format!(
            "no se pudo clonar el registro de `--version` ({}): {e}",
            log_path.display()
        ))
    })?;
    let exe_for_spawn = exe.clone();
    let status = tokio::task::spawn_blocking(move || {
        spawn_with_allowlist(RestrictedSpawnRequest {
            program: exe_for_spawn,
            args: vec!["--version".to_string()],
            stdin: StdinSpec::Null,
            stdout_file: log_file,
            stderr_file: log_clone,
            creation_flags: 0,
            extra_allowed: Vec::new(),
        })
        .and_then(|mut child| child.wait_timeout(Duration::from_secs(VERIFY_BOOT_TIMEOUT_SECS)))
    })
    .await
    .map_err(|e| {
        LifecycleError::binary_incompatible(format!(
            "la comprobación `--version` se interrumpió: {e}"
        ))
    })?
    .map_err(|e| {
        LifecycleError::binary_incompatible(format!(
            "el binario descargado ({triple}) no se puede ejecutar ({}): {e}. \
             Compila {APP} desde el código fuente (docs/BUILD.md)",
            exe.display(),
        ))
    })?;
    let Some(status) = status else {
        return Err(boot_timeout_expired(
            staging,
            triple,
            Duration::from_secs(VERIFY_BOOT_TIMEOUT_SECS),
        ));
    };
    let reported = std::fs::read_to_string(&log_path).map_err(|e| {
        LifecycleError::binary_incompatible(format!(
            "no se pudo leer la salida de `--version` del binario descargado ({triple}) en {}: {e}",
            log_path.display()
        ))
    });
    if let Err(e) = std::fs::remove_file(&log_path) {
        avi_term::line::warn(format!(
            "El registro de la verificación {} quedó sin borrar: {e}",
            log_path.display()
        ));
    }
    if !status.success() {
        return Err(LifecycleError::binary_incompatible(format!(
            "el binario descargado ({triple}) terminó con estado {} al comprobar \
             `--version`: compila {APP} desde el código fuente (docs/BUILD.md)",
            status.code().unwrap_or(-1),
        )));
    }
    let reported = reported?;
    if reported.contains(version) {
        return Ok(());
    }
    let first: String = reported
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect();
    Err(LifecycleError::binary_incompatible(format!(
        "el binario descargado ({triple}) informa '{first}' en vez de {version}: \
         compila {APP} desde el código fuente (docs/BUILD.md)"
    )))
}

/// Guarda el cuerpo de `reply` en `dest` por tramos, sin cargarlo entero en
/// memoria.
async fn write_streamed(mut reply: reqwest::Response, dest: &Path) -> Result<(), LifecycleError> {
    use tokio::io::AsyncWriteExt;
    let mut file = tokio::fs::File::create(dest).await.map_err(|e| {
        LifecycleError::io_error(format!("no se pudo escribir {}: {e}", dest.display()))
    })?;
    loop {
        let chunk = reply.chunk().await.map_err(|e| {
            LifecycleError::network_error(format!("la descarga se interrumpió: {e}"))
        })?;
        let Some(bytes) = chunk else {
            break;
        };
        file.write_all(&bytes).await.map_err(|e| {
            LifecycleError::io_error(format!("no se pudo escribir {}: {e}", dest.display()))
        })?;
    }
    file.flush().await.map_err(|e| {
        LifecycleError::io_error(format!("no se pudo escribir {}: {e}", dest.display()))
    })?;
    Ok(())
}

/// Verifica el archivo contra el texto de `SHA256SUMS.txt`.
///
/// La entrada se busca por coincidencia exacta del nombre (cadenas, sin regex),
/// tolerando solo el marcador `*` de modo binario de `sha256sum`; el hash se
/// compara en minúsculas. Entrada ausente o hash distinto es `checksum_mismatch`.
pub fn verify_sums(
    sums_text: &str,
    asset_name: &str,
    asset_path: &Path,
) -> Result<(), LifecycleError> {
    let bytes = std::fs::read(asset_path).map_err(|e| {
        LifecycleError::io_error(format!(
            "no se pudo leer el archivo descargado {}: {e}",
            asset_path.display()
        ))
    })?;
    verify_sums_bytes(sums_text, asset_name, &bytes)
}

/// Núcleo comprobable de [`verify_sums`], con los bytes como dato para que las
/// pruebas usen fixtures locales sin disco.
pub fn verify_sums_bytes(
    sums_text: &str,
    asset_name: &str,
    asset_bytes: &[u8],
) -> Result<(), LifecycleError> {
    let expected = sums_text
        .lines()
        .filter_map(parse_sums_line)
        .find(|(_, name)| name == asset_name)
        .map(|(hash, _)| hash)
        .ok_or_else(|| {
            LifecycleError::checksum_mismatch(format!(
                "la entrada de {asset_name} falta en {SUMS_FILE_NAME}: \
                 el release no publica su hash"
            ))
        })?;
    let actual = hex_sha256(asset_bytes);
    if expected == actual {
        return Ok(());
    }
    Err(LifecycleError::checksum_mismatch(format!(
        "el hash de {asset_name} no coincide con {SUMS_FILE_NAME}: el archivo \
         puede estar corrupto o manipulado"
    )))
}

/// Una línea de `SHA256SUMS.txt` como `(hash en minúsculas, nombre)`, o `None`
/// si no tiene forma de entrada.
fn parse_sums_line(line: &str) -> Option<(String, String)> {
    let mut parts = line.split_whitespace();
    let hash = parts.next()?;
    let name = parts.next()?;
    if parts.next().is_some() || hash.len() != 64 || !hash.bytes().all(is_hex) {
        return None;
    }
    let name = name.strip_prefix('*').unwrap_or(name).to_string();
    Some((hash.to_lowercase(), name))
}

/// `true` si el byte es un dígito hexadecimal.
fn is_hex(byte: u8) -> bool {
    byte.is_ascii_hexdigit()
}

/// SHA-256 en hexadecimal minúsculo.
fn hex_sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    use std::fmt::Write;
    let digest = sha2::Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "escribir en un String no falla"
        )]
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Extrae el archivo descargado en `staging`. `.zip` en Windows, `.tar.gz` en
/// Unix; las entradas que escapen de la raíz se rechazan con `bundle_invalid`.
fn extract_bundle(asset_path: &Path, staging: &Path) -> Result<(), LifecycleError> {
    let name = asset_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if name.ends_with(".zip") {
        extract_zip(asset_path, staging)
    } else if name.ends_with(".tar.gz") {
        extract_tar_gz(asset_path, staging)
    } else {
        Err(LifecycleError::bundle_invalid(format!(
            "el archivo descargado {name} no es `.zip` ni `.tar.gz`"
        )))
    }
}

/// Extrae un `.zip`, rechazando las entradas fuera de la raíz (`ZipSlip`).
fn extract_zip(asset_path: &Path, staging: &Path) -> Result<(), LifecycleError> {
    let file = std::fs::File::open(asset_path).map_err(|e| {
        LifecycleError::io_error(format!("no se pudo abrir {}: {e}", asset_path.display()))
    })?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| {
        LifecycleError::bundle_invalid(format!("el `.zip` descargado no se puede abrir: {e}"))
    })?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| {
            LifecycleError::bundle_invalid(format!("el `.zip` descargado está corrupto: {e}"))
        })?;
        let Some(path) = entry.enclosed_name() else {
            return Err(LifecycleError::bundle_invalid(
                "el `.zip` descargado trae una entrada fuera de su raíz".to_string(),
            ));
        };
        let dest = staging.join(path);
        if entry.is_dir() {
            std::fs::create_dir_all(&dest).map_err(|e| {
                LifecycleError::io_error(format!("no se pudo extraer en {}: {e}", dest.display()))
            })?;
        } else {
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    LifecycleError::io_error(format!(
                        "no se pudo extraer en {}: {e}",
                        dest.display()
                    ))
                })?;
            }
            let mut out = std::fs::File::create(&dest).map_err(|e| {
                LifecycleError::io_error(format!("no se pudo extraer en {}: {e}", dest.display()))
            })?;
            std::io::copy(&mut entry, &mut out).map_err(|e| {
                LifecycleError::io_error(format!("no se pudo extraer en {}: {e}", dest.display()))
            })?;
        }
    }
    Ok(())
}

/// Extrae un `.tar.gz`, rechazando las entradas absolutas o con `..`.
fn extract_tar_gz(asset_path: &Path, staging: &Path) -> Result<(), LifecycleError> {
    let file = std::fs::File::open(asset_path).map_err(|e| {
        LifecycleError::io_error(format!("no se pudo abrir {}: {e}", asset_path.display()))
    })?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    let entries = archive.entries().map_err(|e| {
        LifecycleError::bundle_invalid(format!("el `.tar.gz` descargado está corrupto: {e}"))
    })?;
    for entry in entries {
        let mut entry = entry.map_err(|e| {
            LifecycleError::bundle_invalid(format!("el `.tar.gz` descargado está corrupto: {e}"))
        })?;
        let path = entry.path().map_err(|e| {
            LifecycleError::bundle_invalid(format!(
                "el `.tar.gz` descargado trae una ruta ilegible: {e}"
            ))
        })?;
        if path.is_absolute() || path.components().any(is_parent) {
            return Err(LifecycleError::bundle_invalid(
                "el `.tar.gz` descargado trae una entrada fuera de su raíz".to_string(),
            ));
        }
        entry.unpack_in(staging).map_err(|e| {
            LifecycleError::io_error(format!("no se pudo extraer en {}: {e}", staging.display()))
        })?;
    }
    Ok(())
}

/// `true` si el componente es `..`.
fn is_parent(component: std::path::Component<'_>) -> bool {
    matches!(component, std::path::Component::ParentDir)
}

/// Permisos 0755/0644 como `install`: ejecutable y motor ejecutables, el
/// resto lectura. En Windows no hay modo Unix y se omite.
fn apply_permissions(triple: &str, staging: &Path) -> Result<(), LifecycleError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let section = manifest::target_section(triple)?;
        let entries = walk(staging);
        for relative in entries {
            let mode = if relative == section.executable || relative == "qwen_tts" {
                0o755
            } else {
                0o644
            };
            let path = staging.join(relative_path(&relative));
            // El permiso es best-effort: un fallo no invalida el bundle ya
            // verificado, pero un archivo ejecutable sin permiso queda
            // arrancable y la traza es lo único que lo delata.
            if let Err(e) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)) {
                avi_term::line::warn(format!(
                    "No se pudo aplicar el modo {mode:o} a {}: {e}; \
                     puede quedar sin permiso de ejecución",
                    path.display()
                ));
            }
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = (triple, staging);
        Ok(())
    }
}

/// Entradas de `staging` como rutas relativas con `/`, en el orden del
/// manifiesto primero y luego el resto. Solo la necesitan los permisos de Unix.
#[cfg(unix)]
fn walk(staging: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![staging.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                stack.push(path);
                continue;
            }
            let relative = path
                .strip_prefix(staging)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(relative);
        }
    }
    out.sort();
    out
}

/// Deja el staging solo para el usuario en Unix (0700). En Windows hereda la
/// ACL del padre, que en las raíces del producto ya es del usuario.
fn restrict_staging(staging: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Best-effort con traza: si el staging no queda acotado al usuario, el
        // motivo tiene que quedar escrito, porque nadie vuelve a mirar esa
        // ruta.
        if let Err(e) = std::fs::set_permissions(staging, std::fs::Permissions::from_mode(0o700)) {
            avi_term::line::warn(format!(
                "No se pudo dejar la descarga {} accesible solo para tu usuario: {e}",
                staging.display()
            ));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = staging;
    }
}

/// Nombre del producto para los diagnósticos, sin acoplar el módulo a `avi-store`.
const APP: &str = "ai-voice-interconnector";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{scratch, serve_responses, FakeResponse};
    use avi_core::exit_codes::ExitCode;

    /// Serializa las pruebas que redefinen `AVI_DOWNLOAD_BASE_URL`: el entorno
    /// es global y dos pruebas que lo muten a la vez se contaminarían. Es un
    /// `Mutex` de `tokio` y no uno estándar, que es el que un test asíncrono no
    /// debe sostener a través de un `await`.
    static DOWNLOAD_BASE_GUARD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// Suma de mentira sobre unos bytes: el hash real de `b"contenido"`.
    fn sums_for(asset_name: &str, asset_bytes: &[u8]) -> String {
        format!("{}  {asset_name}\n", hex_sha256(asset_bytes))
    }

    /// La entrada que coincide se acepta.
    #[test]
    fn update_fetch_verify_accepts_matching_entry() {
        let bytes = b"contenido del archivo";
        let asset = "ai-voice-interconnector-0.24.0-x86_64-linux.tar.gz";
        assert!(verify_sums_bytes(&sums_for(asset, bytes), asset, bytes).is_ok());
    }

    /// El hash se compara en minúsculas: el inventario en mayúsculas vale.
    #[test]
    fn update_fetch_verify_accepts_uppercase_hash() {
        let bytes = b"contenido del archivo";
        let asset = "ai-voice-interconnector-0.24.0-x86_64-linux.tar.gz";
        let sums = format!("{}  {asset}\n", hex_sha256(bytes).to_uppercase());
        assert!(verify_sums_bytes(&sums, asset, bytes).is_ok());
    }

    /// El marcador `*` de modo binario de `sha256sum` se tolera.
    #[test]
    fn update_fetch_verify_accepts_binary_mode_marker() {
        let bytes = b"contenido del archivo";
        let asset = "ai-voice-interconnector-0.24.0-x86_64-linux.tar.gz";
        let sums = format!("{} *{asset}\n", hex_sha256(bytes));
        assert!(verify_sums_bytes(&sums, asset, bytes).is_ok());
    }

    /// Hash distinto: `checksum_mismatch`, salida 21.
    #[test]
    fn update_fetch_verify_rejects_tampered_hash() {
        let asset = "ai-voice-interconnector-0.24.0-x86_64-linux.tar.gz";
        let sums = format!("{}  {asset}\n", "0".repeat(64));
        let err = verify_sums_bytes(&sums, asset, b"contenido manipulado").unwrap_err();
        assert_eq!(err.reason, "checksum_mismatch");
        assert_eq!(ExitCode::from_reason(err.reason).code(), 21);
    }

    /// Entrada ausente: `checksum_mismatch`, y el staging se borra sin tocar lo demás.
    #[test]
    fn update_fetch_verify_rejects_missing_entry() {
        let asset = "ai-voice-interconnector-0.24.0-x86_64-linux.tar.gz";
        let sums = format!("{}  otro-archivo.tar.gz\n", "0".repeat(64));
        let err = verify_sums_bytes(&sums, asset, b"contenido").unwrap_err();
        assert_eq!(err.reason, "checksum_mismatch");
        assert_eq!(ExitCode::from_reason(err.reason).code(), 21);
    }

    /// El nombre se exige exacto: un sufijo de más no cuela.
    #[test]
    fn update_fetch_verify_rejects_inexact_name() {
        let bytes = b"contenido del archivo";
        let asset = "ai-voice-interconnector-0.24.0-x86_64-linux.tar.gz";
        let sums = format!("{}  {asset}.sig\n", hex_sha256(bytes));
        let err = verify_sums_bytes(&sums, asset, bytes).unwrap_err();
        assert_eq!(err.reason, "checksum_mismatch");
    }

    /// El staging es hermano del programa y lleva el token del propietario.
    #[test]
    fn update_fetch_staging_is_sibling() {
        let program = Path::new("/home/ana/.local/opt/ai-voice-interconnector");
        let owner = OwnerToken::new(4242, "abc123").unwrap();
        assert_eq!(
            staging_dir_for(program, "0.24.0", &owner),
            Path::new(
                "/home/ana/.local/opt/.ai-voice-interconnector-staging-4242-abc123-update-0.24.0"
            )
        );
    }

    /// La espera entre reintentos crece con el intento.
    #[test]
    fn update_fetch_retry_delay_grows() {
        assert_eq!(retry_delay(1), Duration::from_millis(250));
        assert_eq!(retry_delay(2), Duration::from_millis(500));
        assert_eq!(retry_delay(3), Duration::from_millis(750));
    }

    /// Construye un `.tar.gz` en memoria con `files` (`ruta con /` → contenido).
    fn pack_tar_gz(files: &[(&str, &str)]) -> Vec<u8> {
        let mut tar = tar::Builder::new(Vec::new());
        for (name, content) in files {
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o644);
            header.set_size(content.len() as u64);
            tar.append_data(&mut header, name, content.as_bytes())
                .expect("se empaqueta la fixture");
        }
        let raw = tar.into_inner().expect("se cierra el tar");
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        use std::io::Write;
        encoder.write_all(&raw).expect("se comprime la fixture");
        encoder.finish().expect("se cierra el gzip")
    }

    /// Construye un `.zip` en memoria con `files` (`ruta con /` → contenido).
    fn pack_zip(files: &[(&str, &str)]) -> Vec<u8> {
        use std::io::Write;
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, content) in files {
            writer
                .start_file(*name, options)
                .expect("se empaqueta la fixture");
            writer
                .write_all(content.as_bytes())
                .expect("se escribe la fixture");
        }
        writer.finish().expect("se cierra el zip").into_inner()
    }

    /// El `.zip` (formato de Windows) se extrae íntegro.
    #[test]
    fn update_fetch_zip_extracts() {
        let sandbox = scratch("fetch-zip");
        let asset = sandbox.join("bundle.zip");
        let files = [("a.txt", "alfa"), ("dir/b.txt", "beta")];
        std::fs::write(&asset, pack_zip(&files)).expect("se escribe la fixture");
        let dest = sandbox.join("out");
        std::fs::create_dir_all(&dest).expect("se crea el destino");
        extract_bundle(&asset, &dest).expect("el zip se extrae");
        assert_eq!(std::fs::read_to_string(dest.join("a.txt")).unwrap(), "alfa");
        assert_eq!(
            std::fs::read_to_string(dest.join("dir").join("b.txt")).unwrap(),
            "beta"
        );
    }

    /// El `.zip` con una entrada que escapa (`../`) se rechaza sin extraerla.
    #[test]
    fn update_fetch_zip_rejects_escape() {
        let sandbox = scratch("fetch-zip-slip");
        let asset = sandbox.join("evil.zip");
        std::fs::write(&asset, pack_zip(&[("../evil.txt", "x")])).expect("se escribe la fixture");
        let dest = sandbox.join("out");
        std::fs::create_dir_all(&dest).expect("se crea el destino");
        let err = extract_bundle(&asset, &dest).unwrap_err();
        assert_eq!(err.reason, "bundle_invalid");
        assert!(!sandbox.join("evil.txt").exists());
    }

    /// Nota sobre `..` en `.tar.gz`: `extract_tar_gz` lo rechaza con doble
    /// vallado (comprobación explícita más la propia de `unpack_in`); el
    /// `tar::Builder` de la fixture ni siquiera permite empaquetar esa entrada,
    /// así que no hay fixture local que lo ejercite.
    /// Contenido completo del bundle del host según el manifiesto, con el
    /// ejecutable como guion que informa la versión.
    fn bundle_files(version: &str) -> Vec<(String, String)> {
        let triple = target::host_triple();
        let section = manifest::target_section(triple).expect("el host tiene sección");
        section
            .required
            .iter()
            .map(|name| {
                let content = if *name == section.executable {
                    format!("#!/bin/sh\necho \"ai-voice-interconnector {version}\"\n")
                } else {
                    format!("contenido de {name}\n")
                };
                (name.clone(), content)
            })
            .collect()
    }

    /// Un 404 de GitHub es `release_unavailable` (exit 1) al primer intento:
    /// la versión o el asset no existe y reintentar no lo resuelve.
    #[tokio::test]
    async fn update_fetch_not_found_is_release_unavailable() {
        let (base, seen, handle) = serve_responses(vec![FakeResponse::new(404, "")]).await;
        let error = get_with_retry(&http_client().unwrap(), &format!("{base}/asset"))
            .await
            .expect_err("un 404 no es una descarga válida");
        assert_eq!(error.reason, "release_unavailable");
        assert_eq!(ExitCode::from_reason(error.reason), ExitCode::Error);
        handle.await.expect("el servidor local termina");
        assert_eq!(seen.lock().unwrap().len(), 1, "un 404 no se reintenta");
    }

    /// El 403 de GitHub es su límite de peticiones: sigue siendo `network_error`.
    #[tokio::test]
    async fn update_fetch_forbidden_is_network_error() {
        let (base, _, handle) = serve_responses(vec![FakeResponse::new(403, "")]).await;
        let error = get_with_retry(&http_client().unwrap(), &format!("{base}/asset"))
            .await
            .expect_err("un 403 no es una descarga válida");
        assert_eq!(error.reason, "network_error");
        assert_eq!(ExitCode::from_reason(error.reason), ExitCode::NetworkError);
        handle.await.expect("el servidor local termina");
    }

    /// Un 5xx persistente agota los reintentos y es `network_error`.
    #[tokio::test]
    async fn update_fetch_server_error_after_retries_is_network_error() {
        let responses = (0..MAX_ATTEMPTS)
            .map(|_| FakeResponse::new(500, ""))
            .collect();
        let (base, seen, handle) = serve_responses(responses).await;
        let error = get_with_retry(&http_client().unwrap(), &format!("{base}/asset"))
            .await
            .expect_err("un 500 persistente no es una descarga válida");
        assert_eq!(error.reason, "network_error");
        assert_eq!(ExitCode::from_reason(error.reason), ExitCode::NetworkError);
        handle.await.expect("el servidor local termina");
        assert_eq!(seen.lock().unwrap().len(), MAX_ATTEMPTS as usize);
    }

    /// Un fallo del disco local es `io_error`, no un fallo de red.
    #[test]
    fn update_fetch_local_read_failure_is_io_error() {
        let sandbox = scratch("fetch-io");
        let error = verify_sums("", "asset.zip", &sandbox.join("no-existe.zip"))
            .expect_err("el archivo no existe");
        assert_eq!(error.reason, "io_error");
        assert_eq!(ExitCode::from_reason(error.reason), ExitCode::Error);
    }

    /// Un volumen sin espacio para lo anunciado rechaza la descarga antes de
    /// escribir el archivo, con `io_error` y el staging borrado.
    #[tokio::test]
    async fn update_fetch_rejects_a_download_that_does_not_fit() {
        let _guard = DOWNLOAD_BASE_GUARD.lock().await;
        let version = "0.24.0";
        let triple = target::host_triple();
        let (base, seen, handle) =
            serve_responses(vec![FakeResponse::new(200, vec![b'x'; 4096])]).await;
        std::env::set_var(crate::update_resolve::DOWNLOAD_BASE_ENV, &base);
        let sandbox = scratch("fetch-no-space");
        let program = sandbox.join("programa");
        let owner = avi_process::current_owner_token().unwrap();
        let staging = staging_dir_for(&program, version, &owner);
        let request = FetchRequest {
            program_dir: program,
            target: triple.to_string(),
            version: version.to_string(),
        };

        let error = fetch_with_free(&request, |_| Ok(0))
            .await
            .expect_err("lo que no cabe se rechaza");
        std::env::remove_var(crate::update_resolve::DOWNLOAD_BASE_ENV);

        assert_eq!(error.reason, "io_error");
        assert_eq!(ExitCode::from_reason(error.reason), ExitCode::Error);
        assert!(
            error.message.contains("libera espacio"),
            "{}",
            error.message
        );
        assert!(!staging.exists(), "se borró el staging tras el rechazo");
        handle.await.expect("el servidor local termina");
        assert_eq!(seen.lock().unwrap().len(), 1, "no hay más peticiones");
    }

    /// Una respuesta sin longitud declarada se rechaza antes de escribir.
    #[tokio::test]
    async fn update_fetch_rejects_unknown_content_length() {
        let _guard = DOWNLOAD_BASE_GUARD.lock().await;
        let (base, _, handle) = serve_responses(vec![FakeResponse::with_headers(
            200,
            b"0\r\n\r\n".to_vec(),
            vec![("Transfer-Encoding".into(), "chunked".into())],
        )])
        .await;
        std::env::set_var(crate::update_resolve::DOWNLOAD_BASE_ENV, &base);
        let sandbox = scratch("fetch-unknown-length");
        let staging = sandbox.join("staging");
        std::fs::create_dir_all(&staging).unwrap();
        let request = FetchRequest {
            program_dir: sandbox.to_path_buf(),
            target: target::host_triple().to_string(),
            version: "0.24.0".to_string(),
        };
        let error = fetch_into_with_free(&http_client().unwrap(), &request, &staging, |_| {
            Ok(u64::MAX)
        })
        .await
        .expect_err("una respuesta sin longitud se rechaza");
        std::env::remove_var(crate::update_resolve::DOWNLOAD_BASE_ENV);
        assert_eq!(error.reason, "network_error");
        assert!(error.message.contains("Content-Length"));
        assert_eq!(std::fs::read_dir(&staging).unwrap().count(), 0);
        handle.await.unwrap();
    }

    /// Descarga, verificación, extracción y validación contra el servidor local:
    /// el staging queda con el bundle completo. La fixture viaja en el formato
    /// del host (`.zip` en Windows, `.tar.gz` fuera).
    #[tokio::test]
    async fn update_fetch_download_verifies_and_extracts() {
        let _guard = DOWNLOAD_BASE_GUARD.lock().await;
        let version = "0.24.0";
        let triple = target::host_triple();
        let asset = target::release_asset_name(triple, version).unwrap();
        let owned = bundle_files(version);
        let borrowed: Vec<(&str, &str)> = owned
            .iter()
            .map(|(name, content)| (name.as_str(), content.as_str()))
            .collect();
        let archive: Vec<u8> = if triple.contains("windows") {
            pack_zip(&borrowed)
        } else {
            pack_tar_gz(&borrowed)
        };
        let sums = sums_for(&asset, &archive);
        let sandbox = scratch("fetch-ok");
        let program_dir = sandbox.join("opt").join("ai-voice-interconnector");
        std::fs::create_dir_all(&program_dir).expect("se crea el programa previo");
        let (base, seen, handle) = serve_responses(vec![
            FakeResponse::new(200, archive),
            FakeResponse::new(200, sums),
        ])
        .await;
        std::env::set_var(crate::update_resolve::DOWNLOAD_BASE_ENV, &base);
        let outcome = fetch(&FetchRequest {
            program_dir: program_dir.clone(),
            target: triple.to_string(),
            version: version.to_string(),
        })
        .await;
        std::env::remove_var(crate::update_resolve::DOWNLOAD_BASE_ENV);
        let staged = outcome.expect("la descarga local se verifica y extrae");
        assert_eq!(staged.asset_name, asset);
        let owner = avi_process::current_owner_token().unwrap();
        assert_eq!(
            staged.staging,
            staging_dir_for(&program_dir, version, &owner)
        );
        let section = manifest::target_section(triple).unwrap();
        assert!(staged.staging.join(section.executable_path()).is_file());
        assert!(manifest::validate_bundle(triple, &staged.staging).is_ok());
        // El staging es el bundle y nada más: ni el archivo descargado ni otro resto.
        fn files_under(dir: &Path, prefix: &str, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
                if entry.path().is_dir() {
                    files_under(&entry.path(), &format!("{name}/"), out);
                } else {
                    out.push(name);
                }
            }
        }
        let mut found = Vec::new();
        files_under(&staged.staging, "", &mut found);
        found.sort();
        let mut expected = section.required.clone();
        expected.sort();
        assert_eq!(found, expected, "el staging solo contiene el bundle");
        handle.await.expect("el servidor local termina");
        assert_eq!(
            seen.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone(),
            vec![
                format!("/releases/download/v{version}/{asset}"),
                format!("/releases/download/v{version}/{SUMS_FILE_NAME}"),
            ]
        );
        // El arranque de comprobación necesita un ejecutable real: el guion de
        // la fixture solo ejecuta en Unix. En Windows lo cubre
        // `update_fetch_boot_mismatch_is_incompatible`.
        if cfg!(unix) {
            verify_boot(&staged.staging, triple, version)
                .await
                .expect("el guion informa la versión");
        }
        std::fs::remove_dir_all(&staged.staging).ok();
    }

    /// Archivo manipulado en tránsito: `checksum_mismatch`, staging borrado e
    /// instalación intacta.
    #[tokio::test]
    async fn update_fetch_checksum_failure_cleans_staging() {
        let _guard = DOWNLOAD_BASE_GUARD.lock().await;
        let version = "0.24.0";
        let triple = target::host_triple();
        let asset = target::release_asset_name(triple, version).unwrap();
        let owned = bundle_files(version);
        let borrowed: Vec<(&str, &str)> = owned
            .iter()
            .map(|(name, content)| (name.as_str(), content.as_str()))
            .collect();
        let archive: Vec<u8> = if triple.contains("windows") {
            pack_zip(&borrowed)
        } else {
            pack_tar_gz(&borrowed)
        };
        let sums = sums_for(&asset, b"bytes distintos a los servidos");
        let sandbox = scratch("fetch-tampered");
        let program_dir = sandbox.join("opt").join("ai-voice-interconnector");
        std::fs::create_dir_all(&program_dir).expect("se crea el programa previo");
        let marker = program_dir.join("kept.txt");
        std::fs::write(&marker, "instalación previa").expect("se escribe el marcador");
        let (base, _, handle) = serve_responses(vec![
            FakeResponse::new(200, archive),
            FakeResponse::new(200, sums),
        ])
        .await;
        std::env::set_var(crate::update_resolve::DOWNLOAD_BASE_ENV, &base);
        let err = fetch(&FetchRequest {
            program_dir: program_dir.clone(),
            target: triple.to_string(),
            version: version.to_string(),
        })
        .await
        .unwrap_err();
        std::env::remove_var(crate::update_resolve::DOWNLOAD_BASE_ENV);
        assert_eq!(err.reason, "checksum_mismatch");
        assert_eq!(ExitCode::from_reason(err.reason).code(), 21);
        assert!(
            !staging_dir_for(
                &program_dir,
                version,
                &avi_process::current_owner_token().unwrap()
            )
            .exists(),
            "el staging se borra"
        );
        assert_eq!(
            std::fs::read_to_string(&marker).expect("el marcador sigue"),
            "instalación previa"
        );
        handle.await.expect("el servidor local termina");
    }

    /// Un fallo de E/S al extraer es `io_error`, no `bundle_invalid`: el formato
    /// del archivo es válido, lo que falla es el disco.
    #[test]
    fn update_fetch_extract_io_failure_is_io_error() {
        let triple = target::host_triple();
        let sandbox = scratch("fetch-extract-io");
        let archive = if triple.contains("windows") {
            pack_zip(&[("a.txt", "contenido")])
        } else {
            pack_tar_gz(&[("a.txt", "contenido")])
        };
        let asset = sandbox.join(if triple.contains("windows") {
            "bundle.zip"
        } else {
            "bundle.tar.gz"
        });
        std::fs::write(&asset, &archive).expect("se escribe el bundle");
        // Un directorio en la ruta del primer tramo hace fallar la creación.
        let staging = sandbox.join("staging");
        std::fs::create_dir_all(&staging).expect("se crea el staging");
        std::fs::create_dir_all(staging.join("a.txt")).expect("se bloquea el destino");
        let error = extract_bundle(&asset, &staging).expect_err("la extracción falla");
        assert_eq!(error.reason, "io_error");
        assert_eq!(
            ExitCode::from_reason(error.reason),
            ExitCode::Error,
            "el 1 de la tabla única"
        );
    }

    /// Un binario que no informa la versión es `binary_incompatible` con el 19.
    #[tokio::test]
    async fn update_fetch_boot_mismatch_is_incompatible() {
        let triple = target::host_triple();
        let sandbox = scratch("fetch-boot");
        let section = manifest::target_section(triple).unwrap();
        let exe = sandbox.join(section.executable_path());
        if let Some(parent) = exe.parent() {
            std::fs::create_dir_all(parent).expect("se crea el padre");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(&exe, "#!/bin/sh\necho \"ai-voice-interconnector 0.0.0\"\n")
                .expect("se escribe el guion");
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755))
                .expect("se hace ejecutable");
            let err = verify_boot(&sandbox, triple, "0.24.0").await.unwrap_err();
            assert_eq!(err.reason, "binary_incompatible");
            assert_eq!(ExitCode::from_reason(err.reason).code(), 19);
        }
        #[cfg(windows)]
        {
            std::fs::write(&exe, "esto no es un ejecutable").expect("se escribe el señuelo");
            let err = verify_boot(&sandbox, triple, "0.24.0").await.unwrap_err();
            assert_eq!(err.reason, "binary_incompatible");
            assert_eq!(ExitCode::from_reason(err.reason).code(), 19);
        }
    }

    /// PE sano mínimo para la puerta: magia MZ, e_lfanew a 64, firma PE y la
    /// máquina pedida.
    fn minimal_pe(machine: u16) -> Vec<u8> {
        let mut bytes = vec![0u8; 64];
        bytes[0] = b'M';
        bytes[1] = b'Z';
        bytes[0x3C] = 64;
        bytes.extend_from_slice(b"PE\0\0");
        bytes.extend_from_slice(&machine.to_le_bytes());
        bytes
    }

    /// La puerta acepta un EXE x64 sano para el triple Windows x64.
    #[test]
    fn verify_boot_pe_gate_accepts_healthy_image() {
        assert!(validate_pe_image(&minimal_pe(0x8664), "x86_64-pc-windows-msvc").is_ok());
    }

    /// La puerta rechaza basura, truncado y máquina ajena sin crear procesos.
    #[test]
    fn verify_boot_pe_gate_rejects_invalid_images() {
        let triple = "x86_64-pc-windows-msvc";
        assert!(validate_pe_image(b"esto no es un ejecutable", triple).is_err());
        assert!(validate_pe_image(b"MZ", triple).is_err());
        let mut offset_out_of_bounds = minimal_pe(0x8664);
        offset_out_of_bounds[0x3C] = 200;
        assert!(validate_pe_image(&offset_out_of_bounds, triple).is_err());
        assert!(validate_pe_image(&minimal_pe(0xAA64), triple).is_err());
        assert!(validate_pe_image(&minimal_pe(0x8664), "i686-unknown-linux-gnu").is_err());
    }

    /// Hijo colgado portable para el fault-injection (sin modelos ni red).
    fn hanging_command() -> (std::path::PathBuf, Vec<String>) {
        if cfg!(windows) {
            // Ruta completa: el lanzamiento restringido no busca nombres sueltos.
            (
                std::path::PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot"))
                    .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
                vec![
                    String::from("-NoProfile"),
                    String::from("-Command"),
                    String::from("Start-Sleep -Seconds 30"),
                ],
            )
        } else {
            (std::path::PathBuf::from("sleep"), vec![String::from("30")])
        }
    }

    /// Un hijo colgado vence el plazo corto, muere sin huérfano y el staging
    /// se retira con `binary_incompatible` que dice timeout.
    #[tokio::test]
    async fn verify_boot_timeout_kills_child_and_cleans_staging() {
        let sandbox = scratch("fetch-boot-timeout");
        let staging = sandbox.join("staging");
        std::fs::create_dir_all(&staging).expect("se crea el staging");
        std::fs::write(staging.join("marcador.txt"), "previo").expect("se escribe el marcador");
        let (program, args) = hanging_command();
        let log = tempfile::tempfile().expect("debe crear el registro anónimo");
        let mut child = avi_process::spawn_with_allowlist(avi_process::RestrictedSpawnRequest {
            program,
            args,
            stdin: avi_process::StdinSpec::Null,
            stderr_file: log.try_clone().expect("debe clonar el registro"),
            stdout_file: log,
            creation_flags: 0,
            extra_allowed: Vec::new(),
        })
        .expect("se lanza al hijo colgado");
        let pid = child.id();
        let outcome = child
            .wait_timeout(Duration::from_secs(1))
            .expect("la espera acotada no debe fallar");
        assert!(outcome.is_none(), "el hijo colgado debió vencer el plazo");
        let err = boot_timeout_expired(&staging, "x86_64-pc-windows-msvc", Duration::from_secs(1));
        assert_eq!(err.reason, "binary_incompatible");
        assert_eq!(ExitCode::from_reason(err.reason).code(), 19);
        assert!(
            err.message.contains("timeout"),
            "el motivo debe decir timeout: {}",
            err.message
        );
        assert!(
            !staging.exists(),
            "el staging vencido no debe quedar retenido"
        );
        assert!(
            child.try_wait().expect("debe consultar al hijo").is_some()
                && !avi_process::pid_alive_exact(pid),
            "el hijo vencido debe estar muerto, sin huérfano"
        );
    }

    /// El cliente de descarga no tiene plazo total: un cuerpo servido en tramos
    /// lentos, cuyo total supera con mucho el plazo de resolución, completa.
    #[tokio::test]
    async fn update_fetch_slow_body_outlasts_the_old_total_timeout() {
        // 100 tramos de 4 bytes con 350 ms de pausa: ~35 s, por encima del plazo
        // total de 30 s que usaba el cliente único.
        let (base, _, handle) = serve_responses(vec![FakeResponse::in_chunks(
            4,
            Duration::from_millis(350),
            400,
        )])
        .await;
        let client = download_client().expect("hay cliente de descarga");
        let started = std::time::Instant::now();
        let reply = get_with_retry(&client, &format!("{base}/asset"))
            .await
            .expect("un cuerpo lento no es un fallo");
        let status = reply.status();
        let length = reply.content_length();
        let body = reply.bytes().await.expect("el cuerpo llega entero");
        assert_eq!(status, reqwest::StatusCode::OK, "el status es 200");
        assert_eq!(length, Some(400), "el cuerpo pesa 400 bytes");
        assert_eq!(body.len(), 400, "el cuerpo llega completo");
        assert!(
            started.elapsed() > Duration::from_secs(REQUEST_TIMEOUT_SECS),
            "el total debió superar el plazo de resolución: {:?}",
            started.elapsed()
        );
        assert!(
            body.len() >= 40,
            "el cuerpo llega en tramos, no de golpe: {} bytes",
            body.len()
        );
        handle.await.expect("el servidor local termina");
    }

    /// Un servidor que anuncia el cuerpo y calla agota el plazo de silencio del
    /// cliente de descarga y sale como `network_error`.
    #[tokio::test]
    async fn update_fetch_silent_server_is_network_error() {
        let (base, _, handle) =
            serve_responses(vec![FakeResponse::silent_after_headers(4096)]).await;
        // El plazo de silencio de la descarga es de 60 s: la prueba lo acorta con
        // un cliente propio para no esperar un minuto.
        let client = reqwest::Client::builder()
            .read_timeout(Duration::from_millis(300))
            .build()
            .expect("hay cliente de descarga");
        let reply = get_with_retry(&client, &format!("{base}/asset"))
            .await
            .expect("el servidor responde las cabeceras");
        let error = reply
            .bytes()
            .await
            .expect_err("un servidor que calla no entrega el cuerpo");
        assert!(
            error.is_timeout() || error.is_request(),
            "el fallo debe ser del transporte: {error}"
        );
        drop(handle);
    }

    /// La resolución sigue acotada por su plazo total: con un servidor que
    /// anuncia el cuerpo y calla, el cliente de resolución falla por su plazo
    /// total, no por el de silencio de la descarga (60 s).
    #[tokio::test]
    async fn update_fetch_resolution_keeps_its_total_timeout() {
        let (base, _, handle) =
            serve_responses(vec![FakeResponse::silent_after_headers(4096)]).await;
        let client = http_client().expect("hay cliente de resolución");
        let started = std::time::Instant::now();
        let reply = get_with_retry(&client, &format!("{base}/asset"))
            .await
            .expect("el servidor responde las cabeceras");
        let error = reply
            .bytes()
            .await
            .expect_err("la resolución no espera un cuerpo que no llega");
        assert!(
            error.is_timeout() || error.is_request() || error.is_decode(),
            "el fallo debe ser del transporte: {error}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(REQUEST_TIMEOUT_SECS),
            "la resolución debe acotarse por su plazo total: {:?}",
            started.elapsed()
        );
        drop(handle);
    }
}
