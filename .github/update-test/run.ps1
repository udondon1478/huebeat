# Never install on a developer PC or a self-hosted runner.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:GITHUB_EVENT_NAME -ne 'push' -or
    $env:GITHUB_REF -notlike 'refs/heads/update-test/*' -or
    $env:CI_ROOT -ne (Join-Path $env:RUNNER_TEMP 'huebeat-test')) { throw 'Disposable runner required' }

$root = $env:CI_ROOT
$source = Join-Path $root 'source'
$evidence = Join-Path $root 'evidence'
$settings = Join-Path $env:APPDATA 'pw.hue2.app'
$exe = Join-Path $env:LOCALAPPDATA 'huebeat\app.exe'
$old = Join-Path $root 'huebeat_0.3.0_x64-setup.exe'
$baseline = '65538f547f6dff15cc6c2f5bfd4a28e499f934cc7e3b2d324d4ed2d821eb5b40'
New-Item -ItemType Directory -Path $root,$source,$evidence | Out-Null

function Record-Result([string]$message) {
    Write-Host $message
    Add-Content -LiteralPath "$evidence\events.txt" -Value $message -Encoding utf8
}
function Assert-Installed([string]$version) {
    $actual = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
    if ($actual -notin @($version,"$version.0")) { throw "Expected $version, got $actual" }
    Record-Result "Installed file version $actual"
}
function Invoke-Package([string]$file, [string[]]$options) {
    # NSIS identifies processes by filename. Refuse unrelated matches.
    foreach ($process in @(Get-Process -Name app -ErrorAction SilentlyContinue)) {
        if ($process.Path -ne $exe) { throw 'Unrelated process named app' }
    }
    $installer = Start-Process -FilePath $file -ArgumentList $options -PassThru
    if (!$installer.WaitForExit(180000)) { throw 'NSIS timed out' }
    if ($installer.ExitCode -ne 0) { throw "NSIS exit $($installer.ExitCode)" }
}
function Assert-Preserved {
    foreach ($item in $hashes.GetEnumerator()) {
        if ((Get-FileHash -LiteralPath $item.Key -Algorithm SHA256).Hash -ne $item.Value) {
            throw 'Fixture bytes changed'
        }
    }
    if (Test-Path -LiteralPath "$settings\ci-began") { throw 'Unexpected auto-start' }
    Record-Result 'Settings and notes byte-identical, no start attempt'
}
function Wait-NewProcess([int]$previous) {
    for ($i=0; $i -lt 120; $i++) {
        $running = @(Get-Process -Name app -ErrorAction SilentlyContinue)
        if ($running.Count -eq 1 -and $running[0].Id -ne $previous -and
            $running[0].Path -eq $exe -and $running[0].MainWindowHandle -ne 0) {
            return $running[0]
        }
        Start-Sleep -Milliseconds 500
    }
    throw 'Expected a new installed app window'
}

if ((Test-Path -LiteralPath $exe) -or (Test-Path -LiteralPath $settings)) { throw 'Runner not clean' }
Set-Location $env:GITHUB_WORKSPACE
Copy-Item -Path app,crates,Cargo.toml,Cargo.lock,README.md,LICENSE -Destination $source -Recurse
Invoke-WebRequest -Uri 'https://github.com/udondon1478/huebeat/releases/download/v0.3.0/huebeat_0.3.0_x64-setup.exe' -OutFile $old
if ((Get-FileHash $old -Algorithm SHA256).Hash -ne $baseline) { throw 'v0.3.0 SHA-256 mismatch' }
Record-Result "v0.3.0 SHA-256 $baseline"
Invoke-Package $old @('/S')
Assert-Installed '0.3.0'

# Let the unconfigured application finish opening before seeding ready settings.
$initial = Start-Process -FilePath $exe -PassThru
$window = Wait-NewProcess 0
if ($window.Id -ne $initial.Id) { throw 'Unexpected baseline process' }
$env:LISTEN_MODEL_DIR = Join-Path $root 'model'
Copy-Item -LiteralPath (Join-Path (Split-Path $exe) 'listen-model') -Destination $env:LISTEN_MODEL_DIR -Recurse
$env:CI_SETTINGS = $settings
node "$PSScriptRoot\build.mjs" seed
if ($LASTEXITCODE) { throw 'Model validation or fixture setup failed' }
$hashes = @{}
foreach ($name in 'performance.json','performances\1-1.notes.csv','performances\1-1.csv') {
    $path = Join-Path $settings $name
    $hashes[$path] = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
}
Record-Result 'Verified model and DLL against MODEL.md, seeded synthetic settings'

Set-Location "$source\app"
npm.cmd ci --no-audit --no-fund
if ($LASTEXITCODE) { throw 'npm ci failed' }
cargo fetch --locked
if ($LASTEXITCODE) { throw 'cargo fetch failed' }
node "$PSScriptRoot\build.mjs" build
if ($LASTEXITCODE) { throw 'Build failed' }
Record-Result 'NSIS with committed public key, no signing'
Assert-Preserved
if ($initial.HasExited) { throw 'Old app stopped before upgrade' }
[IO.File]::WriteAllText("$settings\updated-version",'0.3.1')
Invoke-Package "$root\huebeat_0.3.1_x64-setup.exe" @('/P','/UPDATE','/R','/ARGS')
if (!$initial.HasExited) { throw 'Old process survived replacement' }
$middle = Wait-NewProcess $initial.Id
Assert-Installed '0.3.1'
Assert-Preserved
Record-Result 'Replaced a running v0.3.0 and restarted with NSIS updater arguments'

$null = $middle.Handle
node "$PSScriptRoot\exercise.mjs"
if ($LASTEXITCODE) { throw 'Missing release check failed' }
if (!$middle.WaitForExit(30000)) { throw 'Close timed out' }
Record-Result "After Close: HasExited=$($middle.HasExited), ExitCode=$($middle.ExitCode)"
if ($middle.ExitCode -ne 0) { throw 'Nonzero exit' }
if (Get-Process -Id $middle.Id -ErrorAction SilentlyContinue) { throw 'Still alive' }
Record-Result 'PASS: Close button exited normally'
Assert-Preserved
