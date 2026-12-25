import { memo, useRef, type PointerEvent } from 'react'
import type { ColorChoice, ScenePreview, Snapshot } from './ipc/types'
import { clamp, colorKeys, keyLabel, lampColor, sameColor, sceneKeys } from './show'
import { Room } from './Room'
import { audioStatus, Faults, outputStatus, RestorePanel } from './status'
import type { Console } from './useConsole'
import type { Controls } from './useControls'

const effects = { wash: 'ウォッシュ', breathe: '呼吸', pulse: 'パルス', chase: 'チェイス', split: '分担', build: 'ビルド' }

const Score = memo(function Score({ preview }: { preview?: ScenePreview }) {
  if (!preview?.steps.length) return <span className="score missing" aria-hidden="true">譜面なし</span>
  const steps = [...preview.steps].sort((a, b) => a.step - b.step)
  return <span className="score" aria-hidden="true">{steps[0].lamps.map(row =>
    <span className="score-row" key={row.lamp_id} data-lamp-id={row.lamp_id}>{steps.map(step => <span key={step.step} style={{
      background: lampColor(step.lamps.find(lamp => lamp.lamp_id === row.lamp_id), true),
    }}/>)}</span>)}</span>
})

function Master({ controls, disabled }: { controls: Controls; disabled: boolean }) {
  const drag = useRef<{ y: number; value: number; height: number } | undefined>(undefined)
  const value = Math.round(controls.master * 100)
  function move(event: PointerEvent<HTMLDivElement>) {
    const start = drag.current
    if (!start || !event.currentTarget.hasPointerCapture(event.pointerId)) return
    controls.dispatch({ kind: 'master', value: clamp(start.value + (start.y - event.clientY) / start.height) })
  }
  return <section className="master">
    <div>マスター <kbd>↑↓</kbd></div>
    <output>{value}<small>%</small></output>
    <div className="fader" role="slider" aria-label="マスター明度" aria-orientation="vertical" aria-disabled={disabled}
      aria-valuemin={0} aria-valuemax={100} aria-valuenow={value} tabIndex={disabled ? -1 : 0}
      onPointerDown={event => {
        if (disabled || event.button !== 0) return
        event.currentTarget.setPointerCapture(event.pointerId)
        drag.current = { y: event.clientY, value: controls.master, height: event.currentTarget.clientHeight }
      }}
      onPointerMove={move} onLostPointerCapture={() => { drag.current = undefined }}
      onKeyDown={event => {
        if (disabled || event.repeat) return
        const values: Record<string, number> = { Home: 0, End: 1, PageUp: controls.master + .1, PageDown: controls.master - .1 }
        if (!(event.key in values)) return
        event.preventDefault()
        controls.dispatch({ kind: 'master', value: values[event.key] })
      }}>
      <span className="fader-fill" style={{ height: value + '%' }} />
      <span className="fader-thumb" style={{ bottom: value + '%' }} />
    </div>
  </section>
}

function canPlay(state?: Snapshot) {
  return state?.mode?.kind === 'show' && ['running', 'degraded'].includes(state.state)
}

