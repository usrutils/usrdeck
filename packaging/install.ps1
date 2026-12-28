# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2
#
# Installs usrdeck from a GitHub release for the current user, without administrator rights.
#
#   irm https://github.com/usrutils/usrdeck/raw/main/packaging/install.ps1 | iex
#
# With options:
#
#   & ([scriptblock]::Create((irm https://github.com/usrutils/usrdeck/raw/main/packaging/install.ps1))) -Version 13.1-rwx
#
# Run it again to update. It writes the programs to %LOCALAPPDATA%\Programs\usrdeck, adds that folder
# to your PATH, and makes an entry in the start menu. Before an update it closes usrdeck and copies
# your profiles and settings.
#
# USRDECK_INSTALL_FROM is another address to install from, like in install.sh. It has to start with
# https://, or with http://127.0.0.1 for a server on this computer.

param(
    # Install this version, for example 13.1-rwx. Without it: the newest rwx, else rw, else r.
    [string]$Version,
    # Remove usrdeck. Your profiles and settings stay.
    [switch]$Uninstall
)

# In a block of its own, so that iex leaves nothing behind in the session.
& {
    $ErrorActionPreference = 'Stop'
    # The progress bar makes downloads slow in Windows PowerShell.
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $repo = 'usrutils/usrdeck'
    $form = '^[1-9][0-9]*(\.[1-9][0-9]*)?-(r|rw|rwx)$'
    $api = "https://api.github.com/repos/$repo/releases?per_page=100"
    $download = "https://github.com/$repo/releases/download"

    if ($PSVersionTable.PSEdition -eq 'Core' -and -not $IsWindows) {
        throw 'This script is for Windows. For Linux there is install.sh.'
    }
    if ($env:USRDECK_INSTALL_FROM) {
        $address = '\A(http://(127\.0\.0\.1|localhost)(:[0-9]{1,5})?|https://[A-Za-z0-9.-]+(:[0-9]{1,5})?(/[A-Za-z0-9._/-]*)?)\z'
        if ($env:USRDECK_INSTALL_FROM -cnotmatch $address) {
            throw 'USRDECK_INSTALL_FROM has to start with https://, or with http://127.0.0.1 for a server on this computer.'
        }
        $download = $env:USRDECK_INSTALL_FROM.TrimEnd('/')
        $api = "$download/releases"
    }
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\usrdeck'
    $shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'usrdeck.lnk'
    $autostart = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

    # The raw text, because reading PATH as usual replaces variables like %USERPROFILE% in it.
    function Update-UserPath([bool]$Add) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
        try {
            $old = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
            $parts = @($old -split ';' | Where-Object { $_ -and $_.TrimEnd('\') -ne $dir })
            if ($Add) { $parts += $dir }
            $new = $parts -join ';'
            if ($new -ne $old) { $key.SetValue('Path', $new, 'ExpandString') }
        }
        finally {
            $key.Dispose()
        }
        # Tells open programs that a variable has changed.
        [Environment]::SetEnvironmentVariable('USRDECK_INSTALL', $null, 'User')
    }

    # Only from our folder. Programs with the same name in other folders are not ours.
    function Get-Running([string]$Name) {
        @(Get-Process -Name $Name -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -eq (Join-Path $dir "$Name.exe") })
    }
    function Wait-End([string]$Name) {
        foreach ($try in 1..60) {
            if (-not (Get-Running $Name)) { return }
            Start-Sleep -Milliseconds 250
        }
        throw "$Name.exe is still running, so nothing was changed. Close it and try again."
    }
    # The window first, because it starts usrdeckd again. Says whether usrdeckd ran.
    function Stop-Usrdeck {
        Get-Running 'usrdeck' | ForEach-Object { [void]$_.CloseMainWindow() }
        Wait-End 'usrdeck'
        $ran = [bool](Get-Running 'usrdeckd')
        if ($ran) {
            Start-Process (Join-Path $dir 'usrdeckctl.exe') -ArgumentList 'quit' -Wait -WindowStyle Hidden
            Wait-End 'usrdeckd'
        }
        # It ends with usrdeckd, a moment later, and has nothing to save.
        try { Wait-End 'usrdeck-web' }
        catch {
            Get-Running 'usrdeck-web' | Stop-Process -Force
            Wait-End 'usrdeck-web'
        }
        return $ran
    }

    if ($Uninstall) {
        if (-not (Test-Path $dir)) {
            Write-Host 'usrdeck is not installed.'
            return
        }
        [void](Stop-Usrdeck)
        # The installer has its own way, which also removes the entry in the Windows settings.
        $own = Join-Path $dir 'unins000.exe'
        if (Test-Path $own) { Start-Process $own -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES' -Wait }
        if (Test-Path $dir) { Remove-Item -Recurse -Force $dir }
        if (Test-Path $shortcut) { Remove-Item -Force $shortcut }
        $entry = (Get-ItemProperty $autostart -ErrorAction SilentlyContinue).usrdeckd
        if ($entry -and $entry.Trim('"') -eq (Join-Path $dir 'usrdeckd.exe')) {
            Remove-ItemProperty $autostart -Name 'usrdeckd'
        }
        Update-UserPath $false
        Write-Host 'Removed usrdeck. Your profiles and settings are still in %APPDATA%\usrutils\usrdeck,'
        Write-Host 'and plugins and pictures in %LOCALAPPDATA%\usrutils\usrdeck.'
        return
    }

    # On ARM, Windows 11 also runs programs for x86_64.
    if (-not [Environment]::Is64BitOperatingSystem) {
        throw 'There is no usrdeck for 32-bit Windows.'
    }

    if ($Version) {
        if ($Version -cnotmatch $form) {
            throw "$Version is not a version of usrdeck. They look like 13-rw or 13.1-rwx."
        }
    }
    else {
        # The newest one is first.
        $releases = Invoke-RestMethod $api
        $tags = @($releases | ForEach-Object { $_.tag_name } | Where-Object { $_ -cmatch $form })
        foreach ($letters in 'rwx', 'rw', 'r') {
            $Version = $tags | Where-Object { $_.EndsWith("-$letters") } | Select-Object -First 1
            if ($Version) { break }
        }
        if (-not $Version) { throw 'There is no release of usrdeck yet.' }
    }

    $name = "usrdeck-$Version-windows-x86_64"
    $from = "$download/$Version"
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ('usrdeck-' + [Guid]::NewGuid())
    New-Item -ItemType Directory $tmp | Out-Null
    try {
        Write-Host "Downloading usrdeck $Version"
        Invoke-WebRequest -UseBasicParsing "$from/$name.zip" -OutFile "$tmp\usrdeck.zip"
        Invoke-WebRequest -UseBasicParsing "$from/SHA256SUMS" -OutFile "$tmp\SHA256SUMS"
        $wanted = Get-Content "$tmp\SHA256SUMS" |
            ForEach-Object { , ($_ -split '\s+\*?', 2) } |
            Where-Object { $_[1] -eq "$name.zip" } |
            ForEach-Object { $_[0] } |
            Select-Object -First 1
        if (-not $wanted) { throw "SHA256SUMS has no line for $name.zip." }
        if ((Get-FileHash -Algorithm SHA256 "$tmp\usrdeck.zip").Hash -ne $wanted) {
            throw "The checksum of $name.zip is wrong, so nothing was installed. Please try again."
        }
        Expand-Archive "$tmp\usrdeck.zip" $tmp

        $ran = Stop-Usrdeck

        # A newer version may write files that this one cannot read, so keep them as they are now.
        $settings = Join-Path $env:APPDATA 'usrutils\usrdeck'
        if (Test-Path $settings) {
            $backups = Join-Path $env:LOCALAPPDATA 'usrutils\usrdeck\data\backups'
            New-Item -ItemType Directory -Force $backups | Out-Null
            $copy = Join-Path $backups ('settings-' + (Get-Date -Format 'yyyy-MM-dd-HHmmss'))
            Copy-Item -Recurse -Force $settings $copy
            Write-Host "Saved a copy of your profiles and settings: $copy"
            # The names sort by date. Only the 10 newest stay.
            Get-ChildItem -Directory "$backups\settings-*" | Sort-Object Name -Descending |
                Select-Object -Skip 10 | Remove-Item -Recurse -Force
        }

        New-Item -ItemType Directory -Force $dir | Out-Null
        Copy-Item -Recurse -Force "$tmp\$name\*" $dir

        $shell = New-Object -ComObject WScript.Shell
        $link = $shell.CreateShortcut($shortcut)
        $link.TargetPath = Join-Path $dir 'usrdeck.exe'
        $link.Save()
        Update-UserPath $true
        if ($ran) { Start-Process (Join-Path $dir 'usrdeckd.exe') }
    }
    finally {
        Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
    }
    Write-Host "Installed usrdeck $Version to $dir"
    Write-Host 'Open it from the start menu. In a new terminal, usrdeckctl works too.'
    Write-Host 'Only one program can use a deck at a time, so quit other deck software first.'
}
