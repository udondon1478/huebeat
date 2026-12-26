import { useEffect, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { App } from '../App'
import type { Area, Bridge, BridgeStatus, Device, Discovery, Input, Lamp, RGB, Target, Trust, Restore } from '../ipc/types'
import './stage.css'
import { Setup } from './setup/Setup'

export type SetupView = {
  lit:boolean, searching:boolean, input_label:string,
  complete: [boolean,boolean,boolean,boolean], discoveries: Discovery[], selected_bridge: Bridge | null, trust: Trust | null,
  problem: 'timeout'|'identity'|'save_failed'|'unreachable'|'button_not_pressed'|'key_rejected'|'certificate_changed'|{unsupported:number}|'no_area'|'area_gone'|'lamp_unmapped'|'area_busy'|{stream_failed:string}|null,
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
  ended_at:number, failed_lamps: Restore['pending'], blackout_at_start:boolean, shortcut_enabled:boolean,
  revision: number, screen: string, setup: SetupView, play: PlayView | null,
  trouble: string | null, blackout: boolean, pending: number, restored: boolean
}
export type Action = 'find'|'areas'|'lamps'|'dark'|'retry_lamp'|'done'|'restore'|'close'|{pair:string}|{registered:string}|{area:number}|{omit:string}|{place:{id:string,x:number}}|{allow_strobe:boolean}|
 'enable_shortcut' | 'sound' | 'bright' | 'noise' | 'accept_input' | 'confirm' | 'black' | 'end' | 'start' | 'legacy' | 'records' |
 {select: number} | {low: boolean} | {cap: number} | {ahead: number}

export function Stage(){
  const [view,setView]=useState<AppView>()
  const [error,setError]=useState(false)
  const accept=(next:AppView)=>setView(old=>old && old.revision>=next.revision ? old:next)
  const send=(action:Action)=>void invoke<AppView>('stage_action',{action}).then(v=>{accept(v);setError(false)},()=>setError(true))
  const legacy=view?.screen==='legacy'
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
  const {screen,play:p}=view
  const black=<button className="black" aria-pressed={view.blackout} onClick={()=>send('black')}>{view.blackout?'消灯を解除':'消灯'}　B</button>
  const shortcut=view.shortcut_enabled?'Ctrl+Shift+B　消灯に使えます':'Ctrl+Shift+B　使えません'
  const end=<button onClick={()=>send('end')}>終える</button>
  const warning=view.trouble || (error?'操作を反映できませんでした':null)
  const trouble=warning && <p className="warning" role="status">{warning}</p>
  if(screen==='play')return <main className="stage stageCenter">
    <header>huebeat {end}</header><section>{warning!=='消灯中'&&trouble}<h1>{view.blackout?'消灯中':p?.flow??'前回の用意で始めます'}</h1>
    {view.setup.low&&<p>おだやか出力　入</p>}<p>{shortcut}</p></section>{black}</main>
  return <Setup view={view} send={send} error={error}/>
}
