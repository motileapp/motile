# Installs the Motile server on this Windows machine and links it to your account:
#
#   $env:MOTILE_CODE='<code>'; irm https://motile.app/i.ps1 | iex
#
# The code comes from the install command the Motile client shows; without one, the server installed
# here is updated and stays linked as it was. MOTILE_AUTH_URL links the server with another auth
# server than Motile's, and MOTILE_DOWNLOAD_URL downloads it from another place than the latest
# release. The programs go to %LOCALAPPDATA%\Programs\Motile, where the server updates itself
# without administrator rights.

& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $code = $env:MOTILE_CODE
    Remove-Item Env:MOTILE_CODE -ErrorAction SilentlyContinue
    $downloadUrl = if ($env:MOTILE_DOWNLOAD_URL) { $env:MOTILE_DOWNLOAD_URL } else { 'https://github.com/motileapp/motile/releases/latest/download' }

    # The machine's own architecture: the process's variable and .NET Framework both say the one
    # an emulated PowerShell runs as.
    $machine = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Environment').PROCESSOR_ARCHITECTURE
    $target = switch ($machine) {
        'AMD64' { 'x86_64-pc-windows-msvc' }
        'ARM64' { 'aarch64-pc-windows-msvc' }
        default { throw "motile: unsupported machine: $machine" }
    }

    $folder = Join-Path $env:LOCALAPPDATA 'Programs\Motile'
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("motile-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        Write-Host 'Downloading Motile...'
        $archive = Join-Path $tmp 'motile.zip'
        Invoke-WebRequest -UseBasicParsing -Uri "$downloadUrl/motile-$target.zip" -OutFile $archive
        # Windows' own tar, which reads C:\ as a path where Git's reads it as a host.
        & (Join-Path $env:SystemRoot 'System32\tar.exe') -xf $archive -C $tmp
        if ($LASTEXITCODE -ne 0) { throw 'motile: the download could not be unpacked' }

        # A server that runs is stopped first, so its programs can be replaced.
        $installed = Join-Path $folder 'motile.exe'
        if (Test-Path $installed) { & (Join-Path $tmp 'motile.exe') stop | Out-Null }

        New-Item -ItemType Directory -Force -Path $folder | Out-Null
        foreach ($name in 'motile.exe', 'motilew.exe') {
            $placed = Join-Path $folder $name
            if (Test-Path $placed) { Move-Item -Force $placed "$placed.old-$PID" }
            Copy-Item (Join-Path $tmp $name) $placed
        }
    } finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }

    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not $userPath) { $userPath = '' }
    if (-not (($userPath -split ';') -contains $folder)) {
        $entries = @($userPath.TrimEnd(';'), $folder) | Where-Object { $_ }
        [Environment]::SetEnvironmentVariable('Path', ($entries -join ';'), 'User')
    }
    $env:Path = "$env:Path;$folder"

    if ($code) { & $installed setup $code } else { & $installed setup }
}
