import {randomBytes} from 'node:crypto'
import {execFileSync} from 'node:child_process'
import {copyFileSync, mkdirSync, readFileSync, unlinkSync, writeFileSync} from 'node:fs'
import {join} from 'node:path'
import {instrument, intermediate, template, verifyModel, version} from './fixture.mjs'

const {CI_ROOT:root, CI_SETTINGS:settings, LISTEN_MODEL_DIR:model, CARGO_TARGET_DIR:target} = process.env
if (process.env.RUNNER_ENVIRONMENT!=='github-hosted' || process.platform!=='win32') throw Error('CI only')
const source=join(root,'source')
const app=join(source,'app')
const read=path=>readFileSync(path,'utf8')
if (process.argv[2]==='seed') {
  verifyModel(model,read(join(source,'crates/listen/MODEL.md')))
  mkdirSync(join(settings,'performances'),{recursive:true})
  writeFileSync(join(settings,'performance.json'),JSON.stringify(template,null,2)+'\n')
  writeFileSync(join(settings,'performances/1-1.csv'),'ms,flow\n20,Quiet\n')
  writeFileSync(join(settings,'performances/1-1.notes.csv'),'ms,choice\n20,Good\n')
} else if (process.argv[2]==='build') {
  instrument(source)
  const run=(file,args)=>execFileSync(file,args,{cwd:app,stdio:'inherit'})
  const tools=join(root,'tools')
  run('cargo',['build','--locked','--release','--manifest-path','scripts/signing/Cargo.toml','--target-dir',tools])
  const key=join(root,'temporary.key')
  const pub=join(root,'temporary.pub')
  const password=randomBytes(48).toString('base64')+'\n'
  const signer=(operation,...args)=>execFileSync(join(tools,'release/huebeat-signing.exe'),
    [operation,key,pub,...args],{input:password,stdio:['pipe','ignore','inherit']})
  function bundle(v) {
    run(process.execPath,['scripts/release.mjs'])
    const file='huebeat_'+v+'_x64-setup.exe'
    copyFileSync(join(target,'release/bundle/nsis',file),join(root,file))
    signer('sign',join(root,file),join(root,file+'.sig'),v)
  }
  try {
    signer('create')
    copyFileSync(pub,join(app,'src-tauri/updater.pub'))
    // Increment the version first, so restoring the temporary config does not
    // revert its version or window title when preparing the second build.
    if(JSON.parse(read(join(app,'package.json'))).version!=='0.3.1')
      run(process.execPath,['scripts/version.mjs','0.3.1'])
    const restore=intermediate(source)
    try { bundle('0.3.1') } finally { restore() }
    run(process.execPath,['scripts/version.mjs',version])
    bundle(version)
  } finally {
    for(const file of [key,pub]) {
      try {unlinkSync(file)} catch(e) {if (e.code!=='ENOENT') throw e}
    }
  }
} else throw Error('Expected seed or build')
