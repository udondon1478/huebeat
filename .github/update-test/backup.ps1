$ErrorActionPreference='Stop'
if($env:RUNNER_ENVIRONMENT -ne 'github-hosted'){throw 'Disposable runner required'}
$Tool=Join-Path $env:CI_ROOT 'tools\release\huebeat-signing.exe'
if(!(Test-Path -LiteralPath $Tool)){throw 'Build the signing tool first'}
$root=Join-Path $env:CI_ROOT ('mock-'+[guid]::NewGuid())
# Only test copies run. Replace external interfaces before writing the copy.
$src=(Get-Content app/scripts/sign.ps1 -Raw -Encoding utf8).Replace("`r","")
$src=$src.Substring(0,$src.IndexOf("Add-Type @'"))+$src.Substring($src.IndexOf('$embeddedKey='))
$src=$src.Replace("Join-Path $"+'HOME ''.huebeat-signing''','Join-Path $env:TEST_AREA ''original''').Replace('huebeat.release.signing.v1','mock.sign.review3')
$src=$src.Replace('[SigningVault]::Read($target)','(Read-Fake)').Replace('[SigningVault]::Save($target,$password)','Save-Fake')
$src=$src.Replace('Invoke-Item -LiteralPath $dir','')
$src=$src.Replace('Add-Type -Path "$PSScriptRoot\SigningClipboard.cs" -ReferencedAssemblies System.Windows.Forms','')
$src=$src.Replace('[SigningClipboard]::Copy($password)','if($env:FAILURE -eq "copy"){throw "mock copy"};[IO.File]::WriteAllText($clip,$password)')
$src=$src.Replace('[SigningClipboard]::ClearOwn()','if((Test-Path $clip) -and [IO.File]::ReadAllText($clip) -ceq $password){[IO.File]::WriteAllText($clip,"")}')
$src=$src.Replace('Invoke-Signer create $public','Invoke-Signer create $public; if($env:FAILURE -eq "created"){Wait-Interrupt}')
$src=$src.Replace("$"+'ErrorActionPreference=', '[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false);$ErrorActionPreference=')
$src=$src.Replace('$disk=Get-Partition -DriveLetter ($file.FullName[0]) | Get-Disk','$disk=[pscustomobject]@{BusType=$(if($file.Directory.Name -like "usb*"){"USB"}else{"SATA"})}')
$setup=@'
$vault=Join-Path $env:TEST_AREA 'vault'
$clip=Join-Path $env:TEST_AREA 'clip'
function Wait-Interrupt {
 [IO.File]::WriteAllText("$env:TEST_AREA\holding",'')
 Start-Sleep -Seconds 60
 throw 'timeout'
}
function Read-Fake {
 if(Test-Path $vault){[IO.File]::ReadAllText($vault)}
}
function Save-Fake {
 if($env:FAILURE -eq 'save'){throw 'vault'}
 [IO.File]::WriteAllText($vault,$password)
}
function Read-Host($label,[switch]$AsSecureString){
 if($AsSecureString){
  if($env:FAILURE -eq 'third'){Wait-Interrupt}
  if($script:prompt++){throw 'rejected'}
  $answer=switch($env:FAILURE){
   'wrong' {'wrong'}
   'empty' {''}
   'unsaved' {[IO.File]::ReadAllText($clip)}
   default {[IO.File]::ReadAllText("$env:TEST_AREA\saved")}
  }
  $result=New-Object Security.SecureString
  foreach($c in $answer.ToCharArray()){$result.AppendChar($c)}
  return $result
 }
 if($label){
  if($env:FAILURE -eq 'drag'){Wait-Interrupt}
  if($script:drag++){throw 'bad USB'}
  $f=switch($env:FAILURE){
   'wrongfile' {$public}
   'original' {$key}
   'local' {"$env:TEST_AREA\local\update.key"}
   default {"$env:TEST_AREA\usb copy\update.key"}
  }
  return '"'+$f+'"'
 }
 if($embeddedKey -and !$script:again++){return}
 if(!$script:step++){
  if($env:FAILURE -eq 'first'){Wait-Interrupt}
  if($env:FAILURE -ne 'unsaved'){Copy-Item $clip "$env:TEST_AREA\saved" -Force}
 }else{
  if([IO.File]::ReadAllText($clip)){throw 'clip was not cleared'}
  if($env:FAILURE -eq 'second'){Wait-Interrupt}
  Copy-Item $key "$env:TEST_AREA\usb copy\update.key" -Force
  Copy-Item $key "$env:TEST_AREA\local\update.key" -Force
  if($env:FAILURE -eq 'wrongbytes'){
   $f="$env:TEST_AREA\usb copy\update.key"
   $bytes=[IO.File]::ReadAllBytes($f)
   $bytes[0]=$bytes[0] -bxor 1
   [IO.File]::WriteAllBytes($f,$bytes)
  }
 }
}
if($env:FAILURE -eq 'build'){throw 'build'}
if($env:FAILURE -eq 'nocargo'){& 'missing-cargo-test-command'}
$tool=$env:TEST_TOOL
'@
$src=$src.Substring(0,$src.IndexOf('$build=Join-Path'))+$setup+[Environment]::NewLine+$src.Substring($src.IndexOf('function Invoke-Signer'))
if($src -match 'SigningVault|SigningClipboard|\$HOME|LOCALAPPDATA|Invoke-Item|Get-Partition|Get-Disk|Add-Type'){throw 'isolation'}
$env:TEST_TOOL=$Tool
# Launch a separate process so interruption tests can kill only their own child.
function Run-Case($mode,$tag='Create'){
 $env:FAILURE=$mode
 $log="$base\$mode.log"
 $argsList=@('-NoProfile','-ExecutionPolicy','Bypass','-File',"$base\scripts\sign.ps1",$tag)
 if($tag -eq 'Sign'){$argsList+=@('-Installer',"$base\bad.exe")}
 $proc=Start-Process powershell.exe -ArgumentList $argsList -PassThru -WindowStyle Hidden -RedirectStandardOutput $log -RedirectStandardError "$log.err"
 $null=$proc.Handle
 return $proc
}
function Check-Case($proc,$expected){
 if(!$proc.WaitForExit(22000)){throw "timeout: $case"}
 $proc.Refresh()
 if($proc.ExitCode -ne $expected){throw "result $case $($proc.ExitCode) expected $expected"}
}
try{
 foreach($case in 'build','nocargo','save','copy','created','first','second','drag','third','twice','empty','wrong','unsaved','local','wrongfile','wrongbytes','original','truncated','again','filename'){
  $base=Join-Path $root $case
  $env:TEST_AREA=$base
  [void](New-Item -ItemType Directory -Path "$base\scripts","$base\src-tauri","$base\usb copy","$base\local")
  $src|Set-Content "$base\scripts\sign.ps1" -Encoding utf8
  $embedded="$base\src-tauri\updater.pub"
  [IO.File]::WriteAllText($embedded,'')
  $key="$base\original\update.key"
  $mode=if($case -eq 'twice'){'third'}elseif($case -eq 'truncated'){'created'}else{$case}
  $proc=Run-Case $mode
  if($mode -in 'created','first','second','drag','third'){
   for($i=0;$i -lt 200 -and !(Test-Path "$base\holding") -and !$proc.HasExited;$i++){Start-Sleep -Milliseconds 50}
   if(!(Test-Path "$base\holding")){throw "no wait $case"}
   if($case -eq 'twice'){Check-Case (Run-Case 'parallel') 1}
   if(!$proc.HasExited){$proc.Kill();$proc.WaitForExit()}
   if($case -eq 'truncated'){[IO.File]::WriteAllText("$base\original\update.pub",'')}
   if($mode -eq 'third' -and [IO.File]::ReadAllText("$base\clip")){throw 'clip still present'}
  }elseif($case -in 'again','filename'){Check-Case $proc 0}
  else{Check-Case $proc 1}
  if($case -notin 'again','filename' -and [IO.File]::ReadAllText($embedded)){throw "premature $case"}
  if($case -in 'build','nocargo','save' -and (Test-Path $key)){throw 'unexpected key'}
  if($case -eq 'unsaved' -and [IO.File]::ReadAllText("$base\clip")){throw 'clip'}
  $before=if(Test-Path $key){(Get-FileHash $key).Hash}
  Check-Case (Run-Case 'resume') 0
  if(![IO.File]::ReadAllText($embedded)){throw "no result $case"}
  if($case -eq 'truncated'){
   if((Get-FileHash $key).Hash -eq $before -or !(Get-ChildItem $base -Force -Filter '.huebeat-signing-incomplete-*')){throw 'archive'}
  }elseif($before -and $before -ne (Get-FileHash $key).Hash){throw 'replacement'}
  if($case -eq 'filename'){
   [IO.File]::WriteAllText("$base\bad.exe",'bad')
   [IO.File]::WriteAllText("$base\package.json",'{"version":"0.3.0"}')
   Check-Case (Run-Case 'sign-test' 'Sign') 1
   if(!(Get-Content "$base\sign-test.log" -Encoding UTF8 | Select-String '版またはファイル名が違います')){throw 'wrong hint'}
  }
  if($case -eq 'unsaved' -and !(Get-Content "$base\unsaved.log" -Encoding UTF8|Select-String '一致しません')){throw 'unsaved not rejected'}
  if($case -eq 'again' -and !(Get-Content "$base\resume.log" -Encoding UTF8|Select-String '鍵はもうできています')){throw 'no repeat prompt'}
  "PASS $case" | Tee-Object -FilePath "$env:CI_ROOT\evidence\backup.txt" -Append
 }
}finally{
 if((Resolve-Path $root).Path -like "$env:CI_ROOT\mock-*"){Remove-Item -LiteralPath $root -Recurse -Force}
}
