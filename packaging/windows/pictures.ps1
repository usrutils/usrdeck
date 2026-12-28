# SPDX-FileCopyrightText: 2026 Arne K.
# SPDX-License-Identifier: EUPL-1.2
#
# Takes pictures of the installer and of the window on a build machine, because nobody looks at it.
# Like try.ps1 it is only for machines that are thrown away.
#
# Usage: pictures.ps1 -Dist FOLDER -Out FOLDER

param([Parameter(Mandatory)][string]$Dist, [Parameter(Mandatory)][string]$Out)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$folder = Join-Path $env:LOCALAPPDATA 'Programs\usrdeck'

function Save-Screen([string]$Name) {
    $area = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $image = New-Object System.Drawing.Bitmap $area.Width, $area.Height
    $canvas = [System.Drawing.Graphics]::FromImage($image)
    $canvas.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $image.Save((Join-Path $Out "$Name.png"))
    $canvas.Dispose()
    $image.Dispose()
}

(New-Object -ComObject Shell.Application).MinimizeAll()
$setup = (Get-Item "$Dist\*-setup.exe").FullName

# Through the pages with the Enter key, once in each language.
foreach ($language in 'de', 'en') {
    $program = Start-Process $setup -ArgumentList "/LANG=$language", '/CURRENTUSER' -PassThru
    Start-Sleep 6
    Save-Screen "setup-$language-1"
    foreach ($page in 2, 3) {
        [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
        Start-Sleep 3
        Save-Screen "setup-$language-$page"
    }
    Start-Sleep 15
    Save-Screen "setup-$language-4"
    Get-Process | Where-Object { $_.ProcessName -like 'usrdeck*' } | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep 2
}
(Get-Item "$folder\*.exe").VersionInfo | Format-List | Out-File (Join-Path $Out 'version.txt')

# The window with a deck in memory.
Start-Process "$folder\usrdeckd.exe" -ArgumentList '--simulate' -RedirectStandardError (Join-Path $Out 'log-usrdeckd.txt')
Start-Sleep 5
$program = Start-Process "$folder\usrdeck.exe" -PassThru -RedirectStandardError (Join-Path $Out 'log-usrdeck.txt')
Start-Sleep 12
Save-Screen 'usrdeck'
if ($program.HasExited) { Write-Error "usrdeck has ended with $($program.ExitCode)." -ErrorAction Continue }

$crashes = Join-Path $env:LOCALAPPDATA 'usrutils\usrdeck\state\crashes'
if (Test-Path $crashes) { Copy-Item "$crashes\*" $Out }

# Also shows whether the uninstaller closes the open window.
Start-Process "$folder\unins000.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES' -Wait
Start-Sleep 5
if (Test-Path $folder) { Write-Error 'The folder is still there.' -ErrorAction Continue }
if (Get-Process usrdeck, usrdeckd -ErrorAction SilentlyContinue) { Write-Error 'usrdeck still runs.' -ErrorAction Continue }
