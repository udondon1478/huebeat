import { shortcutLabel } from './shortcut'
import { shortcut as playKey } from './play/keys'
import { Play } from './play/Play'
import { useEffect, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import type { Area, Bridge, BridgeStatus, Device, Discovery, Input, Lamp, RGB, Target, Trust, Restore } from '../ipc/types'
import './stage.css'
import { Setup } from './setup/Setup'

export type SetupView = {
  inherited:boolean[],
  lit:boolean, searching:boolean, input_label:string,
  registry_unreadable: boolean, complete: [boolean,boolean,boolean,boolean], discoveries: Discovery[], selected_bridge: Bridge | null, trust: Trust | null,
  problem: 'timeout'|'identity'|'save_failed'|'unreachable'|'button_not_pressed'|'key_rejected'|'certificate_changed'|{unsupported:number}|'no_area'|'area_gone'|'lamp_unmapped'|'area_busy'|{stream_failed:string}|null,
  devices: Device[], meters: number[], input: Input | null, signal_ms: number,
  noise_floor_db: number | null, measuring_ms: number | null, bridges: BridgeStatus[],
  pairing_seconds: number, paired: boolean, areas: Area[], target: Target | null,
  lamps: Lamp[], identifying: string | null, confirmed_lamps: string[], omitted: string[],
  cap: number, low: boolean, ahead_ms: number, confirmed: boolean, strobe_allowed: boolean
}
export type PlayView = {
  brightness:number, hand:boolean,
  strobe_held:boolean, strobe_cooldown_ms:number, connected_since_ms:number|null,
  started_ms:number, confidence:number, anchor_ms:number|null,
  flow: string, look: string, palette: string, beat: number | null,
  style: { color: boolean, duck: 'off' | 'bulb' | 'ribbon' | 'both', looks: boolean }, cue: 'beat' | 'sound', src: 'grid' | 'sound' | 'free', open: boolean, ever: boolean,
  downbeat: number | null, period_ms: number | null, remaining_s: number, keep: boolean,
  strength: number, master: number, sent: RGB[], ahead: RGB[][], at_ms: number,
  reconnect_ms: number | null, signal: boolean, held: boolean, streaming: boolean
}
export type AppView = {
  updated:boolean, unfinished:boolean, offer:null|{version:string,notes:string,phase:'ready'|'failed'|'download'|'installing',received:number,total:number|null},
  preview:boolean, unplaced:number, diagnostics_saved:boolean,
  ended_at:number, failed_lamps: Restore['pending'], blackout_at_start:boolean, shortcut_enabled:boolean,
  revision: number, screen: string, setup: SetupView, play: PlayView | null,
  trouble: string | null, blackout: boolean, pending: number, restored: boolean
}
export type Action = 'find'|'areas'|'lamps'|'dark'|'retry_lamp'|'done'|'restore'|'close'|{pair:string}|{registered:string}|{migrate_bridge:string}|{area:number}|{omit:string}|{place:{id:string,x:number}}|{allow_strobe:boolean}|
 'enable_shortcut' | 'sound' | 'bright' | 'noise' | 'accept_input' | 'confirm' | 'black' | 'end' | 'start' | 'records' | 'diagnostics' | {repair_registry:{confirmed:true}} | {archive_restore:{reset_lights:true}} |
 {select: number} | {low: boolean} | {cap: number} | {ahead: number} | 'check_update' | 'download_update' | 'cancel_update'

export function Stage(){
  const [view,setView]=useState<AppView>()
  const [error,setError]=useState(false)
  const accept=(next:AppView)=>setView(old=>old && old.revision>=next.revision ? old:next)
  const send=(action:Action)=>void invoke<AppView>('stage_action',{action}).then(v=>{accept(v);setError(false)},()=>setError(true))
  const [preparing,setPreparing]=useState(false)
  useEffect(()=>{if(view?.screen!=='play'||view.blackout)setPreparing(false)},[view?.screen,view?.blackout])
  useEffect(()=>{
    let closed=false
    const poll=async()=>{
      let delay=33
      try{
        const next=await invoke<AppView>('stage_view')
        if(next.screen==='play')delay=12
        accept(next)
        setError(false)
      }catch{setError(true)}
      if(!closed)window.setTimeout(poll,delay)
    }
    void poll()
    const key=(e:KeyboardEvent)=>{
      if(playKey(e,false)==='black'){e.preventDefault();send('black')}
    }
    window.addEventListener('keydown',key)
    return ()=>{closed=true;window.removeEventListener('keydown',key)}
  },[])
  if(!view)return <main className="stage">{error?'画面を開けませんでした':'前回の用意を確認しています'}</main>
  const shortcut=shortcutLabel(view.shortcut_enabled)
  const end=<button onClick={()=>send('end')}>終える</button>
  const warning=warningText(view,error)
  if(view.screen==='play')return <>
    <Play {...{view,end,warning,shortcut}} toggle={()=>send('black')} setup={()=>setPreparing(true)}/>
    {preparing&&<dialog className="prepareConfirm" ref={el=>{if(el&&!el.open)el.showModal()}} onCancel={()=>setPreparing(false)}>
      <h2>演奏を終えて準備に戻りますか？</h2>
      <p>灯を元に戻してから、準備を開きます。</p>
      <button onClick={()=>setPreparing(false)}>演奏を続ける</button>
      <button onClick={()=>{setPreparing(false);send('done')}}>終えて準備へ</button>
    </dialog>}
  </>
  return <Setup view={view} send={send} error={error}/>
}

export function warningText(view:AppView,error:boolean){
  if(view.trouble?.startsWith('配置がない灯'))return `配置がない灯を${view.unplaced}灯外しました。準備で灯を確認してください`
  return view.trouble || (error?'操作を反映できませんでした':null)
}
