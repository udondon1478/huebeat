import { restoreTitle } from './restore'
import { useEffect, useRef, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { drawNight, layout, type Sample } from '../play/draw'
import { LOOKS, PALETTES } from '../play/pads'
import { choices, elapsed as time, feedback, near, position, seek, type Choice, type Moment, type Snapshot } from './notes'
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
function scene(n: Moment) {
  const look = LOOKS[n.look.toLowerCase()]?.name ?? n.look
  const palette = PALETTES.find(p => p.id === n.palette.toLowerCase())?.name ?? n.palette
  return [n.flow, look, palette].join('　')
}
function Summary({view,ending,caption}:{view:AppView,ending:boolean,caption:string}){
  const ref=useRef<HTMLCanvasElement>(null)
  const [review,setReview]=useState<Snapshot|null>(null)
  const [cursor,setCursor]=useState<number>()
  const [busy,setBusy]=useState(false)
  const [message,setMessage]=useState('')
  const request=useRef(0)
  const [bounds,setBounds]=useState([0,0])
  const lamps=JSON.stringify(view.setup.lamps)
  const at=view.play!.at_ms
  const duration=Math.max(1,at-view.play!.started_ms)
  const ready=view.screen==='ended' && view.restored
  useEffect(()=>{
    const canvas=ref.current!
    const places=layout(JSON.parse(lamps) as Lamp[])
    let closed=false, observer:ResizeObserver|undefined
    void invoke<{start:number,rows:Sample[]}>('play_archive',{night:true}).then(({start,rows})=>{
      if(closed||!rows.length)return
      setBounds([rows[0].at_ms-start,Math.min(duration,rows[rows.length-1].end_ms-start-1)])
      observer=new ResizeObserver(()=>drawNight(canvas,places,rows,start,at,true))
      observer.observe(canvas)
      if(ready) return invoke<Snapshot|null>('review_night',{ms:null,choice:null}).then(data=>{
        if(!closed)setReview(data)
      })
    }).catch(()=>{if(!closed&&ready)setMessage('今夜の光を読み込めませんでした。')})
    return ()=>{closed=true;observer?.disconnect()}
  },[at,lamps,ready,duration])
  async function select(ms:number,choice:Choice|null=null){
    if(busy)return
    const id=++request.current
    setMessage('')
    setCursor(ms)
    if(choice)setBusy(true)
    try {
      const data=await invoke<Snapshot|null>('review_night',{ms,choice})
      if(id!==request.current)return
      if(!data)throw Error()
      setReview(data)
      if(!data.point)setMessage(time(ms)+'　この時刻の光は記録されていません。')
      else if(choice)setMessage(data.point.choice?'保存しました。同じボタンを押すと取り消せます。':'感想を取り消しました。')
    } catch {
      if(id===request.current)setMessage(choice?'感想を保存できませんでした。もう一度お試しください。':'この時刻を読み込めませんでした。')
    } finally {
      if(choice)setBusy(false)
    }
  }
  async function copy(){
    if(!review)return
    try {
      await navigator.clipboard.writeText(feedback(review.saved,review.version,scene))
      setMessage('感想をコピーしました。')
    } catch {setMessage('感想をコピーできませんでした。')}
  }
  const point=review?.point?.ms===cursor?review?.point:null
  const left=(ms:number)=>100*ms/duration+'%'
  return <section className="nightReview">
    <div className="band">
      <canvas className="summary" ref={ref} style={{height:ending?110:150}}
        aria-label="今夜の光" role={review?'slider':'img'} tabIndex={review?0:undefined}
        aria-valuemin={review?0:undefined} aria-valuemax={review?duration:undefined}
        aria-valuenow={review?cursor??bounds[0]:undefined} aria-valuetext={review?time(cursor??bounds[0]):undefined}
        aria-describedby={review?'nightHint':undefined}
        onClick={e=>{
          if(!review)return
          const box=e.currentTarget.getBoundingClientRect()
          const t=position(e.clientX-box.left,box.width,duration)
          void select(t)
        }}
        onKeyDown={e=>{
          if(!review)return
          const t=seek(e.key,cursor??bounds[0],bounds[1],review.peaks)
          if(t!==undefined){e.preventDefault();void select(Math.max(bounds[0],t))}
        }}/>
      {review?.peaks.map(t=><i key={t} style={{left:left(t)}}/>)}
      {cursor!==undefined&&<b style={{left:left(cursor)}}/>}
    </div>
    <p className="time">{caption}</p>
    {review&&<p className="time" id="nightHint">帯を押すと感想を残せます。左右キーで1秒ずつ移動。{review.peaks.length>0&&<span>Page Up・Downで山場へ。</span>}</p>}
    {point&&<p className="moment" aria-live="polite">{time(point.ms)}　{scene(point)}　<span>近くの出来事　{near(point)}</span></p>}
    {review&&(point||review.saved.length>0)&&<div className="options">
      {point&&(Object.keys(choices) as Choice[]).map(c=><button key={c} disabled={busy}
        aria-pressed={point.choice===c} onClick={()=>void select(point.ms,c)}>{choices[c]}</button>)}
      {review.saved.length>0&&<>
        <select aria-label="保存した感想" disabled={busy} value={point?.choice?point.ms:''}
          onChange={e=>void select(Number(e.target.value))}>
          <option disabled value="">保存した感想（{review.saved.length}件）</option>
          {review.saved.map(n=><option key={n.ms} value={n.ms}>{time(n.ms)}　{choices[n.choice!]}</option>)}
        </select>
        <button disabled={busy} onClick={()=>void copy()}>感想用にコピー</button>
      </>}
    </div>}
    <p className="time" role="status">{message}</p>
  </section>
}
export function Finish({view,send,warning}:{view:AppView,send:(a:Action)=>void,warning:string|null}){
  const {screen,setup:s,play:p}=view
  const offer=view.offer
  const installing=offer&&(offer.phase==='installing'||(offer.phase==='download'&&offer.total!==null&&offer.received>=offer.total))
  useEffect(()=>{
    if(screen==='ended'&&view.restored&&!view.preview&&p)send('check_update')
  },[screen,view.ended_at])
  const [confirm,setConfirm]=useState(false)
  const resume=screen==='resume', ending=screen==='ending', failed=screen==='endfail'
  const elapsed=p?Math.max(0,p.at_ms-p.started_ms):0
  const start=new Date((view.ended_at||Date.now())-elapsed).toLocaleTimeString('ja-JP',{hour:'2-digit',minute:'2-digit'})
  const title=restoreTitle(view.failed_lamps.map(v=>v.lamp_id),id=>
    s.lamps.some(l=>l.id===id)?label(s,id):undefined)
  const rest=Math.max(0,s.lamps.length-view.pending)
  const done=<button onClick={()=>send('done')}>今日は準備からやり直す</button>
  const close=<button onClick={()=>send('close')}>閉じる</button>
  const records=<div className="options">
    <button onClick={()=>send('records')}>演奏の記録を開く</button>
    <button onClick={()=>send('diagnostics')}>{view.diagnostics_saved?'診断記録を保存しました':'診断記録を保存'}</button>
  </div>
  const broken=screen==='error'
  return <main lang="ja" className="stage finish">
    {broken||failed?<><h1>{broken?'復元記録を読めません':title}</h1>
    {warning?<p className="warning" role="status">{warning}</p>:
      <p>{broken?'記録を保護しています。保存先を確認してください。':<>{rest>0&&`ほかの${rest}灯は戻りました。`}接続と電源を確かめて、もう一度戻してください。</>}</p>}
    <div className="options">{!broken&&<button className="go" onClick={()=>send('restore')}>もう一度戻す</button>}
      <button onClick={()=>setConfirm(true)}>戻すのをあきらめて準備へ</button>{close}</div>
    {records}
    {confirm&&<dialog className="prepareConfirm" ref={el=>{if(el&&!el.open)el.showModal()}} onCancel={()=>setConfirm(false)}>
      <h2>灯を元に戻すのをあきらめますか？</h2>
      <p>復元記録と、読めない登録ファイルがあればそのファイルも別名で残し、自動で戻すのをやめます。<br/>使う灯を Hue アプリで普段の明かりに戻してから進んでください。</p>
      <button onClick={()=>setConfirm(false)}>やめる</button>
      <button onClick={()=>{setConfirm(false);send({archive_restore:{reset_lights:true}})}}>普段の明かりに戻したので準備へ</button>
    </dialog>}</>:resume?<><h1>前回の用意で始めます</h1>
    <dl className="facts"><dt>音</dt><dd>{input(s)}</dd><dt>照明</dt><dd>ブリッジにつないでいます</dd><dt>灯</dt><dd>つながったら確かめます</dd></dl>
    {warning?<p className="warning">{warning}</p>:<p>押すものはありません。つながると、部屋の明かりは小さな灯に変わり、音が来たら光り始めます。終えると、いまの明かりに戻ります。</p>}
    <div className="options">{done}</div></>:<>
    <h1>{ending?'灯を元に戻しています':'灯は元に戻りました'}</h1>
    {ending&&<p>始める前の色と明るさに戻します。終わるまでPCを閉じないでください。</p>}
    {!ending&&warning&&<p role="status" className="warning">{warning}</p>}
    {!ending&&<div className="options">{s.complete.every(Boolean)&&<button className="go" onClick={()=>send('start')}>もう一度始める</button>}{close}{done}</div>}
    {p&&!view.preview&&<Summary view={view} ending={ending} caption={`今夜の光　${start}から${Math.round(elapsed/60000)}分`}/>}
    {!ending&&records}
    {!ending&&offer&&<section className="update">
      <div className="options">
        <span role="status">{offer.phase==='failed'?'更新できませんでした。今の版はそのまま使えます':
          installing?'入れ替えています':<>{offer.phase==='ready'&&'新しい版があります　'}huebeat v{offer.version} {offer.phase==='download'&&
            (offer.total?Math.floor(100*offer.received/offer.total)+'%':(offer.received/1048576).toFixed(1)+' MB')}</>}</span>
        {offer.phase==='ready'&&<button onClick={()=>send('download_update')}>入れ替えて開き直す</button>}
        {!installing&&<button onClick={()=>send('cancel_update')}>{offer.phase==='download'?'やめる':offer.phase==='failed'?'この案内を消す':'あとで'}</button>}
        {offer.phase==='ready'&&<small>いったん閉じて、自動で開き直します</small>}
      </div>
      {offer.phase==='ready'&&<p>{offer.notes}</p>}
    </section>}</>}
  </main>
}
