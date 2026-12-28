# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2
#
# Tries the files for Windows on a build machine: install, use, update, remove. It stops at the first
# thing that is wrong. Only for machines that are thrown away, because it installs usrdeck and
# changes the settings of the user.
#
# Usage: try.ps1 -Dist FOLDER -Version 13.1-rwx -Log FOLDER

param(
    [Parameter(Mandatory)][string]$Dist,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][string]$Log
)

$ErrorActionPreference = 'Stop'
$Dist = (Resolve-Path $Dist).Path
New-Item -ItemType Directory -Force $Log | Out-Null
$Log = (Resolve-Path $Log).Path
$name = "usrdeck-$Version-windows-x86_64"
$folder = Join-Path $env:LOCALAPPDATA 'Programs\usrdeck'
$settings = Join-Path $env:APPDATA 'usrutils\usrdeck'
$backups = Join-Path $env:LOCALAPPDATA 'usrutils\usrdeck\data\backups'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

function Confirm-That($Fact, [string]$Text) {
    if (-not $Fact) { throw "Wrong: $Text" }
    Write-Host "ok  $Text"
}
function Wait-For([scriptblock]$What, [string]$Text) {
    foreach ($try in 1..60) {
        if (& $What) { Write-Host "ok  $Text"; return }
        Start-Sleep -Milliseconds 500
    }
    throw "Wrong, also after 30 seconds: $Text"
}
function Get-Daemon { Get-Process usrdeckd -ErrorAction SilentlyContinue }
function Get-UserPath { [Environment]::GetEnvironmentVariable('Path', 'User') }

function Test-Versions([string]$In) {
    # All but usrdeckctl have no console, so the output has to go into a file.
    foreach ($program in 'usrdeck', 'usrdeckd', 'usrdeckctl', 'usrdeck-web') {
        $file = Join-Path $Log "version-$program.txt"
        $process = Start-Process "$In\$program.exe" -ArgumentList '--version' -Wait -PassThru -NoNewWindow -RedirectStandardOutput $file
        $text = (Get-Content -Raw $file) + ''
        Confirm-That ($process.ExitCode -eq 0 -and $text.Trim() -eq "$program $Version") "$program --version says $($text.Trim())"
    }
}

# A daemon with a deck in memory, and usrdeckctl that talks to it.
function Test-Deck([string]$In) {
    Start-Process "$In\usrdeckd.exe" -ArgumentList '--simulate' -RedirectStandardError (Join-Path $Log 'usrdeckd.txt')
    $ctl = "$In\usrdeckctl.exe"
    Wait-For { & $ctl status 2>$null | Out-Null; $LASTEXITCODE -eq 0 } 'usrdeckctl reaches usrdeckd'
    & $ctl status
    & $ctl profile new 'From the try'
    Confirm-That ($LASTEXITCODE -eq 0) 'usrdeckctl makes a profile'
    Confirm-That ((& $ctl profile list) -match 'From the try') 'the profile is in the list'
    & $ctl press 1
    Confirm-That ($LASTEXITCODE -eq 0) 'usrdeckctl presses a key'
}

function Install-Setup([string[]]$More) {
    $options = @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/CURRENTUSER') + $More
    # Not with -Wait. That also waits for usrdeckd, which an update starts again and which stays.
    $process = Start-Process "$Dist\$name-setup.exe" -ArgumentList $options -PassThru
    $null = $process.Handle # Without this, PowerShell does not know the exit code later.
    if (-not $process.WaitForExit(180000)) { throw 'Wrong: the installer takes longer than 3 minutes' }
    Confirm-That ($process.ExitCode -eq 0) 'the installer ends without an error'
}

Write-Host '== Install'
Install-Setup '/TASKS="path,login"', "/LOG=`"$Log\setup-install.log`""
Test-Versions $folder
Confirm-That ((Get-UserPath) -like "*$folder*") 'the folder is in PATH'
Confirm-That ((Get-ItemProperty $run).usrdeckd -eq "`"$folder\usrdeckd.exe`"") 'usrdeckd starts at login'
Confirm-That (Test-Path (Join-Path ([Environment]::GetFolderPath('Programs')) 'usrdeck.lnk')) 'usrdeck is in the start menu'
Confirm-That (Test-Path "$folder\LICENSES") 'the licenses are there'

Write-Host '== Use'
Test-Deck $folder
Confirm-That (Test-Path $settings) 'the settings are in %APPDATA%'

