// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Módulo `ffmpeg_io.rs` — localización de ffmpeg, probe, extract, egresión de medios y verificación ligera.

use crate::errors::E;
use regex::Regex;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Clasificación canónica del medio de entrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    Video,
    Audio,
}

/// Resultado del análisis probe con ffmpeg de un medio con audio.
#[derive(Debug, Clone)]
pub struct ProbeResult {
    pub duration: f64,
    pub stream_kind: StreamKind,
}

/// Resuelve el FFmpeg integrado en el mismo directorio que el ejecutable de
/// AVI. No consulta `PATH` ni acepta una ruta alternativa: si falta, la
/// capacidad de archivos no está disponible y hay que reinstalar.
pub fn find_bundled_ffmpeg() -> Result<PathBuf, E> {
    let dir = avi_shared::paths::program_dir().map_err(|e| {
        E::EFfmpegNotFound(format!(
            "No se pudo determinar el directorio del programa para localizar FFmpeg: {e}"
        ))
    })?;
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let path = dir.join(name);
    if path.is_file() {
        Ok(path)
    } else {
        Err(E::EFfmpegNotFound(format!(
            "FFmpeg integrado no encontrado en {}. Reinstala ai-voice-interconnector para recuperar el paquete completo.",
            path.display()
        )))
    }
}

/// Versión mayor mínima de FFmpeg que el producto admite: por debajo de ella
/// faltan filtros y codificadores de la matriz de egresión.
const MIN_FFMPEG_MAJOR: u32 = 6;

/// Devuelve la versión mayor que declara la primera línea de `ffmpeg -version`,
/// o `None` si esa línea no declara ninguna versión reconocible.
///
/// Acepta las formas que imprimen los artefactos que el paquete distribuye:
///
/// - **Número de release desnudo**, como `ffmpeg version 9.0.2` (macOS) y
///   `ffmpeg version 9.0.2-full_build-www.gyan.dev` (Windows).
/// - **Prefijo de `git describe`**, como
///   `ffmpeg version n9.0.2-39-g7adfbe40dc-20261031` (Linux). El build de BtbN
///   nombra su versión con la salida de `git describe` sobre el tag de release:
///   la `n` precede al número, y el resto cuenta los commits desde ese tag y
///   resume el compromiso. El número de release sigue siendo el que abre la
///   cadena, así que la `n` es el único añadido que hay que admitir.
/// - **Build sin release**, `N-<n>` o `git-<fecha>-<commit>`: no declara número
///   porque sale de un commit intermedio, y se acepta como build reciente
///   devolviendo [`MIN_FFMPEG_MAJOR`].
fn version_major(first_line: &str) -> Option<u32> {
    let re_ver = Regex::new(r"ffmpeg version n?(\d+)\.").unwrap();
    if let Some(major) = re_ver
        .captures(first_line)
        .and_then(|caps| caps.get(1))
        .and_then(|major_str| major_str.as_str().parse::<u32>().ok())
    {
        return Some(major);
    }
    // Los builds nightly no declaran número de release y solo salen de commits
    // posteriores a la versión mínima que el producto admite.
    if first_line.contains("ffmpeg version N-") || first_line.contains("ffmpeg version git-") {
        return Some(MIN_FFMPEG_MAJOR);
    }
    None
}

/// Verifica que `ffmpeg` sea versión 6+ mediante `ffmpeg -version`. Acepta los
/// artefactos que el paquete distribuye en las tres plataformas, cuya línea de
/// versión reconoce `version_major`.
pub fn verify_ffmpeg(ffmpeg: &Path) -> Result<String, E> {
    let output = Command::new(ffmpeg)
        .arg("-version")
        .output()
        .map_err(|e| E::EFfmpegNotFound(format!("No se pudo ejecutar ffmpeg: {}", e)))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let first_line = stdout.lines().next().unwrap_or("");

    match version_major(first_line) {
        Some(major) if major >= MIN_FFMPEG_MAJOR => Ok(first_line.to_string()),
        Some(major) => Err(E::EFfmpegNotFound(format!(
            "ffmpeg versión {} no soportada (se requiere versión 6+). Reinstala ai-voice-interconnector para recuperar el FFmpeg verificado del paquete.",
            major
        ))),
        None => Err(E::EFfmpegNotFound(format!(
            "No se pudo determinar versión de ffmpeg (se requiere 6+): {}. Reinstala ai-voice-interconnector para recuperar el FFmpeg verificado del paquete.",
            first_line
        ))),
    }
}

/// Detecta un stream de video real: ignora las carátulas adjuntas (`attached pic`),
/// que acompañan a algunos audios y no convierten el medio en video.
fn has_real_video_stream(stderr: &str) -> bool {
    stderr.lines().any(|line| {
        line.contains("Video:") && !line.contains("attached pic") && !line.contains("attached_pic")
    })
}

