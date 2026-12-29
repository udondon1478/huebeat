// Keep model binaries outside the checkout. The bundle and the loose executable
// use the same resource paths. Refuse unverified runtime files before packaging.
import { createHash } from 'node:crypto'
import { readFileSync, writeFileSync, mkdtempSync, unlinkSync, rmdirSync, symlinkSync } from 'node:fs'
import { resolve, join, basename } from 'node:path'
import { homedir, tmpdir } from 'node:os'
import { notices } from './notices.mjs'
import { spawnSync } from 'node:child_process'
const pubkey=readFileSync('src-tauri/updater.pub','utf8').trim()
const args=process.argv.slice(2)
const trial=args[0]==='--trial'
if(trial){
  if(process.env.RUNNER_ENVIRONMENT!=='github-hosted' || !process.env.GITHUB_REF?.startsWith('refs/heads/ci/trial/'))
    throw Error('Use the trial workflow on a disposable runner')
  args.shift()
}
if(!pubkey && !trial) throw Error('Missing updater public key: src-tauri/updater.pub')
const dir=process.env.LISTEN_MODEL_DIR
if(process.platform==='win32'){
  const home=homedir()
  const target=resolve(process.env.CARGO_TARGET_DIR||'../target')
  const roots=[[home,'/home'],[target,'/target']]
  for(const extra of [resolve('..'),process.env.CARGO_HOME]){
    if(extra&&!extra.startsWith(home+'\\'))roots.push([extra,'/src'])
  }
  const flags=process.env.CARGO_ENCODED_RUSTFLAGS?.split('\x1f') ??
    (process.env.RUSTFLAGS||'').split(/\s+/).filter(Boolean)
  for(const [path,label] of roots){
    for(const prefix of [path,path.replaceAll('\\','/')]){
      const flag='--remap-path-prefix='+prefix+'='+label
      if(!flags.includes(flag))flags.push(flag)
    }
  }
  if(!flags.includes('link-arg=/PDBALTPATH:%_PDB%'))flags.push('-C','link-arg=/PDBALTPATH:%_PDB%')
  process.env.CARGO_ENCODED_RUSTFLAGS=flags.join('\x1f')
  // MSVC expands __FILE__ independently of Rust's path mapping.
  const map='/experimental:deterministic /pathmap:'+home+'=source'
  const previous=process.env.AWS_LC_SYS_CFLAGS||''
  if(!previous.includes(map))process.env.AWS_LC_SYS_CFLAGS=[previous,map].filter(Boolean).join(' ')
}
if(!dir) throw Error('Set LISTEN_MODEL_DIR as described in crates/listen/MODEL.md')
const resources={}
const modelDoc=resolve('../crates/listen/MODEL.md')
const provenance=readFileSync(modelDoc,'utf8')
for(const file of ['final0.onnx','onnxruntime.dll','LICENSE-Beat-This','LICENSE-ONNX-Runtime','ThirdPartyNotices.txt']){
  const path=resolve(dir,file)
  const bytes=readFileSync(path)
  if(!bytes.length) throw Error('Empty resource '+file)
  if(file.endsWith('.onnx') || file.endsWith('.dll')){
    const hash=createHash('sha256').update(bytes).digest('hex')
    if(!provenance.split('\n').some(line=>line.startsWith('|'+file+'|')&&line.includes('|'+hash+'|')))
      throw Error('Unexpected hash for '+file)
  }
  resources[file]='listen-model/'+file
}
const temp=mkdtempSync(join(tmpdir(),'huebeat-bundle-'))
const config=join(temp,'resources.json')
// Tauri strips the drive letter of an absolute Windows resource path.
// Point a temporary junction at the model without copying it to the system drive.
const staging=mkdtempSync(resolve('src-tauri/.bundle-'))
const link=join(staging,'model')
const licenses=join(staging,'Libraries.txt')
try{
  symlinkSync(resolve(dir),link,'junction')
  const files={
    '../../LICENSE':'licenses/huebeat-MIT.txt',
    '../../crates/listen/MODEL.md':'listen-model/MODEL.md',
  }
  writeFileSync(licenses,notices())
  files[basename(staging)+'/Libraries.txt']='licenses/Libraries.txt'
  files['../src/assets/fonts/OFL.txt']='licenses/LINESeedJP-OFL.txt'
  for(const [file,dest] of Object.entries(resources))files[basename(staging)+'/model/'+file]=dest
  writeFileSync(config,JSON.stringify({plugins:{updater:{pubkey}},bundle:{resources:files}}))
  const cli=resolve('node_modules/@tauri-apps/cli/tauri.js')
  const result=spawnSync(process.execPath,[cli,'build','--bundles','nsis','--config',config,...args],{stdio:'inherit'})
  if(result.error) throw result.error
  process.exitCode=result.status??1
} finally {
  for(const file of [link,licenses,config]){
    try{unlinkSync(file)}catch(e){if(e.code!=='ENOENT')throw e}
  }
  rmdirSync(staging)
  rmdirSync(temp)
}
