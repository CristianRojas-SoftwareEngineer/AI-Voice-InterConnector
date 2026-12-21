// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

#![cfg_attr(not(test), deny(clippy::let_underscore_must_use))]

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use avi_shared::paths::{
    data_dir, models_cache_dir, models_root_is_shared, ModelSource, MODELS_XET_SUBDIR,
    MODEL_REVISIONS,
};

/// Magia con la que abre todo perfil de voz (`.qvoice`): los cuatro primeros
/// bytes del archivo.
pub const QVOICE_MAGIC: &[u8; 4] = b"QVCE";

/// Versión de perfil de voz vigente: la única que carga el motor de síntesis
/// fijado en `packaging/pins.json`. Cambia cuando el motor cambia su formato
/// de perfil; es la declaración única y ningún otro sitio la repite.
pub const QVOICE_VERSION: u32 = 7;

/// Dice si el perfil de `path` es compatible con el motor fijado: sus ocho
/// primeros bytes son [`QVOICE_MAGIC`] seguidos de [`QVOICE_VERSION`] en
/// little-endian. Un archivo ausente, más corto o ilegible no lo es.
pub fn is_supported_profile(path: &Path) -> bool {
    use std::io::Read;
    let mut header = [0u8; 8];
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    if file.read_exact(&mut header).is_err() {
        return false;
    }
    &header[..4] == QVOICE_MAGIC && header[4..8] == QVOICE_VERSION.to_le_bytes()
}

/// SHA-256 de unos bytes en hexadecimal minúscula: el formato de los nombres
/// de blob de la caché y de las sumas de los archivos de release. Es la única
/// codificación del resumen: quien verifica una descarga y quien la publica
/// comparan contra la misma cadena en todos los crates.
pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Voces de fábrica: `default` es una voz clonada de fábrica (`.qvoice` con
/// solo la huella de timbre, x-vector, que se sintetiza con el modelo Base)
/// para garantizar una tasa de error de palabras ≤ 0.25 en texto corto. Toda
/// voz de AVI, también esta, se identifica por su `reference.qvoice`.
pub const FACTORY_VOICES: &[&str] = &["default"];

/// Asset embebido: perfil de voz vigente de fábrica para `default` (4116
/// bytes: [`QVOICE_MAGIC`], [`QVOICE_VERSION`], `enc_dim` 1024, el x-vector de
/// 1024 `f32`, `lang_id` 0 —sin idioma— y la compensación de ritmo que fija el
/// motor), una voz clonada con solo la huella de timbre que se sintetiza con
/// el modelo Base. Su x-vector es el mismo que el de la voz `default`
/// integrada en el motor. `ensure_initialized` lo materializa si falta y lo
/// reinstala si la `default` del almacén difiere de él. Se regenera copiando
/// aquí el `reference.qvoice` que deja en el almacén de voces la orden
/// `ai-voice-interconnector voice clone --no-daemon --name fabrica
/// --speech-reference "assets/audios/Speech Sampler.wav"`, sin limpiar el
/// ruido de la referencia; `default` no se puede clonar.
const FACTORY_DEFAULT_QVOICE: &[u8] = include_bytes!("../assets/default/reference.qvoice");

/// Temporal hermano de `dest` con el token de este proceso en el nombre: dos
/// procesos que escriben el mismo destino nunca comparten temporal.
fn owned_temp_path(dest: &Path) -> Result<PathBuf> {
    let owner = avi_process::current_owner_token()?;
    avi_shared::staging_names::temp_file::sibling(dest, &owner)
        .ok_or_else(|| anyhow::anyhow!("{} no tiene un nombre de fichero UTF-8", dest.display()))
}

pub fn is_factory_name(name: &str) -> bool {
    FACTORY_VOICES.contains(&name.to_lowercase().as_str())
}

/// Normalización canónica de una entrada de `PATH` para comparación
/// determinista: prefijo verbatim de Windows fuera, `/` → `\`, `lowercase` y separadores
/// **finales** fuera. Hace que `C:\...\Programs/ai-voice-interconnector` y
/// `C:\...\Programs\ai-voice-interconnector\` sean idénticas, y que
/// `\\?\C:\...\ai-voice-interconnector` lo sea también.
///
/// **El separador inicial no se quita nunca**, en ninguna plataforma. Quitarlo
/// tendría dos consecuencias falsas:
///
/// - En Unix convertiría `/home/ana` en `home\ana`, de modo que una ruta absoluta
///   compararía igual a una relativa con el mismo nombre.
/// - En la UNC de Windows `\\servidor\recurso` perdería las dos barras iniciales, que son
///   justo lo que la distingue de una ruta local.
///
/// En Unix los `\` son **caracteres de nombre de archivo legítimos**, así que una ruta
/// que empieza por `\\` no es una verbatim: el prefijo no se quita y lo único que se
/// re-codifica es el separador `/` como `\`, que es lo que permite comparar la forma
/// absoluta con la que escribe el bloque del `PATH`.
///
/// **El prefijo verbatim se quita aquí y no en cada consumidor.** La capa de Windows
/// devuelve `\\?\.` en los modos de apertura extendidos, así que la ruta del ejecutable
/// en ejecución y la del directorio de programa —que viene de una variable de
/// reubicación— llegan con y sin él. Esta función es la fuente única de la semántica de
/// comparación de rutas.
///
/// El prefijo solo se quita en Windows: en Unix no existe, y una ruta que empiece por
/// `\\` es ahí un nombre de archivo legítimo.
pub fn canonical_path_key(p: &Path) -> String {
    without_prefix_verbatim(&p.to_string_lossy())
        .replace('/', "\\")
        .to_lowercase()
        .trim_end_matches('\\')
        .trim_end()
        .to_string()
}

/// Quita el prefijo de ruta verbatim de Windows.
///
/// Cubre las dos formas: `\\?\C:\ruta` es la local, y `\\?\UNC\servidor\recurso` la de
/// red, cuya forma normal es `\\servidor\recurso` —con la barra inicial, que es la que
/// la distingue de una ruta local. Devolver laUNC sin barras haría que una ruta de red
/// comparara igual a un directorio local del mismo nombre.
#[cfg(windows)]
fn without_prefix_verbatim(raw: &str) -> std::borrow::Cow<'_, str> {
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        return std::borrow::Cow::Owned(format!(r"\\{unc}"));
    }
    std::borrow::Cow::Borrowed(raw.strip_prefix(r"\\?\").unwrap_or(raw))
}

/// En Unix no hay prefijo verbatim, así que la ruta se devuelve tal cual.
#[cfg(not(windows))]
fn without_prefix_verbatim(raw: &str) -> std::borrow::Cow<'_, str> {
    std::borrow::Cow::Borrowed(raw)
}

/// ¿Son la misma entrada de `PATH` dos rutas escritas de forma distinta?
///
/// La comparación canónica de entradas de `PATH` distingue mayúsculas, ignora
/// separadores
/// finales y **considera también la forma expandida de cada entrada**. En
/// Windows el valor de `HKCU\Environment\Path` se lee sin expandir, así que
/// `%LOCALAPPDATA%\Programs\ai-voice-interconnector` y la ruta real que el
/// motor acaba de escribir tienen que comparar iguales; sin esta segunda forma
/// la comprobación daría un falso negativo y el motor añadiría la entrada dos
/// veces. En Unix se expanden `${VAR}` y `%VAR%` por el mismo motivo.
pub fn canonical_path_entry_matches(a: &Path, b: &Path) -> bool {
    if canonical_path_key(a) == canonical_path_key(b) {
        return true;
    }
    canonical_path_key(&expand_path_vars(a)) == canonical_path_key(&expand_path_vars(b))
}

/// Sustituye las referencias a variables de entorno de una entrada de `PATH`
/// por su valor. Cubre `%VAR%` (Windows) y `${VAR}`; una referencia sin valor
/// conocido se deja intacta, para que comparar dos entradas no definidas no
/// las vuelva iguales por accidente.
fn expand_path_vars(p: &Path) -> PathBuf {
    let raw = p.to_string_lossy().to_string();
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw.as_str();
    while let Some(start) = rest.find(['%', '$']) {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        // El desplazamiento se cuenta desde `tail` **con** el prefijo puesto, y el
        // nombre se lee de la cola **sin** él; mezclarlos dejaría el `}` de cierre
        // dentro del valor expandido en la forma `${VAR}`.
        let (name, consumed) = match tail.strip_prefix('%') {
            Some(after) => match after.find('%') {
                Some(end) => (&after[..end], start + end + 2),
                None => ("", 0),
            },
            None => match tail.strip_prefix("${").and_then(|after| after.find('}')) {
                Some(end) => (&tail[start + 2..start + 2 + end], start + end + 3),
                None => ("", 0),
            },
        };
        if !name.is_empty() {
            if let Ok(value) = std::env::var(name) {
                out.push_str(&value);
                rest = &tail[consumed..];
                continue;
            }
        }
        let consumed = consumed.max(1);
        out.push_str(&tail[..consumed]);
        rest = &tail[consumed..];
    }
    out.push_str(rest);
    PathBuf::from(out)
}

// ─── Nombres validados ───────────────────────────────────────────────
//
// Los almacenes solo construyen rutas a partir de `VoiceName` y `Label`, y estos
// tipos solo se construyen con `parse`, que aplica el único validador. La
// validación vive en el tipo y no en cada llamador: un nombre que no la supera no
// llega a existir, así que ningún comando puede olvidar comprobarlo ni unir a una
// ruta un `.` o un `..` que la saque del almacén.

/// Clase del nombre que no superó la validación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameKind {
    Voice,
    Label,
}

/// Un nombre de voz o una etiqueta que no cumple la forma del contrato.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidName {
    pub kind: NameKind,
    pub value: String,
}

impl std::fmt::Display for InvalidName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let subject = match self.kind {
            NameKind::Voice => "El nombre de voz",
            NameKind::Label => "La etiqueta",
        };
        write!(
            f,
            "{} '{}' no es válido: solo admite letras ASCII, dígitos, '.', '_' y '-', y no puede ser '.' ni '..'.",
            subject, self.value
        )
    }
}

impl std::error::Error for InvalidName {}

/// Único validador de nombres: no vacío, solo ASCII alfanumérico, `.`, `_` o `-`,
/// y distinto de `.` y `..`. Devuelve el nombre normalizado a minúsculas.
fn validated_name(kind: NameKind, raw: &str) -> Result<String, InvalidName> {
    let legal = !raw.is_empty()
        && raw != "."
        && raw != ".."
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if legal {
        Ok(raw.to_ascii_lowercase())
    } else {
        Err(InvalidName {
            kind,
            value: raw.to_string(),
        })
    }
}

/// Nombre de voz validado y normalizado a minúsculas.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VoiceName(String);

impl VoiceName {
    pub fn parse(raw: &str) -> Result<Self, InvalidName> {
        validated_name(NameKind::Voice, raw).map(Self)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Etiqueta de locución validada y normalizada a minúsculas.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Label(String);

impl Label {
    pub fn parse(raw: &str) -> Result<Self, InvalidName> {
        validated_name(NameKind::Label, raw).map(Self)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for VoiceName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::fmt::Display for Label {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for VoiceName {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl Serialize for Label {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

// ─── VoiceStore ──────────────────────────────────────────────────────

/// Una voz registrada (fábrica o de usuario)
#[derive(Debug, Clone, Serialize)]
pub struct VoiceEntry {
    pub name: VoiceName,
    pub is_factory: bool,
}

/// Referencia clonada de una voz con la identidad de su contenido: la ruta del
/// `reference.qvoice` y su huella sha256. Re-clonar una voz conserva la ruta y
/// cambia la huella, así que dos referencias solo son iguales si el contenido
/// también lo es.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceReference {
    pub path: PathBuf,
    pub fingerprint: String,
}

/// Almacén de voces: gestión de voces clonadas + fábrica.
/// Layout en disco: `<data_dir>/voices/<nombre>/`
#[derive(Clone)]
pub struct VoiceStore {
    base_dir: PathBuf,
}

impl VoiceStore {
    /// Ancla el almacén en `<data_dir>/voices`; falla si la raíz de datos no se
    /// puede resolver.
    pub fn new() -> Result<Self> {
        Ok(Self::at(data_dir()?.join("voices")))
    }

    /// Ancla el almacén de voces en el directorio indicado (el del propio
    /// almacén, no la raíz de datos).
    pub fn at(base_dir: PathBuf) -> Self {
        Self { base_dir }
    }

    /// Directorio donde el almacén guarda las voces.
    pub fn root(&self) -> &Path {
        &self.base_dir
    }

    /// Asegura que el directorio base y las voces de fábrica existan (`default`,
    /// la única, con su `.qvoice`) y que el almacén no contenga voces que el
    /// motor fijado no pueda cargar. Idempotente en ambos pasos:
    ///
    /// - Deja `default/reference.qvoice` igual al asset embebido, así que una
    ///   versión con otra voz de fábrica la instala en el primer uso, se haya
    ///   actualizado por el canal que sea; las locuciones anteriores de la
    ///   `default` se borran antes de publicar la nueva.
    /// - Purga toda voz de usuario sin `reference.qvoice` o con un perfil no
    ///   compatible ([`is_supported_profile`]), junto con sus locuciones,
    ///   porque el motor la rechazaría al cargarla y un perfil antiguo no se
    ///   puede convertir sin su audio original. Si purgó alguna, avisa una
    ///   sola vez con sus nombres. La publicación de una voz nueva es un
    ///   renombrado atómico de un directorio preparado fuera de `voices/`,
    ///   así que la purga nunca ve una voz a medio crear.
    pub fn ensure_initialized(&self) -> Result<()> {
        std::fs::create_dir_all(&self.base_dir)?;
        for name in FACTORY_VOICES {
            let dir = self.base_dir.join(name);
            std::fs::create_dir_all(&dir)?;
        }
        let default_qvoice = self.base_dir.join("default").join("reference.qvoice");
        match std::fs::read(&default_qvoice) {
            Ok(current) if current == FACTORY_DEFAULT_QVOICE => {}
            Ok(_) => {
                // Las locuciones de `default` se sintetizaron con la voz anterior:
                // se borran antes de publicar la nueva, el mismo orden que el de
                // `replace_voice`, para que nunca convivan la voz nueva y las
                // locuciones de la anterior. `speech/` es hermano de `voices/`
                // en la raíz de datos.
                if let Some(data_root) = self.base_dir.parent() {
                    let speech_dir = data_root.join("speech").join("default");
                    if speech_dir.is_dir() {
                        std::fs::remove_dir_all(&speech_dir)?;
                    }
                }
                // Temporal + rename: otro proceso que lea la voz a la vez ve la
                // anterior o la nueva, nunca un archivo a medias.
                let tmp = owned_temp_path(&default_qvoice)?;
                let published = std::fs::write(&tmp, FACTORY_DEFAULT_QVOICE)
                    .and_then(|()| std::fs::rename(&tmp, &default_qvoice));
                if published.is_err() {
                    avi_shared::best_effort(
                        std::fs::remove_file(&tmp),
                        format_args!("no se pudo borrar el temporal {}", tmp.display()),
                    );
                }
                published?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Temporal + rename: otro proceso que lea la voz a la vez ve la
                // anterior o la nueva, nunca un archivo a medias.
                let tmp = owned_temp_path(&default_qvoice)?;
                let published = std::fs::write(&tmp, FACTORY_DEFAULT_QVOICE)
                    .and_then(|()| std::fs::rename(&tmp, &default_qvoice));
                if published.is_err() {
                    avi_shared::best_effort(
                        std::fs::remove_file(&tmp),
                        format_args!("no se pudo borrar el temporal {}", tmp.display()),
                    );
                }
                published?;
            }
            Err(e) => return Err(e.into()),
        }
        self.purge_incompatible_voices()?;
        Ok(())
    }

    /// Elimina las voces de usuario cuyo perfil falta o no es compatible con
    /// el motor fijado, junto con sus locuciones, y avisa una sola vez con sus
    /// nombres si eliminó alguna. El orden es el de [`remove_voice`]: primero
    /// `speech/<voz>/` y después `voices/<voz>/`. Las voces de fábrica nunca
    /// se purgan: su contenido lo reinstala [`Self::ensure_initialized`].
    fn purge_incompatible_voices(&self) -> Result<()> {
        let mut purged: Vec<String> = Vec::new();
        for entry in std::fs::read_dir(&self.base_dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let Ok(name) = VoiceName::parse(&entry.file_name().to_string_lossy()) else {
                continue;
            };
            if is_factory_name(name.as_str()) {
                continue;
            }
            let reference = entry.path().join("reference.qvoice");
            if is_supported_profile(&reference) {
                continue;
            }
            // Mismo orden que `remove_voice`: primero las locuciones y
            // después el registro de la voz. `speech/` es hermano de
            // `voices/` en la raíz de datos.
            if let Some(data_root) = self.base_dir.parent() {
                let speech_dir = data_root.join("speech").join(name.as_str());
                if speech_dir.is_dir() {
                    std::fs::remove_dir_all(&speech_dir)?;
                }
            }
            std::fs::remove_dir_all(entry.path())?;
            purged.push(name.as_str().to_string());
        }
        if !purged.is_empty() {
            purged.sort();
            avi_shared::console::warn(format_args!(
                "Se eliminaron voces incompatibles con el motor de síntesis instalado: {}. Vuelve a clonarlas con `voice clone`.",
                purged.join(", ")
            ));
        }
        Ok(())
    }

    /// Listar todas las voces registradas
    pub fn list(&self) -> Result<Vec<VoiceEntry>> {
        self.ensure_initialized()?;
        let mut voices = Vec::new();
        for entry in std::fs::read_dir(&self.base_dir)? {
            let entry = entry?;
            // Un directorio cuyo nombre no es un nombre de voz válido no es una
            // voz: ningún comando podría nombrarlo.
            if !entry.file_type()?.is_dir() {
                continue;
            }
            if let Ok(name) = VoiceName::parse(&entry.file_name().to_string_lossy()) {
                let is_factory = is_factory_name(name.as_str());
                voices.push(VoiceEntry { name, is_factory });
            }
        }
        // Fábrica primero (`default`), luego clonadas alfabéticamente
        voices.sort_by(|a, b| b.is_factory.cmp(&a.is_factory).then(a.name.cmp(&b.name)));
        Ok(voices)
    }

    /// Verificar si una voz existe, con el nombre normalizado a minúsculas, según
    /// el contrato del registro. Inicializa antes el almacén para que las voces
    /// de fábrica existan en una raíz nueva; si la inicialización falla,
    /// devuelve el error.
    pub fn exists(&self, name: &VoiceName) -> Result<bool> {
        self.ensure_initialized()?;
        Ok(self.voice_dir(name).is_dir())
    }

    /// Eliminar solo el registro de una voz (no permite eliminar voces de fábrica:
    /// `default`). No toca sus locuciones, así que no es pública: fuera
    /// del crate una voz solo se borra con [`remove_voice`], que se las lleva con ella.
    fn remove(&self, name: &VoiceName) -> Result<(), String> {
        self.ensure_removable(name)?;
        std::fs::remove_dir_all(self.voice_dir(name)).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Comprueba que la voz se pueda eliminar: descarta las de fábrica y las que
    /// no existen.
    fn ensure_removable(&self, name: &VoiceName) -> Result<(), String> {
        if is_factory_name(name.as_str()) {
            return Err(format!("La voz {name} es de fábrica y no se puede borrar."));
        }
        if !self.voice_dir(name).is_dir() {
            return Err(format!("La voz '{}' no existe.", name));
        }
        Ok(())
    }

    /// Buscar el archivo de referencia de una voz: `reference.qvoice`.
    /// `reference.qvoice` es lo único que el motor carga de una voz, así que una
    /// voz sin él no se puede sintetizar.
    /// Inicializa antes el almacén para que `default` exista en una raíz nueva;
    /// si la inicialización falla, devuelve el error. Fuera del crate la
    /// referencia se obtiene con su identidad mediante [`VoiceStore::resolve`].
    fn find_reference(&self, name: &VoiceName) -> Result<Option<PathBuf>> {
        self.ensure_initialized()?;
        let path = self.voice_dir(name).join("reference.qvoice");
        if path.is_file() {
            return Ok(Some(path));
        }
        Ok(None)
    }

    /// Referencia clonada de una voz con la identidad de su contenido: la huella
    /// es el sha256 del `reference.qvoice` completo. `None` si la voz no tiene
    /// referencia o no existe; un fallo de E/S es un error.
    pub fn resolve(&self, name: &VoiceName) -> Result<Option<VoiceReference>> {
        let Some(path) = self.find_reference(name)? else {
            return Ok(None);
        };
        let fingerprint = sha256_file(&path)?;
        Ok(Some(VoiceReference { path, fingerprint }))
    }

    /// Huella de la voz: la del `reference.qvoice` que calcula [`Self::resolve`].
    /// Vacía cuando la voz no tiene ese fichero; un error de lectura se
    /// propaga y nunca se disfraza de huella vacía.
    pub fn voice_fingerprint(&self, name: &str) -> Result<String> {
        let name = VoiceName::parse(name)?;
        Ok(self
            .resolve(&name)?
            .map_or_else(String::new, |reference| reference.fingerprint))
    }

    /// Directorio de una voz.
    pub fn voice_dir(&self, name: &VoiceName) -> PathBuf {
        self.base_dir.join(name.as_str())
    }

    /// Prepara el `.qvoice` clonado como `reference.qvoice` de la voz sin
    /// publicarlo todavía: el contenido queda en un temporal y solo
    /// [`StagedReference::publish`] lo hace visible.
    ///
    /// Con la voz ya existente se prepara un temporal hermano del destino, que se
    /// publica con un renombrado atómico. Con una voz nueva el contenido se
    /// prepara en un directorio hermano de `voices/` (misma partición) que se
    /// renombra de una vez a `voices/<nombre>/`: si la copia falla o el proceso
    /// muere, no aparece un directorio de voz vacío que `list` mostraría y que
    /// impediría clonar de nuevo con ese nombre. Si el preparado se suelta sin
    /// publicar, el temporal se borra.
    fn stage_reference(&self, name: &VoiceName, src: &Path) -> Result<StagedReference> {
        let dir = self.voice_dir(name);
        let dest = dir.join("reference.qvoice");
        let staged = if dir.exists() {
            let tmp = owned_temp_path(&dest)?;
            StagedReference {
                pending: Some(Staged::File(tmp.clone())),
                base_dir: self.base_dir.clone(),
                dir,
                dest,
            }
            .filled_with(src, &tmp)?
        } else {
            let parent = self.base_dir.parent().ok_or_else(|| {
                anyhow::anyhow!("el directorio de voces no tiene directorio padre")
            })?;
            let owner = avi_process::current_owner_token()?;
            let staging = parent.join(avi_shared::staging_names::voice_staging::name(
                name.as_str(),
                &owner,
            ));
            avi_shared::best_effort(
                std::fs::remove_dir_all(&staging),
                format_args!("no se pudo borrar el staging previo {}", staging.display()),
            );
            std::fs::create_dir_all(&staging)?;
            StagedReference {
                pending: Some(Staged::Dir(staging.clone())),
                base_dir: self.base_dir.clone(),
                dir,
                dest,
            }
            .filled_with(src, &staging.join("reference.qvoice"))?
        };
        Ok(staged)
    }

    #[cfg(test)]
    fn with_base_dir(base_dir: PathBuf) -> Self {
        Self { base_dir }
    }
}

/// Temporal de un `reference.qvoice` preparado: un fichero hermano del destino
/// (voz existente) o un directorio de staging completo (voz nueva).
enum Staged {
    File(PathBuf),
    Dir(PathBuf),
}

/// Referencia preparada y aún no publicada. Publicarla la hace visible con un
/// renombrado; soltarla sin publicar borra el temporal.
struct StagedReference {
    pending: Option<Staged>,
    base_dir: PathBuf,
    dir: PathBuf,
    dest: PathBuf,
}

impl StagedReference {
    /// Copia `src` a `tmp`, dentro del temporal ya registrado: si la copia falla,
    /// soltar el preparado borra lo que se haya escrito.
    fn filled_with(self, src: &Path, tmp: &Path) -> Result<Self> {
        std::fs::copy(src, tmp)?;
        Ok(self)
    }

    /// Publica la referencia preparada y devuelve la ruta del `reference.qvoice`.
    /// Si el renombrado falla, el temporal sigue pendiente y se borra al soltarlo.
    fn publish(mut self) -> Result<PathBuf> {
        let published = match &self.pending {
            Some(Staged::File(tmp)) => std::fs::rename(tmp, &self.dest),
            Some(Staged::Dir(staging)) => std::fs::create_dir_all(&self.base_dir)
                .and_then(|()| std::fs::rename(staging, &self.dir)),
            None => unreachable!("la referencia preparada solo se publica una vez"),
        };
        published?;
        self.pending = None;
        Ok(self.dest.clone())
    }
}

impl Drop for StagedReference {
    fn drop(&mut self) {
        match self.pending.take() {
            Some(Staged::File(tmp)) => avi_shared::best_effort(
                std::fs::remove_file(&tmp),
                format_args!("no se pudo borrar el temporal {}", tmp.display()),
            ),
            Some(Staged::Dir(staging)) => avi_shared::best_effort(
                std::fs::remove_dir_all(&staging),
                format_args!("no se pudo borrar el staging {}", staging.display()),
            ),
            None => {}
        }
    }
}

// ─── SpeechStore ─────────────────────────────────────────────────────

/// Metadatos de una locución persistida
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeechMetadata {
    pub label: String,
    pub voice: String,
    pub text: String,
    pub created_at: String,
    pub duration_secs: f64,
}

/// Entrada de una locución. El WAV es el registro: voz y etiqueta salen de su
/// ruta; los metadatos del sidecar son opcionales y faltan cuando no hay `.json`.
#[derive(Debug, Clone)]
pub struct SpeechEntry {
    pub voice: VoiceName,
    pub label: Label,
    pub metadata: Option<SpeechMetadata>,
    pub audio_path: PathBuf,
    pub metadata_path: PathBuf,
}

/// El sidecar de una locución existe pero no se puede leer o interpretar.
/// Nombra el fichero para que el llamador pueda indicar cómo resolverlo.
#[derive(Debug)]
pub struct SidecarError {
    pub voice: String,
    pub label: String,
    pub path: PathBuf,
    pub reason: String,
}

impl std::fmt::Display for SidecarError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // La causa (texto de la biblioteca de JSON) viaja en `reason`, para el
        // detalle del error; el mensaje nombra el fichero y dice qué pasó.
        write!(
            f,
            "Los metadatos '{}' del audio sintetizado '{}' de la voz '{}' están dañados.",
            self.path.display(),
            self.label,
            self.voice
        )
    }
}

impl std::error::Error for SidecarError {}

/// Almacén de habla sintética persistida.
/// Layout en disco: `<data_dir>/speech/<voz>/<etiqueta>.wav` + `<etiqueta>.json`
#[derive(Clone)]
pub struct SpeechStore {
    base_dir: PathBuf,
}

impl SpeechStore {
    /// Ancla el almacén en `<data_dir>/speech`; falla si la raíz de datos no se
    /// puede resolver.
    pub fn new() -> Result<Self> {
        Ok(Self::at(data_dir()?.join("speech")))
    }

    /// Ancla el almacén de habla en el directorio indicado (el del propio
    /// almacén, no la raíz de datos).
    pub fn at(base_dir: PathBuf) -> Self {
        Self { base_dir }
    }

    /// Directorio donde el almacén guarda las locuciones.
    pub fn root(&self) -> &Path {
        &self.base_dir
    }

    pub fn ensure_initialized(&self) -> Result<()> {
        std::fs::create_dir_all(&self.base_dir)?;
        Ok(())
    }

    /// Listar todas las locuciones persistidas
    pub fn list(&self) -> Result<Vec<SpeechEntry>> {
        self.list_with_filter(None)
    }

    /// Listar las locuciones persistidas de una sola voz (lectura acotada por
    /// voz). Voz sin locuciones → lista vacía, sin error.
    pub fn list_by_voice(&self, voice: &VoiceName) -> Result<Vec<SpeechEntry>> {
        self.list_with_filter(Some(voice))
    }

    /// Recorrido compartido del almacén con filtro opcional por voz: enumera los
    /// WAV, que son el registro; con filtro solo se lee el directorio de la voz
    /// pedida. Una locución sin sidecar aparece sin metadatos; un sidecar
    /// ilegible o corrupto hace fallar el recorrido con un `SidecarError`. Un
    /// directorio o un WAV cuyo nombre no es un nombre válido no es una locución:
    /// ningún comando podría nombrarlo.
    fn list_with_filter(&self, filter: Option<&VoiceName>) -> Result<Vec<SpeechEntry>> {
        self.ensure_initialized()?;
        let mut entries = Vec::new();
        if !self.base_dir.is_dir() {
            return Ok(entries);
        }
        // Iterar por directorio de voz
        for voice_dir in std::fs::read_dir(&self.base_dir)? {
            let voice_dir = voice_dir?;
            if !voice_dir.file_type()?.is_dir() {
                continue;
            }
            let Ok(voice) = VoiceName::parse(&voice_dir.file_name().to_string_lossy()) else {
                continue;
            };
            // Con filtro, acotar la lectura al directorio de la voz pedida.
            if filter.is_some_and(|f| *f != voice) {
                continue;
            }
            for file in std::fs::read_dir(voice_dir.path())? {
                let file = file?;
                let path = file.path();
                if path.extension().and_then(|e| e.to_str()) != Some("wav") || !path.is_file() {
                    continue;
                }
                let Some(label) = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|s| Label::parse(s).ok())
                else {
                    continue;
                };
                entries.push(Self::entry_for(voice.clone(), label, path)?);
            }
        }
        Ok(entries)
    }

    /// Entrada de un WAV existente: lee su sidecar, si lo hay.
    fn entry_for(voice: VoiceName, label: Label, audio_path: PathBuf) -> Result<SpeechEntry> {
        let metadata_path = audio_path.with_extension("json");
        let metadata = match std::fs::read_to_string(&metadata_path) {
            Ok(content) => Some(
                serde_json::from_str::<SpeechMetadata>(&content).map_err(|e| SidecarError {
                    voice: voice.to_string(),
                    label: label.to_string(),
                    path: metadata_path.clone(),
                    reason: e.to_string(),
                })?,
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                return Err(SidecarError {
                    voice: voice.to_string(),
                    label: label.to_string(),
                    path: metadata_path,
                    reason: e.to_string(),
                }
                .into())
            }
        };
        Ok(SpeechEntry {
            voice,
            label,
            metadata,
            audio_path,
            metadata_path,
        })
    }

    /// Directorio para una voz específica.
    pub fn voice_dir(&self, voice: &VoiceName) -> PathBuf {
        self.base_dir.join(voice.as_str())
    }

    /// Etiquetas de las locuciones de una voz, ordenadas. El WAV es el registro y
    /// no se lee ningún sidecar, de modo que un sidecar corrupto no impide
    /// conocer qué locuciones tiene la voz. Voz sin locuciones → lista vacía.
    pub fn labels_of(&self, voice: &VoiceName) -> Result<Vec<String>> {
        let dir = self.voice_dir(voice);
        let mut labels = Vec::new();
        if !dir.is_dir() {
            return Ok(labels);
        }
        for file in std::fs::read_dir(&dir)? {
            let path = file?.path();
            if path.extension().and_then(|e| e.to_str()) != Some("wav") || !path.is_file() {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                labels.push(stem.to_lowercase());
            }
        }
        labels.sort();
        Ok(labels)
    }

    /// Ruta del WAV para una locución.
    pub fn audio_path(&self, voice: &VoiceName, label: &Label) -> PathBuf {
        self.voice_dir(voice).join(format!("{}.wav", label))
    }

    /// Ruta de la ficha `.json` de una locución.
    fn metadata_path(&self, voice: &VoiceName, label: &Label) -> PathBuf {
        self.voice_dir(voice).join(format!("{}.json", label))
    }

    /// Buscar una locución por (voz, etiqueta). La decide el WAV: sin él es
    /// `None`; sin sidecar la entrada no lleva metadatos; con sidecar ilegible o
    /// corrupto devuelve un `SidecarError`.
    pub fn find(&self, voice: &VoiceName, label: &Label) -> Result<Option<SpeechEntry>> {
        let wav_path = self.audio_path(voice, label);
        if !wav_path.is_file() {
            return Ok(None);
        }
        Self::entry_for(voice.clone(), label.clone(), wav_path).map(Some)
    }

    /// Eliminar una locución: borra el WAV y el sidecar si existen, sin
    /// interpretar el contenido del sidecar.
    pub fn remove(&self, voice: &VoiceName, label: &Label) -> Result<(), String> {
        let wav = self.audio_path(voice, label);
        let meta = self.metadata_path(voice, label);
        if !wav.is_file() && !meta.is_file() {
            return Err(format!(
                "El audio sintetizado '{}' de la voz '{}' no existe.",
                label, voice
            ));
        }
        if wav.is_file() {
            std::fs::remove_file(&wav).map_err(|e| e.to_string())?;
        }
        if meta.is_file() {
            std::fs::remove_file(&meta).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Guardar una locución completa: sidecar con `duration_secs` calculada del
    /// WAV vía hound + publicación del WAV con temporal + rename.
    ///
    /// Todo lo fallible (leer la duración, copiar el WAV y escribir el sidecar)
    /// se prepara en temporales antes de publicar nada. El orden de publicación
    /// es WAV y después sidecar, de modo que el peor estado intermedio ante un
    /// fallo o una interrupción es un WAV sin sidecar —que `list` ya sabe
    /// reportar como una locución sin metadatos—, nunca un sidecar con el texto
    /// o la duración de otro WAV. Si el sidecar anterior existe se borra antes de
    /// publicar el nuevo.
    ///
    /// No comprueba nada, así que no es pública: fuera del crate una locución
    /// solo se guarda con [`persist_locution`].
    pub(crate) fn save(
        &self,
        voice: &VoiceName,
        label: &Label,
        text: &str,
        wav_src: &Path,
    ) -> Result<PathBuf> {
        let reader = hound::WavReader::open(wav_src)?;
        let duration_secs = reader.duration() as f64 / f64::from(reader.spec().sample_rate);
        drop(reader);
        let dir = self.voice_dir(voice);
        std::fs::create_dir_all(&dir)?;
        let final_path = self.audio_path(voice, label);
        let meta_path = self.metadata_path(voice, label);
        // Temporales con dueño: si el proceso cae, el barrido del scratch los
        // reconoce y los retira.
        let wav_tmp = owned_temp_path(&final_path)?;
        let meta_tmp = owned_temp_path(&meta_path)?;
        std::fs::copy(wav_src, &wav_tmp)?;
        let meta = SpeechMetadata {
            label: label.to_string(),
            voice: voice.to_string(),
            text: text.to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
            duration_secs,
        };
        let content = serde_json::to_string_pretty(&meta)?;
        let write_meta = std::fs::write(&meta_tmp, content);
        if let Err(e) = write_meta {
            drop(std::fs::remove_file(&wav_tmp));
            return Err(e.into());
        }
        // El sidecar viejo se retira antes de publicar el nuevo: así nunca hay
        // dos fichas, y una interrupción entre el borrado y el renombrado deja
        // el WAV nuevo sin sidecar, que es el estado válido documentado.
        drop(std::fs::remove_file(&meta_path));
        std::fs::rename(&wav_tmp, &final_path)?;
        std::fs::rename(&meta_tmp, &meta_path)?;
        Ok(final_path)
    }

    #[cfg(test)]
    fn with_base_dir(base_dir: PathBuf) -> Self {
        Self { base_dir }
    }
}

/// Elimina una voz del usuario junto con su namespace de locuciones y devuelve las
/// etiquetas que se llevó. Las locuciones se van con su voz: así no queda ninguna
/// locución de una voz inexistente.
///
/// Las voces de fábrica y las inexistentes se rechazan antes de tocar nada. Las
/// locuciones se borran antes que el registro: si el proceso muere entre ambos
/// pasos queda una voz sin locuciones, que es un estado válido, y nunca locuciones
/// sin voz.
pub fn remove_voice(
    voices: &VoiceStore,
    speech: &SpeechStore,
    name: &VoiceName,
) -> Result<Vec<String>, String> {
    voices.ensure_removable(name)?;
    let labels = speech.labels_of(name).map_err(|e| e.to_string())?;
    let speech_dir = speech.voice_dir(name);
    if speech_dir.is_dir() {
        std::fs::remove_dir_all(&speech_dir).map_err(|e| e.to_string())?;
    }
    voices.remove(name)?;
    Ok(labels)
}

/// Resultado de [`replace_voice`]: la referencia publicada y las etiquetas de las
/// locuciones que se borraron con el contenido anterior de la voz.
#[derive(Debug)]
pub struct ReplacedVoice {
    pub reference: PathBuf,
    pub removed_speech: Vec<String>,
}

/// Publica `src` como `reference.qvoice` de la voz `name`, nueva o existente, y
/// borra las locuciones de su contenido anterior. Es la única forma de cambiar el
/// contenido de una voz clonada, de modo que todo lo derivado de ella corresponde
/// siempre a su contenido actual. Una voz de fábrica no se reemplaza: su
/// contenido es el asset embebido, que [`VoiceStore::ensure_initialized`]
/// restituye.
///
/// El orden es preparar → leer etiquetas → borrar `speech/<voz>/` → publicar, el
/// mismo que el de [`remove_voice`]: si algo falla o el proceso muere antes de
/// publicar, queda la voz anterior sin locuciones, que es un estado válido, y
/// nunca la voz nueva con locuciones de la anterior.
pub fn replace_voice(
    voices: &VoiceStore,
    speech: &SpeechStore,
    name: &VoiceName,
    src: &Path,
) -> Result<ReplacedVoice> {
    if is_factory_name(name.as_str()) {
        anyhow::bail!("La voz {name} es de fábrica y no se puede clonar.");
    }
    let staged = voices.stage_reference(name, src)?;
    let removed_speech = speech.labels_of(name)?;
    let speech_dir = speech.voice_dir(name);
    if speech_dir.is_dir() {
        std::fs::remove_dir_all(&speech_dir)?;
    }
    let reference = staged.publish()?;
    Ok(ReplacedVoice {
        reference,
        removed_speech,
    })
}

/// Conflicto que impide guardar una locución.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocutionConflict {
    /// La voz cambió (re-clonada o eliminada) entre su resolución y el guardado:
    /// la locución se sintetizó con un contenido que ya no es el de la voz.
    VoiceChanged { voice: VoiceName },
    /// Ya existe una locución con esa etiqueta y no se pidió sobrescribirla.
    LabelExists { voice: VoiceName, label: Label },
}

impl std::fmt::Display for LocutionConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::VoiceChanged { voice } => write!(
                f,
                "La voz '{}' cambió durante la síntesis y el audio sintetizado no se guardó.",
                voice
            ),
            Self::LabelExists { label, .. } => write!(
                f,
                "Ya existe un audio sintetizado con la etiqueta '{}'.",
                label
            ),
        }
    }
}

impl std::error::Error for LocutionConflict {}

/// Qué hacer cuando ya existe una locución con la etiqueta pedida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionPolicy {
    /// Negarse con [`LocutionConflict::LabelExists`].
    Fail,
    /// Sobrescribir la locución existente.
    Overwrite,
    /// Conservar la existente y no escribir nada: la síntesis es idempotente.
    Skip,
}

/// Desenlace de guardar una locución.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Persisted {
    /// Se escribió la locución en esta ruta.
    Saved(PathBuf),
    /// Ya existía en esta ruta y la política pedía conservarla.
    Skipped(PathBuf),
}

