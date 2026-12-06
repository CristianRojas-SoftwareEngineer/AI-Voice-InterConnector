#!/bin/sh
# This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
# If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Copyright (c) 2026 Cristián Rojas Arredondo.
# SPDX-License-Identifier: MPL-2.0

# Bootstrap de primera instalación de ai-voice-interconnector (Linux y macOS).
# Comprueba 512 MiB antes de descargar y clasifica fallos locales como io_error.
#
# Uso con la última versión:
#   curl -fsSL https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/latest/download/install.sh | sh
# Uso con opciones (como archivo o tras `sh -s --`):
#   curl -fsSL <url> | sh -s -- --version 0.24.0 --no-setup --yes
#
# Flujo: detecta el target, resuelve la versión, crea un directorio temporal
# propio bajo el temporal del sistema, comprueba su espacio libre antes de descargar,
# descarga por HTTPS y verifica el hash con comparación exacta,
# comprueba que el binario arranca y delega en `self install`. Sin `--check`:
# con el binario instalado se usa `self update --check`. El PATH, los modelos y
# las rutas de estado los decide `self install`, no este script.
#
# Todo el flujo vive en `main`, que se invoca en la última línea: con
# `curl | sh`, una descarga cortada antes de esa línea no ejecuta nada.
# La descarga exige `curl`: solo él permite limitar también las redirecciones a
# HTTPS (`--proto '=https'`).

set -eu
umask 077

repo="CristianRojas-SoftwareEngineer/AI-Voice-InterConnector"
app="ai-voice-interconnector"

# Versión estampada al publicar el release (la sustituye la automatización de
# publicación, una sola vez).
stamped_version="__AVI_STAMPED_VERSION__"

log() { printf '%s\n' "$*" >&2; }
fail() { log "ERROR: $1"; exit "${2:-1}"; }
have() { command -v "$1" >/dev/null 2>&1; }

# Mínimo de 512 MiB, igual al de `install.ps1` y comprobado por `xtask`.
MIN_FREE_BYTES=$((512 * 1024 * 1024))

# KiB disponibles en el sistema de archivos del camino existente más cercano a
# $1. `df -Pk` (POSIX) los deja en la cuarta columna de la segunda línea.
free_kib() { # $1=directorio
    free_path="$1"
    while [ ! -d "$free_path" ]; do
        free_path="${free_path%/*}"
        [ -n "$free_path" ] || free_path=/
    done
    df -Pk "$free_path" 2>/dev/null | awk 'NR==2 { print $4; exit }'
}

# Comprueba antes de descargar que el volumen temporal tiene el mínimo aprobado.
# Si `df` falta o no responde, la escritura conserva su propio diagnóstico.
check_free_space() { # $1=directorio temporal
    free="$(free_kib "$1" || true)"
    case "$free" in ''|*[!0-9]*) return 0 ;; esac
    needed_kib=$((MIN_FREE_BYTES / 1024))
    [ "$free" -ge "$needed_kib" ] || fail "[io_error] no hay espacio suficiente en $1: hacen falta 512 MiB y hay ${free} KiB libres. Fija TMPDIR a un volumen con espacio o libera espacio y repite."
}

print_help() {
    cat >&2 <<'EOF'
Uso: install.sh [--version X.Y.Z] [--no-setup] [--no-modify-path] [--yes]
Variables equivalentes: AVI_VERSION, AVI_NO_SETUP=1, AVI_NO_MODIFY_PATH=1,
AVI_YES=1, AVI_DOWNLOAD_BASE_URL. Sin --check: usa `self update --check`.
EOF
}

# Descarga $1 en $2. Devuelve 0 si descarga, 2 ante un 404 (la versión o el
# archivo no existe), 3 si curl no pudo escribir el archivo (su código 23) y 1
# ante cualquier otro fallo (sin red, 5xx o el 403 del límite de peticiones de
# GitHub). Con `-f`, curl falla ante un estado >= 400 y aun así escribe el código
# de la última respuesta (000 sin respuesta).
fetch() { # $1=url, $2=destino
    status="$(curl -fsSL --proto '=https' --tlsv1.2 -o "$2" -w '%{http_code}' "$1")"
    fetch_code=$?
    [ "$fetch_code" -eq 0 ] && return 0
    [ "$status" = "404" ] && return 2
    [ "$fetch_code" -eq 23 ] && return 3
    return 1
}

