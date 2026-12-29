$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:GITHUB_EVENT_NAME -ne 'push' -or
    $env:GITHUB_REF -notlike 'refs/heads/ci/trial/*') { throw 'Disposable Windows runner required' }

$exe = Join-Path $env:LOCALAPPDATA 'huebeat\app.exe'
$dir = Join-Path $env:APPDATA 'pw.hue2.app'
$prefs = Join-Path $dir 'performance.json'
$previousVersion = '0.3.2'
$previous = Join-Path $env:RUNNER_TEMP "previous/huebeat_${previousVersion}_x64-setup.exe"
$previousHash = '4c612d5d29f663453055928e940fe03613b64c3ad751344f235a0cffc359cbe1'
if ((Get-FileHash $previous).Hash -ne $previousHash) { throw 'Unexpected previous trial' }
if ((git rev-parse HEAD:app/src-tauri/updater.pub) -ne '13d9d17d86bfa4487afcf2a7e3752f430719cf21') { throw 'Unexpected update key' }
$old = Join-Path $env:RUNNER_TEMP 'baseline.exe'
$dist = Join-Path $env:GITHUB_WORKSPACE 'trial'
$env:CARGO_TARGET_DIR = Join-Path $env:GITHUB_WORKSPACE 'target'
# MSVC can shorten a profile name to its 8.3 alias before applying path maps.
# Keep the dependency sources in a short, mapped path outside the profile.
$env:CARGO_HOME = Join-Path $env:GITHUB_WORKSPACE 'cargo'
$env:AWS_LC_SYS_CFLAGS = "/experimental:deterministic /pathmap:$env:CARGO_HOME=source"
$env:LISTEN_MODEL_DIR = Join-Path $env:RUNNER_TEMP 'listen-model'
$trialVersion = (Get-Content -Raw app/package.json | ConvertFrom-Json).version
$name = "huebeat_${trialVersion}_x64-setup.exe"
$trial = Join-Path $dist $name
if ((Test-Path $exe) -or (Test-Path $dir)) { throw 'Runner not clean' }

function Install-PackageFile([string]$file, [string]$version) {
    if (Get-Process -Name app -ErrorAction SilentlyContinue) { throw 'Unexpected running application' }
    $installer = Start-Process -FilePath $file -ArgumentList '/S' -PassThru
    if (!$installer.WaitForExit(180000) -or $installer.ExitCode -ne 0) { throw 'NSIS failed' }
    $actual = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
    if ($actual -notin @($version,"$version.0")) { throw "Unexpected version $actual" }
    Write-Host "Installed $actual"
}
function Test-InstalledApp([string]$version, [int]$port) {
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$port"
    $process = Start-Process -FilePath $exe -PassThru
    try {
        node "$PSScriptRoot/check.mjs" $version $port $trialVersion
        if ($LASTEXITCODE) { throw 'Settings check failed' }
        $process.Refresh()
        if ($process.MainWindowTitle -notlike 'huebeat*' -or
            ($version -eq $trialVersion -and $process.MainWindowTitle -notlike "huebeat v$version *")) {
            throw "Wrong window title: $($process.MainWindowTitle)"
        }
        Write-Host "Window: $($process.MainWindowTitle)"
    } finally {
        if (!$process.HasExited -and (!$process.CloseMainWindow() -or !$process.WaitForExit(30000))) {
            throw 'App did not close'
        }
        Remove-Item Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
    }
}

$url = "$env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY/releases/download/v0.3.0/huebeat_0.3.0_x64-setup.exe"
Invoke-WebRequest -Uri $url -OutFile $old
$baseline = '65538f547f6dff15cc6c2f5bfd4a28e499f934cc7e3b2d324d4ed2d821eb5b40'
if ((Get-FileHash $old).Hash -ne $baseline) { throw 'Baseline checksum mismatch' }
Install-PackageFile $old '0.3.0'
Copy-Item -LiteralPath (Join-Path (Split-Path $exe) 'listen-model') -Destination $env:LISTEN_MODEL_DIR -Recurse
New-Item -ItemType Directory -Force -Path $dir,$dist | Out-Null
# No target or device. The application stays on its first setup screen.
[IO.File]::WriteAllText($prefs,'{"input":{"kind":"line","device_id":null,"channels":null},"target":null,"cap":73,"low":true,"cue":"sound","ahead_ms":67,"noise_floor_db":-54,"confirmed":false,"blackout":true}')
Test-InstalledApp '0.3.0' 39661

Push-Location app
try {
    npm.cmd ci --no-audit --no-fund
    if ($LASTEXITCODE) { throw 'Dependency setup failed' }
    node scripts/release.mjs --trial
    if ($LASTEXITCODE) { throw 'Trial packaging failed' }
} finally { Pop-Location }
Copy-Item -LiteralPath (Join-Path $env:CARGO_TARGET_DIR "release/bundle/nsis/$name") -Destination $trial
$digest = (Get-FileHash $trial).Hash.ToLowerInvariant()
Write-Host "Trial SHA256 $digest"
Set-Content -LiteralPath "$dist/SHA256.txt" -Value "$digest  $name" -Encoding ascii
function Test-UpgradeAndRollback([string]$source,[string]$version,[string]$expected,[int]$up,[int]$back) {
    $before = (Get-FileHash $prefs).Hash
    if ((Get-FileHash $trial).Hash -ne $digest) { throw 'Trial checksum mismatch' }
    Install-PackageFile $trial $trialVersion
    node "$PSScriptRoot/paths.mjs" $exe
    if ($LASTEXITCODE) { throw 'Local paths in installed application' }
    if ((Get-FileHash $prefs).Hash -ne $before) { throw 'Upgrade changed settings' }
    Test-InstalledApp $trialVersion $up
    $after = (Get-FileHash $prefs).Hash
    if ((Get-FileHash $source).Hash -ne $expected) { throw 'Rollback checksum mismatch' }
    Install-PackageFile $source $version
    if ((Get-FileHash $prefs).Hash -ne $after) { throw 'Rollback changed settings' }
    Test-InstalledApp $version $back
}
Test-UpgradeAndRollback $old '0.3.0' $baseline 39662 39663

# Start the second round with a non-default choice saved by the previous trial.
Install-PackageFile $previous $previousVersion
$seed = Get-Content -LiteralPath $prefs -Raw | ConvertFrom-Json
$seed | Add-Member -NotePropertyName style -NotePropertyValue @{ color=$false; duck=$true; duck_target='both'; looks=$true }
[IO.File]::WriteAllText($prefs,($seed | ConvertTo-Json -Depth 20 -Compress))
Test-InstalledApp $previousVersion 39664
Test-UpgradeAndRollback $previous $previousVersion $previousHash 39666 39665
Write-Host 'Upgrade and rollback passed'
$endpoint = "$env:GITHUB_SERVER_URL/$env:GITHUB_REPOSITORY/releases/latest/download/latest.json"
$response = Invoke-WebRequest -Uri $endpoint -SkipHttpErrorCheck
Write-Host "Update manifest HTTP status: $($response.StatusCode)"