export function Performance({ console, controls, side, motion, sceneIds, colors, openSetup }: {
  console: Console; controls: Controls; side: 'left' | 'right'; motion: boolean
  sceneIds: string[]; colors: ColorChoice[]; openSetup: () => void
}) {
  const { snapshot: s, telemetry } = console
  const status = outputStatus(s)
  const unavailable = status === '通信断' || status === '自動復帰中'
  const ready = s?.output_state === 'ready'
  const active = console.scenes.find(scene => scene.id === s?.active_scene_id)
  const pending = console.scenes.find(scene => scene.id === s?.pending_cue?.scene_id)
  const frames = motion && ready && s?.armed && !s.blackout ? (telemetry?.lamps ?? []) : []
  const lamps = s?.area?.lamps
  const grid = telemetry?.grid ?? s?.grid
  const manual = grid?.source === 'manual'
  const disabled = !canPlay(s)
  const delivery = telemetry?.lamps.some(lamp => lamp.delivery === 'sent_unconfirmed')
  const unknown = telemetry?.lamps.some(lamp => lamp.delivery === 'unknown')
  const unsent = ready && s?.armed && !s.blackout && telemetry?.lamps.some(lamp =>
    lamp.delivery === 'not_sent' && lamp.last_sent_at_ms === null)
  const heading = unavailable || s?.restore || !ready ? status
    : s?.blackout ? '消灯中'
    : !s?.armed ? status
    : s.hold?.kind === 'white' ? '白を保持中'
    : s.freeze ? 'フリーズ中' : active?.name ?? '演奏'
  const waitingForBar = s?.pending_cue?.when === 'bar' && s.pending_cue.due_ms === null
  const searching = !grid || grid.sync === 'free'
  const cueHint = waitingForBar
    ? searching ? ' · 拍を探索中' : ' · 1拍目で Y を押してください'
    : s?.pending_cue?.due_ms === null ? ' · 位相待ち' : ''
  const candidate = pending ? '予約 ' + pending.name + cueHint : undefined
  const nextPalette = console.palettes.find(palette => palette.id === (s?.color.kind === 'scene' ? pending?.palette_id : s?.palette_id))

  return <main className="performance">
    <header className="show-header">
      <strong className="indicator">{status}{ready && s?.target?.kind === 'hue' && lamps ? ' ' + lamps.length + '灯' : ''}</strong>
      <span className="indicator">音 {audioStatus(s)}{telemetry?.meter.clipping ? ' · 音割れ' : ''}</span>
      {console.settings?.settings.output.low_stimulation && <span>おだやか出力</span>}
      {unknown && <span>送信状態不明</span>}
      {unsent && <span>未送信</span>}
      {telemetry?.limited && <span>出力制限中</span>}
      <div className="header-actions">
        {s?.session_id && <button className="text-button" disabled={s.state === 'stopping'} onClick={() => controls.dispatch({ kind: 'stop' })}>停止</button>}
        <button className="text-button" onClick={openSetup}>準備を開く</button>
      </div>
    </header>
    {(s?.restore || s?.faults.length || Object.keys(console.faults).length > 0) && <aside className="show-faults"><Faults console={console}/><RestorePanel console={console}/></aside>}
    <div className={'deck ' + side + (s?.blackout ? ' blacked' : '')}>
      <div className="show-main">
        <Room lamps={lamps ?? []} frames={frames} interrupted={unavailable}>
          <div className="room-copy" aria-live="polite">
            <h1 className={s?.blackout && ready ? 'blackout-heading' : ''}>{heading}</h1>
            {unavailable && <p>照明の状態を確認できません。</p>}
            {!motion && ready && !s?.blackout && <p>動きを減らす表示</p>}
            {ready && s?.blackout && <p>戻すと {active?.name ?? '現在のシーン'}、{Math.round(controls.master * 100)}%</p>}
            {delivery && s?.blackout && <p>消灯を送信しました。照明の状態は未確認です。</p>}
            {ready && !s?.armed && !s.blackout && s.state === 'degraded' && <button disabled={s.input_state === 'lost' || s.input_state === 'opening'}
              onClick={() => controls.dispatch({ kind: 'rearm' })}>出力を再開</button>}
            {candidate && <p className="queued-label">{candidate}</p>}
          </div>
        </Room>
        <section className="beat" aria-label="拍">
          <div className={grid?.bpm == null ? 'bpm unresolved' : 'bpm'}>
            <span>{grid?.bpm?.toFixed(1) ?? '未確定'}</span>
            <small>BPM<span role="status" className={'tempo-source' + (manual ? ' manual' : '')}>
              {manual ? '手動' : grid?.source === 'external' ? '外部' : '自動'}
            </span></small>
          </div>
          {grid?.beat_in_bar && motion
            ? <div className="beat-cells" aria-label={'第' + grid.beat_in_bar + '拍'}>
              {[1, 2, 3, 4].map(beat => <span key={beat} className={beat === grid.beat_in_bar ? 'on' : ''}>
                {beat === 1 ? '1' : ''}
                {pending && nextPalette && beat >= grid.beat_in_bar! && <i aria-hidden="true"
                  style={{ backgroundColor: 'rgb(' + nextPalette.colors[beat - 1].join(',') + ')' }}/>}
              </span>)}
            </div>
            : <div className="beat-label">{grid?.sync === 'locked' ? (grid.beat_in_bar ? '拍に追従中' : '小節位置が未確定') : grid?.sync === 'holding' ? '拍を保持中' : '拍を探索中'}</div>}
          <div className="beat-actions">
            <button disabled={disabled} onClick={() => controls.dispatch({ kind: 'tap' })}>タップ <kbd>T</kbd></button>
            <button disabled={disabled || searching} onClick={() => controls.dispatch({ kind: 'mark_downbeat' })}>1拍目に合わせる <kbd>Y</kbd></button>
            <button onClick={() => controls.dispatch({ kind: 'switch_mode' })}>切替は{controls.mode === 'bar' ? '次の小節' : 'すぐ'} <kbd>U</kbd></button>
            <button disabled={disabled || !manual} onClick={() => controls.dispatch({ kind: 'auto_tempo' })}>自動に戻す <kbd>I</kbd></button>
          </div>
        </section>
        <section className="scenes" aria-label="シーン · 見本の1小節">
          {sceneIds.map((id, slot) => {
            const scene = console.scenes.find(item => item.id === id)
            if (!scene) return null
            const isActive = active?.id === id
            const queued = s?.pending_cue?.scene_id === id
            const preview = console.previews.find(item => item.scene_id === id)
            const phase = grid?.phase
            const cursor = grid?.beat_in_bar != null && phase != null ? (grid.beat_in_bar - 1 + phase) * 25 : null
            return <button key={id} disabled={disabled} aria-pressed={isActive}
              className={'scene' + (queued ? ' queued' : '')}
              title={effects[scene.effect] + ' · 見本の1小節'}
              onClick={event => controls.dispatch({ kind: 'scene', slot, immediate: event.shiftKey })}>
              <span className="pad-label"><strong>{scene.name}</strong>{queued && <small>予約</small>}<kbd>{keyLabel(sceneKeys[slot])}</kbd></span>
              <span className="score-wrap"><Score preview={preview}/>
                {isActive && motion && preview && cursor !== null && !s?.blackout &&
                  <span className="playhead" aria-hidden="true" style={{ left: cursor + '%' }}/>}
              </span>
            </button>
          })}
          {!sceneIds.length && <p className="empty">シーンを取得できません。接続状態を確認してください。</p>}
        </section>
        <section className="colors" aria-label="色">
          {colors.map((choice, slot) => {
            const id = choice.kind === 'fixed' ? choice.palette_id : choice.kind === 'scene' ? active?.palette_id : s?.palette_id
            const palette = console.palettes.find(p => p.id === id)
            const label = choice.kind === 'scene' ? 'シーンの色' : choice.kind === 'genre' ? 'ジャンルに追従' : palette?.name
            if (!label) return null
            return <button key={slot} disabled={disabled} aria-pressed={Boolean(s && sameColor(choice, s.color))}
              onClick={() => controls.dispatch({ kind: 'color', slot })}>
              <span className="pad-label">{label}<kbd>{keyLabel(colorKeys[slot])}</kbd></span>
              <span className="swatches" aria-hidden="true">{palette?.colors.map((rgb, index) =>
                <span key={index} style={{ backgroundColor: 'rgb(' + rgb.join(',') + ')' }}/>)}</span>
            </button>
          })}
        </section>
        <section className="effects" aria-label="その場の操作">
          <button disabled={disabled || !s?.armed || s.blackout} aria-pressed={s?.hold?.kind === 'white'}
            onPointerDown={event => {
              if (event.button !== 0) return
              event.currentTarget.setPointerCapture(event.pointerId)
              controls.dispatch({ kind: 'white', pressed: true })
            }}
            onLostPointerCapture={() => controls.dispatch({ kind: 'white', pressed: false })}
            onPointerUp={() => controls.dispatch({ kind: 'white', pressed: false })}
            onPointerCancel={() => controls.dispatch({ kind: 'white', pressed: false })}
            onPointerLeave={() => controls.dispatch({ kind: 'white', pressed: false })}
            onPointerMove={event => {
              if (!event.currentTarget.hasPointerCapture(event.pointerId)) return
              const bounds = event.currentTarget.getBoundingClientRect()
              if (event.clientX < bounds.left || event.clientX > bounds.right || event.clientY < bounds.top || event.clientY > bounds.bottom) {
                controls.dispatch({ kind: 'white', pressed: false })
              }
            }}
            onKeyDown={event => {
              if (!event.repeat && (event.key === ' ' || event.key === 'Enter')) {
                event.preventDefault()
                controls.dispatch({ kind: 'white', pressed: true })
              }
            }}
            onKeyUp={event => {
              if (event.key === ' ' || event.key === 'Enter') controls.dispatch({ kind: 'white', pressed: false })
            }}
            onBlur={() => controls.dispatch({ kind: 'white', pressed: false })}>
            <kbd>Z</kbd><strong>白</strong><small>押している間</small>
          </button>
          <button disabled={disabled || !s?.armed || s.blackout} aria-pressed={s?.freeze}
            onClick={() => controls.dispatch({ kind: 'freeze' })}>
            <kbd>C</kbd><strong>フリーズ</strong><small>もう一度押すまで止める</small>
          </button>
        </section>
      </div>
      <aside className="output-controls">
        <Master controls={controls} disabled={disabled}/>
        <button className="blackout" disabled={!s} aria-pressed={s?.blackout}
          onClick={() => controls.dispatch({ kind: 'blackout' })}>
          <kbd>B</kbd><strong>{s?.blackout ? '消灯中' : '消灯'}</strong>
          <small>{unavailable ? s?.blackout ? 'まだ届いていません' : 'いまは届きません'
            : s?.blackout ? '押すと解除' : '押すと全灯0%'}</small>
        </button>
      </aside>
    </div>
  </main>
}
