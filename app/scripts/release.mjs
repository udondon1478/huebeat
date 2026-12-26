// Keep model binaries outside the checkout. The bundle and the loose executable
// use the same resource paths. Refuse unverified runtime files before packaging.
import { createHash } from 'node:crypto'
import { readFileSync, writeFileSync, mkdtempSync, unlinkSync, rmdirSync, symlinkSync } from 'node:fs'
import { resolve, join, basename } from 'node:path'
import { tmpdir } from 'node:os'
import { spawnSync } from 'node:child_process'
const dir=process.env.LISTEN_MODEL_DIR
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
try{
  symlinkSync(resolve(dir),link,'junction')
  const files={'../../crates/listen/MODEL.md':'listen-model/MODEL.md'}
  for(const [file,dest] of Object.entries(resources))files[basename(staging)+'/model/'+file]=dest
  writeFileSync(config,JSON.stringify({bundle:{resources:files}}))
  const cli=resolve('node_modules/@tauri-apps/cli/tauri.js')
  const result=spawnSync(process.execPath,[cli,'build','--bundles','nsis','--config',config,...process.argv.slice(2)],{stdio:'inherit'})
  if(result.error) throw result.error
  process.exitCode=result.status??1
} finally {unlinkSync(link);rmdirSync(staging);unlinkSync(config);rmdirSync(temp)}
