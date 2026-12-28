# Muestras de formatos de referencia

Estas muestras sirven para probar el clonado de voces con cada formato que el motor de síntesis (`evolutivex-voice-engine`, en la versión que fija `packaging/pins.json`) acepta o rechaza como audio de referencia. Son archivos pequeños versionados: generarlos en cada ejecución haría depender las pruebas de FFmpeg y de su versión.

## Origen

Todas derivan del primer segundo de `assets/audios/Speech Sampler.wav` (grabación estéreo de 48 kHz y 16 bits del repositorio), recortado con `-t 1`. Salvo `sample-stereo-48k.wav`, que conserva el estéreo a 48 kHz, el resto se pasa a mono a 16 kHz para mantener el directorio por debajo de 200 KB.

Se generaron con FFmpeg 9.0.2-essentials_build-www.gyan.dev (el fijado en `packaging/pins.json`, en `ffmpeg-bundle/`).

## Comandos

Con `<ffmpeg>` = `ffmpeg-bundle/ffmpeg.exe` y la fuente `assets/audios/Speech Sampler.wav`:

| Archivo | Comando | Resultado esperado |
|---|---|---|
| `sample.flac` | `<ffmpeg> -i <src> -t 1 -ac 1 -ar 16000 -c:a flac sample.flac` | Aceptado |
| `sample.mp3` | `<ffmpeg> -i <src> -t 1 -ac 1 -ar 16000 -c:a libmp3lame sample.mp3` | Aceptado |
| `sample.ogg` | `<ffmpeg> -i <src> -t 1 -ac 1 -ar 16000 -c:a libvorbis sample.ogg` | Aceptado |
| `sample-aac.m4a` | `<ffmpeg> -i <src> -t 1 -ac 1 -ar 16000 -c:a aac sample-aac.m4a` | Aceptado |
| `sample-alac.m4a` | `<ffmpeg> -i <src> -t 1 -ac 1 -ar 16000 -c:a alac sample-alac.m4a` | Aceptado |
| `sample-stereo-48k.wav` | `<ffmpeg> -i <src> -t 1 -ac 2 -ar 48000 -c:a pcm_u8 sample-stereo-48k.wav` | Aceptado |
| `sample.opus` | `<ffmpeg> -i <src> -t 1 -ac 1 -ar 16000 -c:a libopus sample.opus` | Rechazado |
| `sample-video.mp4` | `<ffmpeg> -i <src> -t 1 -f lavfi -i color=c=black:s=16x16:d=1 -map 0:a -map 1:v -c:v mpeg4 -c:a aac -ac 1 -ar 16000 -shortest sample-video.mp4` | Rechazado |

Notas:

- `sample-stereo-48k.wav` usa PCM de 8 bits (`pcm_u8`) para no duplicar el tamaño del resto; lo que se ejercita es un WAV estéreo a 48 kHz con un formato que no es el de 16 bits habitual.
- `sample-video.mp4` lleva una pista de vídeo (negro de 16×16) además de la de audio AAC: un contenedor con vídeo se rechaza aunque su audio sea válido.
- `sample.opus` es Opus en contenedor Ogg: el motor no admite Opus.

Los casos que se construyen fácilmente en código (0 Hz, WAV truncado, archivo vacío, bytes corruptos) no se versionan como archivos; los crean las pruebas.
