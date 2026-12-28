# El FFmpeg distribuido no lleva la fuente ni los avisos de las bibliotecas que enlaza

| Campo | Valor |
|---|---|
| Estado | abierto |
| Severidad | media |
| Tipo | documentación |
| Componente | empaquetado de FFmpeg (`crates/xtask/src/package.rs`), `SOURCE-OFFER.md`, `THIRD-PARTY-LICENSES.md` |
| Versión detectada | 0.51.0; sigue vigente en 0.53.2 |
| Plataforma | los cuatro targets; la falta de fuente afecta sobre todo a Windows x64 y macOS ARM64 |
| Reproducibilidad | siempre |
| Detectado en | revisión de licencias previa a la beta pública (2026-12-05) |

## Resumen

Cada paquete incluye un ejecutable de FFmpeg compilado por terceros bajo GPL-3.0-or-later, con decenas de bibliotecas enlazadas de forma estática. El proyecto no publica la fuente de esas bibliotecas en Windows ni en macOS: la ofrece por solicitud. Además, en ningún target reproduce sus avisos de licencia. Quien redistribuye un binario GPL asume esas obligaciones, y hoy el proyecto no las cumple por completo.

## Entorno

Paquetes de release `0.53.2` de los cuatro targets (FFmpeg 9.0.2), tal como los produce `cargo xtask package`; el defecto se detectó en `0.51.0` y su sustancia sigue vigente. No depende del sistema operativo del usuario, del daemon ni de los modelos provisionados.

## Precondiciones

Tener los assets de un release (`ai-voice-interconnector-X.Y.Z-<target>.zip`/`.tar.gz`, `SOURCE-OFFER.md` y los assets de fuentes de FFmpeg).

## Pasos para reproducir

1. Leer en `crates/xtask/src/package.rs` la función `ffmpeg_download`: de ella sale el origen del binario de cada target.
2. Leer en `SOURCE-OFFER.md` la sección «FFmpeg» y el apartado «Alcance de las fuentes por plataforma».
3. Ejecutar `ffmpeg -buildconf` con el binario de cada paquete y comparar las bibliotecas habilitadas con `THIRD-PARTY-LICENSES.md`.

## Resultado observado

- **Origen de los binarios** (`ffmpeg_download`):
  - Linux x64 y ARM64: build GPL de BtbN/FFmpeg-Builds.
  - Windows x64: `essentials_build` de GyanD/codexffmpeg.
  - macOS ARM64: build de ffmpeg.martin-riedl.de.
- **Fuente publicada.** En Windows y macOS, `SOURCE-OFFER.md` publica solo el tarball de FFmpeg y la configuración de build. Declara que el proveedor no publica sus scripts y que las bibliotecas enlazadas de forma estática «se ofrecen mediante la solicitud» de un issue, con validez de tres años. En Linux se publican además los scripts de BtbN.
- **Avisos de licencia.** `THIRD-PARTY-LICENSES.md` registra FFmpeg como un único componente GPL-3.0-or-later y no reproduce el aviso de ninguna de las bibliotecas enlazadas: `dav1d`, `libvpx`, `LAME` y `harfbuzz` no aparecen ni una vez.
- **La puerta del corte refleja el hueco como regla.** `ffmpeg_build_scripts_published` (`crates/xtask/src/package.rs`) separa los targets con receta publicada de los que no la tienen, y estos últimos caen en la oferta por solicitud sin que el corte falle.

## Resultado esperado

- **Restricción de licencia de `docs/GOAL.md`.** Las dependencias deben tener licencias compatibles con MPL-2.0: permisivas, o copyleft a nivel de archivo o de biblioteca, como MPL-2.0 o LGPL-2.1+.
- **Fuente correspondiente.** Todo binario de terceros redistribuido debe ir acompañado de su fuente completa, accesible desde el mismo sitio de la descarga: FFmpeg, cada biblioteca enlazada y la receta de build.
- **Avisos.** Deben ir los de cada componente cuya licencia los exige, sea BSD, MIT, Apache o similar.