# Termina con el `reason` del fallo de una descarga del release: un 404 no se
# resuelve reintentando (release_unavailable); un fallo de escritura es del
# volumen, no de la red (io_error); el resto sí puede resolverse reintentando
# (network_error).
download_failed() { # $1=código de fetch, $2=archivo
    [ "$1" -eq 2 ] && fail "[release_unavailable] la versión $version no existe o no publica $2 (404). Comprueba la versión pedida."
    [ "$1" -eq 3 ] && fail "[io_error] no se pudo escribir $2 en el temporal; comprueba el espacio, la cuota y los permisos de TMPDIR y repite."
    fail "[network_error] descarga fallida: $2."
}

# Última estable sin API REST: se sigue la redirección de releases/latest.
resolve_latest_redirect() {
    effective="$(curl -fsSL -o /dev/null -w '%{url_effective}' --proto '=https' --tlsv1.2 "https://github.com/$repo/releases/latest" 2>/dev/null || true)"
    tag="${effective##*/tag/}"
    case "$tag" in "$effective"|"") return 1 ;; esac
    printf '%s' "${tag#v}"
}

# Respaldo con la API sin parsear JSON: solo se extrae tag_name con
# expansiones de la shell (sin grep, sed, awk ni expresiones regulares).
resolve_latest_api() {
    body="$(curl -fsSL --proto '=https' --tlsv1.2 "https://api.github.com/repos/$repo/releases/latest" 2>/dev/null || true)"
    rest="${body#*tag_name}"
    [ "$rest" != "$body" ] || return 1
    rest="${rest#*:}"
    while [ -n "$rest" ]; do case "$rest" in [v0-9]*) break ;; *) rest="${rest#?}" ;; esac; done
    [ -n "$rest" ] || return 1
    tag=""
    while [ -n "$rest" ]; do
        ch="${rest%"${rest#?}"}"
        case "$ch" in [0-9A-Za-z.-]) tag="$tag$ch"; rest="${rest#?}" ;; *) break ;; esac
    done
    [ -n "$tag" ] || return 1
    printf '%s' "${tag#v}"
}

# Borra el temporal de descarga. Si el borrado falla avisa con la ruta y termina
# con éxito: no puede cambiar el código de salida de la instalación.
staging=""
remove_staging() {
    [ -n "$staging" ] || return 0
    if ! rm -rf "$staging" || [ -e "$staging" ]; then
        log "AVISO: no se pudo borrar el directorio temporal $staging; bórralo manualmente."
    fi
    staging=""
    return 0
}