/// Única decisión de colisión: mira solo el WAV, que es el registro, y nunca la
/// ficha, así que una ficha corrupta no cambia la decisión. `Ok(None)` es escribir
/// y `Ok(Some(ruta))` es omitir la locución que ya está en esa ruta.
fn decide_collision(
    speech: &SpeechStore,
    voice: &VoiceName,
    label: &Label,
    policy: CollisionPolicy,
) -> Result<Option<PathBuf>, LocutionConflict> {
    let wav = speech.audio_path(voice, label);
    if !wav.is_file() {
        return Ok(None);
    }
    match policy {
        CollisionPolicy::Overwrite => Ok(None),
        CollisionPolicy::Skip => Ok(Some(wav)),
        CollisionPolicy::Fail => Err(LocutionConflict::LabelExists {
            voice: voice.clone(),
            label: label.clone(),
        }),
    }
}

/// Aplica la política de colisión antes de sintetizar, para no pagar una síntesis
/// que no se va a guardar: `Some(ruta)` si hay que omitir la locución existente.
/// [`persist_locution`] vuelve a decidir al guardar, por si la etiqueta apareció
/// durante la síntesis.
pub fn check_locution(
    speech: &SpeechStore,
    voice: &VoiceName,
    label: &Label,
    policy: CollisionPolicy,
) -> Result<Option<PathBuf>, LocutionConflict> {
    decide_collision(speech, voice, label, policy)
}

/// Guarda una locución sintetizada con la voz `voice`, cuya referencia era
/// `expected` al resolverla para sintetizar (`None` para un preset). Es la única
/// forma de escribir una locución.
///
/// Justo antes de escribir comprueba primero que la voz conserve esa identidad
/// ([`LocutionConflict::VoiceChanged`]) y después aplica la política de colisión,
/// que puede negarse ([`LocutionConflict::LabelExists`]) u omitir el guardado
/// ([`Persisted::Skipped`]); los conflictos viajan tipados dentro del error. El WAV
/// y la ficha se preparan en temporales y se publican con rename, el WAV primero:
/// una interrupción deja el WAV sin sidecar, nunca una ficha de otro WAV.
// Firma ancha deliberada: cada argumento mapea 1:1 a un dato de la locución.
#[allow(clippy::too_many_arguments)]
pub fn persist_locution(
    voices: &VoiceStore,
    speech: &SpeechStore,
    expected: Option<&VoiceReference>,
    voice: &VoiceName,
    label: &Label,
    text: &str,
    wav: &Path,
    policy: CollisionPolicy,
) -> Result<Persisted> {
    if voices.resolve(voice)?.as_ref() != expected {
        return Err(LocutionConflict::VoiceChanged {
            voice: voice.clone(),
        }
        .into());
    }
    if let Some(existing) = decide_collision(speech, voice, label, policy)? {
        return Ok(Persisted::Skipped(existing));
    }
    speech.save(voice, label, text, wav).map(Persisted::Saved)
}

// ─── ModelStore ──────────────────────────────────────────────────────

/// Almacén de modelos descargados.
///
/// Fuente de verdad única: snapshots de HuggingFace en la raíz de modelos del
/// propio almacén, con layout `models--<org>--<repo>/snapshots/<hash>/`. Esa raíz
/// la toma `new()` de `models_cache_dir()` y la fija `at()` a mano, de modo que
/// toda lectura y todo borrado del almacén hablan del mismo árbol. Todos los
/// modelos están pinneados en `MODEL_REVISIONS`, así que la provisión se decide
/// solo por presencia del snapshot; no hay índice `manifest.json` intermedio.
pub struct ModelStore {
    base_dir: PathBuf,
}

/// Tiempo máximo de silencio tolerado **entre lecturas** del cuerpo de una
/// descarga; no es un plazo total, así que una descarga lenta pero viva no se
/// toca.
///
/// Acota el caso que `connect_timeout` no cubre: una conexión que se queda medio
/// abierta —tras las cabeceras, o después de entregar el cuerpo sin cerrar el
/// flujo— no entrega datos ni error, y `hf-hub` consume el cuerpo con
/// `stream.next().await` sin timeout propio. Sin este plazo la descarga espera
/// indefinidamente, sin log ni código de salida, y el silencio es
/// indistinguible de una lentitud real.
pub const DOWNLOAD_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// Plazo para establecer la conexión. Sin él, una red agujereada cuelga cada
/// intento hasta el timeout TCP del sistema (~76 s en macOS; con los 6 intentos
/// de `hf-hub` son ~7,6 min por archivo antes del `network_error`).
pub const DOWNLOAD_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Cliente HTTP de las descargas de modelos, con los dos acotamientos que evitan
/// un cuelgue mudo: el establecimiento de la conexión y el silencio entre
/// lecturas. Los reintentos de `hf-hub` siguen aplicándose encima.
pub fn download_http_client() -> Result<reqwest::Client> {
    download_http_client_with(DOWNLOAD_READ_TIMEOUT)
}

/// Igual que [`download_http_client`], con el plazo de silencio explícito: es el
/// punto por el que las pruebas comprueban el acotamiento sin esperar el minuto
/// real.
pub fn download_http_client_with(read_timeout: std::time::Duration) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
        .read_timeout(read_timeout)
        .build()?)
}

/// Builder del cliente de `hf-hub` con la configuración de la aplicación: el
/// cliente HTTP acotado que recibe y ninguna credencial. Los modelos fijados son
/// repositorios públicos, así que la aplicación nunca envía el token del entorno
/// (`HF_TOKEN`, `HF_TOKEN_PATH` ni el archivo `token`): uno caducado rompería la
/// descarga con un 401 y uno válido escondería un modelo que dejó de ser
/// público. `HF_ENDPOINT`, `HF_HUB_CACHE` y `HF_HOME` se siguen respetando. Es la
/// única forma de construir el cliente, en producción y en pruebas.
pub fn hub_client_builder(http: reqwest::Client) -> hf_hub::HFClientBuilder {
    hf_hub::HFClient::builder().client(http).without_token()
}

/// Clasificación positiva de un fallo de descarga: qué `reason` del contrato le
/// corresponde y si reintentar la provisión puede resolverlo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadFailure {
    /// El Hub rechazó el recurso fijado (401, 403 o 404): no existe o dejó de ser
    /// público, y reintentar no lo resuelve.
    Rejected,
    /// El contenido descargado no coincide con el nombre de su blob en la caché.
    Integrity,
    /// Fallo del disco local (crear, escribir, leer o borrar).
    Io,
    /// Fallo de transporte o del servidor: reintentar puede resolverlo.
    Transport,
    /// Cualquier otra causa, sin un tipo que la explique.
    Unclassified,
}

impl DownloadFailure {
    /// `reason` del contrato para esta clase.
    pub fn reason(self) -> &'static str {
        match self {
            Self::Rejected => "model_unavailable",
            Self::Integrity => "checksum_mismatch",
            Self::Io => "io_error",
            Self::Transport => "network_error",
            Self::Unclassified => "download_failed",
        }
    }
}

/// Clasifica un fallo de descarga recorriendo su cadena de causas.
///
/// El descarte por defecto (todo lo que no es rechazo es red) mandaba un disco
/// lleno o un hash distinto a `network_error`, con el consejo de comprobar la
/// conexión: el integrador reintentaba sin arreglar nada. Aquí cada clase se
/// reconoce por su tipo: `HFError::Io` es E/S local, `HFError::Xet` se clasifica
/// por la categoría de su `XetError` (disco, red o integridad), `HFError::Request`
/// y los estados 429/5xx son transporte, y las variantes de rechazo del Hub son
/// `model_unavailable`.
pub fn classify_download_failure(error: &anyhow::Error) -> DownloadFailure {
    for cause in error.chain() {
        if cause.downcast_ref::<ArtifactIntegrity>().is_some() {
            return DownloadFailure::Integrity;
        }
        let Some(hf) = cause.downcast_ref::<hf_hub::HFError>() else {
            // Descarga por URL: no pasa por `hf-hub`, así que sus fallos llegan
            // como errores de `reqwest` o de E/S local.
            if let Some(request) = cause.downcast_ref::<reqwest::Error>() {
                return match request.status().map(|status| status.as_u16()) {
                    Some(401 | 403 | 404) => DownloadFailure::Rejected,
                    _ => DownloadFailure::Transport,
                };
            }
            if cause.downcast_ref::<std::io::Error>().is_some() {
                return DownloadFailure::Io;
            }
            continue;
        };
        match hf {
            hf_hub::HFError::AuthRequired { .. }
            | hf_hub::HFError::Forbidden { .. }
            | hf_hub::HFError::RepoNotFound { .. }
            | hf_hub::HFError::RevisionNotFound { .. }
            | hf_hub::HFError::EntryNotFound { .. }
            | hf_hub::HFError::BucketNotFound { .. } => return DownloadFailure::Rejected,
            // La paginación de `hf-hub` devuelve cualquier estado como `Http`
            // genérico: 401, 403 y 404 son rechazo; 429 y 5xx, transporte.
            hf_hub::HFError::Http { context } => {
                return match context.status.as_u16() {
                    401 | 403 | 404 => DownloadFailure::Rejected,
                    _ => DownloadFailure::Transport,
                };
            }
            hf_hub::HFError::Io { .. } => return DownloadFailure::Io,
            hf_hub::HFError::Request { .. } | hf_hub::HFError::RateLimited { .. } => {
                return DownloadFailure::Transport;
            }
            hf_hub::HFError::Xet { source, .. } => {
                if let Some(class) = source
                    .downcast_ref::<xet::error::XetError>()
                    .and_then(xet_failure)
                {
                    return class;
                }
            }
            _ => {}
        }
    }
    DownloadFailure::Unclassified
}

/// Clase de un error de xet por su categoría.
///
/// `hf-hub` guarda en `HFError::Xet` el `XetError` de xet, que ya viene
/// categorizado y conserva el texto del error de fondo, no su tipo: buscar un
/// `std::io::Error` en la cadena de causas no lo encuentra, y un disco sin
/// permisos o lleno salía como `download_failed`. Las demás categorías (sesión,
/// cancelación, error interno) no tienen una clase del contrato.
fn xet_failure(error: &xet::error::XetError) -> Option<DownloadFailure> {
    use xet::error::XetError;
    match error {
        XetError::Io(_) => Some(DownloadFailure::Io),
        XetError::Network(_) | XetError::Timeout(_) => Some(DownloadFailure::Transport),
        XetError::DataIntegrity(_) => Some(DownloadFailure::Integrity),
        _ => None,
    }
}