fn is_mov_mp4(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "mp4" | "mov" | "m4v" | "m4a" | "3gp" | "3g2" | "mj2"
    )
}

/// Duración en segundos que `ffmpeg -i` declara para un contenedor, si la declara.
fn container_duration(stderr: &str) -> Option<f64> {
    let pattern = Regex::new(r"Duration:\s*(\d+):(\d+):(\d+(?:\.\d+)?)").unwrap();
    let captures = pattern.captures(stderr)?;
    let part = |index: usize| -> f64 {
        captures
            .get(index)
            .map_or(0.0, |m| m.as_str().parse().unwrap_or(0.0))
    };
    Some(part(1) * 3600.0 + part(2) * 60.0 + part(3))
}

/// Analiza el contenedor de entrada mediante `ffmpeg -hide_banner -i`. Falla si el
/// medio no tiene audio.
pub fn probe(ffmpeg: &Path, input: &Path) -> Result<ProbeResult, E> {
    if !input.exists() {
        return Err(E::EInvalidInput(format!(
            "Archivo no encontrado: {}",
            input.display()
        )));
    }

    let meta = std::fs::metadata(input).map_err(E::EIo)?;
    if meta.len() == 0 {
        return Err(E::EInvalidInput(format!(
            "El archivo tiene 0 bytes: {}",
            input.display()
        )));
    }

    let mut cmd = Command::new(ffmpeg);
    cmd.arg("-hide_banner");
    if is_mov_mp4(input) {
        cmd.arg("-ignore_editlist").arg("1");
    }
    cmd.arg("-i").arg(input);

    let output = cmd
        .output()
        .map_err(|e| E::EFfmpegFailed(format!("Error ejecutando probe: {}", e)))?;

    let stderr = String::from_utf8_lossy(&output.stderr).to_string();

    let has_video = has_real_video_stream(&stderr);
    if !stderr.contains("Audio:") {
        return Err(if has_video {
            E::ENoAudio
        } else {
            E::EInvalidInput(format!(
                "El archivo {} está dañado o no es un audio ni un video reconocible.",
                input.display()
            ))
        });
    }

    Ok(ProbeResult {
        duration: container_duration(&stderr).unwrap_or(0.0),
        stream_kind: if has_video {
            StreamKind::Video
        } else {
            StreamKind::Audio
        },
    })
}

/// Extrae la primera pista de audio a WAV 48kHz PCM16 con todos sus canales:
/// `ffmpeg -y -v error -i IN -map 0:a:0 -vn -ar 48000 -sample_fmt s16 TMP.in.wav`
///
/// `-sample_fmt s16` es obligatorio: sin él FFmpeg puede emitir `flt` (32-bit float)
/// cuando el contenedor de entrada lo sugiere, lo que causaría un fallo silencioso
/// en `WavReader::samples::<i16>()` o datos incorrectos en la limpieza.
pub fn extract_audio48k(ffmpeg: &Path, input: &Path, tmp_wav: &Path) -> Result<(), E> {
    let mut cmd = Command::new(ffmpeg);
    cmd.arg("-y").arg("-v").arg("error");
    if is_mov_mp4(input) {
        cmd.arg("-ignore_editlist").arg("1");
    }
    cmd.arg("-i")
        .arg(input)
        .arg("-map")
        .arg("0:a:0")
        .arg("-vn")
        .arg("-ar")
        .arg("48000")
        .arg("-sample_fmt")
        .arg("s16")
        .arg(tmp_wav);

    let status = cmd
        .status()
        .map_err(|e| E::EFfmpegFailed(format!("Fallo al ejecutar extracción ffmpeg: {}", e)))?;

    if !status.success() {
        return Err(E::EFfmpegFailed(format!(
            "ffmpeg falló al extraer audio de {}",
            input.display()
        )));
    }

    Ok(())
}

/// Remuxa el video original con el audio procesado a AAC y ajustado de volumen:
/// `ffmpeg -y -v error -i IN -i TMP.out.wav -map 0:v:0 -map 1:a:0 -c:v copy -c:a aac -ar 48000 -b:a 320k -af loudnorm=… -t <dur_video> OUT.part.mp4`
pub fn remux_video(
    ffmpeg: &Path,
    input_video: &Path,
    clean_wav: &Path,
    out_part: &Path,
    dur_video: f64,
) -> Result<(), E> {
    let dur_str = format!("{:.3}", dur_video);
    let encoding = audio_encoding_for(out_part)?;

    let mut cmd = Command::new(ffmpeg);
    cmd.arg("-y").arg("-v").arg("error");
    if is_mov_mp4(input_video) {
        cmd.arg("-ignore_editlist").arg("1");
    }
    cmd.arg("-i")
        .arg(input_video)
        .arg("-i")
        .arg(clean_wav)
        .arg("-map")
        .arg("0:v:0")
        .arg("-map")
        .arg("1:a:0")
        .arg("-c:v")
        .arg("copy");
    encoding.add_args(&mut cmd);
    cmd.arg("-t").arg(&dur_str).arg(out_part);

    let status = cmd
        .status()
        .map_err(|e| E::EFfmpegFailed(format!("Fallo al ejecutar remux ffmpeg: {}", e)))?;

    if !status.success() {
        return Err(E::EFfmpegFailed(format!(
            "ffmpeg falló en remux para {}",
            out_part.display()
        )));
    }

    Ok(())
}