main() {
    # Entradas: la opción manda; si falta, vale la variable de entorno.
    opt_version="${AVI_VERSION:-}"
    opt_no_setup=0; opt_no_modify_path=0; opt_yes=0
    case "${AVI_NO_SETUP:-}" in 1|true|yes|True|Yes|TRUE|YES) opt_no_setup=1 ;; esac
    case "${AVI_NO_MODIFY_PATH:-}" in 1|true|yes|True|Yes|TRUE|YES) opt_no_modify_path=1 ;; esac
    case "${AVI_YES:-}" in 1|true|yes|True|Yes|TRUE|YES) opt_yes=1 ;; esac
    while [ "$#" -gt 0 ]; do
        case "$1" in
            --version) [ "$#" -ge 2 ] || fail "[usage_error] --version necesita un valor X.Y.Z." 2; opt_version="$2"; shift 2 ;;
            --version=*) opt_version="${1#--version=}"; shift ;;
            --no-setup) opt_no_setup=1; shift ;;
            --no-modify-path) opt_no_modify_path=1; shift ;;
            --yes) opt_yes=1; shift ;;
            -h|--help) print_help; exit 0 ;;
            --) shift; break ;;
            -*) fail "[usage_error] opción desconocida: $1." 2 ;;
            *) fail "[usage_error] argumento inesperado: $1." 2 ;;
        esac
    done

    # Privilegios: instalación per-user; con sudo se aborta, root puro vale.
    if [ "$(id -u 2>/dev/null || printf '1000')" = "0" ] && [ -n "${SUDO_USER:-}" ]; then
        fail "no ejecutes este instalador con sudo: la instalación es per-user y acabaría en el perfil de root."
    fi

    # Detección del target; en macOS manda sysctl aunque haya Rosetta.
    os="$(uname -s)"
    machine="$(uname -m)"
    case "$os" in
        Linux)
            case "$machine" in
                x86_64|amd64) target="x86_64-unknown-linux-gnu"; asset_arch="x86_64"; asset_os="linux" ;;
                aarch64|arm64) target="aarch64-unknown-linux-gnu"; asset_arch="arm64"; asset_os="linux" ;;
                *) fail "[unsupported_platform] arquitectura no soportada: Linux/$machine (solo x86_64 y arm64). Alternativa: compila desde la fuente (docs/BUILD.md)." ;;
            esac
            ;;
        Darwin)
            if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || printf '0')" = "1" ]; then
                target="aarch64-apple-darwin"; asset_arch="arm64"; asset_os="macos"
            else
                fail "[unsupported_platform] Mac Intel no soportado (solo Apple Silicon). Alternativa: compila desde la fuente (docs/BUILD.md)."
            fi
            ;;
        *) fail "[unsupported_platform] sistema no soportado: $os (solo Linux y macOS; en Windows usa install.ps1)." ;;
    esac

    # Requisitos: POSIX sh más descarga, hash, extracción y temporales.
    for cmd in mktemp tar tr curl; do have "$cmd" || fail "falta el comando requerido: $cmd."; done
    have sha256sum || have shasum || fail "se necesita sha256sum o shasum para verificar."

    # Resolución de versión: opción o variable, estampada, latest.
    version="${opt_version#v}"
    case "$version" in "") case "$stamped_version" in ""|__AVI_*) version="" ;; *) version="$stamped_version" ;; esac ;; esac
    case "$version" in
        "") version="$(resolve_latest_redirect || resolve_latest_api || true)"
            [ -n "$version" ] || fail "[network_error] no se pudo resolver la última versión (sin red o sin GitHub). Fija una con --version X.Y.Z o AVI_VERSION." ;;
    esac
    # Exactamente X.Y.Z: solo dígitos y puntos, sin componentes vacíos y con tres
    # componentes (se cuentan partiendo por `.`, sin expresiones regulares).
    case "$version" in ""|*[!0-9.]*|*..*|.*|*.) fail "[usage_error] versión inválida: '$version' (se espera X.Y.Z)." 2 ;; esac
    old_ifs="$IFS"; IFS=.; set -- $version; IFS="$old_ifs"
    [ "$#" -eq 3 ] || fail "[usage_error] versión inválida: '$version' (se espera X.Y.Z)." 2

    # Temporal propio bajo el directorio temporal del sistema, solo para el
    # usuario (mktemp -d crea con 0700). Nada se crea junto al programa: `self
    # install` copia el bundle a su propio staging. Se borra en toda salida; si el
    # borrado falla se avisa con la ruta, sin cambiar el código de salida.
    staging="$(mktemp -d "${TMPDIR:-/tmp}/ai-voice-interconnector-install.XXXXXX")" || fail "no se pudo crear el directorio temporal."
    trap 'remove_staging; exit 130' INT
    trap 'remove_staging; exit 143' TERM
    trap 'remove_staging' EXIT
    chmod 700 "$staging" || fail "no se pudieron restringir los permisos del directorio temporal."
    check_free_space "$staging"

    # Un directorio temporal montado `noexec` (por ejemplo un `/tmp` con esa
    # opción) hace que el binario descargado no arranque, y el fallo se
    # atribuiría por error a glibc, musl o a la arquitectura. Se comprueba aquí,
    # antes de descargar 150-320 MB, que el staging permite ejecutar un fichero.
    probe="$staging/.probe"
    # El shebang se escribe con un `printf` sin formato (sin `%`): así el texto
    # no depende de que `printf` sea el builtin o el binario del sistema.
    printf '%s\n' '#!/bin/sh' 'exit 0' > "$probe" || fail "[staging_not_executable] no se pudo escribir el fichero de prueba en $staging; revisa TMPDIR (actual: ${TMPDIR:-/tmp})." 1
    chmod +x "$probe" 2>/dev/null
    if ! "$probe" >/dev/null 2>&1; then
        fail "[staging_not_executable] no se puede ejecutar nada desde $staging (directorio temporal sin permiso de ejecución); fija TMPDIR a un directorio ejecutable y repite." 1
    fi
    rm -f "$probe"

    base="${AVI_DOWNLOAD_BASE_URL:-https://github.com/$repo/releases/download}"
    archive="$app-$version-$asset_arch-$asset_os.tar.gz"
    log "Descargando $archive..."
    started="$(date +%s)"
    fetch "$base/v$version/$archive" "$staging/$archive" || download_failed "$?" "$archive"
    fetch "$base/v$version/SHA256SUMS.txt" "$staging/SHA256SUMS.txt" || download_failed "$?" "SHA256SUMS.txt"

    # Verificación exacta: el nombre debe coincidir cadena a cadena, sin regex.
    expected=""
    while IFS= read -r line || [ -n "$line" ]; do
        case "$line" in ""|\#*) continue ;; esac
        # shellcheck disable=SC2086
        set -- $line
        entry="${2:-}"; entry="${entry#"*"}"
        if [ "$entry" = "$archive" ]; then expected="${1:-}"; break; fi
    done < "$staging/SHA256SUMS.txt"
    [ -n "$expected" ] || fail "[checksum_mismatch] SHA256SUMS.txt no contiene ninguna línea para $archive; instalación abortada."
    if have sha256sum; then actual="$(sha256sum "$staging/$archive" || true)"; else actual="$(shasum -a 256 "$staging/$archive" || true)"; fi
    actual="${actual%% *}"
    expected="$(printf '%s' "$expected" | tr 'A-Z' 'a-z')"
    actual="$(printf '%s' "$actual" | tr 'A-Z' 'a-z')"
    [ "$actual" = "$expected" ] || fail "[checksum_mismatch] el checksum de $archive no coincide con SHA256SUMS.txt; instalación abortada."
    # Tamaño en MB decimales con un decimal y coma, y la duración medida; la
    # línea en blanco cierra el bloque del bootstrap.
    bytes="$(wc -c < "$staging/$archive" | tr -d ' ')"
    megabytes="$(awk -v b="$bytes" 'BEGIN { printf "%.1f", b / 1000000 }' | tr '.' ',')"
    log "$megabytes MB en $(( $(date +%s) - started )) s; checksum verificado."
    log ""

    # Antes de extraer, el archivo y su contenido conviven en el staging. La
    # guarda previa de 512 MiB cubre el pico medido; si `df` no respondió, la
    # escritura y la extracción conservan el diagnóstico de E/S.
    tar -xzf "$staging/$archive" -C "$staging" || fail "[io_error] no se pudo extraer $archive en $staging (un volumen lleno lo explica); libera espacio y repite."
    bin="$staging/$app"
    [ -x "$bin" ] || fail "[bundle_invalid] el archivo no contiene el binario esperado: $app."
    # Compatibilidad comprobada, no inferida: si no arranca se
    # diagnostica sin parsear la glibc y lo instalado queda intacto.
    if ! "$bin" --version >/dev/null 2>&1; then
        log "ERROR [binary_incompatible]: el binario descargado ($target) no arranca en este sistema."
        if [ "$os" = "Darwin" ]; then
            log "Causa probable en macOS: versión anterior a macOS 26 (Tahoe), la mínima que exige el binario."
        else
            log "Causa probable en Linux: glibc insuficiente (se requiere glibc >= 2.28), musl (Alpine) o userland de 32 bits."
        fi
        log "Alternativa: compila desde la fuente siguiendo docs/BUILD.md. La instalación existente no se ha modificado."
        exit 1
    fi

    # Delegación en el binario nuevo; con tubería, stdin va a /dev/tty
    # cuando se puede abrir (existe el nodo pero sin terminal rectora no se abre).
    set -- self install
    [ "$opt_no_setup" = "1" ] && set -- "$@" --no-setup
    [ "$opt_no_modify_path" = "1" ] && set -- "$@" --no-modify-path
    [ "$opt_yes" = "1" ] && set -- "$@" --yes
    code=0
    if [ ! -t 0 ] && ( : < /dev/tty ) 2>/dev/null; then
        if "$bin" "$@" < /dev/tty; then code=0; else code=$?; fi
    else
        if "$bin" "$@"; then code=0; else code=$?; fi
    fi
    exit "$code"
}

main "$@"
