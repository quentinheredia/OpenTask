# Installs each built installer on this machine and checks it: files, manifest,
# a running window, and removal. For CI or a throwaway machine; needs an
# elevated PowerShell.
#
#   Windows/packaging/test.ps1 <folder with the bundles>
param([Parameter(Mandatory)][string]$Bundles)
$ErrorActionPreference = 'Stop'

function Find-Install {
    $keys = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*',
            'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'
    Get-ItemProperty $keys -ErrorAction SilentlyContinue |
        Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -eq 'sysmon' }
}

function Invoke-Checked([string]$Program, [string[]]$Arguments) {
    $process = Start-Process $Program $Arguments -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "$Program $Arguments exited with $($process.ExitCode)" }
}

function Test-Installed([string]$Kind) {
    if (-not (Find-Install)) { throw "$Kind did not register an uninstaller" }
    $exe = Join-Path $env:ProgramFiles 'sysmon\sysmon-app.exe'
    if (-not (Test-Path $exe)) { throw "$Kind did not install $exe" }

    $text = [Text.Encoding]::UTF8.GetString([IO.File]::ReadAllBytes($exe))
    $levels = [regex]::Matches($text, 'requestedExecutionLevel\s+level="(\w+)"') | ForEach-Object { $_.Groups[1].Value }
    if ("$levels" -ne 'asInvoker') { throw "the execution level is '$levels'" }

    $app = Start-Process $exe -PassThru
    try {
        foreach ($second in 1..30) {
            Start-Sleep 1
            $app.Refresh()
            if ($app.HasExited) { throw "$exe exited with $($app.ExitCode)" }
            if ($app.MainWindowTitle -eq 'sysmon') { break }
        }
        if ($app.MainWindowTitle -ne 'sysmon') { throw 'no window appeared' }
        # The collector starts after the web view, and has an ETW session
        # because this runs elevated. Closing the window must end it.
        $counted = $false
        foreach ($second in 1..60) {
            logman query sysmon-net -ets | Out-Null
            if ($LASTEXITCODE -eq 0) { $counted = $true; break }
            Start-Sleep 1
        }
        if (-not $counted) { throw 'the app had no ETW session, though elevated' }
        Write-Host "    measuring $second s after the window"
        [void]$app.CloseMainWindow()
        if (-not $app.WaitForExit(10000)) { throw 'it did not close' }
        logman query sysmon-net -ets | Out-Null
        if ($LASTEXITCODE -eq 0) { throw 'the ETW session outlived the app' }
    } finally {
        if (-not $app.HasExited) { $app.Kill() }
    }
    Write-Host "ok: $Kind installs an asInvoker app that opens, counts and closes"
}

$msi = (Get-ChildItem $Bundles -Recurse -Filter *.msi).FullName
$setup = (Get-ChildItem $Bundles -Recurse -Filter *-setup.exe).FullName

Invoke-Checked msiexec @('/i', "`"$msi`"", '/qn', '/norestart')
Test-Installed 'the MSI'
Invoke-Checked msiexec @('/x', "`"$msi`"", '/qn', '/norestart')
if (Find-Install) { throw 'the MSI left an entry behind' }

Invoke-Checked $setup @('/S')
Test-Installed 'the NSIS setup'
Invoke-Checked (Join-Path $env:ProgramFiles 'sysmon\uninstall.exe') @('/S')
foreach ($second in 1..30) { if (-not (Find-Install)) { break }; Start-Sleep 1 }
if (Find-Install) { throw 'the NSIS setup left an entry behind' }
Write-Host 'ok: both uninstall'
exit 0
