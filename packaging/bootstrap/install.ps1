# This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
# If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Copyright (c) 2026 Cristian Rojas Arredondo.
# SPDX-License-Identifier: MPL-2.0

<#
.SYNOPSIS
Bootstrap de primera instalacion de ai-voice-interconnector para Windows.
.DESCRIPTION
Detecta el target, resuelve la version (exactamente X.Y.Z), comprueba antes de descargar que la
unidad temporal tenga 512 MiB libres y clasifica los fallos de escritura como io_error; descarga
por HTTPS, verifica el hash con comparacion exacta, comprueba que el binario arranca y delega en
`self install`. Sin -Check: con el binario instalado se usa
`self update --check`. Toda opcion tiene variable de entorno equivalente,
porque `irm | iex` no admite parametros. Su efecto sobre la sesion es anadir
el directorio de programa al PATH de esa sesion y, solo si el entorno heredado
sombrea los modulos estandar (PSModulePath de PowerShell 7 bajo Windows
PowerShell 5.1), cargar en ella los modulos estandar del propio motor.
.EXAMPLE
irm https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/releases/latest/download/install.ps1 | iex
.EXAMPLE
$env:AVI_NO_SETUP = "1"; irm <url> | iex
#>
# Sin bloque param() en el nivel del script: bajo `irm | iex` sus variables
# quedarian en la sesion del usuario. Los parametros viven en el bloque de
# ambito propio y se enlazan con @args (como archivo admiten -Version y
# conmutadores; bajo `irm | iex` mandan las variables AVI_*).
& {
    param(
        [string]$Version = "",
        [switch]$NoSetup,
        [switch]$NoModifyPath,
        [switch]$Yes,
        [string]$InvocationName = ""
    )

    $ErrorActionPreference = "Stop"
    $ProgressPreference = "SilentlyContinue"

    # Este archivo es ASCII puro y sin BOM: `irm` entrega el cuerpo sin charset
    # (ISO-8859-1 en PowerShell 5.1, UTF-8 con U+FEFF conservado en 7), asi que
    # un BOM rompe el parseo y un byte no ASCII corrompe los mensajes. Las
    # letras con tilde de los mensajes se componen al ejecutarse.
    $a = [char]0x00E1; $i = [char]0x00ED; $o = [char]0x00F3; $u = [char]0x00FA

    $Repo = "CristianRojas-SoftwareEngineer/AI-Voice-InterConnector"
    $App = "ai-voice-interconnector"

    # Version estampada al publicar el release (la sustituye la automatizacion de
    # publicacion, una sola vez).
    $StampedVersion = "__AVI_STAMPED_VERSION__"

    function Write-BootstrapLog {
        param([string]$Message)
        Write-Host $Message
    }

    function Test-BootstrapFlag {
        param([string]$Name)
        $value = [Environment]::GetEnvironmentVariable($Name)
        return ($value -eq "1" -or $value -eq "true" -or $value -eq "yes")
    }

    function Initialize-BootstrapModules {
        # Un PSModulePath heredado de PowerShell 7 hace que Windows PowerShell 5.1
        # cargue sus modulos .NET Core, incompatibles: los cmdlets estandar
        # desaparecen o, peor, se resuelven a una version de otro runtime. Por eso
        # se exige que cada cmdlet salga de un modulo del propio motor ($PSHOME),
        # no solo que exista. Si no, se importa el modulo del motor por ruta
        # absoluta bajo $PSHOME (sin tocar PSModulePath ni usar directorios
        # escribibles por el usuario). Se evita Join-Path: es un cmdlet del
        # modulo que podria faltar. La extraccion del zip no pasa por aqui: usa
        # la API de .NET con una firma comun a ambos runtimes.
        $required = [ordered]@{
            "Microsoft.PowerShell.Utility"  = @("Get-FileHash", "New-Object")
            "Microsoft.PowerShell.Security" = @("Get-Acl", "Set-Acl")
            "Microsoft.PowerShell.Management" = @("Test-Path", "New-Item", "Join-Path", "Split-Path", "Remove-Item", "Get-Content")
        }
        # Los modulos nucleo informan como base el propio $PSHOME y el resto
        # $PSHOME\Modules\<modulo>: se acepta la igualdad o estar debajo.
        $ownRoot = $PSHOME.TrimEnd([IO.Path]::DirectorySeparatorChar)
        $isOwn = {
            param($Name)
            $command = Get-Command $Name -ErrorAction SilentlyContinue
            if ($null -eq $command) { return $false }
            if ($null -eq $command.Module) { return $true }
            $base = $command.Module.ModuleBase
            return ($base -eq $ownRoot -or $base.StartsWith($ownRoot + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase))
        }
        $missing = @()
        foreach ($module in $required.Keys) {
            $absent = @($required[$module] | Where-Object { -not (& $isOwn $_) })
            if ($absent.Count -eq 0) { continue }
            try {
                Import-Module ([IO.Path]::Combine($PSHOME, "Modules", $module)) -Force -ErrorAction Stop
            } catch {
                Write-Verbose "no se pudo importar ${module}: $_"
            }
            $missing += @($absent | Where-Object { -not (& $isOwn $_) })
        }
        if ($missing.Count -gt 0) {
            throw "ERROR [unsupported_platform]: faltan cmdlets est${a}ndar de PowerShell: $($missing -join ', '). Suele deberse a que esta consola hered${o} el entorno de m${o}dulos de PowerShell 7. Abre Windows PowerShell sin heredar ese entorno y vuelve a ejecutar el instalador."
        }
    }

    function Test-BootstrapVersion {
        # Exactamente X.Y.Z (tres componentes numericos). `\z` y no `$`: este
        # ultimo aceptaria un salto de linea final.
        param([string]$Value)
        return ($Value -match '^[0-9]+\.[0-9]+\.[0-9]+\z')
    }

    function Resolve-BootstrapLatest {
        # Ultima estable sin API REST: se sigue la redireccion de releases/latest.
        # La URL final vive en sitios distintos segun la version (5.1: respuesta
        # HTTP con ResponseUri; 7+: mensaje con RequestMessage.RequestUri).
        $response = Invoke-WebRequest -Uri "https://github.com/$Repo/releases/latest" -UseBasicParsing -MaximumRedirection 10 -ErrorAction SilentlyContinue
        if ($null -ne $response) {
            $final = ""
            if ($PSVersionTable.PSVersion.Major -ge 6) {
                $final = [string]$response.BaseResponse.RequestMessage.RequestUri
            } else {
                $final = [string]$response.BaseResponse.ResponseUri.AbsoluteUri
            }
            $tag = $final.Substring($final.LastIndexOf("/") + 1).TrimStart("v")
            if (Test-BootstrapVersion $tag) { return $tag }
        }
        # Respaldo con la API (objeto, sin parsear JSON a mano).
        $release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -UseBasicParsing -Headers @{ "User-Agent" = "ai-voice-interconnector-bootstrap" } -ErrorAction SilentlyContinue
        if ($null -ne $release) {
            $tag = ([string]$release.tag_name).TrimStart("v")
            if (Test-BootstrapVersion $tag) { return $tag }
        }
        return ""
    }

    function Resolve-BootstrapVersion {
        param([string]$Wanted, [string]$Stamped)
        $version = $Wanted.TrimStart("v")
        $isMarker = [string]::IsNullOrWhiteSpace($Stamped) -or $Stamped.StartsWith("__AVI_")
        if ([string]::IsNullOrWhiteSpace($version) -and (-not $isMarker)) { $version = $Stamped }
        if ([string]::IsNullOrWhiteSpace($version)) {
            $version = Resolve-BootstrapLatest
            if ([string]::IsNullOrWhiteSpace($version)) {
                throw "ERROR [network_error]: no se pudo resolver la ${u}ltima versi${o}n (sin red o sin GitHub). Fija una con -Version X.Y.Z o AVI_VERSION."
            }
        }
        if (-not (Test-BootstrapVersion $version)) {
            throw "ERROR [usage_error]: versi${o}n inv${a}lida: '$version' (se espera X.Y.Z)."
        }
        return $version
    }

    function Get-BootstrapDownloadError {
        # Un 404 es release_unavailable, un disco lleno es io_error y los demas
        # fallos de transporte son network_error. El estado HTTP vive en
        # Exception.Response tanto en 5.1 (HttpWebResponse) como en 7+
        # (HttpResponseMessage); las excepciones anidadas pueden indicar un fallo local.
        param([string]$Name, [string]$Version, $ErrorRecord)
        $response = $ErrorRecord.Exception.Response
        if ($null -ne $response -and [int]$response.StatusCode -eq 404) {
            return "ERROR [release_unavailable]: la versi${o}n $Version no existe o no publica $Name (404). Comprueba la versi${o}n pedida."
        }
        $exception = $ErrorRecord.Exception
        while ($null -ne $exception) {
            if ($exception.HResult -eq -2147024784 -or $exception.HResult -eq -2147024857) {
                return "ERROR [io_error]: no se pudo escribir $Name en el temporal; el volumen est${a} lleno o sin cuota. Libera espacio y repite."
            }
            $exception = $exception.InnerException
        }
        return "ERROR [network_error]: descarga fallida: $Name. $ErrorRecord"
    }

    # Minimo de 512 MiB, igual al de `install.sh` y comprobado por `xtask`.
    $MinimumFreeBytes = 512MB

    function Get-BootstrapFreeBytes {
        # Bytes libres en la unidad de $Path. DriveInfo es la API de .NET
        # (comun a Windows PowerShell 5.1 y a PowerShell 7+), igual criterio que
        # la extraccion del zip: nada que dependa del modulo que resuelva
        # PSModulePath.
        param([string]$Path)
        $root = [IO.Path]::GetPathRoot([IO.Path]::GetFullPath($Path))
        $drive = New-Object System.IO.DriveInfo -ArgumentList $root
        return [long]$drive.AvailableFreeSpace
    }

    function Assert-BootstrapFreeSpace {
        param([string]$Path)
        $freeBytes = Get-BootstrapFreeBytes -Path $Path
        if ($freeBytes -lt $MinimumFreeBytes) {
            throw "ERROR [io_error]: no hay espacio suficiente en $Path (hacen falta 512 MiB y hay $freeBytes B libres); libera espacio y repite."
        }
    }

    function Resolve-BootstrapTarget {
        # Arquitectura nativa del SO, no la del proceso (WOW64 o emulacion).
        $osArch = [Environment]::GetEnvironmentVariable("PROCESSOR_ARCHITEW6432")
        if ([string]::IsNullOrWhiteSpace($osArch)) { $osArch = [Environment]::GetEnvironmentVariable("PROCESSOR_ARCHITECTURE") }
        if ([string]::IsNullOrWhiteSpace($osArch)) {
            throw "ERROR [unsupported_platform]: no se pudo detectar la arquitectura del sistema. Alternativa: compila desde la fuente (docs/BUILD.md)."
        }
        if ($osArch -eq "AMD64") { return @{ Target = "x86_64-pc-windows-msvc"; Arch = "x86_64" } }
        throw "ERROR [unsupported_platform]: arquitectura no soportada: $osArch (solo Windows x64; ARM64 no soportado). Alternativa: compila desde la fuente (docs/BUILD.md)."
    }

    function Invoke-BootstrapInstall {
        # El codigo de salida viaja en $Result y no en la salida de la funcion:
        # el llamador no la asigna, asi que `self install` escribe directamente en
        # la consola. Asignarla haria que PowerShell capturara su stdout (el
        # resumen final se perderia y el codigo se mezclaria con esas lineas) y,
        # en Windows PowerShell 5.1, lo recodificaria con la pagina OEM.
        param([hashtable]$Result)

        # TLS 1.2; la barra de progreso ya esta desactivada arriba.
        try {
            [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        } catch {
            Write-BootstrapLog "AVISO: no se pudo forzar TLS 1.2: $_"
        }

        # Antes de cualquier descarga o escritura en disco.
        Initialize-BootstrapModules

        # Con sesion elevada se avisa: la instalacion es per-user, sin tocar HKLM.
        $principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
        if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
            Write-BootstrapLog "AVISO: esta sesi${o}n est${a} elevada, pero la instalaci${o}n es per-user y se har${a} en el perfil de la cuenta actual."
        }

        $wanted = $Version
        if ([string]::IsNullOrWhiteSpace($wanted)) { $wanted = [Environment]::GetEnvironmentVariable("AVI_VERSION") }
        $noSetup = $NoSetup -or (Test-BootstrapFlag "AVI_NO_SETUP")
        $noModifyPath = $NoModifyPath -or (Test-BootstrapFlag "AVI_NO_MODIFY_PATH")
        $yes = $Yes -or (Test-BootstrapFlag "AVI_YES")

        $targetInfo = Resolve-BootstrapTarget
        $target = $targetInfo.Target
        $version = Resolve-BootstrapVersion -Wanted $wanted -Stamped $StampedVersion

        $programDir = [Environment]::GetEnvironmentVariable("AVI_INSTALL_DIR")
        if ([string]::IsNullOrWhiteSpace($programDir)) {
            $programDir = Join-Path ([Environment]::GetEnvironmentVariable("LOCALAPPDATA")) "Programs\$App"
        }
        # Temporal propio bajo el temporal del usuario: nada se crea junto al
        # programa, porque `self install` copia el bundle a su propio staging.
        $tempRoot = [Environment]::GetEnvironmentVariable("TEMP")
        if ([string]::IsNullOrWhiteSpace($tempRoot)) {
            throw "ERROR [usage_error]: la variable TEMP no est${a} definida; no hay d${o}nde descargar."
        }

        $staging = Join-Path $tempRoot ("ai-voice-interconnector-install-" + [guid]::NewGuid().ToString("N"))
        New-Item -ItemType Directory -Path $staging -Force | Out-Null
        try {
            try {
                $acl = Get-Acl -Path $staging -ErrorAction Stop
                $acl.SetAccessRuleProtection($true, $false)
                $identity = [Security.Principal.WindowsIdentity]::GetCurrent().Name
                $rule = New-Object System.Security.AccessControl.FileSystemAccessRule($identity, "FullControl", "ContainerInherit,ObjectInherit", "None", "Allow")
                $acl.AddAccessRule($rule)
                Set-Acl -Path $staging -AclObject $acl -ErrorAction Stop
            } catch {
                throw "ERROR [permission_error]: no se pudieron restringir los permisos del directorio temporal: $_"
            }
            Assert-BootstrapFreeSpace -Path $staging
            $base = [Environment]::GetEnvironmentVariable("AVI_DOWNLOAD_BASE_URL")
            if ([string]::IsNullOrWhiteSpace($base)) { $base = "https://github.com/$Repo/releases/download" }
            $archiveName = "$App-$version-x86_64-windows.zip"
            $archivePath = Join-Path $staging $archiveName
            $sumsPath = Join-Path $staging "SHA256SUMS.txt"
            # La barra nativa sigue desactivada (en 5.1 ralentiza la descarga): en su
            # lugar se informa el tamano y la duracion medidos al terminar.
            Write-BootstrapLog "Descargando $archiveName..."
            $watch = [Diagnostics.Stopwatch]::StartNew()
            try {
                Invoke-WebRequest -Uri "$base/v$version/$archiveName" -OutFile $archivePath -UseBasicParsing
            } catch {
                throw (Get-BootstrapDownloadError -Name $archiveName -Version $version -ErrorRecord $_)
            }
            try {
                Invoke-WebRequest -Uri "$base/v$version/SHA256SUMS.txt" -OutFile $sumsPath -UseBasicParsing
            } catch {
                throw (Get-BootstrapDownloadError -Name "SHA256SUMS.txt" -Version $version -ErrorRecord $_)
            }

            # Verificacion exacta antes de extraer: el nombre coincide cadena a cadena.
            $expected = $null
            foreach ($line in (Get-Content -Path $sumsPath)) {
                $parts = $line -split '\s+', 3
                if ($parts.Count -ge 2 -and $parts[1].TrimStart("*") -ceq $archiveName) { $expected = $parts[0].ToLowerInvariant(); break }
            }
            if ([string]::IsNullOrWhiteSpace($expected)) { throw "ERROR [checksum_mismatch]: SHA256SUMS.txt no contiene ninguna l${i}nea para $archiveName; instalaci${o}n abortada." }
            $actual = (Get-FileHash -Path $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($actual -cne $expected) { throw "ERROR [checksum_mismatch]: el checksum de $archiveName no coincide con SHA256SUMS.txt; instalaci${o}n abortada." }
            # MB decimales con un decimal y coma, con la cultura invariante para no
            # depender de la de la sesion; la linea en blanco cierra el bloque. El
            # tamano sale de .NET y no de Get-Item, que es un cmdlet de modulo.
            $watch.Stop()
            $megabytes = (([IO.FileInfo]$archivePath).Length / 1000000).ToString("0.0", [Globalization.CultureInfo]::InvariantCulture).Replace('.', ',')
            $seconds = [int][math]::Round($watch.Elapsed.TotalSeconds)
            Write-BootstrapLog "$megabytes MB en $seconds s; checksum verificado."
            Write-BootstrapLog ""

            # Antes de extraer, el archivo y su contenido conviven en el staging.
            # La guarda previa de 512 MiB cubre el pico medido; si la extraccion
            # falla, su excepcion se clasifica como error de E/S.
            # API de .NET con la firma de dos argumentos, comun a .NET Framework
            # (Windows PowerShell 5.1) y a .NET (PowerShell 7+): Expand-Archive
            # depende del modulo que resuelva PSModulePath y puede ser el de otro
            # runtime. $staging es un directorio propio y vacio: no hay nada que
            # sobrescribir.
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            try {
                [IO.Compression.ZipFile]::ExtractToDirectory($archivePath, $staging)
            } catch {
                throw "ERROR [io_error]: no se pudo extraer $archiveName en $staging (un disco lleno lo explica; libera espacio y repite): $_"
            }
            $exe = Join-Path $staging "$App.exe"
            if (-not (Test-Path $exe)) { throw "ERROR [bundle_invalid]: el archivo no contiene el ejecutable esperado: $App.exe." }
            $incompatible = "ERROR [binary_incompatible]: el binario descargado ($target) no arranca en este sistema. Alternativa: compila desde la fuente siguiendo docs/BUILD.md. La instalaci${o}n existente no se ha modificado."
            try {
                & $exe --version | Out-Null
            } catch {
                throw $incompatible
            }
            if ($LASTEXITCODE -ne 0) { throw $incompatible }

            $installArgs = @("self", "install")
            if ($noSetup) { $installArgs += "--no-setup" }
            if ($noModifyPath) { $installArgs += "--no-modify-path" }
            if ($yes) { $installArgs += "--yes" }
            & $exe @installArgs
            $Result.ExitCode = $LASTEXITCODE
            if ($Result.ExitCode -eq 0 -and -not $noModifyPath) {
                # Una cancelacion devuelve codigo 0 pero no instala el comando;
                # no anadir el PATH respeta quien eligio no tocarlo.
                if (($env:Path -split ';') -notcontains $programDir) { $env:Path = "$env:Path;$programDir" }
                if (Test-Path (Join-Path $programDir "$App.exe")) {
                    Write-BootstrapLog "El comando ya est${a} disponible en esta ventana."
                }
            }
        } finally {
            # Un borrado fallido no cambia el codigo de salida: se avisa con la ruta.
            try {
                Remove-Item -Path $staging -Recurse -Force -ErrorAction Stop
            } catch {
                Write-BootstrapLog "AVISO: no se pudo borrar el directorio temporal ${staging}: $_ Borralo manualmente."
            }
        }
    }

    if ($InvocationName -eq ".") { return }
    $fromFile = -not [string]::IsNullOrEmpty($InvocationName)
    # Falla cerrado: solo un `self install` que llega a ejecutarse fija otro codigo.
    $result = @{ ExitCode = 1 }
    try {
        Invoke-BootstrapInstall -Result $result
    } catch {
        # No terminante a proposito: bajo `irm | iex` la sesion sigue viva.
        Write-Error $_ -ErrorAction Continue
        $result.ExitCode = 1
    }
    # Bajo `irm | iex` nunca se usa `exit`: un error no cierra la consola.
    if ($fromFile) { exit $result.ExitCode }
} -InvocationName $MyInvocation.InvocationName @args
