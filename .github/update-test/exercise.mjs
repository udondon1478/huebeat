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
const requests=[]
const server=createServer((req,res)=>{
  requests.push(req.method+' '+req.url)
  res.writeHead(404,{'Content-Type':'text/plain'}).end('Not Found')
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

await new Promise((resolve,reject)=>server.once('error',reject).listen(Number(new URL(endpoint).port),address,resolve))
let page
try {
  page=await restarted('first-restart')
  assert.equal(requests.length,0)
  const before=(await page.view()).trouble
  await page.run("window.__TAURI_INTERNALS__.invoke('stage_action',{action:'diagnostics'})")
  await until('metadata request',()=>requests.length>0)
  await delay(6000)
  assert.deepEqual(requests,['GET /latest.json'])
  const state=await page.view()
  assert.equal(state.screen,'ended')
  assert.equal(state.offer,null)
  assert.equal(state.trouble,before)
  assert.equal(before,'消灯中')
  const text=await page.run('document.body.innerText')
  assert(text.includes('灯は元に戻りました') && text.includes('もう一度始める'))
  assert(!/更新|入れ替え|ダウンロード|失敗|あとで|できません/.test(text))
  await page.snap('end-404')
  assert(existsSync(join(evidence,'end-404.png')))
  record('PASS: exactly one local GET /latest.json, HTTP 404, no offer, failure or download after 6s')
  assert(await page.run("(()=>{const b=Array.from(document.querySelectorAll('button')).find(b=>b.textContent==='閉じる'&&!b.disabled);if(!b)return false;setTimeout(()=>b.click(),200);return true})()"))
} catch(e) {
  if(page)await page.snap('failure')
  throw e
} finally {
  page?.close()
  server.closeAllConnections()
  server.close()
}
