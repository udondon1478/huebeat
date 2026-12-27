import { useState } from 'react'
import type { Action, SetupView } from '../Stage'

function reason(p: NonNullable<SetupView['problem']>) {
  if (typeof p==='object') return 'unsupported' in p
    ? [`ブリッジにこの機能がありません（HTTP ${p.unsupported}）`, 'Hue アプリでブリッジを更新してください。']
    : ['灯の復元が残っています','前のエリアの灯を元に戻してください。']
  return {
    timeout:['ブリッジの応答が時間切れになりました','ブリッジの電源を確認してください。'],
    unreachable:['ブリッジと通信できません','PCとブリッジを同じネットワークにつないでください。'],
    key_rejected:['ブリッジが登録を拒否しました（401・403）','ブリッジを登録し直してください。'],
    certificate_changed:['ブリッジの証明書が変わりました','接続先が正しいか確認してください。'],
    button_not_pressed:['まだ登録していません','ブリッジの丸いボタンを押してください。'],
    area_gone:['前のエリアが見つかりません','使うエリアを選んでください。'],
    lamp_unmapped:['エリアの灯を読み取れません','Hue アプリでエリアに対応する灯を入れてください。'],
    area_busy:['ほかのアプリが配信中です','ほかのアプリの配信を止めてください。'],
    save_failed:['登録を保存できません','設定の保存先を確認してください。'],
    identity:['配信用の識別子を取得できません','ブリッジの接続を確認してください。'],
    no_area:['エンターテインメントエリアがまだありません','ブリッジの登録は済んでいます。スマートフォンの Hue アプリでエリアを作ると、ここに出ます。'],
  }[p]
}
export function Bridge({s,screen,send}:{s:SetupView,screen:string,send:(a:Action)=>void}){
  const [selected,select]=useState('')
  const [confirmRepair,setConfirmRepair]=useState(false)
  const [retry,setRetry]=useState('')
  const find=screen==='setup-find', press=screen==='setup-press', ok=screen==='setup-pressed'
  const seconds=s.pairing_seconds
  const rows=[
    ...s.bridges.map(({bridge:b})=>({key:b.id,ip:b.ip,saved:true})),
    ...s.discoveries.map(d=>({key:d.ip,ip:d.ip,saved:false}))
  ]
  const chosen=rows.find(r=>r.key===selected)??rows[0]
  const message=s.problem&&reason(s.problem)
  const again=()=>send(find?'find':'areas')
  if(find&&s.registry_unreadable)return <>
    <h1>登録を読めません</h1>
    <p>元の登録ファイルは別名で残します。登録し直すと、使うブリッジと灯を選び直せます。</p>
    <div className="body">{confirmRepair&&<p>今の登録を別名で残し、準備をやり直しますか？</p>}</div>
    <footer><span/>{confirmRepair?<><button onClick={()=>setConfirmRepair(false)}>やめる</button>
      <button className="go" onClick={()=>{setConfirmRepair(false);send({repair_registry:{confirmed:true}})}}>別名で残して準備へ</button></>
      :<button onClick={()=>setConfirmRepair(true)}>読めない登録を別名で残して、登録し直す</button>}</footer></>
  if(find&&s.trust){
    const {ip,fingerprint_sha256}=s.trust
    return <>
      <h1>以前の登録を引き継ぎますか</h1>
      <p>接続先と証明書を確認してください。確認できないときは戻ってください。</p>
      <div className="body"><p>{ip}</p><p style={{overflowWrap:'anywhere'}}>SHA-256　{fingerprint_sha256}</p></div>
      <footer><button onClick={again}>戻る</button><button className="go" onClick={()=>send({migrate_bridge:fingerprint_sha256})}>確認して引き継ぐ</button></footer>
    </>
  }
  if(press||ok||screen==='setup-timeout')return <>
    <h1 className={press?'instruction':''} aria-live="assertive">{press?<>ブリッジの丸いボタンを<br/>押してください</>:ok?'ボタンが押されました':'ボタンが押されないまま3分たちました'}</h1>
    <p>{press?'画面のボタンではありません。照明のブリッジ(四角い箱)の真ん中にあるボタンを、1回押します。':ok?'ブリッジへの登録が終わりました。このまま灯の確認へ進みます。':'ブリッジはまだ登録できていません。本体のそばへ行ってから、もう一度待たせてください。'}</p>
    <div className="body"><div className="press">
      <svg viewBox="0 0 400 400" role="img" aria-label="ブリッジ本体の中央にある大きな丸いボタン"><rect x="30" y="30" width="340" height="340" rx="58" fill="#dad9d2"/><circle cx="200" cy="200" r="86" fill="none" stroke="#111" strokeWidth={ok||press?10:4}/><circle cx="200" cy="200" r="66" fill={ok||press?'#111':'none'}/>{[152,184,216,248].map(x=><circle key={x} cx={x} cy="72" r="6" fill="#8a8a85"/>)}</svg>
      <div>{press?<><p><b>押されるのを待っています</b><br/>押すと自動で先へ進みます。まだ登録は終わっていません。</p>
      <div className="count"><small>あと </small>{Math.floor(seconds/60)}:{String(seconds%60).padStart(2,'0')}</div>
      <p>3分待ちます。ゆっくり本体のそばへ行ってください。</p><div className="bar"><i style={{width:seconds/1.8+'%'}}/></div></>:ok?<><strong>登録済み</strong><p>もうブリッジのそばを離れて大丈夫です。</p></>:<><b>登録していません</b><p>照明の設定は何も変わっていません。</p></>}</div>
    </div></div>
    <footer><span>{ok&&'3秒で自動で進みます'}</span>{ok?<button className="go" onClick={again}>灯を確かめる</button>:<><button onClick={()=>send('find')}>{press?'やめる':'別のブリッジを選ぶ'}</button>{!press&&<button className="go" onClick={()=>send({pair:retry||chosen.ip})}>もう一度3分待つ</button>}</>}</footer></>
  if(find)return <>
    <h1>{message?.[0]??(s.searching?'ブリッジを探しています':rows.length?`同じネットワークにブリッジが${new Set(rows.map(r=>r.ip)).size}台ありました`:'ブリッジが見つかりません')}</h1>
    <p>{message?.[1]??(chosen?.saved?'登録済みのブリッジを選べます。':chosen?'このブリッジを使ってよければ、次へ進んでください。次に本体のボタンを押します。':'PCとブリッジを同じネットワークにつないでください。')}</p>
    <div className="body"><div className="rows">{rows.map(r=><button className="row bridgeRow" key={r.key} aria-pressed={r===chosen} onClick={()=>select(r.key)}><span>Hue ブリッジ {rows.length>1&&r.ip}</span><small>{r.saved?'登録済み':s.bridges.some(b=>b.bridge.ip===r.ip)?'登録し直す':'まだ登録していません'}</small></button>)}</div></div>
    <footer><span/><button onClick={again} disabled={s.searching}>もう一度探す</button><button className="go" disabled={!chosen} onClick={()=>{setRetry(chosen.ip);send(chosen.saved?{registered:chosen.key}:{pair:chosen.ip})}}>このブリッジを使う</button></footer></>
  const empty=s.problem==='no_area'
  return <><h1>{message?.[0]??(s.searching?'エリアを確認しています':'使うエリアを選んでください')}</h1><p>{message?.[1]}</p>
    <div className="body">{empty?<ol><li>Hue アプリの設定で「エンターテインメントエリア」を開く</li><li>「音楽」を選び、光らせたい灯を入れる</li><li>この画面に戻る</li></ol>:<div className="rows">{s.areas.map((a,i)=><button className="row bridgeRow" key={a.id} onClick={()=>send({area:i})}>{a.name}<small>{a.lamps.length}灯</small></button>)}</div>}</div>
    <footer><span>{empty&&'5秒ごとに見に行っています'}</span>{empty?<button className="go" disabled>灯を確かめる</button>:!s.searching&&(s.problem==='key_rejected'||s.problem==='certificate_changed'?<button onClick={()=>send('find')}>ブリッジを選ぶ</button>:<button onClick={again}>もう一度読み込む</button>)}</footer></>
}
