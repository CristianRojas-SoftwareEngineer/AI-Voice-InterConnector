# This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
# If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Copyright (c) 2026 Cristián Rojas Arredondo.
# SPDX-License-Identifier: MPL-2.0

# Suite del bootstrap POSIX packaging/bootstrap/install.sh (bats-core).
#
# Corre contra el servidor falso local (`openssl s_server -WWW`, HTTPS con CA
# de prueba) con assets por target, SHA256SUMS.txt coherente o corrupto y raíces
# reubicadas a temporales. Cubre el checksum con staging borrado, la plataforma
# no soportada antes de descargar, el binario incompatible con diagnóstico y el
# paso de opciones y confirmación con terminal. Sin casos --check y sin red real.
#
# Ejecutar: bats tests/bootstrap/install.bats (necesita openssl y curl; con
# `sh`, que es dash en WSL). La suite es para Linux y macOS: no corre en Git
# Bash de Windows; allí se ejecuta en WSL o en un contenedor Linux (comando en
# CONTRIBUTING.md, sección «Smoke-tests de instaladores»).

bats_require_minimum_version 1.5.0

load "support/setup"

setup() {
    REPO_ROOT="$(cd "$BATS_TEST_DIRNAME/../.." && pwd)"
    INSTALL_SH="$REPO_ROOT/packaging/bootstrap/install.sh"
    SUPPORT="$REPO_ROOT/tests/bootstrap/support"

    WORK="$(mktemp -d)"
    export HOME="$WORK/home"
    mkdir -p "$HOME"

    # La primera prueba fija la ruta base; las siguientes reutilizan la misma
    # para no acumular directorios ya borrados en el PATH.
    if [ -z "${HARNESS_BASE_PATH:-}" ]; then
        HARNESS_BASE_PATH="$PATH"
        export HARNESS_BASE_PATH
    fi
    MOCK_BIN="$WORK/mock-bin"
    mkdir -p "$MOCK_BIN"
    export PATH="$MOCK_BIN:$HARNESS_BASE_PATH"

    SERVE_DIR="$WORK/serve"
    mkdir -p "$SERVE_DIR"
    harness_make_assets "$SERVE_DIR"
    harness_write_sums "$SERVE_DIR" ok
    sh "$SUPPORT/make-cert.sh" "$WORK/cert"
    harness_start_server "$SERVE_DIR" "$WORK/cert"
    harness_relocate "$WORK/roots"

    # Temporal del sistema acotado a la prueba: ahí vive el staging del bootstrap.
    export TMPDIR="$WORK/tmp"
    mkdir -p "$TMPDIR"

    unset AVI_VERSION AVI_NO_SETUP AVI_NO_MODIFY_PATH AVI_YES AVI_FAKE_MODE
}

teardown() {
    harness_stop_server
    rm -rf "$WORK"
}

# Tras la prueba no queda ningún staging junto al programa ni el temporal del
# bootstrap en el directorio temporal.
assert_no_staging_left() {
    leftovers="$(find "$WORK/roots" -name '.ai-voice-interconnector-staging-*')"
    [ -z "$leftovers" ]
    temp_left="$(find "$TMPDIR" -mindepth 1 -maxdepth 1 -name 'ai-voice-interconnector-install.*')"
    [ -z "$temp_left" ]
}

@test "instala el asset x86_64-linux cuando uname -m es x86_64" {
    mock_uname x86_64

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 0 ]
    [[ "$output" == *"ai-voice-interconnector-9.9.9-x86_64-linux.tar.gz"* ]]
    [[ "$output" == *"Descargando ai-voice-interconnector-9.9.9-x86_64-linux.tar.gz..."* ]]
    [[ "$output" == *" MB en "*" s; checksum verificado."* ]]
    grep -q "^FILE:v9.9.9/ai-voice-interconnector-9.9.9-x86_64-linux.tar.gz$" "$SERVER_LOG"
    assert_no_staging_left
}

@test "instala el asset arm64-linux cuando uname -m es aarch64" {
    mock_uname aarch64

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 0 ]
    [[ "$output" == *"ai-voice-interconnector-9.9.9-arm64-linux.tar.gz"* ]]
    assert_no_staging_left
}

@test "en macOS con Rosetta manda sysctl y elige arm64-macos" {
    mock_uname x86_64 Darwin
    mock_sysctl 1

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 0 ]
    [[ "$output" == *"ai-voice-interconnector-9.9.9-arm64-macos.tar.gz"* ]]
    assert_no_staging_left
}