impl ModelStore {
    /// Ancla el almacén en `models_cache_dir()`, nunca en `data_dir()/models`:
    /// los modelos son caché regenerable de propiedad exclusiva y no estado de
    /// usuario, y la tabla de rutas los coloca en raíces distintas.
    ///
    /// Fija además `HF_XET_CACHE` al subdirectorio `xet` de la raíz cuando esta
    /// es exclusiva. Es la única palanca disponible: `HFClientBuilder::cache_dir`
    /// solo fija la caché de `hub`, de modo que `xet` se sitúa por variable de
    /// entorno; y es la variable que resuelve `xet-runtime` (`HF_XET_CACHE` →
    /// `HF_HOME/xet` → `XDG_CACHE_HOME/huggingface/xet` →
    /// `~/.cache/huggingface/xet`). Con una raíz compartida la variable es del
    /// usuario y no se toca: su contenido no se relocaliza.
    ///
    /// La llamada a `set_var` es segura en la toolchain del proyecto
    /// (edition 2021); pasa a `unsafe` en edition 2024.
    ///
    /// Falla si la raíz de modelos no se puede resolver.
    pub fn new() -> Result<Self> {
        let store = Self::at(models_cache_dir()?);
        if !models_root_is_shared() {
            std::env::set_var("HF_XET_CACHE", store.base_dir.join(MODELS_XET_SUBDIR));
        }
        Ok(store)
    }

    /// Ancla el almacén en una raíz de modelos explícita. La diferencia con
    /// `new()` no es solo el ancla: `new()` además fija `HF_XET_CACHE`, porque
    /// descargar lo necesita, mientras que aquí no se toca el entorno del
    /// proceso. Un sandbox de pruebas o un reporte que debe describir una raíz
    /// ajena a la del usuario construyen el almacén con esta, de modo que leer
    /// el estado de esa raíz nunca dependa de la caché global.
    pub fn at(base_dir: PathBuf) -> Self {
        Self { base_dir }
    }

    /// Resolución del repo HF y revisión pinneada de un modelo lógico. Un modelo
    /// de origen URL no tiene repo ni revisión: devuelve `None`.
    pub fn revision_of(model_name: &str) -> Option<(&'static str, &'static str)> {
        MODEL_REVISIONS
            .iter()
            .find(|pin| pin.name == model_name)
            .and_then(|pin| match pin.source {
                ModelSource::HuggingFace { repo, revision } => Some((repo, revision)),
                ModelSource::Url { .. } => None,
            })
    }

    /// Directorio de un modelo de origen URL bajo `base`:
    /// `url/<nombre>/<sha256>/`. La SHA-256 forma parte de la ruta, de modo que
    /// cambiar el pin nunca reutiliza un fichero de otra versión.
    fn url_model_dir(base: &Path, name: &str, sha256: &str) -> PathBuf {
        base.join("url").join(name).join(sha256)
    }

    /// Ruta del snapshot HF de un modelo.
    ///
    /// La revisión pinneada puede ser un ref (`main`) o un commit hash. hf-hub
    /// materializa el snapshot bajo `snapshots/<commit-hash>` y deja la
    /// resolución del ref en `refs/<revision>` (archivo con el hash). Un modelo
    /// de origen URL resuelve a `url/<nombre>/<sha256>/`.
    pub fn model_snapshot_path(&self, model_name: &str) -> Option<PathBuf> {
        self.model_snapshot_status(model_name).unwrap_or(None)
    }

    /// Resuelve el snapshot HF y propaga errores al leer el ref.
    pub fn model_snapshot_status(&self, model_name: &str) -> Result<Option<PathBuf>> {
        let Some(pin) = MODEL_REVISIONS.iter().find(|pin| pin.name == model_name) else {
            return Ok(None);
        };
        let (repo, rev) = match pin.source {
            ModelSource::HuggingFace { repo, revision } => (repo, revision),
            ModelSource::Url { sha256, .. } => {
                return Ok(Some(Self::url_model_dir(&self.base_dir, pin.name, sha256)));
            }
        };
        let repo_dir = self
            .base_dir
            .join(format!("models--{}", repo.replace('/', "--")));
        let direct = repo_dir.join("snapshots").join(rev);
        match std::fs::metadata(&direct) {
            Ok(metadata) if metadata.is_dir() => return Ok(Some(direct)),
            Ok(_) => return Ok(None),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let ref_file = repo_dir.join("refs").join(rev);
        let hash = match std::fs::read_to_string(&ref_file) {
            Ok(hash) => hash,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Some(direct)),
            Err(error) => return Err(error.into()),
        };
        let hash = hash.trim();
        if hash.is_empty() {
            return Ok(Some(direct));
        }
        let resolved = repo_dir.join("snapshots").join(hash);
        match std::fs::metadata(&resolved) {
            Ok(metadata) if metadata.is_dir() => Ok(Some(resolved)),
            Ok(_) => Ok(Some(direct)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Some(direct)),
            Err(error) => Err(error.into()),
        }
    }

    /// Verificar si un modelo está provisionado: snapshot HF presente con
    /// integridad mínima (ficheros críticos con `size>0`). Sin pin en
    /// `MODEL_REVISIONS` no hay snapshot resoluble → no provisionado.
    pub fn is_provisioned(&self, model_name: &str) -> bool {
        self.provisioning_status(model_name).unwrap_or(false)
    }

    /// Comprueba la integridad mínima del snapshot y propaga errores de lectura.
    pub fn provisioning_status(&self, model_name: &str) -> Result<bool> {
        let Some(snapshot) = self.model_snapshot_status(model_name)? else {
            return Ok(false);
        };
        let metadata = match std::fs::metadata(&snapshot) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        if !metadata.is_dir() {
            return Ok(false);
        }
        let Some(pin) = MODEL_REVISIONS.iter().find(|pin| pin.name == model_name) else {
            return Ok(false);
        };
        for file in pin.files {
            let metadata = match std::fs::metadata(snapshot.join(file)) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(error) => return Err(error.into()),
            };
            if !metadata.is_file() || metadata.len() == 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Directorio de un modelo: snapshot HF pinneado; si no resuelve, cae al
    /// directorio nominal bajo la raíz de modelos.
    pub fn model_dir(&self, model_name: &str) -> PathBuf {
        self.model_snapshot_path(model_name)
            .unwrap_or_else(|| self.base_dir.join(model_name))
    }

    /// Verifica que cada fichero del modelo coincida con un blob de su repo.
    ///
    /// La caché de HuggingFace nombra cada blob con el hash que el Hub asignó
    /// al contenido: el sha256 en los ficheros LFS y el sha1 de git
    /// (`blob <longitud>\0` + contenido) en los demás. Se calculan ambos hashes
    /// del fichero del snapshot y se exige que exista `blobs/<hash>`. Funciona
    /// igual si el fichero del snapshot es un enlace simbólico, un enlace duro
    /// o una copia, porque solo lee su contenido; un fichero truncado o
    /// alterado no coincide con ningún nombre de blob.
    ///
    /// La presencia no se comprueba aquí: un fichero ausente es un error de
    /// lectura, no un contenido distinto. El llamador decide antes si el modelo
    /// está provisionado.
    ///
    /// En un modelo de origen URL el fichero se compara con la SHA-256 del pin.
    pub fn verify_integrity(&self, model_name: &str) -> Result<()> {
        let pin = MODEL_REVISIONS
            .iter()
            .find(|pin| pin.name == model_name)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Modelo desconocido (sin pin en MODEL_REVISIONS): {}",
                    model_name
                )
            })?;
        let snapshot = self.model_snapshot_path(model_name).ok_or_else(|| {
            anyhow::anyhow!("El modelo {} no tiene snapshot resoluble", model_name)
        })?;
        match pin.source {
            ModelSource::HuggingFace { repo, .. } => {
                let repo_dir = self
                    .base_dir
                    .join(format!("models--{}", repo.replace('/', "--")));
                verify_files_against_blobs(&repo_dir, &snapshot, pin.files)
            }
            ModelSource::Url { sha256, .. } => {
                for file in pin.files {
                    verify_file_sha256(&snapshot.join(file), sha256)?;
                }
                Ok(())
            }
        }
    }

    /// Descarga nativa de un modelo pinneado vía HuggingFace Hub.
    ///
    /// Usa `hf-hub` (`snapshot_download` con revisión de `MODEL_REVISIONS`): cache
    /// estándar en `models_cache_dir()`, ETag/commit-hash y reintentos del propio
    /// crate. No reanuda: ante una descarga interrumpida vuelve a bajar el archivo
    /// completo sobre `.incomplete`. Los punteros de `snapshots/` son symlinks en
    /// Unix y enlaces duros en Windows. El progreso (bytes completados y total
    /// del modelo) se entrega a `observer` sin dibujar nada: dibujarlo es cosa de
    /// quien conoce la selección. Compila igual en los 4 targets (rustls, sin
    /// OpenSSL nativo).
    ///
    /// Sin `force`, un snapshot ya presente se resuelve desde la caché sin red.
    /// Con `force`, cada fichero se vuelve a descargar sobre el existente: se
    /// escribe en `.incomplete` y solo al terminar se renombra encima, así que un
    /// corte de red o de disco a mitad deja la copia previa intacta. Un fallo de
    /// integridad, en cambio, se detecta después del renombrado: cada fichero se
    /// compara con el nombre de su blob (`verify_integrity`) y, si alguno no
    /// coincide, se descarta el repo y la copia previa ya no existe. El
    /// renombrado ocurre dentro de `hf-hub`, que no se parchea.
    pub async fn ensure_downloaded(
        model_name: &str,
        force: bool,
        observer: Arc<dyn TransferObserver>,
    ) -> Result<PathBuf> {
        let pin = MODEL_REVISIONS
            .iter()
            .find(|pin| pin.name == model_name)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Modelo desconocido (sin pin en MODEL_REVISIONS): {}",
                    model_name
                )
            })?;
        let (repo_id, revision) = match pin.source {
            ModelSource::HuggingFace { repo, revision } => (repo, revision),
            ModelSource::Url { url, sha256 } => {
                return Self::download_url_model(pin, url, sha256, force, observer).await;
            }
        };
        let progress = hf_hub::progress::Progress::new(TrackerHandler {
            tracker: std::sync::Mutex::new(TransferTracker::default()),
            observer,
        });
        // Cache explícita: la resolución de la app (models_cache_dir) manda sobre el
        // fallback roto de hf-hub (HOME→/tmp); lectura y escritura convergen. El
        // cliente —establecimiento de conexión y silencio de lectura, ambos
        // acotados— lo construye `download_http_client`, y `hub_client_builder`
        // lo deja sin token: los modelos fijados se descargan de forma anónima.
        let http = download_http_client()?;
        let client = hub_client_builder(http)
            .cache_dir(models_cache_dir()?)
            .build()?;
        let (owner, name) = hf_hub::split_id(repo_id);
        let repo = client.model(owner, name);
        // allow_patterns acota la descarga a los ficheros que el motor usa
        // (crítico en repos multi-formato).
        let patterns: Vec<String> = pin.files.iter().map(|s| s.to_string()).collect();
        let snapshot = repo
            .snapshot_download()
            .maybe_revision(Some(revision.to_string()))
            .maybe_allow_patterns(Some(patterns))
            .force_download(force)
            .max_workers(4)
            .progress(progress)
            .send()
            .await?;
        // Validación: el snapshot debe contener los ficheros críticos con tamaño > 0.
        // Si la descarga dejó un snapshot vacío (hub/xet incoherente), se borra y se
        // falla para que el siguiente intento descargue de nuevo. Los errores de E/S
        // al inspeccionar o limpiar se propagan con su ruta.
        let is_non_empty_file = |p: &Path| -> Result<bool> {
            if !p.is_file() {
                return Ok(false);
            }
            let meta = std::fs::metadata(p).with_context(|| {
                format!("No se pudieron leer los metadatos de '{}'", p.display())
            })?;
            Ok(meta.len() > 0)
        };
        let mut valid = true;
        for file in pin.files {
            if !is_non_empty_file(&snapshot.join(file))? {
                valid = false;
                break;
            }
        }
        if !valid {
            std::fs::remove_dir_all(&snapshot).with_context(|| {
                format!(
                    "No se pudo borrar el snapshot incompleto '{}'",
                    snapshot.display()
                )
            })?;
            // Limpiar blobs incompletos del repo si existen
            let repo_dir =
                models_cache_dir()?.join(format!("models--{}", repo_id.replace('/', "--")));
            let blobs = repo_dir.join("blobs");
            if blobs.is_dir() {
                for entry in std::fs::read_dir(&blobs)
                    .with_context(|| format!("No se pudo listar '{}'", blobs.display()))?
                {
                    let path = entry
                        .with_context(|| format!("No se pudo listar '{}'", blobs.display()))?
                        .path();
                    if path.extension().and_then(|e| e.to_str()) == Some("incomplete") {
                        std::fs::remove_file(&path).with_context(|| {
                            format!("No se pudo borrar el blob incompleto '{}'", path.display())
                        })?;
                    }
                }
            }
            return Err(ArtifactIntegrity::IncompleteSnapshot {
                repo_id: repo_id.to_string(),
                revision: revision.to_string(),
            }
            .into());
        }
        // Integridad de los ficheros del modelo: si el contenido no es el
        // revisado, se descarta el repo completo (snapshot y blobs) para que el
        // siguiente intento descargue de nuevo en vez de reutilizar la
        // corrupción. Con `force`, lo descartado ya había sustituido a la copia
        // previa.
        let repo_dir = models_cache_dir()?.join(format!("models--{}", repo_id.replace('/', "--")));
        if let Err(cause) = verify_files_against_blobs(&repo_dir, &snapshot, pin.files) {
            if repo_dir.is_dir() {
                std::fs::remove_dir_all(&repo_dir).with_context(|| {
                    format!(
                        "No se pudo borrar el snapshot corrupto '{}'",
                        repo_dir.display()
                    )
                })?;
            }
            return Err(cause);
        }
        tracing::info!(
            "Snapshot {}@{} listo en {}",
            repo_id,
            revision,
            snapshot.display()
        );
        Ok(snapshot)
    }

    /// Provisiona un modelo de origen URL en `url/<nombre>/<sha256>/`. Sin
    /// `force`, un fichero ya presente cuya SHA-256 coincide se reutiliza sin
    /// red; en cualquier otro caso se descarga de nuevo. Devuelve el directorio
    /// del modelo.
    async fn download_url_model(
        pin: &avi_shared::paths::ModelPin,
        url: &str,
        sha256: &str,
        force: bool,
        observer: Arc<dyn TransferObserver>,
    ) -> Result<PathBuf> {
        let [file] = pin.files else {
            anyhow::bail!(
                "El modelo {} de origen URL debe declarar exactamente un fichero",
                pin.name
            );
        };
        let dir = Self::url_model_dir(&models_cache_dir()?, pin.name, sha256);
        let dest = dir.join(file);
        if !force && dest.is_file() && verify_file_sha256(&dest, sha256).is_ok() {
            return Ok(dir);
        }
        download_url_file(
            &download_http_client()?,
            url,
            sha256,
            &dest,
            pin.approx_bytes,
            observer.as_ref(),
        )
        .await?;
        tracing::info!("Modelo {} listo en {}", pin.name, dir.display());
        Ok(dir)
    }
}

/// Exige que la SHA-256 del fichero sea `expected`. Si no coincide es un
/// [`ArtifactIntegrity::ContentMismatch`].
fn verify_file_sha256(path: &Path, expected: &str) -> Result<()> {
    if sha256_file(path)? != expected {
        return Err(ArtifactIntegrity::ContentMismatch {
            artifact: path.to_path_buf(),
        }
        .into());
    }
    Ok(())
}

/// Descarga `url` en `dest` con el cliente acotado `http`: escribe en un
/// temporal hermano con el token del propietario, verifica la SHA-256 y solo
/// entonces lo renombra a `dest`. Si la verificación o la descarga fallan, el
/// temporal se borra y `dest` queda como estaba. El progreso se entrega a
/// `observer`; `total_hint` es el total que se informa si el servidor no declara
/// la longitud.
async fn download_url_file(
    http: &reqwest::Client,
    url: &str,
    sha256: &str,
    dest: &Path,
    total_hint: u64,
    observer: &dyn TransferObserver,
) -> Result<()> {
    let parent = dest
        .parent()
        .ok_or_else(|| anyhow::anyhow!("{} no tiene directorio padre", dest.display()))?;
    std::fs::create_dir_all(parent)
        .with_context(|| format!("No se pudo crear '{}'", parent.display()))?;
    let tmp = owned_temp_path(dest)?;
    let written =
        write_verified_download(http, url, sha256, dest, &tmp, total_hint, observer).await;
    if let Err(error) = written {
        avi_shared::best_effort(
            std::fs::remove_file(&tmp),
            format_args!("no se pudo borrar el temporal {}", tmp.display()),
        );
        return Err(error);
    }
    std::fs::rename(&tmp, dest).with_context(|| {
        format!(
            "No se pudo renombrar '{}' a '{}'",
            tmp.display(),
            dest.display()
        )
    })
}

/// Escribe en `tmp` el cuerpo de `url` y comprueba su SHA-256 contra `sha256`.
/// El fallo de integridad se atribuye a `dest`, el fichero que se publicaría.
async fn write_verified_download(
    http: &reqwest::Client,
    url: &str,
    sha256: &str,
    dest: &Path,
    tmp: &Path,
    total_hint: u64,
    observer: &dyn TransferObserver,
) -> Result<()> {
    use std::io::Write;
    let mut response = http
        .get(url)
        .send()
        .await
        .with_context(|| format!("No se pudo descargar '{url}'"))?
        .error_for_status()
        .with_context(|| format!("El servidor rechazó la descarga de '{url}'"))?;
    let total = response.content_length().unwrap_or(total_hint);
    let mut out = std::fs::File::create(tmp)
        .with_context(|| format!("No se pudo crear '{}'", tmp.display()))?;
    let mut hasher = Sha256::new();
    let mut completed = 0u64;
    observer.update(0, total);
    while let Some(chunk) = response
        .chunk()
        .await
        .with_context(|| format!("Se interrumpió la descarga de '{url}'"))?
    {
        out.write_all(&chunk)
            .with_context(|| format!("No se pudo escribir '{}'", tmp.display()))?;
        hasher.update(&chunk);
        completed += chunk.len() as u64;
        observer.update(completed, total.max(completed));
        observer.heartbeat(completed, total.max(completed));
    }
    out.flush()
        .with_context(|| format!("No se pudo escribir '{}'", tmp.display()))?;
    drop(out);
    if format!("{:x}", hasher.finalize()) != sha256 {
        return Err(ArtifactIntegrity::ContentMismatch {
            artifact: dest.to_path_buf(),
        }
        .into());
    }
    Ok(())
}

/// SHA256 de un archivo, leído por bloques para no cargarlo entero.
pub fn sha256_file(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("No se pudo abrir '{}'", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("No se pudo leer '{}'", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Fallo de integridad del artefacto descargado: el contenido no es el revisado.
/// Es un tipo aparte para que el clasificador lo reconozca sin depender del texto
/// del mensaje, igual que [`LocutionConflict`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactIntegrity {
    /// El contenido del fichero no coincide con ningún blob del repo ni con la
    /// SHA-256 del pin.
    ContentMismatch {
        /// Ruta del fichero.
        artifact: PathBuf,
    },
    /// El snapshot descargado no contiene los ficheros críticos con contenido.
    IncompleteSnapshot {
        /// Repositorio fijado.
        repo_id: String,
        /// Revisión fijada.
        revision: String,
    },
}

impl std::fmt::Display for ArtifactIntegrity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ContentMismatch { artifact } => write!(
                f,
                "el contenido de '{}' no coincide con el contenido fijado (blob del Hub o SHA-256 del pin)",
                artifact.display()
            ),
            Self::IncompleteSnapshot { repo_id, revision } => write!(
                f,
                "Snapshot {repo_id}@{revision} incompleto tras descarga (ficheros críticos faltantes); limpiado para reintento"
            ),
        }
    }
}

impl std::error::Error for ArtifactIntegrity {}

/// Hashes con los que la caché de HuggingFace puede nombrar el blob de un
/// fichero: el sha256 del contenido (LFS) y el sha1 de git (`blob <longitud>\0`
/// seguido del contenido). Se calculan en una sola lectura.
fn blob_names_of(path: &Path) -> Result<(String, String)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("No se pudo abrir '{}'", path.display()))?;
    let len = file
        .metadata()
        .with_context(|| format!("No se pudieron leer los metadatos de '{}'", path.display()))?
        .len();
    let mut sha256 = Sha256::new();
    let mut sha1 = Sha1::new();
    sha1.update(format!("blob {len}\0").as_bytes());
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("No se pudo leer '{}'", path.display()))?;
        if read == 0 {
            break;
        }
        sha256.update(&buffer[..read]);
        sha1.update(&buffer[..read]);
    }
    Ok((
        format!("{:x}", sha256.finalize()),
        format!("{:x}", sha1.finalize()),
    ))
}

/// Exige que cada fichero del snapshot coincida con el nombre de un blob de
/// `repo_dir/blobs`. Un fichero que no coincide con ninguno es un
/// [`ArtifactIntegrity::ContentMismatch`].
fn verify_files_against_blobs(repo_dir: &Path, snapshot: &Path, files: &[&str]) -> Result<()> {
    let blobs = repo_dir.join("blobs");
    for file in files {
        let artifact = snapshot.join(file);
        let (sha256, sha1) = blob_names_of(&artifact)?;
        if !blobs.join(&sha256).is_file() && !blobs.join(&sha1).is_file() {
            return Err(ArtifactIntegrity::ContentMismatch { artifact }.into());
        }
    }
    Ok(())
}

/// Destinatario del progreso de una descarga: recibe los bytes completados y el
/// total del modelo cada vez que cambian. Lo implementa quien dibuja o vigila la
/// descarga, que es quien conoce el contexto; este crate solo calcula.
pub trait TransferObserver: Send + Sync {
    fn update(&self, completed: u64, total: u64);

    /// Recibe las mismas muestras que `update` sin afectar la salida visible.
    /// Implementaciones que vigilan el proceso pueden usarlo como latido de bytes.
    fn heartbeat(&self, _completed: u64, _total: u64) {}
}

/// Cálculo del progreso de un modelo a partir de los eventos de `hf-hub`.
///
/// `hf-hub` emite por el mismo canal el `Start` del snapshot (suma de tamaños de
/// todos los archivos, tras sus HEAD) y después un `Start` por cada archivo que
/// no va por xet; los `Progress` traen bytes absolutos por archivo, y
/// `AggregateProgress` trae, por grupo xet, lo escrito a disco, el tamaño y lo
/// recibido por red. En xet lo escrito avanza en orden y va por detrás de lo
/// recibido (el prefetch retiene hasta ~1 GB), así que se congela mientras el
/// escritor espera un bloque y salta después. Por eso el total se toma del
/// primer `Start` (o, si llega a 0, de la suma por archivo) y lo completado
/// visible es la suma del último `bytes_completed` por archivo transferido más,
/// por cada grupo, lo recibido (acotado al tamaño) que excede a lo escrito. Se
/// acota al total, no retrocede y el mismo valor alimenta el latido del
/// watchdog. Un archivo en caché (`Complete` sin `Started`/`InProgress`) no
/// cuenta como transferido.
#[derive(Default)]
struct TransferTracker {
    snapshot_total: Option<u64>,
    per_file: std::collections::HashMap<String, (u64, u64, bool)>,
    /// Por `group_id`: escrito (`bytes_completed`), tamaño (`total_bytes`) y
    /// recibido por red (`transfer_bytes_completed`).
    groups: std::collections::HashMap<u64, (u64, u64, u64)>,
    last: Option<(u64, u64)>,
}

impl TransferTracker {
    /// Aplica un evento y devuelve `(completado, total)` solo si cambió.
    fn apply(&mut self, event: &hf_hub::progress::ProgressEvent) -> Option<(u64, u64)> {
        use hf_hub::progress::{DownloadEvent, FileStatus, ProgressEvent};
        match event {
            ProgressEvent::Download(DownloadEvent::Start { total_bytes, .. }) => {
                self.snapshot_total.get_or_insert(*total_bytes);
            }
            ProgressEvent::Download(DownloadEvent::Progress { files }) => {
                for f in files {
                    let transferred = f.status != FileStatus::Complete;
                    let entry = self.per_file.entry(f.filename.clone()).or_default();
                    entry.0 = f.bytes_completed;
                    entry.1 = entry.1.max(f.total_bytes);
                    entry.2 = entry.2 || transferred;
                }
            }
            ProgressEvent::Download(DownloadEvent::AggregateProgress {
                group_id,
                bytes_completed,
                total_bytes,
                transfer_bytes_completed,
                ..
            }) => {
                self.groups.insert(
                    *group_id,
                    (*bytes_completed, *total_bytes, *transfer_bytes_completed),
                );
            }
            _ => return None,
        }
        let written: u64 = self
            .per_file
            .values()
            .filter(|(_, _, transferred)| *transferred)
            .map(|(done, _, _)| done)
            .sum();
        let ahead: u64 = self
            .groups
            .values()
            .map(|(written, size, received)| received.min(size).saturating_sub(*written))
            .sum();
        let total = match self.snapshot_total {
            Some(total) if total > 0 => total,
            _ => self.per_file.values().map(|(_, total, _)| total).sum(),
        };
        let previous = self.last.map_or(0, |(completed, _)| completed);
        let completed = (written + ahead).min(total).max(previous);
        let current = (completed, total);
        if self.last == Some(current) {
            return None;
        }
        self.last = Some(current);
        Some(current)
    }
}

