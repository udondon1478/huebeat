param(
 [Parameter(Mandatory)][ValidateSet('Create','Verify','Sign','Release')]$Mode,
 [string]$Backup, [string]$Installer, [string]$Notes
)
$ErrorActionPreference='Stop'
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
if($Mode -eq 'Create' -and ((Test-Path $dir) -or [SigningVault]::Read($target) -or (Get-Content $embedded -Raw).Trim())){throw 'すでに鍵または保存先があります。上書きしません。'}
if($Mode -ne 'Create' -and !(Get-Content $embedded -Raw).Trim()){throw '更新用の公開鍵がありません。'}
$build=Join-Path $env:LOCALAPPDATA 'huebeat-signing-tools'
cargo build --manifest-path scripts/signing/Cargo.toml --locked --release --target-dir $build
if($LASTEXITCODE){throw '署名ツールを作れませんでした。'}
$tool=Join-Path $build 'release\huebeat-signing.exe'
function Invoke-Signer([string]$operation,[string]$pub){
 $password | & $tool $operation $key $pub "$Installer" "$Installer.sig" "$v"
 if($LASTEXITCODE){throw '鍵または署名を確認できませんでした。'}
}
if($Mode -eq 'Create'){
 Add-Type -AssemblyName System.Windows.Forms
 $acl=New-Object System.Security.AccessControl.DirectorySecurity
 $acl.SetAccessRuleProtection($true,$false)
 $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.WindowsIdentity]::GetCurrent().User,'FullControl','ContainerInherit,ObjectInherit','None','Allow'))
 [void][IO.Directory]::CreateDirectory($dir,$acl)
 $bytes=New-Object byte[] 48
 [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($bytes)
 $password=[Convert]::ToBase64String($bytes)
 Invoke-Signer create $public
 Invoke-Signer verify $public
 [SigningVault]::Save($target,$password)
 [IO.File]::WriteAllText((Resolve-Path $embedded).Path,[IO.File]::ReadAllText($public))
 try{
  Set-Clipboard -Value $password
  Write-Host 'パスワード管理ソフトに貼ってください。update.key も添付してください。'
  Write-Host 'ユーザーフォルダーの .huebeat-signing にある update.key だけを USB にもコピーし、取り外してください。'
  [void](Read-Host '保存したら Enter')
 }finally{[Windows.Forms.Clipboard]::Clear()}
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
if($Mode -eq 'Release'){
 try{
  $env:TAURI_SIGNING_PRIVATE_KEY=$key
  $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD=$password
  npm.cmd run release
  if($LASTEXITCODE){throw '配布版を作れませんでした。'}
 }finally{Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY,Env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD}
 return
}
$Installer=(Resolve-Path $Installer).Path
$v=(Get-Content package.json -Raw|ConvertFrom-Json).version
$name=Split-Path $Installer -Leaf
if($name -ne "huebeat_${v}_x64-setup.exe"){throw '版またはファイル名が違います。'}
Invoke-Signer sign $embedded
$entry=@{url="https://github.com/udondon1478/huebeat/releases/download/v$v/$name";signature=[IO.File]::ReadAllText("$Installer.sig")}
$json=@{version=$v;notes=$Notes;platforms=@{'windows-x86_64'=$entry}}|ConvertTo-Json -Depth 5
[IO.File]::WriteAllText((Join-Path (Split-Path $Installer) 'latest.json'),$json)
