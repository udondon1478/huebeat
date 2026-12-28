$ErrorActionPreference='Stop'
Set-Location "$PSScriptRoot\.."
$root=if($env:CARGO_TARGET_DIR){[IO.Path]::GetFullPath($env:CARGO_TARGET_DIR)}else{(Resolve-Path ..).Path+'\target'}
$fixture=Join-Path $root ('update-test-'+[guid]::NewGuid())
$old=$env:HUEBEAT_TEST_SIGNATURE
try {
 [void](New-Item -ItemType Directory -Path $fixture)
 $env:HUEBEAT_TEST_SIGNATURE=$fixture
 $build=Join-Path $root 'signing-test'
 cargo build --locked --release --manifest-path scripts/signing/Cargo.toml --target-dir $build
 if($LASTEXITCODE){throw 'Tool build failed'}
 $tool=Join-Path $build 'release\huebeat-signing.exe'
 $p=[guid]::NewGuid().ToString('N')+[guid]::NewGuid().ToString('N')
 $public=Join-Path $fixture 'fixture.pub'
 [IO.File]::WriteAllText("$fixture\data",'fixture')
 $p | & $tool create "$fixture\fixture.key" $public
 if($LASTEXITCODE){throw 'Fixture key creation failed'}
 Copy-Item "$fixture\fixture.key" "$fixture\backup"
 $p | & $tool verify "$fixture\backup" $public
 if($LASTEXITCODE){throw 'Backup failed'}
 $p | & $tool sign "$fixture\backup" $public "$fixture\data" "$fixture\fixture.sig" 999.0.0
 if($LASTEXITCODE){throw 'Signature failed'}
 cargo test --locked -p app --features update-fixture --lib stage::update::tests -- --include-ignored --nocapture
 if($LASTEXITCODE){throw 'Local updater test failed'}
}finally{
 $env:HUEBEAT_TEST_SIGNATURE=$old
 if((Test-Path -LiteralPath $fixture) -and (Resolve-Path -LiteralPath $fixture).Path -eq $fixture){
  foreach($name in 'fixture.key','backup','fixture.pub','data','fixture.sig'){
   $file=Join-Path $fixture $name
   if(Test-Path -LiteralPath $file){Remove-Item -LiteralPath $file}
  }
  [IO.Directory]::Delete($fixture)
 }
}