/// Handler de `hf-hub` que pasa cada evento por el `TransferTracker` y avisa
/// al observador cuando el progreso visible cambia. Cada cambio es también un
/// latido del watchdog, así que avanzar solo los bytes recibidos por red (con
/// lo escrito a disco detenido) mantiene viva la descarga.
struct TrackerHandler {
    tracker: std::sync::Mutex<TransferTracker>,
    observer: Arc<dyn TransferObserver>,
}

impl hf_hub::progress::ProgressHandler for TrackerHandler {
    fn on_progress(&self, event: &hf_hub::progress::ProgressEvent) {
        // El estado solo lo escribe este handler, así que un veneno no lo
        // invalida: un `unwrap()` mataría la descarga por un pánico de otro hilo.
        let mut tracker = self.tracker.lock().unwrap_or_else(|poisoned| {
            tracing::warn!("mutex del progreso de descarga envenenado; se recupera");
            poisoned.into_inner()
        });
        if let Some((completed, total)) = tracker.apply(event) {
            // Mantener el orden del cálculo y de la notificación: los eventos
            // pueden llegar desde tareas distintas y la barra no debe retroceder.
            self.observer.update(completed, total);
            self.observer.heartbeat(completed, total);
        }
    }
}

// ─── SessionStore ────────────────────────────────────────────────────

/// Identificador de sesión validado y normalizado a minúsculas. Solo se
/// construye con `parse` (el único validador de nombres) o con `generate`, así
/// que nunca puede sacar una ruta del almacén.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(String);

impl SessionId {
    pub fn parse(raw: &str) -> Result<Self, InvalidName> {
        validated_name(NameKind::Label, raw).map(Self)
    }

    /// Identificador nuevo: fecha y hora UTC más 6 caracteres aleatorios, de modo
    /// que el orden alfabético es el cronológico.
    pub fn generate() -> Result<Self> {
        const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
        let mut random = [0u8; 6];
        getrandom::fill(&mut random)
            .map_err(|e| anyhow::anyhow!("no se pudo obtener aleatoriedad del sistema: {e}"))?;
        let suffix: String = random
            .iter()
            .map(|b| char::from(ALPHABET[usize::from(*b) % ALPHABET.len()]))
            .collect();
        let raw = format!("{}-{suffix}", chrono::Utc::now().format("%Y%m%dt%H%M%Sz"));
        Ok(Self::parse(&raw)?)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for SessionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for SessionId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for SessionId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let raw = String::deserialize(d)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// Estado de una sesión en disco.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Recording,
    Draining,
    Finalized,
    Recoverable,
}

/// Una versión producida de la sesión: qué variante es, qué selección la generó,
/// en qué estado está y dónde quedó su archivo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionVersion {
    /// Identificador estable de la versión (`gen-<n>`), asignado una sola vez
    /// al encolar y conservado en los reintentos.
    #[serde(default)]
    pub gid: String,
    pub variant: String,
    pub selection: String,
    pub status: String,
    /// Motivo del último fallo, o vacío mientras no lo haya fallado.
    #[serde(default)]
    pub reason: String,
    pub path: PathBuf,
    /// Límites finales ya decididos, en muestras de entrada de la sesión.
    #[serde(default)]
    pub start_sample: u64,
    #[serde(default)]
    pub end_sample: u64,
}

/// Contenido de `session.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionMeta {
    pub id: SessionId,
    pub input_language: String,
    pub voice: String,
    /// Huella del `reference.qvoice` al crear la sesión; vacía en las
    /// sesiones anteriores a este campo.
    #[serde(default)]
    pub voice_sha256: String,
    pub status: SessionStatus,
    pub sample_rate: u32,
    pub video_mime: String,
    pub created_at: String,
    /// Conservación pedida por la persona tras terminar la grabación.
    #[serde(default)]
    pub keep: bool,
    pub versions: Vec<SessionVersion>,
}

const SESSION_FILE: &str = "session.json";
const ORIGINAL_FILE: &str = "original.pcm";
const LIVE_OUTPUT_FILE: &str = "live-output.pcm";
const EVENTS_FILE: &str = "events.jsonl";

/// Extensión del archivo de video según su tipo MIME (sin parámetros). Un tipo
/// desconocido es un error: no se adivina un contenedor.
fn video_extension(mime: &str) -> Result<&'static str> {
    let essence = mime.split(';').next().unwrap_or("").trim().to_lowercase();
    match essence.as_str() {
        "video/webm" => Ok("webm"),
        "video/mp4" => Ok("mp4"),
        "video/x-matroska" => Ok("mkv"),
        "video/ogg" => Ok("ogv"),
        _ => anyhow::bail!("el tipo de video '{mime}' no está soportado"),
    }
}

fn video_file_name(meta: &SessionMeta) -> Result<String> {
    Ok(format!("video.{}", video_extension(&meta.video_mime)?))
}

/// Publica `session.json` con temporal propio y renombrado: un lector ve el
/// contenido anterior o el nuevo, nunca uno a medias.
fn publish_session_meta(dir: &Path, meta: &SessionMeta) -> Result<()> {
    let dest = dir.join(SESSION_FILE);
    let tmp = owned_temp_path(&dest)?;
    let published = serde_json::to_vec_pretty(meta)
        .map_err(anyhow::Error::from)
        .and_then(|bytes| {
            let mut file = std::fs::File::create(&tmp)?;
            std::io::Write::write_all(&mut file, &bytes)?;
            file.sync_all()?;
            Ok(())
        })
        .and_then(|()| std::fs::rename(&tmp, &dest).map_err(Into::into));
    if published.is_err() {
        avi_shared::best_effort(
            std::fs::remove_file(&tmp),
            format_args!("no se pudo borrar el temporal {}", tmp.display()),
        );
    }
    published.with_context(|| format!("no se pudo publicar {}", dest.display()))
}

/// Añade `bytes` al final de `file` y los vuelca a disco.
fn append_synced(file: &mut std::fs::File, bytes: &[u8]) -> std::io::Result<()> {
    std::io::Write::write_all(file, bytes)?;
    file.sync_data()
}

fn samples_to_le_bytes(samples: &[i16]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}

/// Almacén de sesiones: una carpeta por sesión con archivos de solo añadir.
/// Layout en disco: `<data_dir>/sessions/<id>/` con `session.json`,
/// `original.pcm`, `video.<ext>`, `live-output.pcm` y `events.jsonl`.
#[derive(Clone)]
pub struct SessionStore {
    base_dir: PathBuf,
    /// Serializa la publicación completa de metadatos dentro del proceso.
    lock: Arc<Mutex<()>>,
}

impl SessionStore {
    /// Ancla el almacén en `<data_dir>/sessions`; falla si la raíz de datos no se
    /// puede resolver.
    pub fn new() -> Result<Self> {
        Ok(Self::at(avi_shared::paths::sessions_dir_in(&data_dir()?)))
    }

    /// Ancla el almacén de sesiones en el directorio indicado (el del propio
    /// almacén, no la raíz de datos).
    pub fn at(base_dir: PathBuf) -> Self {
        Self {
            base_dir,
            lock: Arc::new(Mutex::new(())),
        }
    }

    fn meta_lock(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Directorio donde el almacén guarda las sesiones.
    pub fn root(&self) -> &Path {
        &self.base_dir
    }

    pub fn ensure_initialized(&self) -> Result<()> {
        std::fs::create_dir_all(&self.base_dir)?;
        Ok(())
    }

    /// Carpeta de una sesión.
    pub fn session_dir(&self, id: &SessionId) -> PathBuf {
        self.base_dir.join(id.as_str())
    }

    /// Crea la carpeta de la sesión con sus archivos vacíos y publica
    /// `session.json`. Falla si la sesión ya existe o si el tipo de video no está
    /// soportado.
    pub fn create(&self, meta: SessionMeta) -> Result<SessionWriter> {
        let video_name = video_file_name(&meta)?;
        self.ensure_initialized()?;
        let dir = self.session_dir(&meta.id);
        std::fs::create_dir(&dir)
            .with_context(|| format!("no se pudo crear la sesión {}", dir.display()))?;
        let open = |name: &str| {
            std::fs::OpenOptions::new()
                .create_new(true)
                .append(true)
                .open(dir.join(name))
                .with_context(|| format!("no se pudo crear {name} de la sesión"))
        };
        let original = open(ORIGINAL_FILE)?;
        let video = open(&video_name)?;
        let live_output = open(LIVE_OUTPUT_FILE)?;
        let events = open(EVENTS_FILE)?;
        publish_session_meta(&dir, &meta)?;
        Ok(SessionWriter {
            dir,
            meta,
            original,
            video,
            live_output,
            events,
            video_bytes: 0,
            live_output_bytes: 0,
        })
    }

    /// Lee `session.json` de una sesión.
    pub fn load(&self, id: &SessionId) -> Result<SessionMeta> {
        let path = self.session_dir(id).join(SESSION_FILE);
        let bytes =
            std::fs::read(&path).with_context(|| format!("no se pudo leer {}", path.display()))?;
        let meta: SessionMeta = serde_json::from_slice(&bytes)
            .with_context(|| format!("{} no es una ficha de sesión válida", path.display()))?;
        anyhow::ensure!(
            meta.id == *id,
            "{} declara la sesión '{}' y no '{}'",
            path.display(),
            meta.id,
            id
        );
        Ok(meta)
    }

    /// Fichas de todas las sesiones, ordenadas por identificador (cronológico).
    /// Un directorio cuyo nombre no es un identificador válido no es una sesión.
    pub fn list(&self) -> Result<Vec<SessionMeta>> {
        self.ensure_initialized()?;
        let mut metas = Vec::new();
        for entry in std::fs::read_dir(&self.base_dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            if let Ok(id) = SessionId::parse(&entry.file_name().to_string_lossy()) {
                metas.push(self.load(&id)?);
            }
        }
        metas.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(metas)
    }

    /// Fichas legibles de todas las sesiones: omite con aviso en el registro
    /// de errores las carpetas cuya ficha no se puede leer, en lugar de
    /// fallar el listado entero por una carpeta huérfana.
    pub fn list_tolerant(&self) -> Vec<SessionMeta> {
        if let Err(error) = self.ensure_initialized() {
            eprintln!("No se pudo preparar el almacén de sesiones: {error}");
            return Vec::new();
        }
        let Ok(entries) = std::fs::read_dir(&self.base_dir) else {
            eprintln!(
                "No se pudo leer el almacén de sesiones {}",
                self.base_dir.display()
            );
            return Vec::new();
        };
        let mut metas = Vec::new();
        for entry in entries {
            let Ok(entry) = entry else { continue };
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(id) = SessionId::parse(&name) else {
                continue;
            };
            match self.load(&id) {
                Ok(meta) => metas.push(meta),
                Err(error) => {
                    eprintln!("Se omitió la sesión '{name}' sin ficha legible: {error}");
                }
            }
        }
        metas.sort_by(|a, b| a.id.cmp(&b.id));
        metas
    }

    /// Ruta del audio original guardado de una sesión.
    pub fn original_path(&self, id: &SessionId) -> PathBuf {
        self.session_dir(id).join(ORIGINAL_FILE)
    }

    /// Ruta del audio de salida en vivo guardado de una sesión.
    pub fn live_output_path(&self, id: &SessionId) -> PathBuf {
        self.session_dir(id).join(LIVE_OUTPUT_FILE)
    }

    /// Ruta del registro de eventos de una sesión.
    pub fn events_path(&self, id: &SessionId) -> PathBuf {
        self.session_dir(id).join(EVENTS_FILE)
    }

    /// Ruta del vídeo guardado de una sesión, según el tipo anunciado al
    /// crearla; un tipo desconocido es un error, como al crearla.
    pub fn video_path(&self, id: &SessionId) -> Result<PathBuf> {
        let meta = self.load(id)?;
        Ok(self.session_dir(id).join(video_file_name(&meta)?))
    }

    /// Líneas JSON legibles del registro de eventos de una sesión. La línea
    /// final incompleta de un cierre inesperado se omite con aviso.
    pub fn event_lines(&self, id: &SessionId) -> Result<Vec<serde_json::Value>> {
        let path = self.events_path(id);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("no se pudo leer {}", path.display()))?;
        let mut events = Vec::new();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            match serde_json::from_str(line) {
                Ok(event) => events.push(event),
                Err(error) => eprintln!(
                    "Se omitió una línea ilegible de {}: {error}",
                    path.display()
                ),
            }
        }
        Ok(events)
    }

    /// Borra la carpeta completa de una sesión existente.
    pub fn remove(&self, id: &SessionId) -> Result<()> {
        let _lock = self.meta_lock();
        let dir = self.session_dir(id);
        anyhow::ensure!(dir.is_dir(), "La sesión '{id}' no existe.");
        std::fs::remove_dir_all(&dir)
            .with_context(|| format!("no se pudo borrar la sesión {}", dir.display()))
    }

    /// Aplica `f` a la ficha de la sesión y la publica de forma atómica. `f` no
    /// puede cambiar el identificador.
    pub fn update_meta(
        &self,
        id: &SessionId,
        f: impl FnOnce(&mut SessionMeta),
    ) -> Result<SessionMeta> {
        let _lock = self.meta_lock();
        let mut meta = self.load(id)?;
        f(&mut meta);
        anyhow::ensure!(
            meta.id == *id,
            "update_meta no puede cambiar el identificador de la sesión '{id}'"
        );
        publish_session_meta(&self.session_dir(id), &meta)?;
        Ok(meta)
    }

    /// Abre el acceso de añadir al video de una sesión existente, aparte del
    /// `SessionWriter` que lleva el audio. Retoma donde quedó el último trozo
    /// anotado en `events.jsonl`: el siguiente número de secuencia sale de ese
    /// evento y el archivo se trunca a su tamaño acumulado, de modo que lo que
    /// sobra de una escritura sin anotar nunca se conserva.
    pub fn open_video(&self, id: &SessionId) -> Result<VideoAppender> {
        let meta = self.load(id)?;
        let dir = self.session_dir(id);
        let video_path = dir.join(video_file_name(&meta)?);
        let events_path = dir.join(EVENTS_FILE);
        let last = Self::last_video_chunk(&events_path)?;
        let (next_seq, video_bytes) = last.map_or((0, 0), |(seq, bytes)| (seq + 1, bytes));
        Self::truncate_file(&video_path, video_bytes, true)?;
        let open = |path: &Path| {
            std::fs::OpenOptions::new()
                .append(true)
                .open(path)
                .with_context(|| format!("no se pudo abrir {}", path.display()))
        };
        Ok(VideoAppender {
            video: open(&video_path)?,
            events: open(&events_path)?,
            next_seq,
            video_bytes,
        })
    }

    /// Último `video.chunk_written` completo de `events.jsonl`, como
    /// `(seq, cumulative_bytes)`. Solo lee: una línea final sin terminar es una
    /// escritura en curso de otro escritor y no se considera.
    fn last_video_chunk(path: &Path) -> Result<Option<(u64, u64)>> {
        let bytes =
            std::fs::read(path).with_context(|| format!("no se pudo leer {}", path.display()))?;
        let complete = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let mut last = None;
        for line in bytes[..complete]
            .split(|b| *b == b'\n')
            .filter(|l| !l.is_empty())
        {
            let event: serde_json::Value = serde_json::from_slice(line)
                .with_context(|| format!("{} contiene una línea que no es JSON", path.display()))?;
            if event["type"] == "video.chunk_written" {
                let seq = event["seq"].as_u64();
                let cumulative = event["cumulative_bytes"].as_u64();
                last = Some(seq.zip(cumulative).with_context(|| {
                    format!(
                        "{} tiene un video.chunk_written sin seq o sin cumulative_bytes",
                        path.display()
                    )
                })?);
            }
        }
        Ok(last)
    }

    /// Recupera las sesiones que quedaron en `Recording` o `Draining` tras un
    /// cierre inesperado y las marca `Recoverable`. Por sesión, en orden: descarta
    /// la última línea de `events.jsonl` si está incompleta o no es JSON; trunca
    /// el video al último `cumulative_bytes` anotado en un evento
    /// `video.chunk_written` (o a 0 si no hay ninguno); trunca los PCM a un número
    /// par de bytes; y publica el estado. Es idempotente. Devuelve los
    /// identificadores recuperados.
    pub fn recover_unfinished(&self) -> Result<Vec<SessionId>> {
        let mut recovered = Vec::new();
        for meta in self.list_tolerant() {
            if !matches!(
                meta.status,
                SessionStatus::Recording | SessionStatus::Draining
            ) {
                continue;
            }
            let dir = self.session_dir(&meta.id);
            let chunk_bytes = Self::repair_events(&dir.join(EVENTS_FILE))?;
            Self::truncate_file(&dir.join(video_file_name(&meta)?), chunk_bytes, true)?;
            for name in [ORIGINAL_FILE, LIVE_OUTPUT_FILE] {
                let path = dir.join(name);
                let len = std::fs::metadata(&path)
                    .with_context(|| format!("no se pudo leer {}", path.display()))?
                    .len();
                Self::truncate_file(&path, len & !1, false)?;
            }
            let mut fixed = meta;
            fixed.status = SessionStatus::Recoverable;
            publish_session_meta(&dir, &fixed)?;
            recovered.push(fixed.id);
        }
        Ok(recovered)
    }

    /// Deja `events.jsonl` sin su última línea si está incompleta o corrupta, y
    /// devuelve el último `cumulative_bytes` anotado (0 si no hay ninguno).
    fn repair_events(path: &Path) -> Result<u64> {
        let mut bytes =
            std::fs::read(path).with_context(|| format!("no se pudo leer {}", path.display()))?;
        if !bytes.is_empty() {
            let terminated = bytes.ends_with(b"\n");
            let body_end = if terminated {
                bytes.len() - 1
            } else {
                bytes.len()
            };
            let last_start = bytes[..body_end]
                .iter()
                .rposition(|b| *b == b'\n')
                .map_or(0, |i| i + 1);
            let valid = terminated
                && serde_json::from_slice::<serde_json::Value>(&bytes[last_start..body_end])
                    .is_ok();
            if !valid {
                Self::truncate_file(path, last_start as u64, false)?;
                bytes.truncate(last_start);
            }
        }
        let mut cumulative = 0;
        for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            let event: serde_json::Value = serde_json::from_slice(line)
                .with_context(|| format!("{} contiene una línea que no es JSON", path.display()))?;
            if event["type"] == "video.chunk_written" {
                cumulative = event["cumulative_bytes"].as_u64().with_context(|| {
                    format!(
                        "{} tiene un video.chunk_written sin cumulative_bytes",
                        path.display()
                    )
                })?;
            }
        }
        Ok(cumulative)
    }

    /// Trunca `path` a `len` bytes y lo vuelca a disco. Con `strict`, un archivo
    /// más corto que `len` es un error: ampliarlo con ceros inventaría datos.
    fn truncate_file(path: &Path, len: u64, strict: bool) -> Result<()> {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .with_context(|| format!("no se pudo abrir {}", path.display()))?;
        let current = file.metadata()?.len();
        if current < len {
            anyhow::ensure!(
                !strict,
                "{} mide {current} bytes y los eventos anotan {len}",
                path.display()
            );
            return Ok(());
        }
        if current > len {
            file.set_len(len)?;
            file.sync_all()?;
        }
        Ok(())
    }
}

/// Escritor de una sesión en curso: cada escritura se vuelca a disco antes de
/// volver, de modo que un cierre inesperado solo pierde lo que no se confirmó.
pub struct SessionWriter {
    dir: PathBuf,
    meta: SessionMeta,
    original: std::fs::File,
    video: std::fs::File,
    live_output: std::fs::File,
    events: std::fs::File,
    video_bytes: u64,
    live_output_bytes: u64,
}

impl SessionWriter {
    /// Añade muestras del audio original (PCM `i16` little-endian).
    pub fn append_original(&mut self, samples: &[i16]) -> Result<()> {
        append_synced(&mut self.original, &samples_to_le_bytes(samples))
            .context("no se pudo escribir original.pcm")
    }

    /// Añade muestras de la salida en vivo (PCM `i16` little-endian) y devuelve
    /// los bytes acumulados del archivo.
    pub fn append_live_output(&mut self, samples: &[i16]) -> Result<u64> {
        let bytes = samples_to_le_bytes(samples);
        append_synced(&mut self.live_output, &bytes)
            .context("no se pudo escribir live-output.pcm")?;
        self.live_output_bytes += bytes.len() as u64;
        Ok(self.live_output_bytes)
    }

    /// Añade un fragmento de video, lo vuelca a disco y anota después el evento
    /// `video.chunk_written` con el tamaño acumulado: el evento nunca promete más
    /// bytes de los que hay en el archivo. Devuelve el tamaño acumulado.
    pub fn append_video(&mut self, seq: u64, chunk: &[u8]) -> Result<u64> {
        append_synced(&mut self.video, chunk).context("no se pudo escribir el video")?;
        self.video_bytes += chunk.len() as u64;
        self.log(&serde_json::json!({
            "type": "video.chunk_written",
            "seq": seq,
            "cumulative_bytes": self.video_bytes,
        }))?;
        Ok(self.video_bytes)
    }

    /// Anota un evento como una línea de `events.jsonl`, escrita de una vez y
    /// terminada en `\n`.
    pub fn log(&mut self, event: &serde_json::Value) -> Result<()> {
        let mut line = serde_json::to_vec(event)?;
        line.push(b'\n');
        append_synced(&mut self.events, &line).context("no se pudo escribir events.jsonl")
    }

    /// Cierra la sesión publicando su estado final.
    pub fn finalize(mut self, status: SessionStatus) -> Result<()> {
        self.meta.status = status;
        publish_session_meta(&self.dir, &self.meta)
    }
}

