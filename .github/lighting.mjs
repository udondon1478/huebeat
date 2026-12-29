import {spawn} from 'node:child_process'
import {readFile,writeFile,readdir,mkdir} from 'node:fs/promises'
import {setTimeout as delay} from 'node:timers/promises'
import {join} from 'node:path'
import assert from 'node:assert/strict'
import {lookup} from 'node:dns/promises'
if (process.env.RUNNER_ENVIRONMENT !== 'github-hosted' || process.platform !== 'win32') throw Error('Windows CI only')
const {address} = await lookup('localhost',{family:4})
assert(address.startsWith('127.'))
await mkdir('evidence')
const root=process.cwd(),exe=join(root,'target/debug/app.exe'), port=38692
if(!(await readFile(exe)).includes('pw.hue2.rehearsal'))throw Error('isolation')
if(await fetch('http://'+address+':'+port+'/json/list').catch(()=>null))throw Error('occupied')
const dir=join(process.env.APPDATA,'pw.hue2.rehearsal','performances')
const bridge=join(root,'mock.exe')
const mock=spawn(bridge,['desktop_loopback_bridge','--ignored','--nocapture'],{windowsHide:true,env:{...process.env,HUEBEAT_FOUR_LAMPS:'1',HUEBEAT_SETUP_MOCK:root,HUEBEAT_WIRE_TRACE:'1'}})
let ok=false,child,ws
const wire=[];let rest='';mock.stdout.on('data',v=>{const lines=(rest+v.toString()).split('\n');rest=lines.pop();for(const l of lines){const m=l.match(/^wire (\d+) (true|false) \[(.*)\]/);if(m)wire.push([+m[1],m[2]==='true',m[3].split(',').length/7])}if(v.toString().includes('fixture ready'))ok=true})
mock.stderr.on('data',v=>console.log(v.toString().slice(-200)))
try{
for(let i=0;i<80&&!ok;i++)await delay(100)
if(!ok)throw Error('mock unavailable')
child=spawn(exe,[],{windowsHide:true,env:{...process.env,HUEBEAT_STAGE_FIXTURE:'1',HUEBEAT_TEST_KEY_OFF:'1',WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:'--disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows --remote-debugging-port='+port,WEBVIEW2_USER_DATA_FOLDER:join(root,'Webview')}})
child.stdout.resume();child.stderr.on('data',v=>console.log(v.toString().slice(-300)))
let tab
for(let i=0;i<120&&!tab;i++){
 await delay(200)
 if(child.exitCode!==null)throw Error('exit '+child.exitCode)
 tab=(await fetch('http://'+address+':'+port+'/json/list').then(x=>x.json()).catch(()=>[])).find(t=>t.type==='page'&&t.url.includes('tauri.localhost'))
}
if(!tab)throw Error('no tab')
ws=new WebSocket(tab.webSocketDebuggerUrl);await new Promise((r,j)=>{ws.onopen=r;ws.onerror=j;setTimeout(()=>j(Error('ws timeout')),9000).unref()})
let id=0
const cmd=(method,params={})=>new Promise((resolve,reject)=>{
 setTimeout(()=>reject(Error(method+' timeout')),10000).unref()
 const n=++id,listen=e=>{const r=JSON.parse(e.data);if(r.id===n){ws.removeEventListener('message',listen);r.error?reject(Error(r.error.message)):resolve(r.result)}}
 ws.addEventListener('message',listen);ws.send(JSON.stringify({method,params,id:n}))
})
const run=async expression=>{const r=await cmd('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(r.exceptionDetails.exception?.description??'page exception');return r.result.value}
const action=a=>run("window.__TAURI_INTERNALS__.invoke('stage_action',{action:"+JSON.stringify(a)+"}).then(v=>v.screen)")
const read=()=>run("window.__TAURI_INTERNALS__.invoke('stage_view').then(v=>[v.screen,v.play?.streaming,v.restored,v.setup.lit])")
const wait=async f=>{for(let i=0;i<180;i++){let v=await read();if(f(v))return v;await delay(100)}throw Error(JSON.stringify(await read()))}
const size=(width,height)=>cmd('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile:false})
const snap=async name=>{await delay(450);await writeFile('evidence/'+name+'.png',Buffer.from((await cmd('Page.captureScreenshot',{format:'png'})).data,'base64'))}
await delay(1500)
await size(1280,840)
console.log(await read());let initial=await wait(v=>v[1]&&['setup-bright','play'].includes(v[0]))
if(initial[0]==='setup-bright'){
 await action({cap:78});await delay(2000);await wait(v=>v[3]);await action('confirm');await wait(v=>v[0]==='setup-done');await action('start')
}
console.log('started',await wait(v=>v[0]==='play'&&v[1]))

const ctrl=a=>run("window.__TAURI_INTERNALS__.invoke('play_control',{action:"+JSON.stringify(a)+"})")
await ctrl('panel')
await delay(800)
if(!await run("!!document.querySelector('.styles')"))throw Error('no panel')
const checkLabels=async()=>assert(await run(`(() => {
 const panel=document.querySelector('.hand')
 const title=panel.querySelector('.duck b')
 const buttons=[...panel.querySelectorAll('.duck button')]
 const text=[title,...buttons,panel.querySelector('.duck small')]
 return title.textContent==='さびの前に暗くする' && buttons.length===4 &&
   text.every(e=>e.scrollWidth<=e.clientWidth && e.scrollHeight<=e.clientHeight) &&
   title.getBoundingClientRect().right<=buttons[0].getBoundingClientRect().left &&
   panel.scrollWidth<=panel.clientWidth
})()`))
await snap('hand')
await checkLabels()
await size(1024,720);await snap('small')
await checkLabels()
assert(await run("document.querySelector('.hand').scrollHeight<=document.querySelector('.hand').clientHeight"))
await size(1280,840)
const targets=['off','bulb','ribbon','both']
const name=process.argv[2].replace(/^desktop-/,'')
assert([...targets,'switch','mix'].includes(name))
const labels=['切','電球','リボン','両方']
const group='.styles [aria-label="さびの前に暗くする灯"]'
const selected=()=>run("Array.from(document.querySelectorAll('"+group+" button.on[aria-pressed=true]'),b=>b.textContent).join(',')")
assert.equal(await selected(),'リボン')
assert(await run("document.querySelector('.hand').scrollHeight<=document.querySelector('.hand').clientHeight"))
// Exercise keyboard and pointer focus on the mounted controls.
assert.equal(await run("document.querySelectorAll('.styles button').length"),7)
for(const label of ['全部','色','型',...labels]){
 const selector=labels.includes(label)?group:'.styles'
 const button="Array.from(document.querySelectorAll('"+selector+" button')).find(b=>b.textContent.startsWith('"+label+"'))"
 assert(await run("(()=>{const b="+button+";b.focus();b.click();return b===document.activeElement})()"))
 await delay(300)
 assert(await run("(()=>{const b="+button+";b.focus();b.dispatchEvent(new MouseEvent('click',{detail:1,bubbles:true}));return b!==document.activeElement})()"))
 await delay(300)
 if(labels.includes(label))assert.equal(await selected(),label)
}
await run("document.querySelector('.styles header button').click()")
await delay(500)
assert.equal(await run("document.querySelectorAll('.styles [aria-pressed=true]').length"),1)
assert.equal(await selected(),'切')
await run("document.querySelector('.styles header button').click()")
await delay(500)
assert.equal(await selected(),'リボン')
assert.equal(await run("document.querySelectorAll('.styles [aria-pressed=true]').length"),3)
await ctrl('panel')
const marks=[]
const sample=async name=>{
 const {execFileSync}=await import('node:child_process')
 const t=Date.now()
 const info=execFileSync('powershell',['-NoProfile','-Command','Get-Process -Id '+child.pid+' | Select-Object CPU,WorkingSet64 | ConvertTo-Json'],{windowsHide:true,encoding:'utf8'})
 marks.push({name,t,...JSON.parse(info)});console.log(marks.at(-1))
}
const set=duck=>ctrl({style:{color:true,duck,looks:true}})
// Mark the boundary in the CSV before keeping color and looks enabled.
await ctrl({style:{color:false,duck:'both',looks:false}})
await delay(1000)
const mix=name==='mix'
const masks=Array.from({length:8},(_,i)=>'s'+(i&4?1:0)+(i&2?2:0)+(i&1?1:0))
await set(mix||name==='switch'?'ribbon':name)
await delay(1200)
await sample(name)
const end=Date.now()+600000
while(Date.now()<end){
 if(mix){
   const mask=Math.floor(Math.random()*8)
   await ctrl({style:{color:!!(mask&4),duck:mask&2?'ribbon':'off',looks:!!(mask&1)}})
 }else if(name==='switch') await set(targets[Math.floor(Math.random()*targets.length)])
 await delay(Math.min(end-Date.now(),mix||name==='switch'?2000+Math.random()*4000:600000))
}
await sample(name+'End')

// Leave a known style and event for the post-restore review.
await set(mix?'off':'both')
await ctrl({palette: 0})
await delay(700)
await action('end')
await wait(v=>v[0]==='ended'&&v[2])
const csv=(await readdir(dir)).find(n=>/^\d+-\d+\.csv$/.test(n))
const [header,...lines]=(await readFile(join(dir,csv),'utf8')).trim().split(/\r?\n/)
const keys=header.split(',')
const rows=lines.map(line=>{
 const values=line.split(',')
 return Object.fromEntries(keys.map((k,i)=>[k,values[i]]))
})
const summary={}
const gap=times=>times.reduce((max,t,i)=>i?Math.max(max,t-times[i-1]):max,0)
// The marker is absent from both random sets.
const index=rows.findLastIndex(r=>r.style==='s030')+1
assert(index>0 && index<rows.length)
{
 const [a,b]=marks
 const received=wire.filter(([t])=>t>=a.t && t<b.t)
 const sent=rows.slice(index).filter(r=>+r.ms < +rows[index].ms+600000)
 const styles=[...new Set(sent.map(r=>r.style))].sort()
 const report={
   received: received.length, sent: sent.length, styles,
   dark: received.filter(p=>p[1]).length,
   maxSendGapMs:gap(sent.map(r=>+r.ms)),
   maxReceiveGapMs:gap(received.map(p=>p[0])),
   flashes:Math.max(...sent.map(r=>+r.flashes)),
   held:sent.filter(r=>r.held==='true').length,
   cpuSeconds:b.CPU-a.CPU, elapsedMs:b.t-a.t,
   workingSetMiB:b.WorkingSet64/1048576,
 }
 console.log(a.name,report)
 summary[a.name]=report
 await writeFile('evidence/summary.json',JSON.stringify(summary,null,2))
 assert(received.length>20000 && sent.length>20000)
 assert(received.every(p=>p[2]===4))
 assert.equal(report.dark,0)
 assert(report.flashes<=3)
 const codes=targets.map((_,i)=>'s1'+i+'1')
 assert.deepEqual(styles,mix?masks:name==='switch'?codes:[codes[targets.indexOf(name)]])
}
const review=(ms,choice=null)=>run("window.__TAURI_INTERNALS__.invoke('review_night',"+JSON.stringify({ms,choice})+")")
const finalStyle=mix?'s101':'s131'
const cursor=rows.findLast(r=>r.style===finalStyle && r.black==='false')
const ms=Number(cursor.ms)
const result=await review(ms,'Good')
assert.equal(result.saved.length,1)
assert(result.point.nearest)
assert.deepEqual(result.point.style,{color:true,duck:mix?'off':'both',looks:true})
const notes=await readFile(join(dir,csv.replace('.csv','.notes.csv')),'utf8')
const fields=notes.trim().split(/\r?\n/)[1].split(',')
assert.deepEqual(fields.slice(0,6),[String(ms),'Good',cursor.flow,cursor.look,cursor.palette,finalStyle])
assert(fields[7] && +fields[6]===result.point.nearest[0])
summary.note={ms,event:fields[7],eventMs:+fields[6],style:fields[5],choice:fields[1]}
await writeFile('evidence/summary.json',JSON.stringify(summary,null,2))
await run("const cv=document.querySelector('.summary');const rect=cv.getBoundingClientRect();cv.dispatchEvent(new MouseEvent('click',{bubbles:true,clientX:rect.left+rect.width*0.66}))")
await snap('review')
assert(await run("!document.querySelector('.update')"))
assert(await run("window.__TAURI_INTERNALS__.invoke('stage_view').then(v=>v.screen==='ended'&&!v.offer)"))
void action('close').catch(()=>{})
await delay(1500)
}finally{
 ws?.close()
 if(child && child.exitCode===null)child.kill()
 if(mock.exitCode===null)mock.kill()
}
