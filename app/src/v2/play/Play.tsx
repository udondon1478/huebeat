import { beatText } from './beat'
import { shortcut as playKey, relative, releasePointerFocus } from './keys'
import { useEffect, useLayoutEffect, useRef, type ReactNode } from 'react'
import { invoke } from '@tauri-apps/api/core'
import type { AppView, PlayView } from '../Stage'
import type { Lamp } from '../../ipc/types'
import { drawRoom, drawNight, drawScore, layout, type Forecast, type Sample } from './draw'
import { drawPads, ids, LOOKS, PALETTES, swatch } from './pads'
import './play.css'

type Action =
  | 'sustain'
  | 'next'
  | 'keep'
  | 'auto'
  | 'panel'
  | { style: Partial<PlayView['style']> }
  | { cue: PlayView['cue'] | null }
  | { look: number }
  | { palette: number }
  | { strength: number }
  | { master: number }
  | { adjust: number }
  | { strobe: boolean }
const control = (action: Action) => invoke<void>('play_control', { action })
const on = (active: boolean) => (active ? ' on' : '')

type Timeline = { now: number; start: number; rows: Sample[]; ahead: Forecast | null }
function History({
  night,
  p,
  lamps,
  black,
}: {
  night: boolean
  p: PlayView
  lamps: Lamp[]
  black: boolean
}) {
  const ref = useRef<HTMLCanvasElement>(null)
  const label = !p.streaming ? '届いていません' : black ? '消灯中' : 'この先は音しだい'
  const predict = p.open && p.cue === 'beat' && p.src === 'grid'
  useLayoutEffect(() => {
    const cv = ref.current!
    const L = layout(lamps)
    cv.width = 0
    let closed = false,
      timer = 0,
      paintTimer = 0
    let last: Timeline | undefined,
      received = 0
    function paint() {
      if (closed || !cv.clientWidth || !cv.clientHeight) return
      if (!last) {
        cv.width = 0
        return
      }
      const at = last.now + performance.now() - received
      if (night) drawNight(cv, L, last.rows, last.start, at)
      else {
        const a = last.ahead
        const fresh =
          predict && p.streaming && !black && a?.frames.length && at - a.at_ms <= 600 ? a : null
        const heading = fresh ? 'このまま続くと' : label
        cv.setAttribute('aria-label', '灯ごとの光　' + heading)
        drawScore(cv, L, last.rows, at, fresh, heading)
      }
    }
    async function fetchHistory() {
      const sent = performance.now()
      try {
        const data = await invoke<Timeline>('play_archive', { night })
        if (closed) return
        received = performance.now()
        if (received - sent > 250) data.ahead = null
        last = data
        paint()
      } catch {
        if (last) last.ahead = null
        paint()
      }
      if (!closed) timer = window.setTimeout(fetchHistory, night ? 1000 : 120)
    }
    // Redraw at the new CSS dimensions before the next poll. Otherwise the
    // previous wide bitmap (including its time labels) is stretched to fit.
    const resize = new ResizeObserver(paint)
    resize.observe(cv)
    if (!night)
      paintTimer = window.setInterval(() => {
        if (performance.now() - received > 200) paint()
      }, 100)
    void fetchHistory()
    return () => {
      closed = true
      resize.disconnect()
      clearTimeout(timer)
      clearInterval(paintTimer)
    }
  }, [night, p.started_ms, p.streaming, black, label, predict, JSON.stringify(lamps)])
  return <canvas ref={ref} role="img" aria-label={night ? '今夜の光' : '灯ごとの光　' + label} />
}
function Strobe({ p }: { p: PlayView }) {
  const timer = useRef(0)
  function release() {
    if (timer.current) {
      clearInterval(timer.current)
      timer.current = 0
      void control({ strobe: false })
    }
  }
  useEffect(() => {
    window.addEventListener('blur', release)
    document.addEventListener('visibilitychange', release)
    return () => {
      release()
      window.removeEventListener('blur', release)
      document.removeEventListener('visibilitychange', release)
    }
  }, [])
  return (
    <button
      className={'k' + on(p.strobe_held)}
      disabled={p.strobe_cooldown_ms > 0}
      onPointerDown={(e) => {
        if (e.button || timer.current) return
        e.currentTarget.setPointerCapture(e.pointerId)
        void control({ strobe: true })
        timer.current = window.setInterval(() => void control('sustain'), 80)
      }}
      onLostPointerCapture={release}
      onPointerUp={release}
      onPointerCancel={release}
    >
      {p.strobe_cooldown_ms ? 'あと' + Math.ceil(p.strobe_cooldown_ms / 1000) + '秒' : 'ストロボ'}
    </button>
  )
}

