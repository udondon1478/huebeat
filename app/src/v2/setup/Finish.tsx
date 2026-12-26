import { useEffect, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { drawNight, layout, type Sample } from '../play/draw'
import type { Lamp } from '../../ipc/types'
import type { Action, AppView, SetupView } from '../Stage'

export function label(s:SetupView,id:string){
  const l=s.lamps.find(v=>v.id===id)
  if(!l)return '灯'
  const strip=!!l.archetype?.includes('lightstrip')
  const same=s.lamps.filter(v=>!!v.archetype?.includes('lightstrip')===strip)
  return (strip?'リボン':'電球')+(same.length>1?' '+(same.indexOf(l)+1):'')
}
export function input(s:SetupView){
  return s.input_label || (s.input?.kind==='loopback'?'PCの再生音':'ライン入力(外部ミキサー)')
}
function Summary({view,ending}:{view:AppView,ending:boolean}){
  const ref=useRef<HTMLCanvasElement>(null)
  const lamps=JSON.stringify(view.setup.lamps)
  const at=view.play!.at_ms
  useEffect(()=>{
    const canvas=ref.current!
    const places=layout(JSON.parse(lamps) as Lamp[])
    let closed=false, observer:ResizeObserver|undefined
    void invoke<{start:number,rows:Sample[]}>('play_archive',{night:true}).then(({start,rows})=>{
      if(closed||!rows.length)return
      observer=new ResizeObserver(()=>drawNight(canvas,places,rows,start,at,true))
      observer.observe(canvas)
    }).catch(()=>{})
    return ()=>{closed=true;observer?.disconnect()}
  },[at,lamps])
  return <canvas className="summary" ref={ref} style={{height:ending?110:150}}/>
}
export function Finish({view,send,warning}:{view:AppView,send:(a:Action)=>void,warning:string|null}){
  const {screen,setup:s,play:p}=view
  const [confirm,setConfirm]=useState(false)
  const resume=screen==='resume', ending=screen==='ending', failed=screen==='endfail'
  const elapsed=p?Math.max(0,p.at_ms-p.started_ms):0
  const start=new Date((view.ended_at||Date.now())-elapsed).toLocaleTimeString('ja-JP',{hour:'2-digit',minute:'2-digit'})
  const names=view.failed_lamps.map(v=>s.lamps.find(l=>l.id===v.lamp_id)?label(s,v.lamp_id):v.name).join('、')
  const rest=Math.max(0,s.lamps.length-view.pending)
  const done=<button onClick={()=>send('done')}>今日は準備からやり直す</button>
  const close=<button onClick={()=>send('close')}>閉じる</button>
  const records=<div className="options">
    <button onClick={()=>send('records')}>演奏の記録を開く</button>
    <button onClick={()=>send('diagnostics')}>{view.diagnostics_saved?'診断記録を保存しました':'診断記録を保存'}</button>
  </div>
  const broken=screen==='error'
  return <main lang="ja" className="stage finish">
    {broken||failed?<><h1>{broken?'復元記録を読めません':names?names+' だけ元に戻せていません':'灯を元に戻せていません'}</h1>
    {warning?.includes('診断記録')||warning?.includes('退避')||warning?.includes('操作を反映')?<p className="warning" role="status">{warning}</p>:
      <p>{broken?'記録を保護しています。保存先を確認してください。':<>{rest>0&&`ほかの${rest}灯は戻りました。`}接続と電源を確かめて、もう一度戻してください。</>}</p>}
    <div className="options">{!broken&&<button className="go" onClick={()=>send('restore')}>もう一度戻す</button>}
      <button onClick={()=>setConfirm(true)}>戻すのをあきらめて準備へ</button>{close}</div>
    {records}
    {confirm&&<dialog className="prepareConfirm" ref={el=>{if(el&&!el.open)el.showModal()}} onCancel={()=>setConfirm(false)}>
      <h2>灯を元に戻すのをあきらめますか？</h2>
      <p>記録を別名で残し、自動で戻すのをやめます。<br/>使う灯を Hue アプリで普段の明かりに戻してから進んでください。</p>
      <button onClick={()=>setConfirm(false)}>やめる</button>
      <button onClick={()=>{setConfirm(false);send({archive_restore:{reset_lights:true}})}}>普段の明かりに戻したので準備へ</button>
    </dialog>}</>:resume?<><h1>前回の用意で始めます</h1>
    <dl className="facts"><dt>音</dt><dd>{input(s)}</dd><dt>照明</dt><dd>ブリッジにつないでいます</dd><dt>灯</dt><dd>つながったら確かめます</dd></dl>
    {warning?<p className="warning">{warning}</p>:<p>押すものはありません。つながると、部屋の明かりは小さな灯に変わり、音が来たら光り始めます。終えると、いまの明かりに戻ります。</p>}
    <div className="options">{done}</div></>:<>
    <h1>{ending?'灯を元に戻しています':'灯は元に戻りました'}</h1>
    {ending&&<p>始める前の色と明るさに戻します。終わるまでPCを閉じないでください。</p>}
    {!ending&&warning&&<p role="status" className="warning">{warning}</p>}
    {p&&!view.preview&&<><Summary view={view} ending={ending}/>
    <p className="time">今夜の光 {start}から{Math.round(elapsed/60000)}分</p></>}
    {!ending&&<div className="options">{s.complete.every(Boolean)&&<button className="go" onClick={()=>send('start')}>もう一度始める</button>}{close}{done}</div>}{!ending&&records}</>}
  </main>
}