/// Ajuste de volumen de toda salida: hacia −16 LUFS, el nivel habitual de la voz
/// en la web, con picos de −1,5 dBTP como máximo.
const LOUDNESS_FILTER: &str = "loudnorm=I=-16.0:TP=-1.5:LRA=11";

/// Códec de audio de una salida y su bitrate en kbps, que no lleva si es sin
/// pérdida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AudioEncoding {
    codec: &'static str,
    kbps: Option<u32>,
}

impl AudioEncoding {
    fn add_args(self, cmd: &mut Command) {
        // `loudnorm` trabaja a 192 kHz: se fija la salida a 48 kHz en todos los
        // formatos para no alterar la tasa del WAV de trabajo ni romper códecs que
        // no admiten esa tasa (Vorbis) o degradan el bitrate (AAC).
        cmd.args(["-c:a", self.codec, "-ar", "48000", "-af", LOUDNESS_FILTER]);
        if let Some(kbps) = self.kbps {
            cmd.arg("-b:a").arg(format!("{kbps}k"));
        }
    }
}

/// Códec y bitrate de `output` según su extensión, que es lo único que decide el
/// formato de salida.
pub(crate) fn audio_encoding_for(output: &Path) -> Result<AudioEncoding, E> {
    let ext = lowercase_extension(output);
    let (codec, kbps) = match ext.as_str() {
        "wav" => ("pcm_s16le", None),
        "flac" => ("flac", None),
        "mp3" => ("libmp3lame", Some(320)),
        "m4a" | "aac" | "mp4" | "mov" => ("aac", Some(320)),
        "ogg" => ("libvorbis", Some(192)),
        "opus" => ("libopus", Some(256)),
        _ => {
            return Err(E::EInvalidInput(format!(
                "Extensión de salida de audio no soportada: '{ext}'"
            )))
        }
    };
    Ok(AudioEncoding { codec, kbps })
}