Write-Host '== Update while it runs'
$old = (Get-Daemon).Id
Install-Setup "/LOG=`"$Log\setup-update.log`""
Wait-For { (Get-Daemon) -and (Get-Daemon).Id -ne $old } 'usrdeckd was ended and started again'
Confirm-That (@(Get-ChildItem "$backups\settings-*").Count -eq 1) 'there is a copy of the settings'
Confirm-That (Get-ChildItem -Recurse "$backups\settings-*" -Filter '*.json') 'the copy has files'
Confirm-That (@((Get-UserPath) -split ';' -eq $folder).Count -eq 1) 'the folder is in PATH only once'

Write-Host '== Remove while it runs'
Start-Process "$folder\unins000.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', "/LOG=`"$Log\setup-remove.log`"" -Wait
Wait-For { -not (Test-Path $folder) } 'the folder is gone'
Confirm-That (-not (Get-Daemon)) 'usrdeckd has ended'
Confirm-That ((Get-UserPath) -notlike "*$folder*") 'the folder is not in PATH any more'
Confirm-That (-not (Get-ItemProperty $run -ErrorAction SilentlyContinue).usrdeckd) 'nothing starts at login any more'
Confirm-That (Get-ChildItem -Recurse $settings -Filter '*.json') 'the settings are still there'

Write-Host '== Portable'
$portable = Join-Path ([IO.Path]::GetTempPath()) 'usrdeck-portable'
Expand-Archive "$Dist\$name-portable.zip" $portable
$portable = Join-Path $portable "$name-portable"
$before = Get-ChildItem -Recurse -File $settings | Measure-Object LastWriteTime -Maximum
Test-Versions $portable
Test-Deck $portable
Confirm-That (Get-ChildItem -Recurse "$portable\usrdeck-data" -Filter '*.json') 'the files are in usrdeck-data'
& "$portable\usrdeckctl.exe" quit
Wait-For { -not (Get-Daemon) } 'usrdeckctl quit ends usrdeckd'
$after = Get-ChildItem -Recurse -File $settings | Measure-Object LastWriteTime -Maximum
Confirm-That ($before.Count -eq $after.Count -and $before.Maximum -eq $after.Maximum) 'the settings of the user are as before'

Write-Host '== install.ps1'
# Like tools/serve-installer: the folders of a release, and what the script reads from GitHub.
$web = Join-Path ([IO.Path]::GetTempPath()) 'usrdeck-server'
New-Item -ItemType Directory -Force "$web\$Version" | Out-Null
Copy-Item "$Dist\$name.zip" "$web\$Version"
Copy-Item "$PSScriptRoot\..\install.ps1" $web
$sum = (Get-FileHash -Algorithm SHA256 "$Dist\$name.zip").Hash.ToLower()
Set-Content "$web\$Version\SHA256SUMS" "$sum  $name.zip"
Set-Content "$web\releases" "[{`"tag_name`": `"$Version`"}]"
$server = Start-Process python -ArgumentList '-I', '-m', 'http.server', '--bind', '127.0.0.1', '--directory', "`"$web`"", '8642' -PassThru -WindowStyle Hidden
try {
    $address = 'http://127.0.0.1:8642'
    Wait-For { try { (Invoke-WebRequest "$address/releases").StatusCode -eq 200 } catch { $false } } 'the server answers'
    $env:USRDECK_INSTALL_FROM = $address
    # The PowerShell that is part of Windows, and the way people start it.
    foreach ($time in 'installs', 'updates') {
        powershell -NoProfile -ExecutionPolicy Bypass -Command "irm $address/install.ps1 | iex"
        Confirm-That ($LASTEXITCODE -eq 0) "install.ps1 $time"
        Test-Versions $folder
        if ($time -eq 'installs') { Test-Deck $folder }
        else { Wait-For { Get-Daemon } 'usrdeckd runs again' }
    }
    powershell -NoProfile -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((irm $address/install.ps1))) -Uninstall"
    Confirm-That ($LASTEXITCODE -eq 0) 'install.ps1 -Uninstall'
    Confirm-That (-not (Test-Path $folder)) 'the folder is gone'
    Confirm-That (-not (Get-Daemon)) 'usrdeckd has ended'
    Confirm-That ((Get-UserPath) -notlike "*$folder*") 'the folder is not in PATH any more'
}
finally {
    $env:USRDECK_INSTALL_FROM = $null
    $server | Stop-Process -Force -ErrorAction SilentlyContinue
}
Write-Host 'All of it works.'