## Impacto y workaround

- **Quién lo sufre.** No afecta al uso del programa. Afecta a quien distribuye y a quien redistribuye los paquetes.
- **Riesgo.** Un titular de los derechos de FFmpeg o de una biblioteca enlazada puede reclamar el incumplimiento. Si no se subsana, se pierde el derecho a distribuir FFmpeg, y con él `speech denoise` y la entrada de audio y vídeo que depende de él.
- **Subsanación.** La GPLv3 (§8), que la LGPLv3 incorpora, restablece la licencia si el incumplimiento se corrige dentro de los 30 días siguientes al primer aviso.
- **Workaround.** No hay ninguno para el usuario.
- **Exposición.** Existe desde que el paquete incluye FFmpeg y crece con cada release publicado.

## Evidencia

- **Bibliotecas que enlaza BtbN.** Evaluando la función `ffbuild_enabled` de cada script de `BtbN/FFmpeg-Builds` en el commit fijado (`5031c6f1082414e53688d39e521849905071070d`, el de `ffmpeg-builds-autobuild-2026-10-31-12-59.tar.gz` en `packaging/pins.json`), la variante LGPL activa 91 componentes con fuente externa en `win64`, 110 en `linux64` y 109 en `linuxarm64`. La variante GPL, que es la que se usa hoy en Linux, activa además x264, x265, xvid, rubberband, vidstab, frei0r, avisynth y la pila de DVD.
- **Los scripts de BtbN fijan cada dependencia por commit o revisión**, por ejemplo `opus`, `vorbis` y `ogg` por commit de git y `lame` por revisión de SVN. Los descargan en tiempo de build, pero esas fuentes no se archivan en ningún asset.
- **Códecs que necesita el proyecto.** Son seis, y ninguno es exclusivo de GPL: `smoke_ffmpeg` (`crates/xtask/src/package.rs`) exige `libmp3lame`, `libvorbis`, `libopus`, `aac`, `flac` y `pcm_s16le`. `audio_encoding_for` (`crates/denoise/src/ffmpeg_io.rs`) elige entre esos mismos, y `remux_video` copia el vídeo sin recodificarlo.
- **Variantes LGPL disponibles.** BtbN publica en el mismo tag `win64-lgpl`, `linux64-lgpl` y `linuxarm64-lgpl`, que compila con `--enable-version3` y es, por tanto, LGPL-3.0. No publica builds de macOS.

## Análisis de causa

1. **Binarios de terceros sin receta publicada en Windows y macOS** (*confirmada*). El proyecto consume binarios cuya receta no controla, y por eso no puede publicar la fuente correspondiente: no sabe con exactitud qué versión de cada biblioteca enlazaron GyanD y Martin Riedl.
2. **La oferta escrita no basta para binarios descargados** (*probable*; es una interpretación de la licencia, no una opinión legal). La GPLv3 (§6(b)) limita la oferta escrita a binarios entregados en un producto físico. Para una descarga, la vía es §6(d): acceso equivalente a la fuente completa, sin coste adicional. «Solicitar mediante un issue» no es acceso equivalente.
3. **El inventario de licencias solo cubre el grafo de Cargo y los componentes declarados a mano** (*confirmada*). Lo genera `cargo xtask licenses`, y FFmpeg entra como una sola fila, sin desglose de lo que lleva dentro.
4. **La fuente de Linux depende de orígenes externos** (*por verificar*). Los scripts de BtbN reconstruyen la fuente a partir de repositorios de terceros. Si alguno desaparece, la fuente deja de estar disponible.
5. **Lo que no es causa.** El modo de uso no cambia el diagnóstico: FFmpeg se ejecuta como proceso aparte y no se enlaza con el binario Rust, pero la obligación recae igualmente sobre el ejecutable redistribuido.

## Diagnóstico sugerido

La causa está confirmada.