/// ¿Informan los dos tipos MIME el mismo contenedor de video? Se compara la
/// extensión del archivo que cada uno produce, sin los parámetros de códec; un
/// tipo no soportado nunca coincide.
pub fn same_video_container(a: &str, b: &str) -> bool {
    match (video_extension(a), video_extension(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// Acceso de añadir al video de una sesión, independiente del `SessionWriter`.
/// Escribe en `events.jsonl` por un manejador propio abierto en modo añadir y
/// con una sola escritura por línea, así que sus anotaciones se intercalan sin
/// mezclarse con las del `SessionWriter`.
pub struct VideoAppender {
    video: std::fs::File,
    events: std::fs::File,
    next_seq: u64,
    video_bytes: u64,
}

impl VideoAppender {
    /// Número de secuencia que se espera a continuación: el del último trozo
    /// anotado más uno, o 0 si no hay ninguno.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// Añade un trozo de video, lo vuelca a disco y anota después
    /// `video.chunk_written` con el tamaño acumulado. Devuelve ese tamaño. Solo
    /// admite el siguiente número de secuencia esperado.
    pub fn append(&mut self, seq: u64, chunk: &[u8]) -> Result<u64> {
        anyhow::ensure!(
            seq == self.next_seq,
            "se esperaba el trozo de video {} y llegó el {seq}",
            self.next_seq
        );
        append_synced(&mut self.video, chunk).context("no se pudo escribir el video")?;
        self.video_bytes += chunk.len() as u64;
        let mut line = serde_json::to_vec(&serde_json::json!({
            "type": "video.chunk_written",
            "seq": seq,
            "cumulative_bytes": self.video_bytes,
        }))?;
        line.push(b'\n');
        append_synced(&mut self.events, &line).context("no se pudo escribir events.jsonl")?;
        self.next_seq = seq + 1;
        Ok(self.video_bytes)
    }
}

/// Sembrador de ficheros de modelo para las pruebas, con la estructura real de
/// la caché de HuggingFace: `blobs/<sha256(contenido)>` más el fichero del
/// snapshot del pin vigente. Es la única forma de construir un modelo de prueba.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    use super::*;

    /// Perfil de voz sintético válido para pruebas: 4116 bytes con la cabecera
    /// vigente, `enc_dim` 1024, un x-vector derivado de `seed` (dos semillas
    /// dan contenidos distintos), `lang_id` 0 y compensación de ritmo 0,75.
    /// Es el único generador de perfiles de prueba: toda prueba que siembra un
    /// `reference.qvoice` y abre el almacén debe usarlo, para que la purga de
    /// voces incompatibles no borre sus propias voces sembradas.
    pub fn profile_bytes(seed: u8) -> Vec<u8> {
        let mut profile = vec![0u8; 4116];
        profile[0..4].copy_from_slice(QVOICE_MAGIC);
        profile[4..8].copy_from_slice(&QVOICE_VERSION.to_le_bytes());
        profile[8..12].copy_from_slice(&1024u32.to_le_bytes());
        for (index, byte) in profile[12..4108].iter_mut().enumerate() {
            // Derivación determinista de la semilla: difiere por semilla y por
            // posición, sin aleatoriedad entre ejecuciones.
            *byte = seed
                .wrapping_add((index % 251) as u8)
                .wrapping_mul(31)
                .wrapping_add((index / 251) as u8);
        }
        profile[4108..4112].copy_from_slice(&0u32.to_le_bytes());
        profile[4112..4116].copy_from_slice(&0.75f32.to_le_bytes());
        profile
    }

    /// Escribe `relative` de `model_name` bajo `cache_root` con `contents`: el
    /// blob con nombre sha256 y el fichero del snapshot como copia. Devuelve la
    /// ruta del fichero del snapshot.
    pub fn seed_model_file(
        cache_root: &Path,
        model_name: &str,
        relative: &str,
        contents: &[u8],
    ) -> PathBuf {
        let pin = MODEL_REVISIONS
            .iter()
            .find(|pin| pin.name == model_name)
            .unwrap_or_else(|| panic!("el modelo {model_name} no tiene pin"));
        let target = match pin.source {
            ModelSource::HuggingFace { repo, revision } => {
                let repo_dir = cache_root.join(format!("models--{}", repo.replace('/', "--")));
                let blobs = repo_dir.join("blobs");
                std::fs::create_dir_all(&blobs).expect("directorio de blobs");
                let name = format!("{:x}", Sha256::digest(contents));
                std::fs::write(blobs.join(name), contents).expect("blob sembrado");
                repo_dir.join("snapshots").join(revision).join(relative)
            }
            // Un modelo de origen URL no tiene blobs: solo el fichero bajo su
            // directorio. El contenido sembrado no tiene la SHA-256 del pin, de
            // modo que `verify_integrity` lo rechaza.
            ModelSource::Url { sha256, .. } => {
                ModelStore::url_model_dir(cache_root, pin.name, sha256).join(relative)
            }
        };
        std::fs::create_dir_all(target.parent().expect("el fichero tiene directorio"))
            .expect("directorio del snapshot");
        std::fs::write(&target, contents).expect("fichero del snapshot sembrado");
        target
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use avi_shared::paths::{bin_dir, install_dir, shared_hf_root, xet_cache_dir, APP_NAME};
    use std::sync::Mutex;

    /// Serializa los tests que manipulan variables de entorno (estado global
    /// del proceso): `cargo test` los corre en paralelo y sin lock se pisan.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    /// Servidor local que responde a toda petición con `status` y cuerpo vacío.
    async fn serve_status(status: u16) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("se puede enlazar el servidor local de la prueba");
        let addr = listener
            .local_addr()
            .expect("el servidor local tiene dirección");
        tokio::spawn(async move {
            loop {
                let Ok((mut conn, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while let Ok(read) = conn.read(&mut chunk).await {
                        if read == 0 {
                            break;
                        }
                        request.extend_from_slice(&chunk[..read]);
                        if request.len() > 8192 || request.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    let head = format!(
                        "HTTP/1.1 {status} Estado\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = conn.write_all(head.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }

    /// Error real de `snapshot_download` contra un servidor que responde
    /// `status`, envuelto en `anyhow` como en `ensure_downloaded`. Con una
    /// revisión de commit (como las de `MODEL_REVISIONS`) `hf-hub` pasa directo
    /// al listado paginado de archivos; con una rama consulta antes la
    /// información del repositorio.
    async fn snapshot_error(status: u16, revision: &str) -> anyhow::Error {
        let cache = tempfile::tempdir().expect("directorio temporal de la caché");
        let client = hub_client_builder(
            download_http_client_with(std::time::Duration::from_secs(5))
                .expect("el cliente HTTP de descargas se construye"),
        )
        .endpoint(serve_status(status).await)
        .cache_dir(cache.path())
        .retry_max_attempts(0)
        .build()
        .expect("el cliente se construye con endpoint y caché explícitos");
        let error = client
            .model("owner", "model")
            .snapshot_download()
            .maybe_revision(Some(revision.to_string()))
            .send()
            .await
            .expect_err("el servidor responde con un estado de error");
        anyhow::Error::from(error)
    }

    const PINNED_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    #[tokio::test(flavor = "current_thread")]
    async fn hub_rejections_are_classified_as_rejected() {
        for status in [401u16, 403, 404] {
            let error = snapshot_error(status, PINNED_COMMIT).await;
            assert!(
                matches!(
                    error.downcast_ref::<hf_hub::HFError>(),
                    Some(hf_hub::HFError::Http { .. })
                ),
                "el listado paginado devuelve el estado como Http genérico: {error:?}"
            );
            assert_eq!(
                classify_download_failure(&error),
                DownloadFailure::Rejected,
                "{status} es un rechazo"
            );
        }
        let auth = snapshot_error(401, "main").await;
        assert!(matches!(
            auth.downcast_ref::<hf_hub::HFError>(),
            Some(hf_hub::HFError::AuthRequired { .. })
        ));
        assert_eq!(classify_download_failure(&auth), DownloadFailure::Rejected);
        let forbidden = snapshot_error(403, "main").await;
        assert!(matches!(
            forbidden.downcast_ref::<hf_hub::HFError>(),
            Some(hf_hub::HFError::Forbidden { .. })
        ));
        assert_eq!(
            classify_download_failure(&forbidden),
            DownloadFailure::Rejected
        );
        for missing in [
            hf_hub::HFError::RepoNotFound {
                repo_id: "owner/model".to_string(),
                context: None,
            },
            hf_hub::HFError::RevisionNotFound {
                repo_id: "owner/model".to_string(),
                revision: PINNED_COMMIT.to_string(),
                context: None,
            },
            hf_hub::HFError::EntryNotFound {
                path: "config.json".to_string(),
                repo_id: "owner/model".to_string(),
                context: None,
            },
        ] {
            let error = anyhow::Error::from(missing);
            assert_eq!(
                classify_download_failure(&error),
                DownloadFailure::Rejected,
                "{error} es un rechazo"
            );
        }
        // El rechazo se reconoce también envuelto en contexto.
        let wrapped = anyhow::Error::from(hf_hub::HFError::RepoNotFound {
            repo_id: "owner/model".to_string(),
            context: None,
        })
        .context("No se pudo descargar el modelo");
        assert_eq!(
            classify_download_failure(&wrapped),
            DownloadFailure::Rejected
        );
    }

    /// El disco local es `io_error`, no un fallo de red: un `HFError::Io` directo
    /// y el `XetError::Io` que `hf-hub` guarda en `HFError::Xet`.
    #[test]
    fn local_io_failures_are_classified_as_io() {
        let direct = anyhow::Error::from(hf_hub::HFError::Io(std::io::Error::new(
            std::io::ErrorKind::StorageFull,
            "no queda espacio",
        )));
        assert_eq!(
            classify_download_failure(&direct),
            DownloadFailure::Io,
            "un HFError::Io es E/S local"
        );

        let xet = |error: xet::error::XetError| {
            anyhow::Error::from(hf_hub::HFError::xet(
                hf_hub::XetOperation::BatchDownload,
                error,
            ))
        };
        assert_eq!(
            classify_download_failure(&xet(xet::error::XetError::Io(
                "I/O error: Acceso denegado. (os error 5)".to_string()
            ))),
            DownloadFailure::Io,
            "el error de disco de xet llega como XetError::Io y no como io::Error"
        );
    }

    /// Las categorías de red y de integridad de xet conservan su clase, y una
    /// categoría sin clase del contrato queda sin clasificar.
    #[test]
    fn xet_categories_are_classified_by_kind() {
        let xet = |error: xet::error::XetError| {
            anyhow::Error::from(hf_hub::HFError::xet(
                hf_hub::XetOperation::BatchDownload,
                error,
            ))
        };
        for (error, expected) in [
            (
                xet::error::XetError::Network("conexión cortada".to_string()),
                DownloadFailure::Transport,
            ),
            (
                xet::error::XetError::Timeout("plazo agotado".to_string()),
                DownloadFailure::Transport,
            ),
            (
                xet::error::XetError::DataIntegrity("hash distinto".to_string()),
                DownloadFailure::Integrity,
            ),
            (
                xet::error::XetError::Internal("fallo interno".to_string()),
                DownloadFailure::Unclassified,
            ),
        ] {
            assert_eq!(classify_download_failure(&xet(error)), expected);
        }
    }

    /// Un hash distinto y un snapshot incompleto son integridad, no red.
    #[test]
    fn integrity_failures_are_classified_as_integrity() {
        let hash = anyhow::Error::from(ArtifactIntegrity::ContentMismatch {
            artifact: PathBuf::from("modelo.bin"),
        });
        assert_eq!(classify_download_failure(&hash), DownloadFailure::Integrity);
        let incomplete = anyhow::Error::from(ArtifactIntegrity::IncompleteSnapshot {
            repo_id: "owner/model".to_string(),
            revision: PINNED_COMMIT.to_string(),
        });
        assert_eq!(
            classify_download_failure(&incomplete),
            DownloadFailure::Integrity
        );
    }

    /// Un fallo sin tipo que lo explique es el residuo `download_failed`.
    #[test]
    fn unclassified_failures_are_download_failed() {
        let error = anyhow::anyhow!("fallo sin HFError");
        assert_eq!(
            classify_download_failure(&error),
            DownloadFailure::Unclassified
        );
        assert_eq!(DownloadFailure::Unclassified.reason(), "download_failed");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn retryable_failures_are_classified_as_transport() {
        for status in [429u16, 503] {
            let error = snapshot_error(status, PINNED_COMMIT).await;
            assert_eq!(
                classify_download_failure(&error),
                DownloadFailure::Transport,
                "{status} se arregla reintentando"
            );
        }
        // Oyente que acepta cada conexión y la cierra sin responder: fallo de
        // transporte (`HFError::Request`) inmediato en todas las plataformas. Un
        // puerto cerrado tardaría en Windows ~2 s en rechazar la conexión.
        let closing = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("se reserva un puerto local");
        let endpoint = format!("http://{}", closing.local_addr().expect("dirección local"));
        tokio::spawn(async move {
            while let Ok((stream, _)) = closing.accept().await {
                drop(stream);
            }
        });
        let cache = tempfile::tempdir().expect("directorio temporal de la caché");
        let client = hub_client_builder(
            download_http_client_with(std::time::Duration::from_secs(5))
                .expect("el cliente HTTP de descargas se construye"),
        )
        .endpoint(endpoint)
        .cache_dir(cache.path())
        .retry_max_attempts(0)
        .build()
        .expect("el cliente se construye con endpoint y caché explícitos");
        let transport = anyhow::Error::from(
            client
                .model("owner", "model")
                .snapshot_download()
                .maybe_revision(Some(PINNED_COMMIT.to_string()))
                .send()
                .await
                .expect_err("el oyente cierra la conexión sin responder"),
        );
        assert!(
            matches!(
                transport.downcast_ref::<hf_hub::HFError>(),
                Some(hf_hub::HFError::Request { .. })
            ),
            "una conexión cerrada sin respuesta es un fallo de transporte: {transport:?}"
        );
        assert_eq!(
            classify_download_failure(&transport),
            DownloadFailure::Transport
        );
        assert_eq!(
            classify_download_failure(&anyhow::anyhow!("fallo sin HFError")),
            DownloadFailure::Unclassified
        );
    }

    fn download(event: hf_hub::progress::DownloadEvent) -> hf_hub::progress::ProgressEvent {
        hf_hub::progress::ProgressEvent::Download(event)
    }

    fn file(name: &str, completed: u64, total: u64) -> hf_hub::progress::FileProgress {
        hf_hub::progress::FileProgress {
            filename: name.to_string(),
            bytes_completed: completed,
            total_bytes: total,
            status: if completed == total {
                hf_hub::progress::FileStatus::Complete
            } else {
                hf_hub::progress::FileStatus::InProgress
            },
        }
    }

    #[derive(Default)]
    struct RecordedTransfers {
        heartbeats: Mutex<Vec<(u64, u64)>>,
        updates: Mutex<Vec<(u64, u64)>>,
    }

    impl TransferObserver for RecordedTransfers {
        fn update(&self, completed: u64, total: u64) {
            self.updates.lock().unwrap().push((completed, total));
        }

        fn heartbeat(&self, completed: u64, total: u64) {
            self.heartbeats.lock().unwrap().push((completed, total));
        }
    }

    /// Muestra agregada de un grupo xet: lo escrito a disco y lo recibido por red.
    fn aggregate(
        group_id: u64,
        written: u64,
        size: u64,
        received: u64,
    ) -> hf_hub::progress::ProgressEvent {
        download(hf_hub::progress::DownloadEvent::AggregateProgress {
            group_id,
            bytes_completed: written,
            total_bytes: size,
            transfer_bytes_completed: received,
            transfer_bytes: size,
            bytes_per_sec: None,
        })
    }

    fn start(total_bytes: u64) -> hf_hub::progress::ProgressEvent {
        download(hf_hub::progress::DownloadEvent::Start {
            total_files: 1,
            total_bytes,
        })
    }

    #[test]
    fn received_bytes_alone_keep_the_heartbeat_alive() {
        use hf_hub::progress::ProgressHandler;
        let observer = Arc::new(RecordedTransfers::default());
        let handler = TrackerHandler {
            tracker: Mutex::new(TransferTracker::default()),
            observer: observer.clone(),
        };
        handler.on_progress(&start(200));
        for received in [0, 0, 100, 100, 101] {
            handler.on_progress(&aggregate(1, 0, 200, received));
        }
        assert_eq!(
            *observer.heartbeats.lock().unwrap(),
            [(0, 200), (100, 200), (101, 200)]
        );
        assert_eq!(
            *observer.updates.lock().unwrap(),
            [(0, 200), (100, 200), (101, 200)]
        );
    }

    #[test]
    fn groups_add_up_and_never_go_backwards() {
        use hf_hub::progress::ProgressHandler;
        let observer = Arc::new(RecordedTransfers::default());
        let handler = TrackerHandler {
            tracker: Mutex::new(TransferTracker::default()),
            observer: observer.clone(),
        };
        handler.on_progress(&start(200));
        for (group_id, received) in [(1, 100), (2, 50), (1, 100), (2, 51), (1, 10), (1, 11)] {
            handler.on_progress(&aggregate(group_id, 0, 200, received));
        }
        assert_eq!(
            *observer.heartbeats.lock().unwrap(),
            [(0, 200), (100, 200), (150, 200), (151, 200)]
        );
    }

    /// Un archivo xet de 1 000 bytes: lo recibido por red va por delante de lo
    /// escrito y el visible sigue al mayor de los dos sin pasar del tamaño.
    #[test]
    fn received_bytes_lead_the_written_ones_in_the_visible_progress() {
        let mut tracker = TransferTracker::default();
        tracker.apply(&start(1_000));
        let mut visible = Vec::new();
        for (written, received) in [(0, 300), (0, 600), (600, 900), (1_000, 1_000)] {
            let events = [
                aggregate(1, written, 1_000, received),
                download(hf_hub::progress::DownloadEvent::Progress {
                    files: vec![file("model.safetensors", written, 1_000)],
                }),
            ];
            visible.extend(
                events
                    .iter()
                    .filter_map(|e| tracker.apply(e))
                    .map(|(completed, _)| completed),
            );
        }
        assert_eq!(visible, [300, 600, 900, 1_000]);
    }

    #[test]
    fn file_heartbeats_exclude_cache_and_repeated_samples() {
        use hf_hub::progress::{DownloadEvent, FileProgress, FileStatus, ProgressHandler};
        let observer = Arc::new(RecordedTransfers::default());
        let handler = TrackerHandler {
            tracker: Mutex::new(TransferTracker::default()),
            observer: observer.clone(),
        };
        let sample = |name: &str, completed, status| FileProgress {
            filename: name.to_owned(),
            bytes_completed: completed,
            total_bytes: 100,
            status,
        };
        handler.on_progress(&start(300));
        for files in [
            vec![sample("cached", 100, FileStatus::Complete)],
            vec![sample("a", 0, FileStatus::Started)],
            vec![sample("a", 1, FileStatus::InProgress)],
            vec![sample("a", 1, FileStatus::InProgress)],
            vec![sample("b", 2, FileStatus::InProgress)],
            vec![sample("a", 100, FileStatus::Complete)],
        ] {
            handler.on_progress(&download(DownloadEvent::Progress { files }));
        }
        assert_eq!(
            *observer.heartbeats.lock().unwrap(),
            [(0, 300), (1, 300), (3, 300), (102, 300)]
        );
    }

    #[test]
    fn nested_starts_do_not_reset_progress_sources() {
        use hf_hub::progress::{DownloadEvent, ProgressHandler};
        let observer = Arc::new(RecordedTransfers::default());
        let handler = TrackerHandler {
            tracker: Mutex::new(TransferTracker::default()),
            observer: observer.clone(),
        };
        let group = || aggregate(7, 0, 100, 10);
        handler.on_progress(&start(100));
        handler.on_progress(&group());
        handler.on_progress(&download(DownloadEvent::Progress {
            files: vec![file("a", 5, 100)],
        }));
        handler.on_progress(&start(100));
        handler.on_progress(&group());
        handler.on_progress(&download(DownloadEvent::Progress {
            files: vec![file("a", 5, 100)],
        }));
        handler.on_progress(&download(DownloadEvent::Progress {
            files: vec![file("a", 2, 100)],
        }));
        handler.on_progress(&download(DownloadEvent::Progress {
            files: vec![file("a", 3, 100)],
        }));
        assert_eq!(
            *observer.heartbeats.lock().unwrap(),
            [(0, 100), (10, 100), (15, 100)]
        );
    }

    /// Secuencia real de `hf-hub` para un snapshot: `Start` del snapshot, `Start`
    /// de un archivo HTTP pequeño, `Progress` por archivo de xet y de HTTP, y
    /// `AggregateProgress` del lote xet intercalados. El total no puede tomar el
    /// del archivo pequeño, la posición no retrocede y termina en el total.
    #[test]
    fn transfer_tracker_keeps_the_snapshot_total_across_per_file_starts() {
        use hf_hub::progress::DownloadEvent::*;
        const TOTAL: u64 = 2_500_000_000;
        const VOCAB: u64 = 2_776_833;
        const WEIGHTS: u64 = TOTAL - VOCAB;
        let events = vec![
            download(Start {
                total_files: 2,
                total_bytes: TOTAL,
            }),
            download(Start {
                total_files: 1,
                total_bytes: VOCAB,
            }),
            download(Progress {
                files: vec![file("vocab.json", 1_000_000, VOCAB)],
            }),
            download(Progress {
                files: vec![file("model.safetensors", 500_000_000, WEIGHTS)],
            }),
            download(AggregateProgress {
                group_id: 1,
                bytes_completed: 500_000_000,
                total_bytes: WEIGHTS,
                transfer_bytes_completed: 800_000_000,
                transfer_bytes: WEIGHTS,
                bytes_per_sec: None,
            }),
            download(Progress {
                files: vec![file("vocab.json", VOCAB, VOCAB)],
            }),
            download(Progress {
                files: vec![file("model.safetensors", WEIGHTS, WEIGHTS)],
            }),
            download(AggregateProgress {
                group_id: 1,
                bytes_completed: WEIGHTS,
                total_bytes: WEIGHTS,
                transfer_bytes_completed: WEIGHTS,
                transfer_bytes: WEIGHTS,
                bytes_per_sec: None,
            }),
            download(Complete),
        ];
        let mut tracker = TransferTracker::default();
        let updates: Vec<(u64, u64)> = events.iter().filter_map(|e| tracker.apply(e)).collect();
        assert!(
            updates.iter().all(|(_, total)| *total == TOTAL),
            "{updates:?}"
        );
        assert!(updates.windows(2).all(|w| w[0].0 <= w[1].0), "{updates:?}");
        assert_eq!(updates.last(), Some(&(TOTAL, TOTAL)));
    }

    /// Si el `Start` del snapshot llega con 0 bytes, el total es la suma de los
    /// totales por archivo.
    #[test]
    fn transfer_tracker_sums_per_file_totals_when_the_start_is_zero() {
        use hf_hub::progress::DownloadEvent::*;
        let mut tracker = TransferTracker::default();
        assert_eq!(
            tracker.apply(&download(Start {
                total_files: 2,
                total_bytes: 0
            })),
            Some((0, 0))
        );
        tracker.apply(&download(Progress {
            files: vec![file("a", 10, 100)],
        }));
        assert_eq!(
            tracker.apply(&download(Progress {
                files: vec![file("b", 50, 200)]
            })),
            Some((60, 300))
        );
    }

    /// Copia de las variables de entorno que un test va a tocar. `ENV_LOCK`
    /// serializa a los lectores, pero sin restaurar al final un fallo a mitad
    /// contaminaría el resto de la suite.
    fn env_guard(vars: &[&str]) -> Vec<(String, Option<String>)> {
        vars.iter()
            .map(|v| ((*v).to_string(), std::env::var(v).ok()))
            .collect()
    }

    fn env_restore(saved: Vec<(String, Option<String>)>) {
        for (var, value) in saved {
            match value {
                Some(v) => std::env::set_var(&var, v),
                None => std::env::remove_var(&var),
            }
        }
    }

    /// Sin `HF_HUB_CACHE` ni `HF_HOME` la raíz de modelos es la **exclusiva de
    /// la aplicación**: nunca la caché compartida de HuggingFace, y con
    /// `xet` colgando de ella.
    #[test]
    fn models_root_is_exclusive_by_default() {
        let _guard = ENV_LOCK.lock().unwrap();
        let saved = env_guard(&["AVI_CACHE_DIR", "HF_HUB_CACHE", "HF_HOME", "XDG_CACHE_HOME"]);
        std::env::remove_var("AVI_CACHE_DIR");
        std::env::remove_var("HF_HUB_CACHE");
        std::env::remove_var("HF_HOME");
        std::env::remove_var("XDG_CACHE_HOME");

        assert!(
            shared_hf_root().is_none(),
            "sin variables de HuggingFace no hay raíz compartida"
        );
        assert!(!models_root_is_shared());
        let root = models_cache_dir().unwrap();
        let rendered = root.to_string_lossy().to_string();
        if cfg!(windows) {
            assert_eq!(root.file_name().unwrap(), "models");
            assert_eq!(root.parent().unwrap().file_name().unwrap(), "cache");
            assert_eq!(
                root.parent()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .file_name()
                    .unwrap(),
                APP_NAME
            );
        } else if cfg!(target_os = "macos") {
            assert!(
                root.ends_with("Library/Caches/ai-voice-interconnector/models"),
                "columna de modelos de macOS: {rendered}"
            );
        } else {
            assert!(
                root.ends_with(".cache/ai-voice-interconnector/models"),
                "columna de modelos de Linux: {rendered}"
            );
        }
        assert!(
            !rendered.contains("huggingface"),
            "la raíz por defecto no puede ser la caché HF: {rendered}"
        );
        assert_eq!(xet_cache_dir().unwrap(), root.join(MODELS_XET_SUBDIR));

        env_restore(saved);
    }

    /// `HF_HUB_CACHE` tiene precedencia sobre `HF_HOME/hub`, y cualquiera de las
    /// dos convierte la raíz de modelos en la caché compartida que eligió el
    /// usuario. `AVI_CACHE_DIR` es la reubicación de la aplicación y manda sobre
    /// las dos: es lo que permite aislar una prueba con un `HF_HOME` global.
    #[test]
    fn shared_hf_root_takes_precedence() {
        let _guard = ENV_LOCK.lock().unwrap();
        let saved = env_guard(&["AVI_CACHE_DIR", "HF_HUB_CACHE", "HF_HOME"]);
        std::env::remove_var("AVI_CACHE_DIR");

        std::env::set_var("HF_HUB_CACHE", r"C:\cache_custom\hub");
        std::env::set_var("HF_HOME", "/hf_home_custom");
        assert_eq!(
            shared_hf_root(),
            Some(PathBuf::from(r"C:\cache_custom\hub"))
        );
        assert_eq!(
            models_cache_dir().unwrap(),
            PathBuf::from(r"C:\cache_custom\hub")
        );
        assert!(models_root_is_shared());

        std::env::remove_var("HF_HUB_CACHE");
        assert_eq!(
            shared_hf_root(),
            Some(PathBuf::from("/hf_home_custom").join("hub"))
        );
        assert_eq!(
            models_cache_dir().unwrap(),
            PathBuf::from("/hf_home_custom").join("hub")
        );

        std::env::set_var("AVI_CACHE_DIR", "/isolated_root");
        assert_eq!(
            models_cache_dir().unwrap(),
            PathBuf::from("/isolated_root").join("models")
        );
        assert!(
            models_root_is_shared(),
            "reubicar no cambia la propiedad: el contenido sigue siendo compartido"
        );

        env_restore(saved);
    }

    /// Directorio de programa y directorio del enlace según la tabla de rutas, en
    /// los dos layouts, y su reubicación por `AVI_INSTALL_DIR`/`AVI_BIN_DIR`.
    #[test]
    fn install_and_bin_dirs_per_platform() {
        let _guard = ENV_LOCK.lock().unwrap();
        let saved = env_guard(&["AVI_INSTALL_DIR", "AVI_BIN_DIR", "LOCALAPPDATA"]);
        std::env::remove_var("AVI_INSTALL_DIR");
        std::env::remove_var("AVI_BIN_DIR");
        // La aserción no puede depender de la máquina del que corre el test.
        // Prueba: la raíz simulada cuelga del temporal del sistema, sin scratch.
        #[allow(clippy::disallowed_methods)]
        let fake_local = std::env::temp_dir().join("AppData").join("Local");
        std::env::set_var("LOCALAPPDATA", fake_local);

        let (install, bin) = (install_dir().unwrap(), bin_dir().unwrap());
        let rendered = install.to_string_lossy().to_string();
        // La aserción es de Windows: allí una ruta con `/` mezclado sale de una variable
        // de reubicación escrita con la barra equivocada. En Unix `/` **es** el
        // separador, así que la comprobación sería falsa por construcción.
        #[cfg(windows)]
        assert!(
            !rendered.contains('/'),
            "sin separadores mixtos en el directorio de programa: {rendered}"
        );
        #[cfg(not(windows))]
        assert!(
            rendered.contains('/'),
            "en Unix el separador del directorio de programa es `/`: {rendered}"
        );
        if cfg!(windows) {
            assert!(
                install.ends_with(r"Programs\ai-voice-interconnector"),
                "columna de programa en Windows: {rendered}"
            );
            assert_eq!(
                bin, install,
                "en Windows la entrada del PATH es el directorio de programa"
            );
        } else {
            assert!(
                install.ends_with(".local/opt/ai-voice-interconnector"),
                "columna de programa en Unix: {rendered}"
            );
            assert!(
                bin.ends_with(".local/bin"),
                "directorio del enlace en Unix: {}",
                bin.display()
            );
        }

        std::env::set_var("AVI_INSTALL_DIR", "/opt/avi_relocated");
        std::env::set_var("AVI_BIN_DIR", "/usr/local/bin");
        assert_eq!(install_dir().unwrap(), PathBuf::from("/opt/avi_relocated"));
        assert_eq!(bin_dir().unwrap(), PathBuf::from("/usr/local/bin"));
        if cfg!(windows) {
            // Sin reubicar el enlace, la entrada del PATH cae en el programa.
            std::env::remove_var("AVI_BIN_DIR");
            assert_eq!(bin_dir().unwrap(), PathBuf::from("/opt/avi_relocated"));
        }

        env_restore(saved);
    }

    /// `xet` cuelga de la raíz de modelos exclusiva y `ModelStore::new()` la
    /// fija en `HF_XET_CACHE` porque es la única palanca disponible. Con raíz
    /// compartida la variable es del usuario y no se toca: `xet` sigue la
    /// cadena real de `xet-runtime` y queda fuera de cualquier borrado.
    #[test]
    fn xet_resolves_inside_exclusive_models_root() {
        let _guard = ENV_LOCK.lock().unwrap();
        let saved = env_guard(&[
            "AVI_CACHE_DIR",
            "HF_HUB_CACHE",
            "HF_HOME",
            "HF_XET_CACHE",
            "XDG_CACHE_HOME",
        ]);
        for var in [
            "AVI_CACHE_DIR",
            "HF_HUB_CACHE",
            "HF_HOME",
            "HF_XET_CACHE",
            "XDG_CACHE_HOME",
        ] {
            std::env::remove_var(var);
        }

        let root = models_cache_dir().unwrap();
        assert_eq!(xet_cache_dir().unwrap(), root.join(MODELS_XET_SUBDIR));
        assert!(xet_cache_dir().unwrap().starts_with(&root));

        let _store = ModelStore::new().unwrap();
        assert_eq!(
            std::env::var("HF_XET_CACHE").ok(),
            Some(root.join(MODELS_XET_SUBDIR).to_string_lossy().to_string()),
            "`HFClientBuilder::cache_dir` solo fija `hub`: la variable es la única palanca"
        );

        std::env::set_var("HF_HOME", "/hf_home_custom");
        std::env::set_var("HF_XET_CACHE", "/user_xet");
        assert_eq!(
            models_cache_dir().unwrap(),
            PathBuf::from("/hf_home_custom").join("hub")
        );
        assert_eq!(xet_cache_dir().unwrap(), PathBuf::from("/user_xet"));
        let _store = ModelStore::new().unwrap();
        assert_eq!(
            std::env::var("HF_XET_CACHE").ok(),
            Some("/user_xet".to_string()),
            "con raíz compartida la variable es del usuario y no se toca"
        );

        std::env::remove_var("HF_XET_CACHE");
        assert_eq!(
            xet_cache_dir().unwrap(),
            PathBuf::from("/hf_home_custom").join("xet"),
            "sin HF_XET_CACHE, `xet-runtime` cae a HF_HOME/xet"
        );

        env_restore(saved);
    }

    /// La comparación de entradas de `PATH` no da un falso negativo
    /// con una entrada escrita con una variable sin expandir, que es como se
    /// lee el valor `Path` del registro de Windows.
    #[test]
    fn canonical_path_entry_comparison_handles_percent_vars() {
        let _guard = ENV_LOCK.lock().unwrap();
        let saved = env_guard(&["AVI_TEST_PATH_ROOT"]);
        let root_dir = tempfile::Builder::new()
            .prefix("avi_store_path_entry_")
            .tempdir()
            .unwrap();
        let root = root_dir.path().to_path_buf();
        std::env::set_var("AVI_TEST_PATH_ROOT", &root);

        let real = root.join("Programs").join(APP_NAME);
        let written = if cfg!(windows) {
            Path::new(r"%AVI_TEST_PATH_ROOT%\Programs\ai-voice-interconnector")
        } else {
            Path::new("${AVI_TEST_PATH_ROOT}/Programs/ai-voice-interconnector")
        };
        assert!(canonical_path_entry_matches(written, &real));
        assert!(
            canonical_path_entry_matches(written, &real.join("")),
            "la comparación sigue normalizando separadores finales"
        );

        // Entradas que solo se parecen en el nombre de la variable.
        let sibling = if cfg!(windows) {
            Path::new(r"%AVI_TEST_PATH_ROOT%\Programs")
        } else {
            Path::new("${AVI_TEST_PATH_ROOT}/Programs")
        };
        assert!(!canonical_path_entry_matches(
            sibling,
            &root.join("Programs").join("other")
        ));

        // Una variable sin valor deja la entrada intacta: dos referencias
        // distintas no se vuelven iguales por accidente.
        assert!(!canonical_path_entry_matches(
            Path::new("%AVI_TEST_PATH_NO_EXISTE%"),
            Path::new("%AVI_TEST_PATH_TAMPOCO_EXISTE%")
        ));

        env_restore(saved);
    }

    /// El prefijo de ruta verbatim de Windows se quita antes de normalizar, en las
    /// dos formas que tiene: la local `\\?\C:\…` y la de red `\\?\UNC\servidor\…`.
    ///
    /// Es lo que hace que la ruta del ejecutable en ejecución —que la API de Windows
    /// puede devolver con el prefijo— y la del directorio de programa —que viene de
    /// `AVI_INSTALL_DIR` o de la convención, sin él— comparen iguales. Sin esto,
    /// `self install` invocado desde dentro del directorio de programa creería estar
    /// fuera y trataría una reparación como una instalación.
    #[cfg(windows)]
    #[test]
    fn canonical_path_key_strips_the_verbatim_prefix() {
        let without_prefix =
            Path::new(r"C:\Users\ana\AppData\Local\Programs\ai-voice-interconnector");
        let with_prefix =
            Path::new(r"\\?\C:\Users\ana\AppData\Local\Programs\ai-voice-interconnector");
        assert_eq!(
            canonical_path_key(with_prefix),
            canonical_path_key(without_prefix)
        );
        assert!(
            canonical_path_entry_matches(with_prefix, without_prefix),
            "el comparador de entradas hereda la normalización"
        );
        assert!(canonical_path_entry_matches(without_prefix, with_prefix));

        // Con separadores mixtos y barra final, que es como suele venir de verdad.
        assert_eq!(
            canonical_path_key(Path::new(r"\\?\C:\Users\ana\AppData\Local\Programs\")),
            canonical_path_key(Path::new(r"C:\Users\ana\AppData\Local\Programs")),
            "el prefijo se quita antes que cualquier otra normalización"
        );

        // La forma de red: `\\?\UNC\server\resource` es `\\server\resource`, con la
        // barra inicial, que es la que la distingue de una ruta local.
        assert_eq!(
            canonical_path_key(Path::new(r"\\?\UNC\server\resource\bin")),
            canonical_path_key(Path::new(r"\\server\resource\bin")),
            "la UNC verbatim se normaliza a la UNC normal"
        );
        assert_ne!(
            canonical_path_key(Path::new(r"\\?\UNC\server\resource\bin")),
            canonical_path_key(Path::new(r"C:\server\resource\bin")),
            "y no se confunde con una ruta local del mismo nombre"
        );

        // Una ruta que solo se parece no se toca: el prefijo no amplía lo que compara
        // igual.
        assert_ne!(
            canonical_path_key(Path::new(r"\\?\C:\other-program")),
            canonical_path_key(Path::new(r"C:\ai-voice-interconnector"))
        );

        // Una ruta sin prefijo no cambia por quitar el prefijo verbatim.
        assert_eq!(
            canonical_path_key(Path::new(r"C:\Users\ana\AppData\Local\Programs")),
            r"c:\users\ana\appdata\local\programs",
            "sin prefijo, el comportamiento es el de siempre"
        );
    }

    /// En Unix el prefijo verbatim no existe y **no** se quita nada: una ruta que
    /// empieza por `\\` es aquí un nombre de archivo, y tratarla como una de Windows
    /// haría comparar dos cosas distintas.
    ///
    /// Lo que la normalización sí hace en Unix es re-codificar `/` como `\` y conservar
    /// **un** separador inicial: eso distingue una ruta absoluta de una relativa con el
    /// mismo nombre, la propiedad que hace falta y que `trim_matches` rompe. Por eso la
    /// expectativa es `\\?`: quitar un separador inicial de una cadena que tiene dos es
    /// quitar contenido, no normalizar.
    #[cfg(not(windows))]
    #[test]
    fn canonical_path_key_keeps_backslashes_on_unix() {
        assert_eq!(
            canonical_path_key(Path::new(r"\\?/home/ana/.local/bin")),
            r"\\?\home\ana\.local\bin",
            "en Unix los caracteres de la forma verbatim son parte del nombre"
        );
        assert_eq!(
            canonical_path_key(Path::new("/home/ana/.local/bin/")),
            r"\home\ana\.local\bin",
            "y la normalización de siempre sigue igual: un separador inicial, ninguno final"
        );
        assert_ne!(
            canonical_path_key(Path::new("/home/ana/bin")),
            canonical_path_key(Path::new("home/ana/bin")),
            "una ruta absoluta no compara igual a una relativa con el mismo nombre"
        );
    }

    fn min_wav() -> Vec<u8> {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 24_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = hound::WavWriter::new(&mut cursor, spec).unwrap();
            writer.write_sample(0i16).unwrap();
            writer.finalize().unwrap();
        }
        cursor.into_inner()
    }

    /// Directorio de trabajo de una prueba con dueño: se borra al soltarse el valor,
    /// también cuando la prueba falla.
    struct OwnedDir(tempfile::TempDir);

    impl std::ops::Deref for OwnedDir {
        type Target = Path;
        fn deref(&self) -> &Path {
            self.0.path()
        }
    }

    fn temp_dir(tag: &str) -> OwnedDir {
        OwnedDir(
            tempfile::Builder::new()
                .prefix(&format!("avi_store_test_{tag}_"))
                .tempdir()
                .unwrap(),
        )
    }

    /// Nombre de voz de prueba ya validado.
    fn v(raw: &str) -> VoiceName {
        VoiceName::parse(raw).unwrap()
    }

    /// Etiqueta de prueba ya validada.
    fn l(raw: &str) -> Label {
        Label::parse(raw).unwrap()
    }

    /// Normalización de mayúsculas en todas las operaciones del almacén, según
    /// el contrato del registro.
    #[test]
    fn normalization_lowercase() {
        let dir = temp_dir("norm");
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let wav_src = dir.join("src.wav");
        std::fs::write(&wav_src, min_wav()).unwrap();

        let saved = speech
            .save(&v("BEA"), &l("TestGreeting"), "Hola", &wav_src)
            .unwrap();
        let rel = saved
            .strip_prefix(dir.join("speech"))
            .unwrap()
            .to_string_lossy()
            .to_string();
        assert_eq!(rel.replace('\\', "/"), "bea/testgreeting.wav");

        assert!(speech
            .find(&v("bea"), &l("testgreeting"))
            .unwrap()
            .is_some());
        assert!(speech
            .find(&v("BEA"), &l("TESTGREETING"))
            .unwrap()
            .is_some());
        let entries = speech.list().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].voice.as_str(), "bea");
        assert_eq!(entries[0].label.as_str(), "testgreeting");

        speech.remove(&v("BEA"), &l("TESTGREETING")).unwrap();
        assert!(speech
            .find(&v("bea"), &l("testgreeting"))
            .unwrap()
            .is_none());

        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        voices.ensure_initialized().unwrap();
        let vdir = voices.voice_dir(&v("MyVoice"));
        std::fs::create_dir_all(&vdir).unwrap();
        std::fs::write(
            vdir.join("reference.qvoice"),
            test_support::profile_bytes(11),
        )
        .unwrap();
        assert!(
            voices.exists(&v("MYVOICE")).unwrap(),
            "exists debe normalizar a minúsculas"
        );
        assert_eq!(
            voices
                .find_reference(&v("MYVOICE"))
                .unwrap()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy(),
            "reference.qvoice"
        );
    }

    /// `list_by_voice` devuelve solo la voz pedida (insensible a
    /// mayúsculas) y lista vacía para voz sin locuciones; `list` sin filtro
    /// sigue devolviendo todo.
    #[test]
    fn list_by_voice_filters_by_voice() {
        let dir = temp_dir("list_voice");
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let wav_src = dir.join("src.wav");
        std::fs::write(&wav_src, min_wav()).unwrap();
        speech
            .save(&v("ana"), &l("greeting"), "Hola", &wav_src)
            .unwrap();
        speech
            .save(&v("bea"), &l("farewell"), "Adiós", &wav_src)
            .unwrap();

        let ana = speech.list_by_voice(&v("ANA")).unwrap();
        assert_eq!(ana.len(), 1);
        assert_eq!(ana[0].voice.as_str(), "ana");
        assert_eq!(ana[0].label.as_str(), "greeting");

        let bea = speech.list_by_voice(&v("bea")).unwrap();
        assert_eq!(bea.len(), 1);
        assert_eq!(bea[0].label.as_str(), "farewell");

        assert!(speech.list_by_voice(&v("nonexistent")).unwrap().is_empty());
        assert_eq!(speech.list().unwrap().len(), 2);
    }

    /// `labels_of` lista los WAV de la voz ordenados y sin leer sidecars; una voz
    /// sin namespace da lista vacía.
    #[test]
    fn labels_of_lists_wavs_without_reading_sidecars() {
        let dir = temp_dir("labels_of");
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let wav_src = dir.join("src.wav");
        std::fs::write(&wav_src, min_wav()).unwrap();
        speech.save(&v("ana"), &l("zeta"), "Z", &wav_src).unwrap();
        speech.save(&v("ana"), &l("Alfa"), "A", &wav_src).unwrap();
        std::fs::write(speech.voice_dir(&v("ana")).join("zeta.json"), b"{roto").unwrap();

        assert_eq!(speech.labels_of(&v("ANA")).unwrap(), vec!["alfa", "zeta"]);
        assert!(speech.labels_of(&v("bea")).unwrap().is_empty());
    }

    /// `remove_voice` borra el registro de la voz y su namespace de locuciones y
    /// devuelve las etiquetas; rechaza fábrica e inexistentes sin tocar nada.
    /// Una carpeta sin perfil ya no es una voz: la purga de
    /// `ensure_initialized` la elimina antes de que `remove_voice` la vea.
    #[test]
    fn remove_voice_drags_speech_namespace() {
        let dir = temp_dir("remove_voice");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        voices.ensure_initialized().unwrap();
        let wav_src = dir.join("src.wav");
        std::fs::write(&wav_src, min_wav()).unwrap();
        // Voces con perfil vigente: la purga las conserva y `remove_voice`
        // las puede borrar.
        for (name, seed) in [("locutor", 31u8), ("otra", 32u8), ("sola", 33u8)] {
            let vdir = voices.voice_dir(&v(name));
            std::fs::create_dir_all(&vdir).unwrap();
            std::fs::write(
                vdir.join("reference.qvoice"),
                test_support::profile_bytes(seed),
            )
            .unwrap();
        }
        speech.save(&v("locutor"), &l("b"), "B", &wav_src).unwrap();
        speech.save(&v("locutor"), &l("a"), "A", &wav_src).unwrap();
        speech.save(&v("otra"), &l("c"), "C", &wav_src).unwrap();
        speech.save(&v("default"), &l("d"), "D", &wav_src).unwrap();

        // Fábrica e inexistente: error y nada borrado.
        assert!(remove_voice(&voices, &speech, &v("default")).is_err());
        assert!(remove_voice(&voices, &speech, &v("noexiste")).is_err());
        assert!(speech.find(&v("default"), &l("d")).unwrap().is_some());

        let labels = remove_voice(&voices, &speech, &v("LOCUTOR")).unwrap();
        assert_eq!(labels, vec!["a", "b"]);
        assert!(!voices.voice_dir(&v("locutor")).exists());
        assert!(!speech.voice_dir(&v("locutor")).exists());
        // Las demás voces y sus locuciones quedan intactas.
        assert!(voices.voice_dir(&v("otra")).is_dir());
        assert!(speech.find(&v("otra"), &l("c")).unwrap().is_some());
        assert!(speech.find(&v("default"), &l("d")).unwrap().is_some());

        // Voz válida sin namespace de locuciones: se borra con lista vacía.
        assert!(remove_voice(&voices, &speech, &v("sola"))
            .unwrap()
            .is_empty());
        // Una carpeta sin perfil no es una voz: la purga la elimina al abrir
        // el almacén y `remove_voice` la rechaza como inexistente.
        std::fs::create_dir_all(voices.voice_dir(&v("sinperfil"))).unwrap();
        voices.ensure_initialized().unwrap();
        assert!(!voices.voice_dir(&v("sinperfil")).exists());
        assert!(remove_voice(&voices, &speech, &v("sinperfil")).is_err());
    }

    /// La purga elimina las voces incompatibles (otra versión, sin perfil,
    /// perfil corto) junto con sus locuciones, conserva las vigentes y nunca
    /// toca la `default`, aunque ya esté al día.
    #[test]
    fn purge_removes_incompatible_voices_and_keeps_current_ones() {
        let dir = temp_dir("purge");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        voices.ensure_initialized().unwrap();
        let wav_src = dir.join("src.wav");
        std::fs::write(&wav_src, min_wav()).unwrap();

        // Vigente: se conserva con su locución.
        let current = voices.voice_dir(&v("vigente"));
        std::fs::create_dir_all(&current).unwrap();
        std::fs::write(
            current.join("reference.qvoice"),
            test_support::profile_bytes(41),
        )
        .unwrap();
        speech
            .save(&v("vigente"), &l("hola"), "Hola", &wav_src)
            .unwrap();

        // Otra versión: se purga con su locución.
        let mut other_version = test_support::profile_bytes(42);
        other_version[4..8].copy_from_slice(&(QVOICE_VERSION - 1).to_le_bytes());
        let antigua = voices.voice_dir(&v("antigua"));
        std::fs::create_dir_all(&antigua).unwrap();
        std::fs::write(antigua.join("reference.qvoice"), &other_version).unwrap();
        speech
            .save(&v("antigua"), &l("hola"), "Hola", &wav_src)
            .unwrap();

        // Sin perfil: se purga.
        let sin_perfil = voices.voice_dir(&v("sinperfil"));
        std::fs::create_dir_all(&sin_perfil).unwrap();
        speech
            .save(&v("sinperfil"), &l("hola"), "Hola", &wav_src)
            .unwrap();

        // Perfil de menos de 8 bytes: se purga.
        let short = voices.voice_dir(&v("corto"));
        std::fs::create_dir_all(&short).unwrap();
        std::fs::write(short.join("reference.qvoice"), b"QVCE").unwrap();

        // La `default` ya está al día (ensure_initialized la instaló arriba):
        // conserva su locución y la purga no la toca.
        speech
            .save(&v("default"), &l("hola"), "Hola", &wav_src)
            .unwrap();

        voices.ensure_initialized().unwrap();

        assert!(current.is_dir(), "la voz vigente se conserva");
        assert!(speech.find(&v("vigente"), &l("hola")).unwrap().is_some());
        assert!(!antigua.exists(), "la de otra versión se purga");
        assert!(
            !speech.voice_dir(&v("antigua")).exists(),
            "sus locuciones se van con ella"
        );
        assert!(!sin_perfil.exists(), "la carpeta sin perfil se purga");
        assert!(
            !speech.voice_dir(&v("sinperfil")).exists(),
            "sus locuciones se van con ella"
        );
        assert!(!short.exists(), "el perfil corto se purga");
        let default_qvoice = voices.voice_dir(&v("default")).join("reference.qvoice");
        assert_eq!(
            std::fs::read(&default_qvoice).unwrap(),
            FACTORY_DEFAULT_QVOICE,
            "la default no se purga y queda instalada"
        );
        assert!(speech.find(&v("default"), &l("hola")).unwrap().is_some());
        let names: Vec<String> = voices
            .list()
            .unwrap()
            .iter()
            .map(|e| e.name.as_str().to_string())
            .collect();
        assert_eq!(names, vec!["default", "vigente"]);
    }

    /// Una `default` que difiere del asset embebido, la de una versión anterior,
    /// se reinstala desde el asset y pierde sus locuciones, que se sintetizaron
    /// con la voz anterior; las demás voces conservan las suyas y no queda ningún
    /// temporal.
    #[test]
    fn ensure_initialized_restores_factory_default_and_drops_its_speech() {
        let dir = temp_dir("refresh_default");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let wav_src = dir.join("src.wav");
        std::fs::write(&wav_src, min_wav()).unwrap();
        let default_qvoice = voices.voice_dir(&v("default")).join("reference.qvoice");
        std::fs::create_dir_all(default_qvoice.parent().unwrap()).unwrap();
        std::fs::write(&default_qvoice, test_support::profile_bytes(12)).unwrap();
        for name in ["default", "otra"] {
            speech.save(&v(name), &l("hola"), "Hola", &wav_src).unwrap();
        }

        voices.ensure_initialized().unwrap();

        assert_eq!(
            std::fs::read(&default_qvoice).unwrap(),
            FACTORY_DEFAULT_QVOICE
        );
        assert!(!speech.voice_dir(&v("default")).exists());
        assert!(speech.find(&v("otra"), &l("hola")).unwrap().is_some());
        let leftovers: Vec<_> = std::fs::read_dir(default_qvoice.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .filter(|n| n != "reference.qvoice")
            .collect();
        assert!(leftovers.is_empty(), "temporales sobrantes: {leftovers:?}");
    }

    /// Una `default` igual al asset no se reescribe y conserva sus locuciones.
    #[test]
    fn ensure_initialized_keeps_current_factory_default_and_its_speech() {
        let dir = temp_dir("current_default");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let wav_src = dir.join("src.wav");
        std::fs::write(&wav_src, min_wav()).unwrap();
        voices.ensure_initialized().unwrap();
        speech
            .save(&v("default"), &l("hola"), "Hola", &wav_src)
            .unwrap();

        voices.ensure_initialized().unwrap();

        assert!(speech.find(&v("default"), &l("hola")).unwrap().is_some());
    }

    /// Una voz de fábrica no se reemplaza con un clonado: su contenido es el
    /// asset embebido.
    #[test]
    fn replace_voice_rejects_factory_voice() {
        let dir = temp_dir("replace_factory");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        voices.ensure_initialized().unwrap();
        let src = dir.join("nueva.qvoice");
        std::fs::write(&src, test_support::profile_bytes(13)).unwrap();

        assert!(replace_voice(&voices, &speech, &v("default"), &src).is_err());
        assert_eq!(
            std::fs::read(voices.voice_dir(&v("default")).join("reference.qvoice")).unwrap(),
            FACTORY_DEFAULT_QVOICE
        );
    }

    /// `is_supported_profile` solo acepta la magia y la versión vigentes:
    /// otra versión, otra magia, un archivo corto y uno ausente no lo son.
    #[test]
    fn supported_profile_requires_current_header() {
        let dir = temp_dir("supported_profile");
        let path = dir.join("perfil.qvoice");

        std::fs::write(&path, test_support::profile_bytes(1)).unwrap();
        assert!(
            is_supported_profile(&path),
            "el perfil vigente es compatible"
        );

        let mut other_version = test_support::profile_bytes(1);
        other_version[4..8].copy_from_slice(&6u32.to_le_bytes());
        std::fs::write(&path, &other_version).unwrap();
        assert!(
            !is_supported_profile(&path),
            "otra versión de perfil no es compatible"
        );

        let mut other_magic = test_support::profile_bytes(1);
        other_magic[0] = b'X';
        std::fs::write(&path, &other_magic).unwrap();
        assert!(!is_supported_profile(&path), "otra magia no es compatible");

        std::fs::write(&path, &test_support::profile_bytes(1)[..7]).unwrap();
        assert!(!is_supported_profile(&path), "un archivo corto no lo es");

        assert!(
            !is_supported_profile(&dir.join("ausente.qvoice")),
            "un archivo ausente no lo es"
        );
    }

    /// `profile_bytes` produce un perfil de 4116 bytes con la cabecera
    /// vigente, `lang_id` 0 y compensación 0,75; dos semillas difieren.
    #[test]
    fn test_profile_bytes_has_current_layout() {
        let profile = test_support::profile_bytes(3);
        assert_eq!(profile.len(), 4116);
        assert_eq!(&profile[..4], QVOICE_MAGIC);
        assert_eq!(profile[4..8], QVOICE_VERSION.to_le_bytes());
        assert_eq!(profile[8..12], 1024u32.to_le_bytes());
        assert_eq!(
            u32::from_le_bytes(profile[4108..4112].try_into().unwrap()),
            0,
            "lang_id 0 (solo timbre)"
        );
        assert_eq!(
            f32::from_le_bytes(profile[4112..4116].try_into().unwrap()),
            0.75,
            "compensación de ritmo 0,75"
        );
        assert_ne!(
            test_support::profile_bytes(3),
            test_support::profile_bytes(4),
            "dos semillas dan contenidos distintos"
        );
    }

    /// El asset embebido de `default` es un perfil vigente de 4116 bytes cuyo
    /// x-vector es el de la voz `default` del motor fijado.
    #[test]
    fn factory_default_asset_is_current_profile() {
        assert_eq!(FACTORY_DEFAULT_QVOICE.len(), 4116);
        assert_eq!(&FACTORY_DEFAULT_QVOICE[..4], QVOICE_MAGIC);
        assert_eq!(
            FACTORY_DEFAULT_QVOICE[4..8],
            QVOICE_VERSION.to_le_bytes(),
            "versión de perfil vigente"
        );
        assert_eq!(
            format!("{:x}", Sha256::digest(&FACTORY_DEFAULT_QVOICE[12..4108])),
            "14015110ff57927804b691430429bcbceb71deb88ff03e6a919a3c5323893b3c",
            "x-vector de la voz default del motor"
        );
        assert_eq!(
            u32::from_le_bytes(FACTORY_DEFAULT_QVOICE[4108..4112].try_into().unwrap()),
            0,
            "lang_id 0 (solo timbre)"
        );
        assert_eq!(
            f32::from_le_bytes(FACTORY_DEFAULT_QVOICE[4112..4116].try_into().unwrap()),
            0.75,
            "compensación de ritmo del motor"
        );
    }

    /// round-trip `save` → `find` con `duration_secs` calculada del WAV.
    #[test]
    fn save_find_round_trip_with_duration() {
        let dir = temp_dir("roundtrip");
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let wav_src = dir.join("src.wav");
        std::fs::write(&wav_src, min_wav()).unwrap();

        let path = speech
            .save(&v("ana"), &l("greeting"), "Hola", &wav_src)
            .unwrap();
        assert!(path.is_file());
        let entry = speech
            .find(&v("ana"), &l("greeting"))
            .unwrap()
            .expect("el audio sintetizado debe existir");
        let metadata = entry
            .metadata
            .expect("el audio sintetizado guardado lleva sidecar");
        assert_eq!(metadata.text, "Hola");
        // 1 muestra a 24 kHz → 1/24000 s
        assert!((metadata.duration_secs - 1.0 / 24_000.0).abs() < 1e-9);
    }

    /// Sin sidecar la locución sigue en el registro (la decide el WAV): `list` y
    /// `find` la devuelven sin metadatos.
    #[test]
    fn sidecar_missing_lists_speech_without_metadata() {
        let dir = temp_dir("sidecar_missing");
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let wav_src = dir.join("src.wav");
        std::fs::write(&wav_src, min_wav()).unwrap();
        speech
            .save(&v("ana"), &l("greeting"), "Hola", &wav_src)
            .unwrap();
        std::fs::remove_file(speech.voice_dir(&v("ana")).join("greeting.json")).unwrap();

        let entries = speech.list().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].voice.as_str(), "ana");
        assert_eq!(entries[0].label.as_str(), "greeting");
        assert!(entries[0].metadata.is_none());

        let found = speech.find(&v("ana"), &l("greeting")).unwrap().unwrap();
        assert!(found.metadata.is_none());
    }

    /// Un sidecar huérfano (sin WAV) no es una locución: ni `list` ni `find` lo ven.
    #[test]
    fn orphan_sidecar_is_not_an_entry() {
        let dir = temp_dir("sidecar_orphan");
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let wav_src = dir.join("src.wav");
        std::fs::write(&wav_src, min_wav()).unwrap();
        speech
            .save(&v("ana"), &l("greeting"), "Hola", &wav_src)
            .unwrap();
        std::fs::remove_file(speech.audio_path(&v("ana"), &l("greeting"))).unwrap();

        assert!(speech.list().unwrap().is_empty());
        assert!(speech.find(&v("ana"), &l("greeting")).unwrap().is_none());
    }

    /// Un sidecar corrupto hace fallar `list` y `find` con un `SidecarError` que
    /// nombra el fichero; `remove` borra ambos ficheros sin interpretarlo.
    #[test]
    fn sidecar_corrupt_fails_list_and_find_but_remove_succeeds() {
        let dir = temp_dir("sidecar_corrupt");
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let wav_src = dir.join("src.wav");
        std::fs::write(&wav_src, min_wav()).unwrap();
        speech
            .save(&v("ana"), &l("greeting"), "Hola", &wav_src)
            .unwrap();
        let sidecar = speech.voice_dir(&v("ana")).join("greeting.json");
        std::fs::write(&sidecar, b"{roto").unwrap();

        for err in [
            speech.list().unwrap_err(),
            speech.list_by_voice(&v("ana")).unwrap_err(),
            speech.find(&v("ana"), &l("greeting")).unwrap_err(),
        ] {
            let sidecar_err = err
                .downcast_ref::<SidecarError>()
                .expect("el error debe ser un SidecarError");
            assert_eq!(sidecar_err.path, sidecar);
            assert_eq!(sidecar_err.label, "greeting");
            assert_eq!(sidecar_err.voice, "ana");
            assert!(err.to_string().contains("greeting.json"), "{err}");
        }

        speech.remove(&v("ana"), &l("greeting")).unwrap();
        assert!(!sidecar.exists());
        assert!(!speech.audio_path(&v("ana"), &l("greeting")).exists());
    }

    /// El validador único acepta la forma del contrato normalizada a minúsculas y
    /// rechaza el nombre vacío, los caracteres ilegales, `.` y `..`, con el mismo
    /// criterio para voces y etiquetas y un error que nombra la clase.
    #[test]
    fn name_validator_table() {
        for (raw, normalized) in [
            ("Mi_Voz-2", "mi_voz-2"),
            ("a.b", "a.b"),
            ("a..b", "a..b"),
            (".oculta", ".oculta"),
            ("...", "..."),
            ("BEA", "bea"),
        ] {
            assert_eq!(VoiceName::parse(raw).unwrap().as_str(), normalized);
            assert_eq!(Label::parse(raw).unwrap().as_str(), normalized);
        }
        for raw in [
            "", ".", "..", "a/b", "../x", "a\\b", "a\0b", "mi voz", " a", "mi@voz", "ñandú",
        ] {
            assert_eq!(
                VoiceName::parse(raw).unwrap_err(),
                InvalidName {
                    kind: NameKind::Voice,
                    value: raw.to_string()
                },
                "voz {raw:?}"
            );
            assert_eq!(
                Label::parse(raw).unwrap_err(),
                InvalidName {
                    kind: NameKind::Label,
                    value: raw.to_string()
                },
                "etiqueta {raw:?}"
            );
        }
        let voice = VoiceName::parse("..").unwrap_err().to_string();
        assert!(voice.starts_with("El nombre de voz '..'"), "{voice}");
        let label = Label::parse(".").unwrap_err().to_string();
        assert!(label.starts_with("La etiqueta '.'"), "{label}");
    }

    /// `VoiceName` y `Label` no admiten `.` ni `..`, y un directorio `.`/`..` que
    /// aparezca en disco nunca se lista como voz, así que ese nombre no alcanza los
    /// almacenes.
    #[test]
    fn dot_names_never_reach_the_stores() {
        assert!(VoiceName::parse(".").is_err());
        assert!(VoiceName::parse("..").is_err());
        let dir = temp_dir("dot_names");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let names: Vec<String> = voices
            .list()
            .unwrap()
            .into_iter()
            .map(|e| e.name.to_string())
            .collect();
        assert_eq!(names, vec!["default"]);
    }

    /// Prepara y publica `src` como referencia de la voz `name`.
    fn publish_reference(voices: &VoiceStore, name: &str, src: &Path) -> Result<PathBuf> {
        voices.stage_reference(&v(name), src)?.publish()
    }

    /// Preparar y publicar escribe `reference.qvoice` con tmp+rename y
    /// `find_reference` resuelve solo por `reference.qvoice` (sin fallback WAV).
    #[test]
    fn save_reference_qvoice_canonical_without_fallback_wav() {
        let dir = temp_dir("ref");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let src = dir.join("clone.qvoice");
        std::fs::write(&src, test_support::profile_bytes(14)).unwrap();
        let saved = publish_reference(&voices, "MyVoice", &src).unwrap();
        assert_eq!(
            saved.file_name().unwrap().to_string_lossy(),
            "reference.qvoice"
        );
        assert!(saved.is_file());
        assert_eq!(
            voices.find_reference(&v("myvoice")).unwrap().unwrap(),
            saved
        );

        // Sin fallback wav: solo qvoice es canónico.
        let vdir = voices.voice_dir(&v("other"));
        std::fs::create_dir_all(&vdir).unwrap();
        std::fs::write(vdir.join("speech-reference.wav"), b"RIFF").unwrap();
        assert!(
            voices.find_reference(&v("OTHER")).unwrap().is_none(),
            "sin reference.qvoice no resuelve como clonada"
        );
    }

    /// Guardar la referencia de una voz nueva desde un origen inexistente
    /// devuelve error y no deja ni el directorio de la voz ni una entrada en
    /// el listado.
    #[test]
    fn save_reference_missing_source_leaves_no_voice_dir() {
        let dir = temp_dir("ref_missing_new");
        let voices_dir = dir.join("voices");
        std::fs::create_dir_all(&voices_dir).unwrap();
        let voices = VoiceStore::with_base_dir(voices_dir);
        let missing = dir.join("missing.qvoice");
        assert!(publish_reference(&voices, "fresh", &missing).is_err());
        assert!(
            !voices.voice_dir(&v("fresh")).exists(),
            "un guardado fallido no debe dejar el directorio de la voz"
        );
        assert!(
            voices
                .list()
                .unwrap()
                .iter()
                .all(|e| e.name.as_str() != "fresh"),
            "un guardado fallido no debe dejar la voz en el listado"
        );
    }

    /// Con la voz ya existente, un guardado fallido por origen inexistente
    /// conserva su `reference.qvoice` previo y su directorio.
    #[test]
    fn save_reference_missing_source_keeps_existing_reference() {
        let dir = temp_dir("ref_missing_existing");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let src = dir.join("clone.qvoice");
        std::fs::write(&src, test_support::profile_bytes(15)).unwrap();
        let saved = publish_reference(&voices, "existing", &src).unwrap();
        let missing = dir.join("missing.qvoice");
        assert!(publish_reference(&voices, "existing", &missing).is_err());
        assert!(voices.voice_dir(&v("existing")).is_dir());
        assert_eq!(
            std::fs::read(&saved).unwrap(),
            test_support::profile_bytes(15)
        );
    }

    /// `resolve` da la misma identidad a contenidos iguales aunque la ruta sea
    /// otra, distinta a contenidos distintos en la misma ruta, y `None` sin
    /// `reference.qvoice`.
    #[test]
    fn resolve_identity_follows_content() {
        let dir = temp_dir("resolve");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let a = dir.join("a.qvoice");
        let b = dir.join("b.qvoice");
        std::fs::write(&a, test_support::profile_bytes(16)).unwrap();
        std::fs::write(&b, test_support::profile_bytes(17)).unwrap();

        publish_reference(&voices, "uno", &a).unwrap();
        publish_reference(&voices, "dos", &a).unwrap();
        let first = voices.resolve(&v("UNO")).unwrap().unwrap();
        let second = voices.resolve(&v("dos")).unwrap().unwrap();
        assert_eq!(
            first.fingerprint, second.fingerprint,
            "misma huella por copia"
        );
        assert_eq!(
            first.path,
            voices.voice_dir(&v("uno")).join("reference.qvoice")
        );

        publish_reference(&voices, "uno", &b).unwrap();
        let recloned = voices.resolve(&v("uno")).unwrap().unwrap();
        assert_eq!(recloned.path, first.path, "re-clonar conserva la ruta");
        assert_ne!(recloned, first, "re-clonar cambia la identidad");

        assert!(
            voices.resolve(&v("ana")).unwrap().is_none(),
            "voz sin referencia"
        );
        assert!(voices.resolve(&v("nadie")).unwrap().is_none());
    }

    /// `replace_voice` publica la voz created, borra las locuciones de la anterior
    /// y devuelve sus etiquetas; con una voz created no borra nada.
    #[test]
    fn replace_voice_drops_previous_speech() {
        let dir = temp_dir("replace");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let a = dir.join("a.qvoice");
        let b = dir.join("b.qvoice");
        std::fs::write(&a, test_support::profile_bytes(18)).unwrap();
        std::fs::write(&b, test_support::profile_bytes(19)).unwrap();
        let wav_src = dir.join("src.wav");
        std::fs::write(&wav_src, min_wav()).unwrap();

        let created = replace_voice(&voices, &speech, &v("Locutor"), &a).unwrap();
        assert!(created.removed_speech.is_empty());
        assert_eq!(
            std::fs::read(&created.reference).unwrap(),
            test_support::profile_bytes(18)
        );
        speech.save(&v("locutor"), &l("b"), "B", &wav_src).unwrap();
        speech.save(&v("locutor"), &l("a"), "A", &wav_src).unwrap();
        speech.save(&v("otra"), &l("c"), "C", &wav_src).unwrap();

        let replaced = replace_voice(&voices, &speech, &v("locutor"), &b).unwrap();
        assert_eq!(replaced.removed_speech, vec!["a", "b"]);
        assert_eq!(
            std::fs::read(&replaced.reference).unwrap(),
            test_support::profile_bytes(19)
        );
        assert!(!speech.voice_dir(&v("locutor")).exists());
        assert!(
            speech.find(&v("otra"), &l("c")).unwrap().is_some(),
            "otras voces intactas"
        );
    }

    fn session_meta(id: &str) -> SessionMeta {
        SessionMeta {
            id: SessionId::parse(id).unwrap(),
            input_language: "es".to_string(),
            voice: "default".to_string(),
            voice_sha256: String::new(),
            status: SessionStatus::Recording,
            sample_rate: 16_000,
            video_mime: "video/webm;codecs=vp9".to_string(),
            created_at: "2026-01-01T00:00:00+00:00".to_string(),
            keep: false,
            versions: vec![SessionVersion {
                gid: String::new(),
                variant: "en".to_string(),
                selection: "todo".to_string(),
                status: "pending".to_string(),
                reason: String::new(),
                path: PathBuf::from("out.wav"),
                start_sample: 0,
                end_sample: 0,
            }],
        }
    }

    /// El identificador de sesión pasa por el único validador y el generado es
    /// válido, único y cronológico.
    #[test]
    fn session_id_is_validated_and_generated() {
        assert_eq!(SessionId::parse("ABC-1.x_2").unwrap().as_str(), "abc-1.x_2");
        for bad in ["", ".", "..", "a/b", "a b", "ñ"] {
            assert!(SessionId::parse(bad).is_err(), "{bad:?}");
        }
        let a = SessionId::generate().unwrap();
        let b = SessionId::generate().unwrap();
        assert_ne!(a, b);
        assert_eq!(SessionId::parse(a.as_str()).unwrap(), a);
        assert_eq!(a.as_str().len(), "20260101t000000z-".len() + 6);
        assert!(serde_json::from_str::<SessionId>("\"../x\"").is_err());
    }

    /// Crear una sesión deja la carpeta con sus cinco archivos, y cada
    /// escritura queda en disco con el formato esperado.
    #[test]
    fn session_create_and_append_write_expected_files() {
        let dir = temp_dir("session_create");
        let store = SessionStore::at(dir.join("sessions"));
        let meta = session_meta("s1");
        let mut writer = store.create(meta.clone()).unwrap();
        let sdir = store.session_dir(&meta.id);
        for name in [
            "session.json",
            "original.pcm",
            "video.webm",
            "live-output.pcm",
            "events.jsonl",
        ] {
            assert!(sdir.join(name).is_file(), "{name}");
        }
        assert!(store.create(meta.clone()).is_err(), "no se recrea");

        writer.append_original(&[1, -2]).unwrap();
        assert_eq!(writer.append_live_output(&[3]).unwrap(), 2);
        assert_eq!(writer.append_live_output(&[4, 5]).unwrap(), 6);
        assert_eq!(writer.append_video(0, b"abc").unwrap(), 3);
        assert_eq!(writer.append_video(1, b"de").unwrap(), 5);
        writer.log(&serde_json::json!({"type": "x"})).unwrap();
        assert_eq!(
            std::fs::read(sdir.join("original.pcm")).unwrap(),
            [1, 0, 0xFE, 0xFF]
        );
        assert_eq!(std::fs::read(sdir.join("video.webm")).unwrap(), b"abcde");
        let events = std::fs::read_to_string(sdir.join("events.jsonl")).unwrap();
        assert_eq!(
            events,
            "{\"cumulative_bytes\":3,\"seq\":0,\"type\":\"video.chunk_written\"}\n\
             {\"cumulative_bytes\":5,\"seq\":1,\"type\":\"video.chunk_written\"}\n\
             {\"type\":\"x\"}\n"
        );

        writer.finalize(SessionStatus::Finalized).unwrap();
        assert_eq!(
            store.load(&meta.id).unwrap().status,
            SessionStatus::Finalized
        );
        let mut bad = session_meta("s2");
        bad.video_mime = "audio/ogg".to_string();
        assert!(store.create(bad).is_err());
    }

    /// Tras un cierre inesperado se descarta la línea final incompleta, se
    /// trunca el video al último tamaño anotado y los PCM a par; las sesiones
    /// terminadas no se tocan.
    #[test]
    fn session_recovery_repairs_unfinished_sessions() {
        let dir = temp_dir("session_recover");
        let store = SessionStore::at(dir.join("sessions"));
        let meta = session_meta("rec");
        let mut writer = store.create(meta.clone()).unwrap();
        writer.append_original(&[7, 8]).unwrap();
        writer.append_video(0, b"abcd").unwrap();
        drop(writer);
        let sdir = store.session_dir(&meta.id);
        let append = |name: &str, bytes: &[u8]| {
            let mut f = std::fs::OpenOptions::new()
                .append(true)
                .open(sdir.join(name))
                .unwrap();
            std::io::Write::write_all(&mut f, bytes).unwrap();
        };
        append("events.jsonl", b"{\"type\":\"video.chunk_wri");
        append("video.webm", b"sobrante");
        append("original.pcm", &[9]);
        append("live-output.pcm", &[1, 2, 3]);

        let done = session_meta("done");
        let done_writer = store.create(done.clone()).unwrap();
        done_writer.finalize(SessionStatus::Finalized).unwrap();

        assert_eq!(store.recover_unfinished().unwrap(), vec![meta.id.clone()]);
        assert_eq!(
            std::fs::read_to_string(sdir.join("events.jsonl")).unwrap(),
            "{\"cumulative_bytes\":4,\"seq\":0,\"type\":\"video.chunk_written\"}\n"
        );
        assert_eq!(std::fs::read(sdir.join("video.webm")).unwrap(), b"abcd");
        assert_eq!(std::fs::read(sdir.join("original.pcm")).unwrap().len(), 4);
        assert_eq!(
            std::fs::read(sdir.join("live-output.pcm")).unwrap().len(),
            2
        );
        assert_eq!(
            store.load(&meta.id).unwrap().status,
            SessionStatus::Recoverable
        );
        assert_eq!(
            store.load(&done.id).unwrap().status,
            SessionStatus::Finalized
        );
        assert!(store.recover_unfinished().unwrap().is_empty());
    }

    /// Una línea final terminada en `\n` pero no JSON también se descarta, y sin
    /// eventos de video el video queda vacío.
    #[test]
    fn session_recovery_drops_corrupt_last_line_and_empties_video_without_events() {
        let dir = temp_dir("session_recover2");
        let store = SessionStore::at(dir.join("sessions"));
        let meta = session_meta("rec2");
        let mut writer = store.create(meta.clone()).unwrap();
        writer.log(&serde_json::json!({"type": "ok"})).unwrap();
        drop(writer);
        let sdir = store.session_dir(&meta.id);
        std::fs::write(sdir.join("video.webm"), b"huerfano").unwrap();
        let mut events = std::fs::read(sdir.join("events.jsonl")).unwrap();
        events.extend_from_slice(b"{roto\n");
        std::fs::write(sdir.join("events.jsonl"), events).unwrap();

        store.recover_unfinished().unwrap();
        assert_eq!(
            std::fs::read_to_string(sdir.join("events.jsonl")).unwrap(),
            "{\"type\":\"ok\"}\n"
        );
        assert!(std::fs::read(sdir.join("video.webm")).unwrap().is_empty());
    }

    /// Listado ordenado, actualización de la ficha y borrado de sesiones.
    #[test]
    fn session_list_update_and_remove() {
        let dir = temp_dir("session_list");
        let store = SessionStore::at(dir.join("sessions"));
        assert!(store.list().unwrap().is_empty());
        store.create(session_meta("b")).unwrap();
        store.create(session_meta("a")).unwrap();
        std::fs::create_dir_all(store.root().join("no valido")).unwrap();
        let ids: Vec<String> = store
            .list()
            .unwrap()
            .iter()
            .map(|m| m.id.to_string())
            .collect();
        assert_eq!(ids, ["a", "b"]);

        let id = SessionId::parse("a").unwrap();
        let updated = store
            .update_meta(&id, |m| m.status = SessionStatus::Draining)
            .unwrap();
        assert_eq!(updated.status, SessionStatus::Draining);
        assert_eq!(store.load(&id).unwrap().status, SessionStatus::Draining);
        assert!(store
            .update_meta(&id, |m| m.id = SessionId::parse("z").unwrap())
            .is_err());

        store.remove(&id).unwrap();
        assert!(!store.session_dir(&id).exists());
        assert!(store.remove(&id).is_err());
        assert_eq!(store.list().unwrap().len(), 1);
    }

    /// Borrar o reemplazar una voz no toca `sessions/`.
    #[test]
    fn voice_removal_and_replacement_leave_sessions_untouched() {
        let dir = temp_dir("voice_sessions");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let sessions = SessionStore::at(dir.join("sessions"));
        let mut writer = sessions.create(session_meta("keep")).unwrap();
        writer.append_original(&[1, 2, 3]).unwrap();
        let src = dir.join("a.qvoice");
        std::fs::write(&src, test_support::profile_bytes(20)).unwrap();

        replace_voice(&voices, &speech, &v("locutor"), &src).unwrap();
        replace_voice(&voices, &speech, &v("locutor"), &src).unwrap();
        remove_voice(&voices, &speech, &v("locutor")).unwrap();

        let id = SessionId::parse("keep").unwrap();
        assert_eq!(sessions.load(&id).unwrap().voice, "default");
        assert_eq!(
            std::fs::read(sessions.session_dir(&id).join("original.pcm"))
                .unwrap()
                .len(),
            6
        );
    }

    /// Si publicar falla, la voz no queda con el contenido nuevo y sus
    /// locuciones viejas ya se borraron: nunca hay voz created con locuciones
    /// viejas. El temporal preparado tampoco queda en el directorio de la voz.
    #[test]
    fn replace_voice_publish_failure_never_mixes_contents() {
        let dir = temp_dir("replace_fail");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let src = dir.join("new.qvoice");
        std::fs::write(&src, test_support::profile_bytes(21)).unwrap();
        let wav_src = dir.join("src.wav");
        std::fs::write(&wav_src, min_wav()).unwrap();
        // Un directorio no vacío en el destino hace fallar el renombrado.
        let blocked = voices.voice_dir(&v("voz")).join("reference.qvoice");
        std::fs::create_dir_all(blocked.join("bloqueo")).unwrap();
        speech.save(&v("voz"), &l("vieja"), "V", &wav_src).unwrap();

        assert!(replace_voice(&voices, &speech, &v("voz"), &src).is_err());
        assert!(blocked.is_dir(), "el contenido nuevo no se publicó");
        assert!(
            !speech.voice_dir(&v("voz")).exists(),
            "los audios sintetizados viejos se borraron"
        );
        let leftovers: Vec<_> = std::fs::read_dir(voices.voice_dir(&v("voz")))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(
            leftovers,
            vec![std::ffi::OsString::from("reference.qvoice")]
        );
    }

    /// Las tres políticas de colisión, con y sin WAV, antes de sintetizar y al
    /// guardar; también cuando la etiqueta aparece durante la síntesis. Una ficha
    /// corrupta no cambia la decisión, que solo mira el WAV.
    #[test]
    fn collision_policy_table() {
        let dir = temp_dir("collision");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let wav = dir.join("src.wav");
        std::fs::write(&wav, min_wav()).unwrap();
        let (voice, label) = (v("ana"), l("hola"));
        let path = speech.audio_path(&voice, &label);
        let conflict = |e: anyhow::Error| e.downcast::<LocutionConflict>().unwrap();
        let exists = LocutionConflict::LabelExists {
            voice: voice.clone(),
            label: label.clone(),
        };

        // Sin WAV: las tres escriben.
        for policy in [
            CollisionPolicy::Fail,
            CollisionPolicy::Overwrite,
            CollisionPolicy::Skip,
        ] {
            assert_eq!(check_locution(&speech, &voice, &label, policy), Ok(None));
        }
        // La etiqueta aparece durante la síntesis: el guardado vuelve a decidir.
        speech.save(&voice, &label, "primera", &wav).unwrap();
        let persist =
            |policy| persist_locution(&voices, &speech, None, &voice, &label, "x", &wav, policy);
        assert_eq!(
            conflict(persist(CollisionPolicy::Fail).unwrap_err()),
            exists
        );
        assert_eq!(
            persist(CollisionPolicy::Skip).unwrap(),
            Persisted::Skipped(path.clone())
        );
        assert_eq!(
            speech
                .find(&voice, &label)
                .unwrap()
                .unwrap()
                .metadata
                .unwrap()
                .text,
            "primera",
            "omitir no escribe"
        );

        // Con WAV y la ficha corrupta: la decisión solo mira el WAV.
        std::fs::write(path.with_extension("json"), b"{roto").unwrap();
        assert_eq!(
            check_locution(&speech, &voice, &label, CollisionPolicy::Fail),
            Err(exists.clone())
        );
        assert_eq!(
            check_locution(&speech, &voice, &label, CollisionPolicy::Skip),
            Ok(Some(path.clone()))
        );
        assert_eq!(
            check_locution(&speech, &voice, &label, CollisionPolicy::Overwrite),
            Ok(None)
        );
        assert_eq!(
            persist(CollisionPolicy::Overwrite).unwrap(),
            Persisted::Saved(path.clone())
        );
        assert_eq!(
            speech
                .find(&voice, &label)
                .unwrap()
                .unwrap()
                .metadata
                .unwrap()
                .text,
            "x",
            "sobrescribir reemplaza el audio sintetizado"
        );
    }

    /// `persist_locution` guarda solo si la voice conserva la identidad esperada y,
    /// con la política `Fail`, si la etiqueta está libre; un preset se guarda sin
    /// referencia.
    #[test]
    fn persist_locution_checks_identity_and_collision() {
        let dir = temp_dir("persist");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let a = dir.join("a.qvoice");
        let b = dir.join("b.qvoice");
        std::fs::write(&a, test_support::profile_bytes(18)).unwrap();
        std::fs::write(&b, test_support::profile_bytes(19)).unwrap();
        let wav = dir.join("src.wav");
        std::fs::write(&wav, min_wav()).unwrap();
        let conflict = |e: anyhow::Error| e.downcast::<LocutionConflict>().unwrap();

        replace_voice(&voices, &speech, &v("voz"), &a).unwrap();
        let resolved = voices.resolve(&v("voz")).unwrap();
        let saved = persist_locution(
            &voices,
            &speech,
            resolved.as_ref(),
            &v("VOZ"),
            &l("Hola"),
            "Hola",
            &wav,
            CollisionPolicy::Fail,
        )
        .unwrap();
        assert_eq!(
            saved,
            Persisted::Saved(speech.audio_path(&v("voz"), &l("hola")))
        );

        let e = persist_locution(
            &voices,
            &speech,
            resolved.as_ref(),
            &v("voz"),
            &l("hola"),
            "x",
            &wav,
            CollisionPolicy::Fail,
        )
        .unwrap_err();
        assert_eq!(
            conflict(e),
            LocutionConflict::LabelExists {
                voice: v("voz"),
                label: l("hola")
            }
        );
        persist_locution(
            &voices,
            &speech,
            resolved.as_ref(),
            &v("voz"),
            &l("hola"),
            "x",
            &wav,
            CollisionPolicy::Overwrite,
        )
        .unwrap();

        // La voz se re-clona entre la resolución y el guardado: no se escribe.
        std::fs::copy(&b, voices.voice_dir(&v("voz")).join("reference.qvoice")).unwrap();
        let e = persist_locution(
            &voices,
            &speech,
            resolved.as_ref(),
            &v("voz"),
            &l("otra"),
            "x",
            &wav,
            CollisionPolicy::Overwrite,
        )
        .unwrap_err();
        assert_eq!(
            conflict(e),
            LocutionConflict::VoiceChanged { voice: v("voz") }
        );
        assert!(!speech.audio_path(&v("voz"), &l("otra")).exists());

        // Una voz sin referencia se guarda sin ella; esperar una referencia que no
        // tiene es un cambio de voz.
        persist_locution(
            &voices,
            &speech,
            None,
            &v("ana"),
            &l("saludo"),
            "Hola",
            &wav,
            CollisionPolicy::Fail,
        )
        .unwrap();
        let e = persist_locution(
            &voices,
            &speech,
            resolved.as_ref(),
            &v("ana"),
            &l("x"),
            "x",
            &wav,
            CollisionPolicy::Fail,
        )
        .unwrap_err();
        assert!(matches!(conflict(e), LocutionConflict::VoiceChanged { .. }));
    }

    /// La entry se publica con temporal + rename: tras guardar no queda ningún
    /// temporal junto al WAV y la entry es JSON completo.
    #[test]
    fn save_leaves_no_temporary_and_a_complete_entry() {
        let dir = temp_dir("meta_atomic");
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let wav = dir.join("src.wav");
        std::fs::write(&wav, min_wav()).unwrap();
        speech.save(&v("ana"), &l("saludo"), "Hola", &wav).unwrap();
        let mut names: Vec<_> = std::fs::read_dir(speech.voice_dir(&v("ana")))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        assert_eq!(names, vec!["saludo.json", "saludo.wav"]);
        let entry = speech.find(&v("ana"), &l("saludo")).unwrap().unwrap();
        assert_eq!(entry.metadata.unwrap().text, "Hola");
    }

    /// Un fallo al copiar el WAV deja intacto el par anterior: el WAV y el
    /// sidecar siguen siendo los de antes, con su texto y su duración.
    #[test]
    fn save_wav_copy_failure_keeps_the_previous_pair() {
        let dir = temp_dir("save_copy_fail");
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let first = dir.join("primero.wav");
        std::fs::write(&first, min_wav()).unwrap();
        speech
            .save(&v("ana"), &l("saludo"), "texto viejo", &first)
            .unwrap();
        let second = dir.join("segundo.wav");
        std::fs::write(&second, min_wav()).unwrap();
        // Un directorio en la ruta del temporal del WAV hace fallar la copia.
        let final_path = speech.audio_path(&v("ana"), &l("saludo"));
        let wav_tmp = owned_temp_path(&final_path).unwrap();
        std::fs::create_dir_all(&wav_tmp).unwrap();
        let error = speech
            .save(&v("ana"), &l("saludo"), "texto nuevo", &second)
            .unwrap_err();
        assert!(
            error.to_string().contains("segundo.wav") || !error.to_string().is_empty(),
            "{error}"
        );
        let entry = speech.find(&v("ana"), &l("saludo")).unwrap().unwrap();
        let meta = entry.metadata.expect("el sidecar anterior sigue");
        assert_eq!(meta.text, "texto viejo", "el par anterior queda intacto");
        assert!(final_path.is_file(), "el WAV anterior sigue");
        assert!(
            !wav_tmp.is_file(),
            "el temporal del fallo no queda como WAV"
        );
    }

    /// El estado intermedio sin sidecar es un WAV que `list` reporta sin
    /// metadatos, no un fallo.
    #[test]
    fn wav_without_sidecar_lists_without_metadata() {
        let dir = temp_dir("wav_sin_sidecar");
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let src = dir.join("src.wav");
        std::fs::write(&src, min_wav()).unwrap();
        speech.save(&v("ana"), &l("saludo"), "Hola", &src).unwrap();
        std::fs::remove_file(speech.metadata_path(&v("ana"), &l("saludo"))).unwrap();
        let listed = speech.list().unwrap();
        let entry = listed
            .iter()
            .find(|e| e.label == l("saludo"))
            .expect("la locución sigue listada");
        assert!(entry.metadata.is_none(), "sin sidecar no hay metadatos");
    }

    /// Una sobrescritura nunca deja un texto o una duración distintos del WAV:
    /// el sidecar y el WAV publicados son siempre del mismo guardado.
    #[test]
    fn overwrite_never_mixes_text_with_the_wav() {
        let dir = temp_dir("overwrite_mix");
        let speech = SpeechStore::with_base_dir(dir.join("speech"));
        let src = dir.join("src.wav");
        std::fs::write(&src, min_wav()).unwrap();
        speech
            .save(&v("ana"), &l("saludo"), "primero", &src)
            .unwrap();
        speech
            .save(&v("ana"), &l("saludo"), "segundo", &src)
            .unwrap();
        let entry = speech.find(&v("ana"), &l("saludo")).unwrap().unwrap();
        let meta = entry.metadata.expect("el sidecar existe");
        assert_eq!(meta.text, "segundo", "el texto es el del último guardado");
        assert!(
            meta.duration_secs > 0.0,
            "la duración es la del WAV: {}",
            meta.duration_secs
        );
        let names: Vec<_> = std::fs::read_dir(speech.voice_dir(&v("ana")))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names.len(), 2, "solo el par publicado: {names:?}");
    }

    /// La consulta de existencia garantiza la voz de fábrica en una raíz
    /// recién creada, sin necesidad de listar antes; una voz ajena no existe.
    #[test]
    fn exists_guarantees_factory_voices_on_fresh_root() {
        let dir = temp_dir("exists-fresh");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        assert!(
            voices.exists(&v("default")).unwrap(),
            "'default' debe existir"
        );
        assert!(!voices.exists(&v("nadie")).unwrap());
    }

    /// `ensure_initialized` registra la voz de fábrica `default` (clonada, con
    /// `.qvoice`) y `list`/`remove`/`find_reference` reflejan el registro.
    #[test]
    fn ensure_initialized_registers_voices_factory() {
        let dir = temp_dir("factory");
        let voices = VoiceStore::with_base_dir(dir.join("voices"));
        voices.ensure_initialized().unwrap();
        // La voz de fábrica debe existir y llevar su `reference.qvoice`.
        let d = voices.voice_dir(&v("default"));
        assert!(d.is_dir(), "directorio de fábrica 'default' debe existir");
        assert!(
            voices.exists(&v("default")).unwrap(),
            "exists('default') debe ser true"
        );
        // No debe haber WAV de referencia materializado
        assert!(
            !d.join("speech-reference.wav").is_file(),
            "no debe materializar speech-reference.wav para 'default'"
        );
        assert!(
            voices.find_reference(&v("default")).unwrap().is_some(),
            "fábrica 'default' debe tener reference.qvoice"
        );
        assert_eq!(
            voices
                .find_reference(&v("default"))
                .unwrap()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy(),
            "reference.qvoice"
        );
        // Idempotencia: segunda inicialización no borra directorios ni datos de usuario
        let custom_dir = voices.voice_dir(&v("myvoice"));
        std::fs::create_dir_all(&custom_dir).unwrap();
        std::fs::write(
            custom_dir.join("reference.qvoice"),
            test_support::profile_bytes(9),
        )
        .unwrap();
        voices.ensure_initialized().unwrap();
        assert!(
            custom_dir.join("reference.qvoice").is_file(),
            "voz clonada preservada"
        );
        assert!(
            voices.voice_dir(&v("default")).is_dir(),
            "fábrica 'default' preservada tras 2º init"
        );
        // `list` debe ver la fábrica marcada is_factory + la clonada
        let list = voices.list().unwrap();
        let factory_names: Vec<String> = list
            .iter()
            .filter(|e| e.is_factory)
            .map(|e| e.name.to_string())
            .collect();
        assert_eq!(factory_names, vec!["default".to_string()]);
        // La fábrica está protegida contra borrado
        for name in ["default", "DEFAULT"] {
            assert!(
                voices.remove(&v(name)).is_err(),
                "remove('{}') debe fallar (fábrica protegida)",
                name
            );
        }
        // Voz sin qvoice no resuelve como clonada aunque tenga un wav inerte
        let clone_dir = voices.voice_dir(&v("other"));
        std::fs::create_dir_all(&clone_dir).unwrap();
        std::fs::write(clone_dir.join("speech-reference.wav"), b"RIFF").unwrap();
        assert!(
            voices.find_reference(&v("OTHER")).unwrap().is_none(),
            "sin qvoice no resuelve como clonada"
        );
    }

    /// Sobre una raíz nueva, `find_reference("default")` inicializa el almacén
    /// y devuelve el `.qvoice` de fábrica materializado.
    #[test]
    fn find_reference_default_initializes_fresh_root() {
        let dir = temp_dir("find_ref_fresh");
        let voices = VoiceStore::at(dir.join("voices"));
        let path = voices
            .find_reference(&v("default"))
            .unwrap()
            .expect("default debe resolver en una raíz nueva");
        assert!(path.is_file(), "el reference.qvoice debe existir en disco");
    }

    /// Si la base del almacén es un fichero, inicializar es imposible y tanto
    /// `ensure_initialized` como `find_reference` devuelven error.
    #[test]
    fn base_dir_being_a_file_fails_initialization() {
        let dir = temp_dir("base_is_file");
        let base = dir.join("voices");
        std::fs::write(&base, b"no soy un directorio").unwrap();
        let voices = VoiceStore::at(base);
        assert!(voices.ensure_initialized().is_err());
        assert!(voices.find_reference(&v("default")).is_err());
    }

    /// `revision_of("qwen3-tts-0.6b-base")` existe con repo público confirmado y hash
    /// real (40 hex), y `model_snapshot_path` resuelve bajo la raíz de modelos
    /// reubicada.
    #[test]
    fn revision_of_base_exists_and_snapshot_resolves() {
        let _guard = ENV_LOCK.lock().unwrap();
        // Pin debe existir
        let (repo, rev) = ModelStore::revision_of("qwen3-tts-0.6b-base")
            .expect("qwen3-tts-0.6b-base debe estar en MODEL_REVISIONS");
        assert_eq!(repo, "Qwen/Qwen3-TTS-12Hz-0.6B-Base");
        assert_eq!(rev.len(), 40, "commit hash debe ser 40 chars");
        // Snapshot resuelve contra la raíz de modelos reubicada
        let saved = env_guard(&["AVI_CACHE_DIR", "HF_HUB_CACHE", "HF_HOME"]);
        let tmp = temp_dir("base_snapshot");
        std::env::set_var("AVI_CACHE_DIR", tmp.as_os_str());
        std::env::remove_var("HF_HUB_CACHE");
        std::env::remove_var("HF_HOME");
        let store = ModelStore::new().unwrap();
        assert_eq!(models_cache_dir().unwrap(), tmp.join("models"));
        // Un snapshot con solo los configs —el estado que deja una descarga
        // interrumpida, con los ficheros pequeños escritos y los pesos ausentes—
        // no acredita provisión: el contrato del pin exige sus pesos.
        let (repo2, rev2) = ModelStore::revision_of("qwen3-tts-0.6b-base").unwrap();
        let repo_dir = models_cache_dir()
            .unwrap()
            .join(format!("models--{}", repo2.replace('/', "--")));
        let snap = repo_dir.join("snapshots").join(rev2);
        std::fs::create_dir_all(&snap).unwrap();
        std::fs::write(snap.join("config.json"), br#"{"tts_model_type":"base"}"#).unwrap();
        assert!(
            !store.is_provisioned("qwen3-tts-0.6b-base"),
            "sin los pesos del contrato, el snapshot no está provisionado"
        );
        assert!(!store.provisioning_status("qwen3-tts-0.6b-base").unwrap());
        // Con todos los ficheros del contrato, sí lo está.
        let pin = MODEL_REVISIONS
            .iter()
            .find(|p| p.name == "qwen3-tts-0.6b-base")
            .expect("el pin Qwen declara su contrato de ficheros");
        for pattern in pin.files {
            let target = snap.join(pattern);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&target, b"artefacto").unwrap();
        }
        assert!(store.is_provisioned("qwen3-tts-0.6b-base"));
        assert!(store.provisioning_status("qwen3-tts-0.6b-base").unwrap());
        let resolved = store.model_snapshot_path("qwen3-tts-0.6b-base").unwrap();
        assert!(resolved.is_dir());
        env_restore(saved);
    }

    /// El cálculo de SHA256 coincide con el digest conocido de `abc`.
    #[test]
    fn sha256_file_matches_known_digest() {
        let dir = temp_dir("sha256_known");
        let file = dir.join("abc.bin");
        std::fs::write(&file, b"abc").unwrap();
        assert_eq!(
            sha256_file(&file).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// Siembra todos los ficheros de un modelo con contenido propio de cada uno.
    fn seed_whole_model(root: &Path, model_name: &str) {
        let pin = MODEL_REVISIONS
            .iter()
            .find(|pin| pin.name == model_name)
            .unwrap();
        for file in pin.files {
            test_support::seed_model_file(
                root,
                model_name,
                file,
                format!("datos de {file}").as_bytes(),
            );
        }
    }

    /// Servidor local que responde a toda petición con `status` y `body`; devuelve
    /// la URL del recurso.
    async fn serve_body(status: u16, body: &'static [u8]) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("se puede enlazar el servidor local de la prueba");
        let addr = listener
            .local_addr()
            .expect("el servidor local tiene dirección");
        tokio::spawn(async move {
            loop {
                let Ok((mut conn, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while let Ok(read) = conn.read(&mut chunk).await {
                        if read == 0 {
                            break;
                        }
                        request.extend_from_slice(&chunk[..read]);
                        if request.len() > 8192 || request.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    let head = format!(
                        "HTTP/1.1 {status} Estado\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = conn.write_all(head.as_bytes()).await;
                    let _ = conn.write_all(body).await;
                });
            }
        });
        format!("http://{addr}/modelo.onnx")
    }

    /// Observador que acumula las muestras de progreso recibidas.
    #[derive(Default)]
    struct RecordingObserver {
        samples: Mutex<Vec<(u64, u64)>>,
    }

    impl TransferObserver for RecordingObserver {
        fn update(&self, completed: u64, total: u64) {
            self.samples.lock().unwrap().push((completed, total));
        }
    }

    fn test_http_client() -> reqwest::Client {
        download_http_client_with(std::time::Duration::from_secs(5)).unwrap()
    }

    /// Una descarga con la SHA-256 correcta publica el fichero, informa el
    /// progreso hasta el total y no deja temporales.
    #[tokio::test]
    async fn url_download_publishes_a_verified_file() {
        let dir = temp_dir("url_download_ok");
        let url = serve_body(200, b"contenido del modelo").await;
        let dest = dir.join("url").join("modelo").join("hash").join("m.onnx");
        let observer = RecordingObserver::default();
        download_url_file(
            &test_http_client(),
            &url,
            &sha256_hex(b"contenido del modelo"),
            &dest,
            1,
            &observer,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"contenido del modelo");
        let names: Vec<_> = std::fs::read_dir(dest.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "sin temporales: {names:?}");
        let samples = observer.samples.lock().unwrap();
        assert_eq!(samples.first(), Some(&(0, 20)));
        assert_eq!(samples.last(), Some(&(20, 20)));
    }

    /// Una SHA-256 distinta es un fallo de integridad: no se publica nada y el
    /// temporal se borra.
    #[tokio::test]
    async fn url_download_rejects_a_wrong_sha256_and_cleans_up() {
        let dir = temp_dir("url_download_bad_sha");
        let url = serve_body(200, b"contenido del modelo").await;
        let dest = dir.join("m.onnx");
        let err = download_url_file(
            &test_http_client(),
            &url,
            &sha256_hex(b"otro contenido"),
            &dest,
            1,
            &RecordingObserver::default(),
        )
        .await
        .unwrap_err();
        assert_eq!(classify_download_failure(&err), DownloadFailure::Integrity);
        assert!(!dest.exists());
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 0);
    }

    /// Un cuerpo vacío no coincide con la SHA-256 del pin y no deja fichero.
    #[tokio::test]
    async fn url_download_rejects_an_empty_body() {
        let dir = temp_dir("url_download_empty");
        let url = serve_body(200, b"").await;
        let dest = dir.join("m.onnx");
        let err = download_url_file(
            &test_http_client(),
            &url,
            &sha256_hex(b"contenido del modelo"),
            &dest,
            1,
            &RecordingObserver::default(),
        )
        .await
        .unwrap_err();
        assert_eq!(classify_download_failure(&err), DownloadFailure::Integrity);
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 0);
    }

    /// Un 404 se clasifica como rechazo y respeta el fichero previo.
    #[tokio::test]
    async fn url_download_failure_keeps_the_previous_file() {
        let dir = temp_dir("url_download_404");
        let url = serve_body(404, b"").await;
        let dest = dir.join("m.onnx");
        std::fs::write(&dest, b"previo").unwrap();
        let err = download_url_file(
            &test_http_client(),
            &url,
            &sha256_hex(b"contenido del modelo"),
            &dest,
            1,
            &RecordingObserver::default(),
        )
        .await
        .unwrap_err();
        assert_eq!(classify_download_failure(&err), DownloadFailure::Rejected);
        assert_eq!(std::fs::read(&dest).unwrap(), b"previo");
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 1);
    }

    /// Un modelo de origen URL vive bajo `url/<nombre>/<sha256>/`; está
    /// provisionado con su fichero no vacío, y el contenido que no tiene la
    /// SHA-256 del pin no supera la verificación.
    #[test]
    fn url_model_is_provisioned_by_its_file_and_verified_by_sha256() {
        let dir = temp_dir("url_model_store");
        let store = ModelStore::at(dir.to_path_buf());
        let name = avi_shared::paths::SILERO_VAD_MODEL;
        let file = avi_shared::paths::SILERO_VAD_MODEL_FILE;
        assert!(!store.is_provisioned(name));
        let seeded = test_support::seed_model_file(&dir, name, file, b"marker");
        let snapshot = store.model_snapshot_path(name).unwrap();
        assert_eq!(snapshot, seeded.parent().unwrap());
        assert!(snapshot.starts_with(dir.join("url").join(name)));
        assert_eq!(store.model_dir(name), snapshot);
        assert!(store.is_provisioned(name));
        let err = store.verify_integrity(name).unwrap_err();
        assert_eq!(classify_download_failure(&err), DownloadFailure::Integrity);
        std::fs::write(&seeded, b"").unwrap();
        assert!(!store.is_provisioned(name));
        assert!(!store.provisioning_status(name).unwrap());
    }

    /// Un modelo de origen URL no tiene repo ni revisión de HuggingFace.
    #[test]
    fn url_model_has_no_hugging_face_revision() {
        assert!(ModelStore::revision_of(avi_shared::paths::SILERO_VAD_MODEL).is_none());
    }

    /// Un modelo sembrado con la estructura de la caché supera la verificación,
    /// y el snapshot puede ser una copia del blob.
    #[test]
    fn verify_integrity_accepts_a_seeded_model() {
        let dir = temp_dir("verify_ok");
        seed_whole_model(&dir, "opus-mt-tc-big-es-en");
        ModelStore::at(dir.to_path_buf())
            .verify_integrity("opus-mt-tc-big-es-en")
            .unwrap();
    }

    /// Un fichero LFS truncado no coincide con el nombre de su blob.
    #[test]
    fn verify_integrity_detects_a_truncated_lfs_file() {
        let dir = temp_dir("verify_truncated");
        seed_whole_model(&dir, "opus-mt-tc-big-es-en");
        let store = ModelStore::at(dir.to_path_buf());
        let model = store
            .model_snapshot_path("opus-mt-tc-big-es-en")
            .unwrap()
            .join("model.bin");
        std::fs::write(&model, b"datos de").unwrap();
        let err = store.verify_integrity("opus-mt-tc-big-es-en").unwrap_err();
        assert_eq!(classify_download_failure(&err), DownloadFailure::Integrity);
    }

    /// Un fichero pequeño alterado, con la misma longitud, se detecta.
    #[test]
    fn verify_integrity_detects_an_altered_small_file() {
        let dir = temp_dir("verify_altered");
        seed_whole_model(&dir, "opus-mt-tc-big-es-en");
        let store = ModelStore::at(dir.to_path_buf());
        let config = store
            .model_snapshot_path("opus-mt-tc-big-es-en")
            .unwrap()
            .join("config.json");
        let mut bytes = std::fs::read(&config).unwrap();
        bytes[0] ^= 0xff;
        std::fs::write(&config, bytes).unwrap();
        let err = store.verify_integrity("opus-mt-tc-big-es-en").unwrap_err();
        assert_eq!(classify_download_failure(&err), DownloadFailure::Integrity);
    }

    /// Un blob nombrado con el sha1 de git (ficheros no LFS) también acredita
    /// el contenido.
    #[test]
    fn verify_integrity_accepts_a_git_sha1_blob() {
        let dir = temp_dir("verify_sha1");
        seed_whole_model(&dir, "opus-mt-tc-big-es-en");
        let contents = b"datos de config.json";
        let repo_dir = dir.join("models--CristianRojaas--opus-mt-tc-big-es-en-ct2-int8");
        let sha256_name = format!("{:x}", Sha256::digest(contents));
        let mut git = Sha1::new();
        git.update(format!("blob {}\0", contents.len()).as_bytes());
        git.update(contents);
        std::fs::rename(
            repo_dir.join("blobs").join(sha256_name),
            repo_dir.join("blobs").join(format!("{:x}", git.finalize())),
        )
        .unwrap();
        ModelStore::at(dir.to_path_buf())
            .verify_integrity("opus-mt-tc-big-es-en")
            .unwrap();
    }
}
