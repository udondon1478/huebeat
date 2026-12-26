import { useState } from 'react'
import type { Fault, Snapshot } from './ipc/types'
import type { Console } from './useConsole'

const faultNames: Record<Fault['code'], string> = {
  link_button: 'ペアリング待ち', invalid_argument: '設定値を確認してください', busy: '処理中', stale_session: '演奏が切り替わりました',
  stale_revision: '設定が別の操作で更新されました', input_lost: '入力切れ',
  bridge_unavailable: 'ブリッジに接続できません', area_missing: 'エリアが見つかりません',
  area_busy: 'エリアを別のアプリが使用中', authentication: 'ブリッジの認証に失敗しました',
  trust_required: 'ブリッジの指紋を確認してください', trust_changed: 'ブリッジの指紋が変わりました',
  stream_failed: '通信断', restore_pending: '復元未完', save_failed: '保存失敗',
  settings_corrupt: '設定破損', shortcut_conflict: '消灯キーが競合しています',
  scene_failed: 'シーンの切替に失敗しました', preview_failed: '譜面を取得できません',
  unsupported: 'この機能はまだ利用できません', transport: 'アプリとの通信に失敗しました',
}

const nextSteps: Partial<Record<Fault['code'], string>> = {
  input_lost: '機器の接続を確認し、準備画面で入力を選び直してください。',
  bridge_unavailable: 'ブリッジの電源とネットワークを確認してください。',
  area_missing: '準備画面でエリア一覧を更新し、出力先を選び直してください。',
  area_busy: '他のアプリの Hue 同期を終了してから、もう一度開始してください。',
  authentication: '準備画面でブリッジを登録し直してください。',
  trust_required: '準備画面で、ブリッジの指紋を確認してから承認してください。',
  trust_changed: '準備画面で、以前の指紋と実際のブリッジを確認してください。',
  stream_failed: '入力と出力の接続を確認し、復元が残っている場合は先に完了してください。',
  restore_pending: '準備画面から照明の復元を再試行してください。',
}

export function Faults({ console }: { console: Console }) {
  const faults = [...(console.snapshot?.faults ?? []), ...Object.values(console.faults)]
    .filter(fault => !console.snapshot?.restore || fault.code !== 'restore_pending')
  const unique = new Map(faults.map(fault => [[fault.code, fault.message, ...fault.lamp_ids].join('|'), fault]))
  if (!unique.size) return null
  return <ul className="faults" aria-live="polite">{[...unique].map(([key, fault]) =>
    <li key={key}><strong>{fault.code === 'scene_failed' && fault.source === 'session' ? '照明の送信待ち' : faultNames[fault.code]}</strong> <small>{/[ぁ-んァ-ヶ一-龯]/.test(fault.message) && nextSteps[fault.code] ? `${fault.message} ` : ''}{nextSteps[fault.code] ?? fault.message}</small></li>)}</ul>
}

export function audioStatus(snapshot?: Snapshot) {
  switch (snapshot?.input_state) {
    case 'signal': return '信号あり'
    case 'silent': return '無音'
    case 'opening': return '入力を開いています'
    case 'lost': return '入力切れ'
    default: return '待機中'
  }
}

export function outputStatus(snapshot?: Snapshot) {
  if (!snapshot) return '状態を取得中'
  if (snapshot.restore) return '復元未完'
  if (snapshot.state === 'starting') return '開始中'
  if (snapshot.state === 'stopping') return '停止中'
  if (snapshot.recovery) return '自動復帰中'
  if (snapshot.output_state === 'lost') return '通信断'
  if (snapshot.input_state === 'lost') return '入力切れ'
  if (snapshot.state === 'degraded' && snapshot.output_state === 'ready') return '再開待ち'
  if (snapshot.output_state === 'ready') return snapshot.target?.kind === 'sim' ? '模擬出力' : 'Hue 送信中'
  return '出力停止'
}

export function RestorePanel({ console }: { console: Console }) {
  const [confirmation, setConfirmation] = useState<string>()
  const restore = console.snapshot?.restore
  if (!restore) return null
  return <section className="restore">
    <strong>復元未完</strong>
    <p>開始前の状態に戻せなかった灯具</p>
    <ul>{restore.pending.map(lamp => <li key={lamp.lamp_id}>{lamp.name}{lamp.fault && ' · ' + faultNames[lamp.fault.code]}</li>)}</ul>
    <button onClick={event => {
      const button = event.currentTarget
      button.disabled = true
      void console.run('v1_restore', { restore_id: restore.id, action: 'retry' }).finally(() => { button.disabled = false })
    }}>復元を再試行</button>
    {confirmation === restore.id ? <>
      <p>未復元の照明は現在の状態に残り、この記録からの再試行はできなくなります。</p>
      <button onClick={() => void console.run('v1_restore', { restore_id: restore.id, action: 'dismiss' })}>了承して閉じる</button>
      <button onClick={() => setConfirmation(undefined)}>取消</button>
    </> : <button onClick={() => setConfirmation(restore.id)}>未復元を了承して閉じる</button>}
  </section>
}
