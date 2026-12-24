# Disponibilidad del código fuente (MPL-2.0 §3.2)

**AI Voice-InterConnector 0.53.2** se distribuye bajo la licencia
**MPL-2.0** (ver `LICENSE`). Conforme a la sección 3.2 de la MPL-2.0,
el código fuente correspondiente a esta versión exacta está disponible en:

- **Código fuente (tarball del tag):**
  <https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/archive/refs/tags/v0.53.2.tar.gz>
- **Release v0.53.2 (artefactos y notas):**
  <https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/tag/v0.53.2>
- **Repositorio:** <https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector>

Las atribuciones de las dependencias redistribuidas están en
`THIRD-PARTY-LICENSES.md`, junto a este archivo. Los pesos de los modelos no se
empaquetan en el binario: se descargan con `setup` y conservan sus licencias:
Qwen3-TTS (Base) y DPDFNet, Apache-2.0; Parakeet TDT 0.6B v3
(ONNX) y los derivados int8 de OPUS-MT tc-big, CC-BY-4.0; Silero VAD v6.3, MIT.

## Crates de terceros bajo MPL-2.0

El binario enlaza estos crates de terceros, también bajo MPL-2.0; su código fuente exacto se publica en crates.io:

- `audio_thread_priority` 0.35.1: <https://crates.io/crates/audio_thread_priority/0.35.1>
- `colored` 3.1.1: <https://crates.io/crates/colored/3.1.1>
- `option-ext` 0.2.0: <https://crates.io/crates/option-ext/0.2.0>
- `symphonia` 0.6.1: <https://crates.io/crates/symphonia/0.6.1>
- `symphonia-bundle-flac` 0.6.1: <https://crates.io/crates/symphonia-bundle-flac/0.6.1>
- `symphonia-bundle-mp3` 0.6.1: <https://crates.io/crates/symphonia-bundle-mp3/0.6.1>
- `symphonia-codec-aac` 0.6.1: <https://crates.io/crates/symphonia-codec-aac/0.6.1>
- `symphonia-codec-alac` 0.6.1: <https://crates.io/crates/symphonia-codec-alac/0.6.1>
- `symphonia-codec-pcm` 0.6.1: <https://crates.io/crates/symphonia-codec-pcm/0.6.1>
- `symphonia-codec-vorbis` 0.6.1: <https://crates.io/crates/symphonia-codec-vorbis/0.6.1>
- `symphonia-common` 0.6.1: <https://crates.io/crates/symphonia-common/0.6.1>
- `symphonia-core` 0.6.1: <https://crates.io/crates/symphonia-core/0.6.1>
- `symphonia-format-isomp4` 0.6.1: <https://crates.io/crates/symphonia-format-isomp4/0.6.1>
- `symphonia-format-ogg` 0.6.1: <https://crates.io/crates/symphonia-format-ogg/0.6.1>
- `symphonia-format-riff` 0.6.1: <https://crates.io/crates/symphonia-format-riff/0.6.1>
- `symphonia-metadata` 0.6.1: <https://crates.io/crates/symphonia-metadata/0.6.1>

## FFmpeg 9.0.2

El paquete incluye **FFmpeg 9.0.2** como ejecutable independiente: la
aplicación lo invoca como proceso y no lo enlaza con el binario principal. Los
builds distribuidos son GPL-3.0-or-later. Su código fuente correspondiente está
disponible en estos assets del release v0.53.2, verificados contra los
hashes fijados en `packaging/pins.json`:

- `ffmpeg-9.0.2.tar.xz`: <https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/download/v0.53.2/ffmpeg-9.0.2.tar.xz>
- `ffmpeg-builds-autobuild-2026-10-31-12-59.tar.gz`: <https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/download/v0.53.2/ffmpeg-builds-autobuild-2026-10-31-12-59.tar.gz>

Los binarios proceden de estos builds (Linux: build `n9.0.2-39-g7adfbe40dc` del
release `autobuild-2026-10-31-12-59` de BtbN):

- macOS ARM64: <https://ffmpeg.martin-riedl.de/download/macos/arm64/1789931890_9.0.2/ffmpeg.zip>
- Linux ARM64: <https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-10-31-12-59/ffmpeg-n9.0.2-39-g7adfbe40dc-linuxarm64-gpl-9.0.tar.xz>
- Windows x64: <https://github.com/GyanD/codexffmpeg/releases/download/9.0.2/ffmpeg-9.0.2-essentials_build.zip>
- Linux x64: <https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-10-31-12-59/ffmpeg-n9.0.2-39-g7adfbe40dc-linux64-gpl-9.0.tar.xz>

La configuración con la que se compiló cada binario figura en estos assets del
mismo release:

- `ffmpeg-9.0.2-buildconf-aarch64-apple-darwin.txt`: <https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/download/v0.53.2/ffmpeg-9.0.2-buildconf-aarch64-apple-darwin.txt>
- `ffmpeg-9.0.2-buildconf-aarch64-unknown-linux-gnu.txt`: <https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/download/v0.53.2/ffmpeg-9.0.2-buildconf-aarch64-unknown-linux-gnu.txt>
- `ffmpeg-9.0.2-buildconf-x86_64-pc-windows-msvc.txt`: <https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/download/v0.53.2/ffmpeg-9.0.2-buildconf-x86_64-pc-windows-msvc.txt>
- `ffmpeg-9.0.2-buildconf-x86_64-unknown-linux-gnu.txt`: <https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/download/v0.53.2/ffmpeg-9.0.2-buildconf-x86_64-unknown-linux-gnu.txt>

Alcance de las fuentes por plataforma:

- macOS ARM64: el tarball upstream y la configuración de build como assets de este release. El proveedor del binario no publica sus scripts de build, y las bibliotecas que ese binario enlaza de forma estática no forman parte de estos assets: se ofrecen mediante la solicitud descrita al final de este documento.
- Linux ARM64: el tarball upstream, los scripts de build del compilador y la configuración de build, todos como assets de este release.
- Windows x64: el tarball upstream y la configuración de build como assets de este release. El proveedor del binario no publica sus scripts de build, y las bibliotecas que ese binario enlaza de forma estática no forman parte de estos assets: se ofrecen mediante la solicitud descrita al final de este documento.
- Linux x64: el tarball upstream, los scripts de build del compilador y la configuración de build, todos como assets de este release.

## qwen-tts-engine 2.1.2

El paquete incluye el motor de síntesis de voz **qwen-tts-engine
2.1.2** (`qwen_tts`) como ejecutable independiente bajo **MPL-2.0**:
la aplicación lo invoca como proceso. Su código fuente correspondiente está
disponible en:

- **Tag del repositorio:** <https://github.com/CristianRojas-SoftwareEngineer/qwen-tts-engine/tree/v2.1.2>
- **Archivo de fuentes de la release:**
  <https://github.com/CristianRojas-SoftwareEngineer/qwen-tts-engine/releases/download/v2.1.2/qwen-tts-engine-v2.1.2-src.tar.gz>,
  con SHA-256 `39da4b267bbdf02532dc50edea3dd878e9fed546af3bc901fdde6418ab0454c2` (fijado en `packaging/pins.json`)

Su `LICENSE`, su `NOTICE` y su `THIRD-PARTY-LICENSES.md` se reproducen en
`THIRD-PARTY-LICENSES.md`.

## Solicitud del código fuente

Si necesitas el árbol de fuentes exacto de un build, incluidas las bibliotecas
que enlaza, o recibiste este binario sin acceso a las URLs anteriores, solicítalo
abriendo un issue en <https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/issues>. La oferta se mantiene
durante al menos tres años desde la entrega del binario.