**Corrección decidida: un FFmpeg mínimo propio, con una sola receta para los cuatro targets.**

1. **Receta.** FFmpeg 9.0.2 con `--disable-autodetect`, `--disable-network`, sin `ffplay` ni `ffprobe`, y con solo `--enable-libmp3lame --enable-libopus --enable-libvorbis` además de los codificadores nativos. Las dependencias (`lame`, `opus`, `vorbis` y `ogg`) se fijan por URL y SHA-256. La licencia resultante es LGPL-2.1-or-later.
2. **Pipeline en un repositorio aparte**, con el mismo patrón que `evolutivex-voice-engine`. Compila los cuatro binarios y, en el mismo job, el archivo de fuentes: FFmpeg, las cuatro dependencias, la receta y los registros de `configure`. Publica una release por pin.
3. **Integración en AVI.**
   - `ffmpeg_download` apunta a esa release, y `packaging/pins.json` fija los hashes de los binarios y del archivo de fuentes.
   - Desaparecen `ffmpeg_build_scripts_published`, los assets de configuración de build por target y la oferta por solicitud.
   - `source-offer --check` y la verificación de los assets del Release exigen el archivo de fuentes.
   - El número de assets del Release pasa de 13 a 11.
4. **Licencias.** `THIRD-PARTY-LICENSES.md` recoge FFmpeg y `lame` como LGPL y `opus`, `vorbis` y `ogg` como BSD, con sus avisos. Se reescribe `SOURCE-OFFER.md`.

Antes del plan hay que validar fuera del repositorio:
- que la receta compila en los cuatro targets: Linux con la ABI de glibc 2.28, Windows con mingw cruzado y macOS nativo;
- que pasa `smoke_ffmpeg`;
- que `speech denoise` con audio y vídeo da un resultado equivalente al del FFmpeg actual;
- que `verify_ffmpeg` acepta la cadena de versión;
- cuánto miden el binario y el archivo de fuentes.

**Alternativa descartada: BtbN LGPL en Windows y Linux, y una receta propia solo en macOS.** Abarata el cambio de binarios, pero obliga a publicar la fuente y los avisos de entre 91 y 110 componentes por target, a revisar sus licencias en cada subida de BtbN y a mantener dos mecanismos. Además incluye la receta de macOS, que es la parte más laboriosa de la corrección elegida.

**Decisión de calendario.** No bloquea la beta pública: el defecto ya existe en `0.51.0`, es subsanable y su probabilidad es baja. Se aborda en cuanto se cumpla la primera de estas condiciones:
1. antes de cortar la versión 1.0;
2. antes de enviar el paquete a un catálogo que revise licencias, como Homebrew core o winget;
3. de inmediato, si llega una solicitud de fuente por el canal de `SOURCE-OFFER.md` o un aviso de un titular de derechos. Desde ese momento corre el plazo de 30 días de subsanación.

## Criterio de aceptación

- Los cuatro paquetes llevan un FFmpeg producido por la receta propia, con licencia LGPL-2.1-or-later.
- Cada release publica el archivo de fuentes de FFmpeg verificado contra su SHA-256 fijado en `packaging/pins.json`.
- `SOURCE-OFFER.md` no contiene ninguna oferta por solicitud para FFmpeg.
- `THIRD-PARTY-LICENSES.md` reproduce los avisos de FFmpeg, `lame`, `opus`, `vorbis` y `ogg`.
- Prueba de regresión: `source-offer --check` y la verificación de los assets del Release fallan si un target distribuye un FFmpeg sin su archivo de fuentes, y `smoke_ffmpeg` sigue exigiendo los seis codificadores.

## Relacionados

- `docs/GOAL.md`, restricción «Licencia».
- `SOURCE-OFFER.md`, sección «FFmpeg».
- `THIRD-PARTY-LICENSES.md`, entrada de FFmpeg.
- `docs/RELEASING.md`, contrato de los assets del Release.
