import {execFileSync} from 'node:child_process'
import {dirname, join} from 'node:path'
import {readFileSync, readdirSync, statSync} from 'node:fs'

// Use the locked Windows graph, including the build and test tools. No network
// license lookup or absolute cache paths in the distributed notices.
export function notices() {
  const {packages}=JSON.parse(execFileSync('cargo', [
    'metadata','--format-version','1','--locked','--filter-platform','x86_64-pc-windows-msvc'
  ], {maxBuffer:64*1024*1024}))
  const output=[]
  const read=(dir,file)=>readFileSync(join(dir,file),'utf8')
  const crate=(name,file)=>read(dirname(packages.find(p=>p.name===name).manifest_path),file)
  function include(dir,name,version,license,source) {
    output.push('==== '+name+' '+version+'   '+license+'   '+source+' ====')
    const files=readdirSync(dir).filter(f=>/^(licen[cs]e|copying|unlicense|notice)/i.test(f)
      && statSync(join(dir,f)).isFile())
    if(files.length) {
      for(const file of files) output.push(read(dir,file))
    } else if(license.includes('Apache-2.0')) {
      output.push(crate('serde','LICENSE-APACHE'))
    } else if(name==='selectors') {
      output.push(crate('cssparser','LICENSE'))
    } else if(name==='alloc-stdlib') {
      output.push(crate('alloc-no-stdlib','LICENSE'))
    } else if(name.startsWith('webview2-com')) {
      output.push(read('licenses','webview2-rs-MIT.txt'))
    } else throw Error('Missing license: '+name)
  }
  for(const p of packages.filter(p=>p.source)) {
    include(dirname(p.manifest_path),p.name,p.version,p.license,'https://crates.io/crates/'+p.name+'/'+p.version)
  }
  for(const [path,p] of Object.entries(JSON.parse(read('.','package-lock.json')).packages)) {
    // Vite injects its modulepreload polyfill into the release JavaScript.
    if(path&&(!p.dev||path==='node_modules/vite'))include(path,path.slice(13),p.version,p.license,p.resolved)
  }
  output.push('==== Microsoft WebView2 SDK 1.0.3650.58 ====',
    read('licenses','WebView2-SDK-LICENSE.txt'), read('licenses','WebView2-SDK-NOTICE.txt'),
    read('licenses','SOURCES.md'))
  return output.join('\n\n')
}
