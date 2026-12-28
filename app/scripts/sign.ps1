param(
 [Parameter(Mandatory)][ValidateSet('Create','Verify','Sign','Release')]$Mode,
 [string]$Backup, [string]$Installer, [string]$Notes
)
$ErrorActionPreference='Stop'
$hint='もう一度実行してください。'
try {
if($Mode -eq 'Create'){Write-Host '準備をしています。初回は数分かかります。'}
Set-Location "$PSScriptRoot\.."
$dir=Join-Path $HOME '.huebeat-signing'
$key=Join-Path $dir 'update.key'
$public=Join-Path $dir 'update.pub'
$embedded='src-tauri\updater.pub'
$target='huebeat.release.signing.v1'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class SigningVault {
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)]
 struct Cred {
  public uint flags,type;
  public string target,comment;
  public long time;
  public int size;
  public IntPtr blob;
  public uint persist,count;
  public IntPtr attributes,alias;
  public string user;
 }
 [DllImport("advapi32", CharSet=CharSet.Unicode, SetLastError=true)]
 static extern bool CredWriteW(ref Cred c,uint flags);
 [DllImport("advapi32", CharSet=CharSet.Unicode, SetLastError=true)]
 static extern bool CredReadW(string name,uint type,uint flags,out IntPtr p);
 [DllImport("advapi32")] static extern void CredFree(IntPtr p);
 public static string Read(string name){
  IntPtr p;
  if(!CredReadW(name,1,0,out p)){
   if(Marshal.GetLastWin32Error()==1168)return null;
   throw new Exception("Credential read failed");
  }
  try {var c=(Cred)Marshal.PtrToStructure(p,typeof(Cred));return Marshal.PtrToStringUni(c.blob,c.size/2);}
  finally {CredFree(p);}
 }
 public static void Save(string name,string value){
  var c=new Cred{type=1,target=name,user="huebeat",persist=2,size=value.Length*2,blob=Marshal.StringToCoTaskMemUni(value)};
  try {if(!CredWriteW(ref c,0))throw new Exception("Credential save failed");}
  finally {Marshal.ZeroFreeCoTaskMemUnicode(c.blob);}
 }
}
'@
$embeddedKey=[IO.File]::ReadAllText((Resolve-Path $embedded).Path).Trim()
if($Mode -ne 'Create' -and !$embeddedKey){
 $hint='公開鍵がありません。鍵の控えと公開鍵を確認してください。'
 throw 'missing'
}
if($Mode -eq 'Release'){
 npm.cmd run release
 if($LASTEXITCODE){throw 'release'}
 return
}
$hint='準備ができませんでした。ネット接続と Rust の設定を確認してください。'
$build=Join-Path $env:LOCALAPPDATA 'huebeat-signing-tools'
cargo build --quiet --manifest-path scripts/signing/Cargo.toml --locked --release --target-dir $build *> $null
if($LASTEXITCODE){throw '署名ツールを作れませんでした。'}
$tool=Join-Path $build 'release\huebeat-signing.exe'
function Invoke-Signer([string]$operation,[string]$pub){
 $password | & $tool $operation $key $pub "$Installer" "$Installer.sig" "$v" *> $null
 if($LASTEXITCODE){throw '鍵または署名を確認できませんでした。'}
}
$hint='鍵を確認できません。控えとパスワードを確認してください。'
if($Mode -eq 'Create'){
 $mutex=[Threading.Mutex]::new($false,'Local\huebeat.release.signing.v1')
 try{$held=$mutex.WaitOne(0)}catch [Threading.AbandonedMutexException]{$held=$true}
 if(!$held){$hint='先に開いた画面で続けてください。';throw 'busy'}
 $password=[SigningVault]::Read($target)
 $complete=(Test-Path -LiteralPath $key -PathType Leaf) -and (Test-Path -LiteralPath $public -PathType Leaf)
 if($embeddedKey -and (!$complete -or !$password -or $embeddedKey -cne [IO.File]::ReadAllText($public).Trim())){
  $hint='登録済みの鍵を確認できません。上書きせず、控えからの復旧を依頼してください。'
  throw 'existing'
 }
 if(!$complete -or !$password){
  $hint='保存を完了できませんでした。もう一度この道具を開いてください。'
  if(Test-Path -LiteralPath $dir){
   Rename-Item -LiteralPath $dir -NewName ('.huebeat-signing-incomplete-'+[guid]::NewGuid())
  }
  if(!$password){
   $bytes=New-Object byte[] 48
   [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
   $password=[Convert]::ToBase64String($bytes)
   [SigningVault]::Save($target,$password)
   if([SigningVault]::Read($target) -cne $password){throw 'vault'}
  }
  $acl=New-Object System.Security.AccessControl.DirectorySecurity
  $acl.SetAccessRuleProtection($true,$false)
  $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.WindowsIdentity]::GetCurrent().User,'FullControl','ContainerInherit,ObjectInherit','None','Allow'))
  [void][IO.Directory]::CreateDirectory($dir,$acl)
  Invoke-Signer create $public
 }
 Invoke-Signer verify $public
 $hint='コピーできませんでした。ほかの画面を閉じ、もう一度この道具を開いてください。'
 Add-Type -Path "$PSScriptRoot\SigningClipboard.cs" -ReferencedAssemblies System.Windows.Forms
 try{
  [SigningClipboard]::Copy($password)
  Write-Host '1/3 パスワードを写しました。パスワード管理ソフトに貼り付けて保存してください。'
  Invoke-Item -LiteralPath $dir
  Write-Host '2/3 開いたフォルダーの update.key を同じ項目に添付し、USB メモリにもこのファイルだけをコピーして取り外してください。'
  Write-Host '3/3 管理ソフトから保存したパスワードをコピーし、下に貼り付けて Enter を押してください。'
  do{
   $secure=Read-Host '控えのパスワード（画面には表示しません）' -AsSecureString
   $ok=[Net.NetworkCredential]::new('',$secure).Password -ceq $password
   if(!$ok){Write-Host '一致しません。保存したパスワードをもう一度貼り付けてください。'}
  }until($ok)
 }finally{[SigningClipboard]::ClearOwn()}
 $hint='公開鍵を保存できません。保存先を確認し、もう一度この道具を開いてください。'
 if(!$embeddedKey){
  $dest=(Resolve-Path $embedded).Path
  $temp=$dest+'.'+[guid]::NewGuid()
  [IO.File]::Copy($public,$temp)
  [IO.File]::Replace($temp,$dest,$temp+'.empty')
  [IO.File]::Delete($temp+'.empty')
 }
 Write-Host '控えを確認しました。これで完了です。'
 return
}
if($Mode -eq 'Verify'){
 $key=(Resolve-Path $Backup).Path
 $secure=Read-Host '控えのパスワード' -AsSecureString
 $password=[Net.NetworkCredential]::new('',$secure).Password
 Invoke-Signer verify $embedded
 Write-Host '控えで署名と確認ができました。'
 return
}
$password=[SigningVault]::Read($target)
if(!$password){throw '署名用のパスワードがありません。'}
Invoke-Signer verify $embedded
$Installer=(Resolve-Path $Installer).Path
$v=(Get-Content package.json -Raw|ConvertFrom-Json).version
$name=Split-Path $Installer -Leaf
if($name -ne "huebeat_${v}_x64-setup.exe"){throw '版またはファイル名が違います。'}
Invoke-Signer sign $embedded
$entry=@{url="https://github.com/udondon1478/huebeat/releases/download/v$v/$name";signature=[IO.File]::ReadAllText("$Installer.sig")}
$json=@{version=$v;notes=$Notes;platforms=@{'windows-x86_64'=$entry}}|ConvertTo-Json -Depth 5
[IO.File]::WriteAllText((Join-Path (Split-Path $Installer) 'latest.json'),$json)
}catch{
 Write-Host $hint
 exit 1
}finally{
 if($held){$mutex.ReleaseMutex()}
 if($mutex){$mutex.Dispose()}
}
