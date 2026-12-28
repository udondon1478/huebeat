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
  if (read(join(app,'src-tauri/updater.pub')).trim().length!==152) throw Error('Missing public key')
  intermediate(source)
  run(process.execPath,['scripts/release.mjs'])
  const file='huebeat_0.3.1_x64-setup.exe'
  copyFileSync(join(target,'release/bundle/nsis',file),join(root,file))
} else throw Error('Expected seed or build')
