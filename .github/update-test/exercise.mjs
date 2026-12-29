import {appendFileSync, existsSync, readFileSync, writeFileSync} from 'node:fs'
import {createServer} from 'node:http'
import {lookup} from 'node:dns/promises'
import {join} from 'node:path'
import {setTimeout as delay} from 'node:timers/promises'
import assert from 'node:assert/strict'
import {asset,endpoint,version} from './fixture.mjs'

const {CI_ROOT:root, CI_SETTINGS:settings}=process.env
if (process.env.RUNNER_ENVIRONMENT!=='github-hosted' || process.platform!=='win32') throw Error('CI only')
const evidence=join(root,'evidence')
function record(line) {
  appendFileSync(join(evidence,'events.txt'),line+'\n')
  console.log(line)
}
const {address}=await lookup('localhost',{family:4})
assert(address.startsWith('127.'))
const bytes=readFileSync(join(root,asset))
const signature=readFileSync(join(root,asset+'.sig'),'utf8')
const path='/v'+version+'/'+asset
const metadata=JSON.stringify({version,notes:'CI update',platforms:{
  'windows-x86_64':{url:endpoint+path,signature}
}})
let corrupt=true, checks=0, downloads=0
const server=createServer((req,res)=>{
  if(req.url==='/latest.json'){
    checks++
    res.writeHead(200,{'Content-Type':'application/json','Cache-Control':'no-store'})
    res.end(metadata)
  }else if(req.url===path){
    downloads++
    const body=corrupt?Buffer.from(bytes):bytes
    if(corrupt)body[body.length-1]^=1
    res.writeHead(200,{'Content-Type':'application/octet-stream','Content-Length':body.length})
    res.end(body)
  }else res.writeHead(404).end()
})

async function until(label,fn,ms=30000) {
  const end=Date.now()+ms
  while(Date.now()<end) {
    const value=await fn()
    if(value)return value
    await delay(250)
  }
  throw Error('Timed out: '+label)
}

async function connect() {
  const pages=await fetch('http://'+address+':39762/json/list',{signal:AbortSignal.timeout(2000)}).then(r=>r.json())
  const tab=pages.find(p=>p.type==='page' && new URL(p.url).hostname==='tauri.localhost')
  if(!tab)return
  const socket=new WebSocket(tab.webSocketDebuggerUrl)
  await new Promise((resolve,reject)=>{
    socket.onopen=resolve
    socket.onerror=()=>reject(Error('CDP connection failed'))
  })
  let id=0
  const cmd=(method,params={})=>new Promise((resolve,reject)=>{
    const n=++id
    const timer=setTimeout(()=>reject(Error('CDP timeout: '+method)),8000)
    socket.onmessage=event=>{
      const msg=JSON.parse(event.data)
      if(msg.id!==n)return
      clearTimeout(timer)
      if(msg.error)reject(Error('CDP error: '+method))
      else resolve(msg.result)
    }
    socket.send(JSON.stringify({id:n,method,params}))
  })
  const run=async expression=>{
    const reply=await cmd('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true})
    if(reply.exceptionDetails)throw Error('WebView evaluation failed')
    return reply.result.value
  }
  const snap=async name=>{
    try {
      const shot=await cmd('Page.captureScreenshot',{format:'png'})
      writeFileSync(join(evidence,name+'.png'),Buffer.from(shot.data,'base64'))
    }catch{record('Screenshot unavailable: '+name)}
  }
  const view=()=>run("window.__TAURI_INTERNALS__.invoke('stage_view')")
  return {run,view,snap,close:()=>socket.close()}
}

async function restarted(label) {
  const page=await until('restarted WebView '+label,async()=>{
    const p=await connect().catch(()=>null)
    if(!p)return
    try{
      const state=await p.view()
      if(state.updated && state.screen==='setup-done')return p
    }catch{}
    p.close()
  },180000)
  await delay(1500)
  const state=await page.view()
  assert.equal(state.screen,'setup-done')
  assert.equal(state.updated,true)
  assert.equal(state.play,null)
  assert(!existsSync(join(settings,'updated-version')))
  assert(!existsSync(join(settings,'ci-began')))
  assert(await page.run(`document.body.innerText.includes('更新しました') &&
    [...document.querySelectorAll('button')].some(b=>!b.disabled&&b.textContent==='演奏を始める')`))
  await page.snap(label)
  record(label+': new WebView, updated notice and enabled Start, marker consumed, no automatic performance')
  return page
}

async function request(page,attempt) {
  // The temporary intermediate build maps diagnostics to one synthetic end.
  await page.run("window.__TAURI_INTERNALS__.invoke('stage_action',{action:'diagnostics'})")
  await until('ready offer',async()=> (await page.view()).offer?.phase==='ready' &&
    await page.run("document.body.innerText.includes('入れ替えて開き直す')"))
  assert.equal(checks,attempt)
  assert.equal(downloads,attempt-1)
  if(attempt===1)record('Marker probe passed: intermediate launch preserved the destination for the new version')
  await page.snap('offer-'+attempt)
  assert(await page.run(`(()=>{
    const button=[...document.querySelectorAll('button')].find(b=>b.textContent==='入れ替えて開き直す')
    if(!button)return false
    button.click()
    return true
  })()`))
}

await new Promise((resolve,reject)=>server.once('error',reject).listen(Number(new URL(endpoint).port),address,resolve))
let page
try {
  page=await restarted('first-restart')
  assert.equal(checks,0)
  await request(page,1)
  await until('corrupt download rejected',async()=> (await page.view()).offer?.phase==='failed' &&
    await page.run("document.body.innerText.includes('更新できませんでした')"))
  assert.equal(readFileSync(join(settings,'ci-rejected'),'utf8'),String(bytes.length))
  assert(!existsSync(join(settings,'updated-version')))
  await page.snap('signature-rejected')
  record('Corrupt NSIS rejected by Update.verify after full transfer, app remained open')
  corrupt=false
  await request(page,2)
  page.close()
  page=null
  // Avoid mistaking the first WebView for the relaunched one.
  await until('second installer request',()=>downloads===2)
  page=await restarted('plugin-restart')
  assert.equal(checks,2)
  assert.equal(downloads,2)
  record('Valid package installed through the updater plugin, two checks and two downloads')
} catch(e) {
  if(page)await page.snap('failure')
  throw e
} finally {
  page?.close()
  server.closeAllConnections()
  server.close()
}