@test "Mac Intel (sysctl sin ARM64) falla como plataforma no soportada" {
    mock_uname x86_64 Darwin
    mock_sysctl 0
    export AVI_DOWNLOAD_BASE_URL="http://127.0.0.1:1"

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 1 ]
    [[ "$output" == *"Mac Intel no soportado"* ]]
}

@test "arquitectura no soportada falla antes de descargar" {
    mock_uname riscv64
    # Puerto cerrado: si intentara descargar, el error sería de red, no de plataforma.
    export AVI_DOWNLOAD_BASE_URL="http://127.0.0.1:1"

    run sh "$INSTALL_SH" --no-setup --no-modify-path --yes

    [ "$status" -eq 1 ]
    [[ "$output" == *"arquitectura no soportada: Linux/riscv64"* ]]
}

@test "la opción --version manda sobre AVI_VERSION" {
    mock_uname x86_64
    export AVI_VERSION="8.8.8"

    # El arnés solo sirve 9.9.9: si eligiera 8.8.8, la instalación fallaría.
    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 0 ]
    grep -q "^FILE:v9.9.9/" "$SERVER_LOG"
    run ! grep -q "8.8.8" "$SERVER_LOG"
}

@test "AVI_VERSION se usa sin --version" {
    mock_uname x86_64
    export AVI_VERSION="9.9.9"

    run sh "$INSTALL_SH" --no-setup --no-modify-path --yes

    [ "$status" -eq 0 ]
    [[ "$(cat "$AVI_FAKE_LOG")" == "self install --no-setup --no-modify-path --yes" ]]
}

@test "la versión estampada se usa sin --version ni AVI_VERSION" {
    mock_uname x86_64
    cp "$INSTALL_SH" "$WORK/install-stamped.sh"
    # Sufijo de respaldo explícito: el `-i` sin argumento solo lo acepta GNU;
    # en BSD (macOS) exige el sufijo y falla sin él.
    sed -i.bak "s/__AVI_STAMPED_VERSION__/9.9.9/" "$WORK/install-stamped.sh"
    rm -f "$WORK/install-stamped.sh.bak"

    run sh "$WORK/install-stamped.sh" --no-setup --no-modify-path --yes

    [ "$status" -eq 0 ]
    grep -q "^FILE:v9.9.9/ai-voice-interconnector-9.9.9-x86_64-linux.tar.gz$" "$SERVER_LOG"
}

@test "versión inválida falla sin descargar" {
    mock_uname x86_64
    export AVI_DOWNLOAD_BASE_URL="http://127.0.0.1:1"

    run sh "$INSTALL_SH" --version "abc" --no-setup --no-modify-path --yes

    [ "$status" -eq 2 ]
    [[ "$output" == *"versión inválida: 'abc' (se espera X.Y.Z)"* ]]
}

@test "versión que no tiene exactamente tres componentes falla sin descargar" {
    mock_uname x86_64
    export AVI_DOWNLOAD_BASE_URL="http://127.0.0.1:1"

    for bad in "1" "1.2" "1.2.3.4" "1.2.x" "1..2"; do
        run sh "$INSTALL_SH" --version "$bad" --no-setup --no-modify-path --yes
        [ "$status" -eq 2 ] || { echo "'$bad' no salió con 2: $status"; return 1; }
        [[ "$output" == *"versión inválida: '$bad' (se espera X.Y.Z)"* ]] || { echo "sin mensaje para '$bad'"; return 1; }
    done
}

# El nombre evita la `í`: bats en macOS (bash 3.2) no resuelve nombres de
# prueba que la contengan.
@test "un script truncado antes de su última orden no ejecuta nada" {
    mock_uname x86_64
    export AVI_VERSION="9.9.9" AVI_NO_SETUP=1 AVI_NO_MODIFY_PATH=1 AVI_YES=1

    # `sed '$d'` quita la última línea (la llamada final): lo que `curl | sh`
    # ejecutaría si la descarga se cortara justo antes de ella.
    run sh -c 'sed "\$d" "$1" | sh' _ "$INSTALL_SH"

    [ "$status" -eq 0 ]
    # Ninguna descarga: el registro del servidor no nombra ningún archivo.
    run ! grep -q "^FILE:" "$SERVER_LOG"
    [ ! -s "$AVI_FAKE_LOG" ]
}

@test "checksum corrupto falla con staging borrado y nada instalado" {
    mock_uname x86_64
    harness_write_sums "$SERVE_DIR" corrupt "ai-voice-interconnector-9.9.9-x86_64-linux.tar.gz"

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 1 ]
    [[ "$output" == *"el checksum de ai-voice-interconnector-9.9.9-x86_64-linux.tar.gz no coincide"* ]]
    assert_no_staging_left
    # `self install` nunca se invocó: el doble no registró nada.
    [ ! -s "$AVI_FAKE_LOG" ]
}

