// Run from app. Cargo refreshes all workspace package entries together.
import {readFileSync, writeFileSync} from 'node:fs'
import {execFileSync} from 'node:child_process'
const next=process.argv[2]
const read=file=>readFileSync(file,'utf8')
const old=JSON.parse(read('package.json')).version
if(!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(next))throw Error('Expected X.Y.Z')
const difference=next.split('.').map((n,i)=>Number(n)-Number(old.split('.')[i])).find(n=>n!==0)
if(!(difference>0))throw Error('Choose a higher version')
const edits=new Map()
for(const file of ['../Cargo.toml','src-tauri/Cargo.toml','src-tauri/tauri.conf.json','package.json','package-lock.json']){
  const source=read(file)
  const from=file.endsWith('.toml')?'version = "'+old+'"':'"version": "'+old+'"'
  const to=from.replace(old,next)
  let text=source.replace(from,to)
  if(text===source)throw Error('Version mismatch in '+file)
  if(file==='package-lock.json'){
    if(JSON.parse(source).packages[''].version!==old)throw Error('Lock mismatch')
    text=text.replace(from,to)
  }
  if(file.endsWith('conf.json')){
    if(!text.includes('huebeat v'+old+' '))throw Error('Window title mismatch')
    text=text.replace('huebeat v'+old+' ','huebeat v'+next+' ')
  }
  edits.set(file,text)
}
for(const [file,text] of edits)writeFileSync(file,text)
writeFileSync('../README.md',read('../README.md').replaceAll('v'+old,'v'+next).replaceAll('huebeat_'+old+'_','huebeat_'+next+'_'))
execFileSync('cargo',['metadata','--offline','--format-version','1','--filter-platform','x86_64-pc-windows-msvc'],{stdio:['ignore','ignore','inherit']})