function Beat({ p, low, ahead }: { p: PlayView; low: boolean; ahead: number }) {
  const text = beatText(p, low)
  if (text)
    return (
      <>
        <b>{text[0]}</b>
        {text[1] && <span>{text[1]}</span>}
      </>
    )
  if (!p.period_ms || p.anchor_ms === null) return null
  const phase = (p.at_ms + ahead - p.anchor_ms) / p.period_ms,
    bar = p.downbeat
  return (
    <>
      <b className="num">{Math.round(60000 / p.period_ms)} BPM</b>
      <i>
        {Array.from({ length: bar === null ? 1 : 4 }, (_, i) => (
          <s
            key={i}
            className={on(
              bar === null
                ? phase - Math.floor(phase) < 0.35
                : (bar + Math.floor(phase) + 4) % 4 === i,
            )}
          />
        ))}
      </i>
      <span>
        {bar === null ? '拍に合わせています。小節の頭は探しています' : '拍と小節に合わせています'}
      </span>
    </>
  )
}

export function Play({
  view,
  end,
  warning,
  shortcut,
  toggle,
  setup,
}: {
  view: AppView
  end: ReactNode
  warning: string | null
  shortcut: string
  toggle: () => void
  setup: () => void
}) {
  const { play: p, setup: s, blackout: black } = view
  const room = useRef<HTMLCanvasElement>(null),
    pads = useRef<HTMLDivElement>(null)
  const drag = useRef<{ y: number; m: number } | null>(null)
  const live = p?.streaming && !black && p.sent.length === s.lamps.length
  const hand = live && p.hand
  const palette = p?.palette.toLowerCase() ?? ''
  useLayoutEffect(() => {
    if (live && room.current) drawRoom(room.current, layout(s.lamps), p.sent)
  }, [live, p?.at_ms])
  useLayoutEffect(() => {
    if (!hand || !pads.current) return
    const el = pads.current
    const observer = new ResizeObserver(() =>
      drawPads(el.querySelectorAll('canvas'), layout(s.lamps), palette),
    )
    observer.observe(el)
    return () => observer.disconnect()
  }, [hand, palette, JSON.stringify(s.lamps)])
  useEffect(() => {
    if (!live) return
    function key(e: KeyboardEvent) {
      const action = playKey(e, !!hand)
      if (!action || action === 'black') return
      e.preventDefault()
      if (action === 'cue') {
        if (!s.low) void control({ cue: null })
        return
      }
      if (typeof action === 'object' && 'look' in action && s.low && action.look >= 3) return
      void control(action)
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [hand, live, s.low])
  if (!p)
    return (
      <main className="stage stageCenter">
        <header>huebeat {end}</header>
        <section>
          <h1>{warning ?? '前回の用意で始めます'}</h1>
          <p>{shortcut}</p>
        </section>
        <button className="black" onClick={toggle}>
          {black ? '消灯を解除' : '消灯'}　B
        </button>
      </main>
    )
  const tr = !p.streaming,
    seconds = Math.floor((p.reconnect_ms ?? 0) / 1000),
    long = seconds >= 60
  const lost = warning === '音の入力が外れています'
  const device = s.input && s.input.kind !== 'synthetic' ? s.input.device_id : null
  const label = s.devices.find((d) => d.id === device)?.label
  const flow = p.flow === '待つ' ? '音を待っています' : p.flow
  const look = p.look.toLowerCase()
  const enableAll = !(p.style.color || p.style.looks || p.style.duck !== 'off')
  const targets = [
    ['off', '切', '低音が途切れても暗くしない'],
    ['bulb', '電球', '低音が途切れると電球が暗くなる'],
    ['ribbon', 'リボン', '低音が途切れるとリボンが暗くなり、強い音で明るくなる'],
    ['both', '両方', '低音が途切れると両方が暗くなり、強い音で明るくなる'],
  ] as const
  const m = p.brightness
  const detail = black
    ? view.blackout_at_start
      ? '前回、消灯のまま終わったので、消したまま始めました。押すと点きます'
      : 'もう一度押すと「' + flow + '」の光に戻ります'
    : lost
      ? (label ?? '音の入力機器') + 'を差し直してください'
      : (warning ??
        (p.flow === '待つ'
          ? '曲が流れたら、そのまま始まります'
          : LOOKS[look]?.name +
            '  /  ' +
            PALETTES.find((q) => q.id === palette)?.name +
            (p.keep
              ? '  を続けています'
              : p.remaining_s > 0
                ? '  手で出しています。あと' + Math.ceil(p.remaining_s) + '秒で自動に戻ります'
                : '')))
  return (
    <main lang="ja" className={'play' + (black ? ' dim' : '') + (hand ? ' handopen' : '')}>
      <div className="head">
        <b>{tr ? '照明 つなぎ直し中' : '照明 ' + p.sent.length + '灯に送っています'}</b>
        <b>
          {lost ? '音 入力機器が外れています' : p.signal ? '音 入っています' : '音 来ていません'}
        </b>
        <span className="opt">点滅は毎秒{s.low ? 1 : p.strobe_held ? 4 : 3}回まで</span>
        <span className="shortcut">{shortcut}</span>
        {live && s.strobe_allowed && !s.low && <Strobe p={p} />}
        <button onClick={setup}>準備</button>
        {end}
      </div>
      <div className="room" role="status">
        {live && <canvas ref={room} id="room" />}
        {tr ? (
          <div className="trouble">
            <div>
              <h1>照明に届いていません</h1>
              <p>
                {warning && !warning.startsWith('照明に届')
                  ? warning
                  : long
                    ? '1分つなぎ直しましたが、ブリッジから返事がありません。ブリッジの電源と、LANケーブルを見てください。'
                    : 'ブリッジにつなぎ直しています。音は聞き続けているので、つながればそのまま再開します。'}
              </p>
              <div className="next">
                {long ? '見つかりしだい、自動で再開します' : seconds + '秒経過'}
              </div>
            </div>
          </div>
        ) : (
          <div className="say">
            <h1>{black ? '消灯中' : lost ? warning : flow}</h1>
            <p>{detail}</p>
          </div>
        )}
      </div>
      <div className="beat">
        <Beat p={p} low={s.low} ahead={s.ahead_ms} />
      </div>
      <div className="score">
        <History black={black} p={p} lamps={s.lamps} night={false} />
      </div>
      <div className="night">
        <History black={black} p={p} lamps={s.lamps} night />
      </div>
      <div className="keys">
        <div className="duo" role="group" aria-label="動き方">
          {(['beat', 'sound'] as const).map((cue) => (
            <button
              key={cue}
              className={'k' + on(p.cue === cue)}
              aria-pressed={p.cue === cue}
              disabled={s.low}
              onClick={() => control({ cue })}
            >
              <b>{cue === 'beat' ? '拍に合わせる' : '音に反応'}</b>
              <small>
                {s.low
                  ? 'おだやか出力では使いません'
                  : cue === 'beat'
                    ? '先回りして光る'
                    : '鳴ったら光る'}
              </small>
              {cue === 'sound' && <kbd>T</kbd>}
            </button>
          ))}
        </div>
        <button className={'k' + on(p.keep)} onClick={() => control('keep')}>
          <b>続ける</b>
          <small>いまの光り方のまま</small>
          <kbd>H</kbd>
        </button>
        <button className="k" onClick={() => control('next')}>
          <b>替える</b>
          <small>光り方と色を次へ</small>
          <kbd>N</kbd>
        </button>
        <div className="tri" role="group" aria-label="強さ">
          {['ひかえめ', 'おまかせ', 'つよめ'].map((name, strength) => (
            <button
              key={name}
              className={'k' + on(p.strength === [0.7, 1, 1.3][strength])}
              onClick={() => control({ strength })}
            >
              <b>{name}</b>
            </button>
          ))}
        </div>
        <button className={'k' + on(!!hand)} onClick={() => control('panel')}>
          <b>手で出す</b>
          <small>2分で自動に戻る</small>
          <kbd>M</kbd>
        </button>
      </div>
      <div className="side">
        <div
          className="master"
          role="slider"
          tabIndex={0}
          aria-label="明るさ"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={m}
        >
          <label>
            明るさ<span>↑↓</span>
          </label>
          <output>
            {m}
            <small>%</small>
          </output>
          <div
            className="fader"
            onPointerDown={(e) => {
              if (live && e.isPrimary) {
                drag.current = { y: e.clientY, m }
                e.currentTarget.setPointerCapture(e.pointerId)
              }
            }}
            onPointerMove={(e) => {
              if (live && drag.current && e.currentTarget.hasPointerCapture(e.pointerId))
                void control({
                  master: relative(
                    drag.current.m,
                    drag.current.y,
                    e.clientY,
                    e.currentTarget.clientHeight,
                  ),
                })
            }}
            onLostPointerCapture={() => (drag.current = null)}
          >
            <i style={{ height: m + '%' }} />
            <u style={{ bottom: m + '%' }} />
          </div>
        </div>
        <button
          className={'off' + on(black)}
          onKeyDown={(e) => {
            if (e.repeat && e.key === 'Enter') e.preventDefault()
          }}
          onClick={toggle}
        >
          <b>{black ? '消灯中' : '消灯'}</b>
          <small>{black ? '押すと戻る' : tr ? '届きしだい消します' : '押すと全部消える'}</small>
          <kbd>B</kbd>
        </button>
      </div>
      {hand && (
        <div className="hand">
          <header>
            <b>手で出す</b>
            <span>押すとすぐ替わり、2分後に自動へ戻ります</span>
            <button onClick={() => control('auto')}>自動に戻す</button>
          </header>
          <div className="pads" ref={pads}>
            {ids.map((id, i) => (
              <button
                disabled={s.low && i >= 3}
                className={'pad' + on(id === look)}
                key={id}
                onClick={() => control({ look: i })}
              >
                <b>{LOOKS[id].name}</b>
                <kbd>{(i + 1) % 10}</kbd>
                <canvas />
              </button>
            ))}
          </div>
          <div className="cols">
            {PALETTES.map((q, i) => (
              <button
                key={q.id}
                className={on(q.id === palette)}
                onClick={() => control({ palette: i })}
              >
                {q.name}
                <i>
                  {q.c.map((c, j) => (
                    <s key={j} style={{ background: swatch(c) }} />
                  ))}
                </i>
              </button>
            ))}
          </div>
          <section className="styles" aria-label="自動演出">
            <header>
              <b>自動演出</b>
              <span>{s.low ? 'おだやか出力の間は設定だけ保存します' : '色は次の大きな一打から変わります'}。次回も残ります</span>
              <button onClick={(e) => {
                releasePointerFocus(e)
                void control({ style: { color: enableAll, duck: enableAll ? 'ribbon' : 'off', looks: enableAll } })
              }}>
                {enableAll ? '全部入れる' : '全部切る'}
              </button>
            </header>
            <div>
              {([
                ['color', '色', '大きな一打で部屋の色が動く'],
                ['looks', '型', '山場に塗り替えを足す'],
              ] as const).map(([key, title, hint]) => (
                <button key={key} className={on(p.style[key])} aria-pressed={p.style[key]}
                  onClick={(e) => {
                    releasePointerFocus(e)
                    void control({ style: { [key]: !p.style[key] } })
                  }}>
                  <b>{title}　{p.style[key] ? '入' : '切'}</b>
                  <small>{hint}</small>
                </button>
              ))}
            </div>
            <div className="duck">
              <b>さびの前に暗くする</b>
              <div role="group" aria-label="さびの前に暗くする灯">
                {targets.map(([duck, label]) => (
                  <button key={duck} className={on(p.style.duck === duck)} aria-pressed={p.style.duck === duck}
                    onClick={(e) => {
                      releasePointerFocus(e)
                      void control({ style: { duck } })
                    }}>{label}</button>
                ))}
              </div>
              <small>{targets.find(([duck]) => duck === p.style.duck)?.[2]}</small>
            </div>
          </section>
        </div>
      )}
    </main>
  )
}