@test "falta el asset en SHA256SUMS y falla como checksum inválido" {
    mock_uname x86_64
    harness_write_sums "$SERVE_DIR" missing "ai-voice-interconnector-9.9.9-x86_64-linux.tar.gz"

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 1 ]
    [[ "$output" == *"no contiene ninguna línea"* ]]
    assert_no_staging_left
    [ ! -s "$AVI_FAKE_LOG" ]
}

@test "sin el mínimo de espacio aborta con io_error antes de descargar y nombra TMPDIR" {
    mock_uname x86_64
    # `df` finge un volumen con 1 KiB libre: el rechazo ocurre antes de descargar.
    cat > "$MOCK_BIN/df" <<'EOF'
#!/bin/sh
printf 'Filesystem 1024-blocks Used Available Capacity Mounted on\n'
printf '/dev/fake 100000 99999 1 100%% /\n'
EOF
    /bin/chmod +x "$MOCK_BIN/df"

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 1 ]
    [[ "$output" == *"[io_error]"* ]]
    [[ "$output" == *"no hay espacio suficiente"* ]]
    [[ "$output" == *"TMPDIR"* ]]
    [[ "$output" == *"512 MiB"* ]]
    # La comprobación previa evita descargar, extraer o delegar.
    run ! grep -q "^FILE:" "$SERVER_LOG"
    assert_no_staging_left
    [ ! -s "$AVI_FAKE_LOG" ]
}

@test "un fallo de escritura de curl se clasifica como io_error y no como network_error" {
    mock_uname x86_64
    # `curl` con el código 23: no pudo escribir el archivo. Es un problema del
    # volumen, no de la red, y reintentar no lo resuelve.
    cat > "$MOCK_BIN/curl" <<'EOF'
#!/bin/sh
exit 23
EOF
    /bin/chmod +x "$MOCK_BIN/curl"

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 1 ]
    [[ "$output" == *"[io_error]"* ]]
    [[ "$output" != *"[network_error]"* ]]
    [[ "$output" == *"TMPDIR"* ]]
    assert_no_staging_left
    [ ! -s "$AVI_FAKE_LOG" ]
}

@test "binario incompatible diagnostica glibc y deja lo instalado intacto" {
    mock_uname x86_64
    export AVI_FAKE_MODE="noexec"
    harness_precreate_install

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -ne 0 ]
    [[ "$output" == *"binary_incompatible"* ]]
    [[ "$output" == *"glibc"* ]]
    [[ "$output" == *"BUILD.md"* ]]
    [ "$(cat "$AVI_INSTALL_DIR/sentinel")" = "instalación previa" ]
    assert_no_staging_left
}

@test "binario incompatible en macOS diagnostica la version minima y no la glibc" {
    mock_uname arm64 Darwin
    mock_sysctl 1
    export AVI_FAKE_MODE="noexec"
    harness_precreate_install

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -ne 0 ]
    [[ "$output" == *"binary_incompatible"* ]]
    [[ "$output" == *"macOS 26"* ]]
    [[ "$output" != *"glibc"* ]]
    [ "$(cat "$AVI_INSTALL_DIR/sentinel")" = "instalación previa" ]
    assert_no_staging_left
}

@test "el bootstrap trabaja en el temporal del sistema y no crea nada junto al programa" {
    mock_uname x86_64

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 0 ]
    # Durante `self install` el binario corría dentro de $TMPDIR...
    [[ "$(cat "$AVI_FAKE_EXE_LOG")" == "$TMPDIR"/ai-voice-interconnector-install.*/ai-voice-interconnector ]]
    # ...y junto al programa no había nada: el arnés no creó ni el directorio de
    # programa ni su padre, y el bootstrap tampoco los creó antes de delegar.
    [ "$(cat "$AVI_FAKE_SIBLINGS_LOG")" = "PARENT_ABSENT" ]
    assert_no_staging_left
}

@test "si no se pueden restringir los permisos del temporal falla antes de descargar y lo borra" {
    mock_uname x86_64
    # `chmod` falla solo para el temporal del bootstrap.
    cat > "$MOCK_BIN/chmod" <<'EOF'
#!/bin/sh
case "$*" in
    *ai-voice-interconnector-install.*) exit 1 ;;
    *) exec /bin/chmod "$@" ;;
esac
EOF
    /bin/chmod +x "$MOCK_BIN/chmod"

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 1 ]
    [[ "$output" == *"no se pudieron restringir los permisos del directorio temporal"* ]]
    # El temporal ya existía y se borra; no se descargó nada ni se delegó.
    assert_no_staging_left
    run ! grep -q "^FILE:" "$SERVER_LOG"
    [ ! -s "$AVI_FAKE_LOG" ]
    [ ! -e "$AVI_INSTALL_DIR" ]
}

