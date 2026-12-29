import { shortcutLabel } from '../shortcut'
import { useMemo } from 'react'
import type { Lamp, LampFrame, RGB } from '../../ipc/types'
import type { AppView, SetupView, PlayView, Action } from '../Stage'
import { warningText } from '../Stage'
import { Room } from './Room'
import { Bridge } from './Bridge'
import { Finish, label, input } from './Finish'
import './setup.css'

function frames(s: SetupView, p: PlayView | null): LampFrame[] {
  if (!p?.streaming) return []
  return s.lamps.map((l,i) => ({
    lamp_id:l.id, delivery:'sent_unconfirmed', last_sent_at_ms:p.at_ms,
    channels:[{channel_id:l.channels[0],rgb:p.sent[i].map(x=> Math.round(255*(x<=.0031308?12.92*x:1.055*x**(1/2.4)-.055))) as RGB}]
  }))
}
export function Setup({view,send,error}:{view:AppView,send:(a:Action)=>void,error:boolean}){
  // Keep the whole strip visible even for an endpoint at the edge of the area.
  const layout=JSON.stringify(view?.setup.lamps??[])
  const lamps=useMemo(()=>(JSON.parse(layout) as Lamp[]).map(l=>{
    const pos=l.bridge_position??l.position
    if(!pos||!l.archetype?.includes('lightstrip'))return l
    return {...l,bridge_position:[Math.min(.60,Math.max(-.60,pos[0])),pos[1],pos[2]] as typeof pos}
  }),[layout])
  const {screen,setup:s,play:p}=view
  const bright=screen==='setup-bright', silent=screen==='setup-nosound'
  const black=<button className="black" aria-pressed={view.blackout} onClick={()=>send('black')}>{view.blackout?'消灯を解除':'消灯'}　B</button>
  const shortcut=shortcutLabel(view.shortcut_enabled)
  const end=<button onClick={()=>send('end')}>終える</button>
  const warning=warningText(view,error)
  const trouble=warning && <p className="warning" role="status">{warning}</p>
  if(!screen.startsWith('setup-'))return <Finish view={view} send={send} warning={warning}/>
  const sound=silent||screen==='setup-sound', done=screen==='setup-done', identify=screen==='setup-lamps'||screen==='setup-dark'
  const step=done?-1:sound?0:bright?3:identify||['setup-areas','setup-noarea'].includes(screen)?2:1
  const id=s.identifying??''
  const current=lamps.find(l=>l.id===id)
  const area=s.areas.find(a=>s.target?.kind==='hue'&&a.id===s.target.area_id)
  const strips=lamps.filter(l=>l.archetype?.includes('lightstrip')).length
  const place=(x:number)=>send({place:{id,x:Math.max(-1,Math.min(1,x))}})
  const actions=['sound','find','lamps','bright'] as const
  return <main lang="ja" className="stage setupStage">
    <nav><h2>はじめの準備</h2><ul>{['音','ブリッジ','灯','明るさ'].map((v,i)=><li key={v} className={i===step?'on':''}><button disabled={!done&&!s.complete[i]&&i>=step} onClick={()=>send(actions[i])}>{i+1}　{v}</button><small>{i===step?'いまここ':s.complete[i]?(s.inherited[i]?'前の設定':'済み'):'まだ'}</small></li>)}</ul>
    <p>4つとも済むと演奏を<br/>始められます。<br/>途中で閉じても、済んだ所<br/>から続けられます。</p>
    {bright&&(view.shortcut_enabled?<span className="shortcut">{shortcut}</span>:<button onClick={()=>send('enable_shortcut')}>{shortcut}<br/>消灯キーを有効にする</button>)}{(identify||bright||view.blackout)&&black}{(identify||bright)&&end}</nav>
    <section>{trouble}
    {done?<><h1>{!lamps.length||s.inherited.some(Boolean)?'前の設定を使います':'準備ができました'}</h1><p>{view.unfinished?'更新の途中です。1分ほどで自動で開き直します。変わらなければ、演奏を始めてください。':<>{view.updated&&'更新しました。'}変えたい項目は左から選べます。</>}</p>
      <div className="body"><dl className="facts"><dt>音</dt><dd>{input(s)}</dd><dt>照明</dt><dd>{lamps.length?<>{lamps.length}灯 リボン{strips}、電球{lamps.length-strips}</>:'つながったら確かめます'}</dd>
      <dt>いちばん明るい時</dt><dd>{s.cap}%</dd><dt>点滅</dt><dd>毎秒{s.low?1:3}回まで</dd>
      <dt>ストロボ</dt><dd>{s.strobe_allowed?'許可済み（毎秒4回まで・5秒で停止・10秒休止）':'使わない'}
      {!s.low&&<button className="allow" onClick={()=>send({allow_strobe:!s.strobe_allowed})}>{s.strobe_allowed?'許可を取り消す':'使えるようにする'}</button>}</dd></dl></div>
      <footer><span>左の項目を押すと、そこだけやり直せます</span>{s.complete.every(Boolean)&&<button className="go" onClick={()=>send('start')}>演奏を始める</button>}</footer></>:
    screen==='setup-dark'?<><h1>{label(s,id)} が光りませんでした</h1><p>電球の側を見てください。</p>
      <div className="body"><ol><li>壁のスイッチで電源が切れていないか</li><li>Hue アプリからその電球を点けられるか</li></ol></div>
      <footer><span>{lamps.length-s.omitted.length>1&&<>残りの{lamps.length-s.omitted.length-1}灯だけでも始められます</>}</span>
      {lamps.length-s.omitted.length>1&&<button onClick={()=>send({omit:id})}>この灯を外して進む</button>}<button className="go" onClick={()=>send('retry_lamp')}>もう一度光らせる</button></footer></>:
    identify?<><h1>{s.lit?'いま部屋で光っている'+(current?.archetype?.includes('lightstrip')?'リボン':'電球')+'は、どこにありますか':'灯を確認しています'}</h1>
      <p>下の図の、実際の場所を押してください。左右の順番が、光の受け渡しの順番になります。</p>
      <div className="body"><div className="pick" onClick={e=>{const r=e.currentTarget.getBoundingClientRect();if(s.lit)place(((e.clientX-r.left)/r.width-.5)/.46)}}><Room lamps={lamps} frames={frames(s,p)}/></div>
      <div className="chips">{lamps.map(l=><div className={l.id===id?'on':''} key={l.id}>{label(s,l.id)}<small>{s.confirmed_lamps.includes(l.id)?'済み':s.omitted.includes(l.id)?'外した':l.id===id&&s.lit?'光っています':'まだ'}</small></div>)}</div></div>
      <footer><span>エリア「{area?.name}」の{lamps.length}灯</span><button disabled={!id} onClick={()=>send('dark')}>どれも光っていない</button>
      <button className="go" disabled={!s.lit} onClick={()=>place(current?.bridge_position?.[0]??(lamps.length===1?0:2*lamps.findIndex(l=>l.id===id)/(lamps.length-1)-1))}>ここで合っている</button></footer></>:
    !bright&&!sound?<Bridge s={s} send={send} screen={screen}/>:
    bright?<><h1>いちばん明るい時の明るさを決めてください</h1>
    <p>{s.lit?'部屋の灯が、いま山場の明るさで光っています。まぶしくない所まで動かしてください。':'明るさを確認できるまでお待ちください。'}</p>
    <div className="body"><Room lamps={lamps} frames={frames(s,p)}/>
    <div className="range"><input type="range" min="10" max="100" value={s.cap} onChange={e=>send({cap:+e.target.value})} aria-label="いちばん明るい時"/><output>{s.cap}<small>%</small></output></div>
    <div className="options"><button aria-pressed={s.low} onClick={()=>send({low:!s.low})}>おだやか出力　{s.low?'入':'切'}</button>
    {s.low&&<span>点滅を毎秒1回までに抑え、拍に合わせません</span>}
    <label>先出し <select value={s.ahead_ms} onChange={e=>send({ahead:+e.target.value})}>{Array.from({length:51},(_,i)=><option key={i} value={10*i}>{10*i} ms</option>)}</select></label></div></div>
    <footer><span>普段はこの5分の1から半分ほどで動きます</span><button className="go" disabled={!s.lit} onClick={()=>send('confirm')}>この明るさにする</button></footer></>:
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
