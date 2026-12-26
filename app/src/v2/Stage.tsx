import { useEffect, useMemo, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { App } from '../App'
import type { Area, Bridge, BridgeStatus, Device, Discovery, Input, Lamp, LampFrame, RGB, Target, Trust, Restore } from '../ipc/types'
import { Room } from './trial/Room'
import './stage.css'

export type SetupView = {
  complete: [boolean,boolean,boolean,boolean], discoveries: Discovery[], selected_bridge: Bridge | null, trust: Trust | null,
  problem: 'unreachable'|'button_not_pressed'|'key_rejected'|'certificate_changed'|{unsupported:number}|'no_area'|'area_gone'|'lamp_unmapped'|'area_busy'|{stream_failed:string}|null,
  devices: Device[], meters: number[], input: Input | null, signal_ms: number,
  noise_floor_db: number | null, measuring_ms: number | null, bridges: BridgeStatus[],
  pairing_seconds: number, paired: boolean, areas: Area[], target: Target | null,
  lamps: Lamp[], identifying: string | null, confirmed_lamps: string[], omitted: string[],
  cap: number, low: boolean, ahead_ms: number, confirmed: boolean, strobe_allowed: boolean
}
export type PlayView = {
  history: {at_ms:number,rgb:RGB[]}[], night: {at_ms:number,rgb:RGB[]}[], hand:boolean,
  strobe_held:boolean, strobe_cooldown_ms:number, connected_since_ms:number|null,
  started_ms:number, confidence:number, anchor_ms:number|null,
  flow: string, look: string, palette: string, w: number, beat: number | null,
  downbeat: number | null, period_ms: number | null, remaining_s: number, keep: boolean,
  strength: number, master: number, sent: RGB[], ahead: RGB[][], at_ms: number,
  reconnect_ms: number | null, signal: boolean, held: boolean, streaming: boolean
}
export type AppView = {
  failed_lamps: Restore['pending'], blackout_at_start:boolean, shortcut_enabled:boolean,
  revision: number, screen: string, setup: SetupView, play: PlayView | null,
  trouble: string | null, blackout: boolean, pending: number, restored: boolean
}
type Action = 'enable_shortcut' | 'sound' | 'bright' | 'noise' | 'accept_input' | 'confirm' | 'black' | 'end' | 'start' | 'legacy' | 'records' |
 {select: number} | {low: boolean} | {cap: number} | {ahead: number}

function frames(s: SetupView, p: PlayView | null): LampFrame[] {
  if (!p?.streaming) return []
  return s.lamps.map((l,i) => ({
    lamp_id:l.id, delivery:'sent_unconfirmed', last_sent_at_ms:p.at_ms,
    channels:[{channel_id:l.channels[0],rgb:p.sent[i].map(x=> Math.round(255*(x<=.0031308?12.92*x:1.055*x**(1/2.4)-.055))) as RGB}]
  }))
}
export function Stage(){
  const [view,setView]=useState<AppView>()
  const [error,setError]=useState(false)
  const accept=(next:AppView)=>setView(old=>old && old.revision>=next.revision ? old:next)
  const send=(action:Action)=>void invoke<AppView>('stage_action',{action}).then(v=>{accept(v);setError(false)},()=>setError(true))
  const legacy=view?.screen==='legacy'
  // Keep the whole strip visible even for an endpoint at the edge of the area.
  const layout=JSON.stringify(view?.setup.lamps??[])
  const lamps=useMemo(()=>(JSON.parse(layout) as Lamp[]).map(l=>{
    const pos=l.bridge_position??l.position
    if(!pos||!l.archetype?.includes('lightstrip'))return l
    return {...l,bridge_position:[Math.min(.60,Math.max(-.60,pos[0])),pos[1],pos[2]] as typeof pos}
  }),[layout])
  useEffect(()=>{
    if(legacy)return
    let closed=false
    const poll=async()=>{
      try{accept(await invoke<AppView>('stage_view'))}catch{setError(true)}
      if(!closed)window.setTimeout(poll,33)
    }
    void poll()
    const key=(e:KeyboardEvent)=>{
      if(e.code==='KeyB'&&!e.repeat&&!e.isComposing&&!e.ctrlKey&&!e.altKey&&!e.metaKey&&!e.shiftKey){e.preventDefault();send('black')}
    }
    window.addEventListener('keydown',key)
    return ()=>{closed=true;window.removeEventListener('keydown',key)}
  },[legacy])
  if(legacy)return <App initialPage="setup"/>
  if(!view)return <main className="stage">{error?'画面を開けませんでした':'前回の用意を確認しています'}</main>
  const {screen,setup:s,play:p}=view
  const bright=screen==='setup-bright', silent=screen==='setup-nosound'
  const black=<button className="black" aria-pressed={view.blackout} onClick={()=>send('black')}>{view.blackout?'消灯を解除':'消灯'}　B</button>
  const shortcut=view.shortcut_enabled?'Ctrl+Shift+B　消灯に使えます':'Ctrl+Shift+B　使えません'
  const end=<button onClick={()=>send('end')}>終える</button>
  const warning=view.trouble || (error?'操作を反映できませんでした':null)
  const trouble=warning && <p className="warning" role="status">{warning}</p>
  const old=<button onClick={()=>send('legacy')}>従来の準備・光り方を試す</button>
  if(screen==='play'||screen==='resume')return <main className="stage stageCenter">
    <header>huebeat {end}</header><section>{warning!=='消灯中'&&trouble}<h1>{view.blackout?'消灯中':p?.flow??'前回の用意で始めます'}</h1>
    {view.setup.low&&<p>おだやか出力　入</p>}<p>{shortcut}</p></section>{black}</main>
  if(screen==='ended'||screen==='ending'||screen==='error')return <main className="stage stageCenter"><section>
    <h1>{screen==='ending'?'元に戻しています':screen==='error'?'準備を確認してください':view.restored?'灯は元に戻りました':'復元を続けます'}</h1>
    {trouble}
    {screen!=='ending'&&<div className="options">
    {screen==='ended'&&<><button className="go" onClick={()=>send('start')}>もう一度始める</button>
    <button onClick={()=>send('sound')}>音を選び直す</button>
    <button onClick={()=>send('bright')}>明るさと先出し</button></>}
    <button onClick={()=>send('records')}>演奏の記録を開く</button>{old}</div>}
  </section></main>
  const step=bright?3:0
  return <main className="stage setupStage">
    <nav><h2>はじめの準備</h2><ul>{['音','ブリッジ','灯','明るさ'].map((v,i)=><li key={v} className={i===step?'on':''}>{i+1}　{v}<small>{i===step?'いまここ':i<step&&s.complete[i]?'済み':'まだ'}</small></li>)}</ul>
    <p>4つとも済むと演奏を始められます。<br/>途中で閉じても、済んだ所から続けられます。</p>
    {bright&&<>{view.shortcut_enabled?<span className="shortcut">{shortcut}</span>:<button onClick={()=>send('enable_shortcut')}>{shortcut}<br/>消灯キーを有効にする</button>}{black}{end}</>}{old}</nav>
    <section>{trouble}
    {bright?<><h1>いちばん明るい時の明るさを決めてください</h1>
    <p>{p?.streaming&&!view.blackout?'部屋の灯が、いま山場の明るさで光っています。まぶしくない所まで動かしてください。':'明るさを確認できるまでお待ちください。'}</p>
    <div className="body"><Room lamps={lamps} frames={frames(s,p)}/>
    <div className="range"><input type="range" min="10" max="100" value={s.cap} onChange={e=>send({cap:+e.target.value})} aria-label="いちばん明るい時"/><output>{s.cap}<small>%</small></output></div>
    <div className="options"><button aria-pressed={s.low} onClick={()=>send({low:!s.low})}>おだやか出力　{s.low?'入':'切'}</button>
    {s.low&&<span>点滅を毎秒1回までに抑え、拍に合わせません</span>}
    <label>先出し <select value={s.ahead_ms} onChange={e=>send({ahead:+e.target.value})}>{Array.from({length:51},(_,i)=><option key={i} value={10*i}>{10*i} ms</option>)}</select></label></div></div>
    <footer><span>普段はこの5分の1から半分ほどで動きます</span><button className="go" disabled={!p?.streaming||view.blackout} onClick={()=>send('confirm')}>この明るさにする</button></footer></>:
    <><h1>{silent?'まだ音が入ってきていません':'曲を流して、棒が大きく動く行を選んでください'}</h1>
    <p>{silent?'ミキサーで曲を鳴らし、出力(REC OUT など)とPCの入力がつながっているか見てください。':'ミキサーやオーディオIFの音が入っている行です。いま見えている入力を全部同時に聞いています。'}</p>
    <div className="body"><div className="rows">{s.devices.map((d,i)=>{
      const level=s.meters[i]??-120
      const first=d.channels[0]?.index
      return <button key={d.id+'-'+i} className="row" aria-pressed={s.input?.kind!=='synthetic'&&d.id===s.input?.device_id&&(s.input.channels?.[0]??0)===first} onClick={()=>send({select:i})}>
      <span>{d.label}</span><span className="meter"><i style={{width:Math.max(0,Math.min(100,(60+level)*1.67))+'%'}}/></span><small>{level< -120?'開けません':level> -60?'入っています':'音なし'}</small></button>
    })}</div></div>
    <footer><span>{s.signal_ms>=3000?'音が3秒続けて入っているのを確かめました':'音が入ると、その行の棒が動きます。聞き続けています'}</span>
    <button onClick={()=>send('noise')} disabled={s.measuring_ms!==null}>{s.measuring_ms!==null?'測定中 '+Math.ceil((5000-s.measuring_ms)/1000)+'秒':s.noise_floor_db!==null?'ノイズ測定済み':'曲を止めてノイズを測る'}</button>
    <button className="go" disabled={s.signal_ms<3000||s.measuring_ms!==null} onClick={()=>send('accept_input')}>この入力に決める</button></footer></>}
    </section></main>
}