@test "un staging sin permiso de ejecucion aborta antes de descargar y nombra TMPDIR" {
    mock_uname x86_64
    # `chmod` finge conceder `+x` al fichero de prueba sin tocar sus permisos: el
    # `chmod 700` del directorio sigue funcionando, así que el fallo es
    # exactamente el de un staging montado `noexec` y no el de los permisos del
    # directorio.
    cat > "$MOCK_BIN/chmod" <<'EOF'
#!/bin/sh
case "$*" in
    *ai-voice-interconnector-install.*.probe) exit 0 ;;
    *) exec /bin/chmod "$@" ;;
esac
EOF
    /bin/chmod +x "$MOCK_BIN/chmod"

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 1 ]
    [[ "$output" == *"[staging_not_executable]"* ]]
    [[ "$output" == *"TMPDIR"* ]]
    # No se descargó nada ni se delegó al binario.
    assert_no_staging_left
    run ! grep -q "^FILE:" "$SERVER_LOG"
    [ ! -s "$AVI_FAKE_LOG" ]
}

@test "el temporal se borra también cuando self install falla" {
    mock_uname x86_64
    if command -v setsid >/dev/null 2>&1; then
        run setsid --wait sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path < /dev/null
    elif [ -e /dev/tty ]; then
        skip "sin setsid y con terminal rectora no se puede aislar la falta de terminal"
    else
        run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path < /dev/null
    fi

    [ "$status" -eq 42 ]
    assert_no_staging_left
}

@test "si el borrado del temporal falla avisa con la ruta y conserva el código de salida" {
    mock_uname x86_64
    # `rm` falla solo al borrar recursivamente el temporal del bootstrap.
    cat > "$MOCK_BIN/rm" <<'EOF'
#!/bin/sh
case "$*" in
    -rf\ *ai-voice-interconnector-install.*) exit 1 ;;
    *) exec /bin/rm "$@" ;;
esac
EOF
    chmod +x "$MOCK_BIN/rm"

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 0 ]
    [[ "$output" == *"AVISO: no se pudo borrar el directorio temporal $TMPDIR/ai-voice-interconnector-install."* ]]
    # Limpieza del temporal que el doble de `rm` dejó a propósito.
    /bin/rm -rf "$TMPDIR"/ai-voice-interconnector-install.*
}

@test "las opciones se pasan tal cual a self install" {
    mock_uname x86_64

    run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path --yes

    [ "$status" -eq 0 ]
    [ "$(cat "$AVI_FAKE_LOG")" = "self install --no-setup --no-modify-path --yes" ]
}

@test "las variables AVI_* equivalen a las opciones" {
    mock_uname x86_64
    export AVI_VERSION="9.9.9"
    export AVI_NO_SETUP="1"
    export AVI_NO_MODIFY_PATH="true"
    export AVI_YES="yes"

    run sh "$INSTALL_SH"

    [ "$status" -eq 0 ]
    [ "$(cat "$AVI_FAKE_LOG")" = "self install --no-setup --no-modify-path --yes" ]
}

@test "sin terminal y sin --yes la confirmación no procede" {
    mock_uname x86_64
    # setsid retira la terminal rectora: sin ella /dev/tty no existe y el
    # bootstrap no puede redirigir la confirmación (donde hay rectora, como
    # una consola local, la redirección procede y este caso no aplica).
    if command -v setsid >/dev/null 2>&1; then
        run setsid --wait sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path < /dev/null
    elif [ -e /dev/tty ]; then
        skip "sin setsid y con terminal rectora no se puede aislar la falta de terminal"
    else
        run sh "$INSTALL_SH" --version 9.9.9 --no-setup --no-modify-path < /dev/null
    fi

    [ "$status" -eq 42 ]
    [[ "$output" == *"se necesita confirmación interactiva o --yes"* ]]
}

@test "con terminal la confirmación procede sin --yes" {
    if [ "$(uname -s)" != "Linux" ] || ! command -v script >/dev/null 2>&1; then
        skip "requiere script(1) de util-linux"
    fi
    mock_uname x86_64

    # stdin por tubería pero con terminal rectora: el bootstrap redirige
    # /dev/tty al binario y el doble, que exige terminal sin --yes, procede.
    run script -qec "sh '$INSTALL_SH' --version 9.9.9 --no-setup --no-modify-path < /dev/null" /dev/null

    [ "$status" -eq 0 ]
    [ "$(cat "$AVI_FAKE_LOG")" = "self install --no-setup --no-modify-path" ]
    assert_no_staging_left
}