fn lowercase_extension(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

/// Empaqueta el audio limpio preservando el contenedor pedido por la extensión
/// de `out_part`, con metadatos del medio original cuando el contenedor lo permite.
pub fn encode_audio(
    ffmpeg: &Path,
    input: &Path,
    clean_wav: &Path,
    out_part: &Path,
) -> Result<(), E> {
    let encoding = audio_encoding_for(out_part)?;

    let mut cmd = Command::new(ffmpeg);
    cmd.arg("-y").arg("-v").arg("error");

    if lowercase_extension(out_part) == "wav" {
        // Escritura PCM16 sin pérdida desde el WAV limpio del DSP.
        cmd.arg("-i").arg(clean_wav);
    } else {
        // Se abre el medio original para heredar sus metadatos de contenedor.
        if is_mov_mp4(input) {
            cmd.arg("-ignore_editlist").arg("1");
        }
        cmd.arg("-i")
            .arg(input)
            .arg("-i")
            .arg(clean_wav)
            .arg("-map")
            .arg("1:a:0")
            .arg("-map_metadata")
            .arg("0");
    }

    encoding.add_args(&mut cmd);
    cmd.arg(out_part);

    let status = cmd
        .status()
        .map_err(|e| E::EFfmpegFailed(format!("Fallo al ejecutar egresión de audio: {}", e)))?;

    if !status.success() {
        return Err(E::EFfmpegFailed(format!(
            "ffmpeg falló al empaquetar audio para {}",
            out_part.display()
        )));
    }

    Ok(())
}

/// Orquesta la egresión según el tipo de medio de entrada.
pub fn egress_file(
    ffmpeg: &Path,
    kind: StreamKind,
    input: &Path,
    clean_wav: &Path,
    out_part: &Path,
    duration: f64,
) -> Result<(), E> {
    match kind {
        StreamKind::Video => remux_video(ffmpeg, input, clean_wav, out_part, duration),
        StreamKind::Audio => encode_audio(ffmpeg, input, clean_wav, out_part),
    }
}

/// Verificación ligera runtime: OUT existe >0B + duración ±0.5s + stream Audio presente.
/// Solo exige stream de video cuando el medio es `StreamKind::Video`.
pub fn verify_output_lightweight(
    ffmpeg: &Path,
    out_file: &Path,
    expected_dur: f64,
    kind: StreamKind,
) -> Result<bool, E> {
    if !out_file.exists() {
        return Ok(false);
    }
    let meta = std::fs::metadata(out_file).map_err(E::EIo)?;
    if meta.len() == 0 {
        return Ok(false);
    }

    let output = Command::new(ffmpeg)
        .arg("-hide_banner")
        .arg("-i")
        .arg(out_file)
        .output()
        .map_err(|e| E::EFfmpegFailed(format!("Error verificando salida: {}", e)))?;

    let stderr = String::from_utf8_lossy(&output.stderr);
    if !stderr.contains("Audio:") {
        return Ok(false);
    }

    if kind == StreamKind::Video && !stderr.contains("Video:") {
        return Ok(false);
    }

    Ok(container_duration(&stderr).is_none_or(|actual| (actual - expected_dur).abs() <= 0.5))
}

#[cfg(test)]
mod tests {
    use super::{
        audio_encoding_for, container_duration, has_real_video_stream, version_major,
        MIN_FFMPEG_MAJOR,
    };
    use std::path::Path;

    /// La duración sale de la línea que imprime `ffmpeg -i`.
    #[test]
    fn test_container_duration() {
        assert_eq!(
            container_duration("  Duration: 01:02:03.50, start: 0.0"),
            Some(3723.5)
        );
        assert_eq!(container_duration("Duration: N/A"), None);
    }

    #[test]
    fn test_version_major_recognizes_every_bundled_artifact() {
        // Windows: release desnudo con el sufijo del build de Gyan.
        assert_eq!(
            version_major(
                "ffmpeg version 9.0.2-essentials_build-www.gyan.dev Copyright (c) 2000-2026 the FFmpeg developers"
            ),
            Some(9)
        );
        // Linux: el build de BtbN publica la salida de `git describe` del tag.
        assert_eq!(
            version_major(
                "ffmpeg version n9.0.2-39-g7adfbe40dc-20261031 Copyright (c) 2000-2026 the FFmpeg developers"
            ),
            Some(9)
        );
        // macOS: release desnudo.
        assert_eq!(
            version_major("ffmpeg version 9.0.2 Copyright (c) 2000-2026 the FFmpeg developers"),
            Some(9)
        );
    }

    #[test]
    fn test_version_major_accepts_builds_without_release() {
        assert_eq!(
            version_major(
                "ffmpeg version git-2020-01-01-abc1234 Copyright (c) 2000-2020 the FFmpeg developers"
            ),
            Some(MIN_FFMPEG_MAJOR)
        );
    }

    #[test]
    fn test_version_major_reports_outdated_version_to_reject_it() {
        // Por debajo del mínimo se reconoce el número para poder rechazarlo
        // nombrándolo, en vez de responder que la versión es indescifrable.
        assert_eq!(
            version_major("ffmpeg version 5.1.4 Copyright (c) 2000-2023 the FFmpeg developers"),
            Some(5)
        );
    }

    #[test]
    fn test_version_major_ignores_unrecognizable_line() {
        assert_eq!(version_major("FFmpeg developers"), None);
        assert_eq!(version_major(""), None);
    }

    /// El formato de salida depende solo de la extensión, en mayúsculas o
    /// minúsculas; los formatos sin pérdida no llevan bitrate.
    #[test]
    fn test_audio_encoding_follows_the_extension() {
        for (name, codec, kbps) in [
            ("a.wav", "pcm_s16le", None),
            ("a.flac", "flac", None),
            ("a.mp3", "libmp3lame", Some(320)),
            ("a.m4a", "aac", Some(320)),
            ("a.aac", "aac", Some(320)),
            ("a.MP4", "aac", Some(320)),
            ("a.ogg", "libvorbis", Some(192)),
            ("a.opus", "libopus", Some(256)),
        ] {
            let encoding = audio_encoding_for(Path::new(name)).unwrap();
            assert_eq!((encoding.codec, encoding.kbps), (codec, kbps), "{name}");
        }
        assert!(audio_encoding_for(Path::new("a.mkv")).is_err());
        assert!(audio_encoding_for(Path::new("sin_extension")).is_err());
    }

    #[test]
    fn test_attached_picture_is_not_a_video_stream() {
        let audio_with_cover = "  Stream #0:0: Audio: mp3, 48000 Hz, stereo\n  Stream #0:1: Video: mjpeg (attached pic), yuvj420p, 600x600";
        assert!(!has_real_video_stream(audio_with_cover));

        let audio_only = "  Stream #0:0: Audio: pcm_s16le, 48000 Hz, mono";
        assert!(!has_real_video_stream(audio_only));

        let real_video = "  Stream #0:0: Video: h264, yuv420p, 1920x1080\n  Stream #0:1: Audio: aac, 48000 Hz, stereo";
        assert!(has_real_video_stream(real_video));
    }
}
