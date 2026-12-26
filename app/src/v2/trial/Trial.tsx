import { invoke } from '@tauri-apps/api/core'
import { useEffect, useRef, useState } from 'react'
import type { Area, Snapshot, Target } from '../../ipc/types'
import type { Console } from '../../useConsole'
import { Room } from './Room'
import './trial.css'

type View = {
  step: number
  elapsed: number
  comparing: boolean
  warning: boolean
  delay: number
  next_flash: number | null
}
type Action = 'poll' | 'earlier' | 'later' | 'compare' | 'replay' | { answer: number }
const difference = ['はっきり違う', 'なんとなく違う', '分からない']
const dark = ['色まで分かる', '点いているのは分かる', '消えて見える']
const bright = ['暗い', 'ちょうどよい', 'まぶしい']

function Square({ next, delay }: { next: number | null; delay: number }) {
  const square = useRef<HTMLDivElement>(null)
  const origin = useRef(next)
  useEffect(() => {
    if (!next) {
      origin.current = null
      square.current?.classList.remove('lit')
      return
    }
    origin.current ??= next
    let frame = 0
    const tick = () => {
      const elapsed = Date.now() - next - delay
      square.current?.classList.toggle(
        'lit',
        Date.now() >= origin.current! + delay && ((elapsed % 1000) + 1000) % 1000 < 180,
      )
      frame = requestAnimationFrame(tick)
    }
    tick()
    return () => cancelAnimationFrame(frame)
  }, [next, delay])
  return <div id="sq" ref={square} />
}

export function Trial({
  console: c,
  target,
  area,
  exit,
}: {
  console: Console
  target: Target
  area: Area
  exit: () => void
}) {
  const [view, setView] = useState<View>()
  const [version, setVersion] = useState('')
  const [result, setResult] = useState('')
  const [error, setError] = useState('')
  const [copied, setCopied] = useState(false)
  const [starting, setStarting] = useState(false)
  const [saving, setSaving] = useState(false)
  const pending = useRef(false)
  const serial = useRef(0)
  const state = c.snapshot
  const id = state?.mode?.kind === 'trial' ? state.session_id : null
  const step = view?.step ?? -1
  const done = !!result
  const blackout = state?.blackout
  const blocked = !!(
    blackout ||
    !state?.armed ||
    state.state !== 'running' ||
    view?.comparing ||
    view?.warning
  )
  const sync = step === 9,
    look = step >= 0 && step < 9
  const options = look ? difference : step < 12 ? dark : bright

  useEffect(() => {
    void invoke<string>('trial_version').then(setVersion)
  }, [])
  async function begin() {
    setStarting(true)
    setError('')
    try {
      await invoke<Snapshot>('trial_start', { target })
    } catch {
      setError('始められませんでした。準備画面で接続と復元を確認してください。')
    } finally {
      setStarting(false)
    }
  }
  async function send(action: Action) {
    if (!id || pending.current || (blocked && action !== 'poll')) return
    const seq = ++serial.current
    pending.current = action !== 'poll'
    try {
      const v = await invoke<View>('trial_action', { id, step: Math.max(0, step), action })
      if (seq === serial.current) {
        setView(v)
        setError('')
      }
    } catch {
      if (action !== 'poll') setError('操作できませんでした。灯の状態を確認してください。')
    } finally {
      if (seq === serial.current) pending.current = false
    }
  }
  useEffect(() => {
    if (!id || state?.state === 'starting') return
    const timer = setInterval(() => void send('poll'), 100)
    return () => clearInterval(timer)
  }, [id, step, state?.state])
  async function save() {
    setSaving(true)
    try {
      setResult(await invoke<string>('trial_save'))
      setError('')
    } catch {
      setError('答えを保存できませんでした。')
    } finally {
      setSaving(false)
    }
  }
  useEffect(() => {
    if (step === 15 && state?.state === 'idle' && !state.restore && !done) void save()
  }, [step, state?.state, state?.restore, done])
  const lastBlack = useRef(-Infinity)
  const toggle = () => {
    if (blackout && performance.now() - lastBlack.current < 400) return
    lastBlack.current = performance.now()
    void c.run('v1_blackout', { enabled: !blackout, session_id: id })
  }
  const answer = (answer: number) => void send({ answer })
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.ctrlKey || e.altKey || e.metaKey || e.isComposing) return
      if (e.repeat || blocked || step < 0 || step >= 15) return
      if (/^[123]$/.test(e.key) && ((step !== 0 && !sync) || e.key === '1')) {
        e.preventDefault()
        answer(Number(e.key) - 1)
      }
    }
    window.addEventListener('keydown', key, true)
    return () => window.removeEventListener('keydown', key, true)
  })
  const stop = async () => {
    if (id || starting) await c.run('v1_stop', {})
    if (!c.latest.current?.session_id) exit()
  }
  const sec = (label: string, action: Action) => (
    <button className="sec" disabled={blocked} onClick={() => void send(action)}>
      {label}
    </button>
  )
  const wait = step === 15 || state?.state === 'stopping'
  const elapsed = Math.floor((view?.elapsed ?? 0) / 1000)
  const status = state?.restore
    ? '前の明かりに戻せていません。'
    : state?.state === 'faulted'
      ? '灯に接続できませんでした。準備画面で確認してください。'
      : state?.state === 'degraded'
        ? '通信が切れました。灯が消えない時は電源を切ってください。'
        : !id && step >= 0 && !wait && !done
          ? '試しを終了しました。'
          : error
  let label = '光り方を試す  約10分',
    title = '実物の灯で、光り方を見比べます'
  let lead = '音は使いません。こちらで用意した一定の速さで光ります。終えると、いまの明かりに戻ります。'
  let body = (
    <dl className="facts" style={{ fontSize: 21 }}>
      <dt>始める前に</dt>
      <dd>灯の電源スイッチに手が届くこと</dd>
      <dt></dt>
      <dd>光の点滅が苦手な人が部屋にいないこと</dd>
      <dt>光らせる灯</dt>
      <dd>
        {target.kind === 'sim' ? (
          '模擬出力'
        ) : (
          <>
            エリア「{area.name}」の{area.lamps.length}灯
          </>
        )}
      </dd>
      <dt>明るさの上限</dt>
      <dd>30%から始めます</dd>
      <dt>点滅</dt>
      <dd>
        毎秒3回まで
        {c.settings?.settings.output.low_stimulation && (
          <>
            <br />
            この試しでは、おだやか出力を使いません
          </>
        )}
      </dd>
    </dl>
  )
  let foot = (
    <>
      <span className="say2">途中でも、右の「消灯」か B キーですぐ消えます</span>
      <button
        className="go"
        disabled={
          !!(starting || id || blackout || state?.restore || state?.output_state === 'restore_pending')
        }
        onClick={() => void begin()}
      >
        {starting || id ? '準備中' : '始める'}
      </button>
    </>
  )
  if (done) {
    label = '終わり'
    title = '灯は元に戻りました'
    lead = '答えはこのPCに保存しました。下の文をそのまま伝えてもらえれば、続きの設計に使えます。'
    body = (
      <pre className="res">
        {result.split('\n').slice(0, 4).join('\n')}
        <span className="details">{'\n' + result.split('\n').slice(4).join('\n')}</span>
      </pre>
    )
    foot = (
      <>
        <span className="say2">灯の名前やブリッジの情報は入っていません</span>
        <button
          className="sec"
          onClick={() => {
            setResult('')
            setView(undefined)
            setCopied(false)
          }}
        >
          もう一度試す
        </button>
        <button
          className="go"
          onClick={() =>
            void navigator.clipboard.writeText(result).then(
              () => setCopied(true),
              () => setError('文を選んでコピーしてください。'),
            )
          }
        >
          {copied ? 'コピーしました' : '文をコピーする'}
        </button>
      </>
    )
  } else if (wait) {
    label = '終わり'
    title = state?.restore ? '復元が必要です' : id ? '元の明かりに戻しています' : '答えを保存しています'
    lead = ''
    body = <></>
    foot = (
      <>
        {!id && error && !saving && (
          <button className="go" onClick={() => void save()}>
            保存を再試行
          </button>
        )}
      </>
    )
  } else if (sync) {
    label = '2 遅れ'
    title = '四角と灯が、同時に光るように合わせてください'
    lead = '毎秒1回、同時に光らせています。灯が遅れて見えたら「灯を早く」を押します。'
    body = (
      <div className="sync">
        <Square next={blocked ? null : view!.next_flash} delay={view!.delay} />
        <div>
          <output className="num">
            {view!.delay}
            <small> ミリ秒</small>
          </output>
          <p>灯を早める量</p>
          <div style={{ display: 'flex', gap: 8, marginTop: 20 }}>
            {sec('灯を遅く', 'later')}
            {sec('灯を早く', 'earlier')}
          </div>
        </div>
      </div>
    )
    foot = (
      <>
        <span className="say2">だいたい合えば十分です。1回で40ミリ秒動きます</span>
        <button className="go" disabled={blocked} onClick={() => answer(0)}>
          合った
        </button>
      </>
    )
  } else if (view && step >= 0) {
    label = look ? '1 見分け  ' + (step + 1) + 'つ目 / 9' : '3 暗さとまぶしさ  ' + (step - 9) + 'つ目 / 5'
    title = view.warning
      ? '次は明るくなります'
      : view.comparing
        ? 'ひとつ前の光り方です'
        : step === 0
          ? '最初の光り方を見てください'
          : look
            ? 'ひとつ前の光り方と、違って見えますか'
            : step < 12
              ? 'いま、灯の色は分かりますか'
              : 'いまの明るさはどうですか'
    lead = look
      ? '画面ではなく、部屋の灯を見てください。20秒ずつ続きます。'
      : step === 10
        ? 'いちばん暗い時の明るさです。'
        : step === 11
          ? '「しずか」の明るさです。曲の静かな所では、ここまで暗くなります。'
          : view.warning
            ? '3秒後に上限を70%にします。'
            : 'いちばん明るい時を上限' + [30, 50, 70][step - 12] + '%で見ています。'
    body = (
      <>
        <Room lamps={state?.area?.lamps ?? area.lamps} frames={blackout ? undefined : c.telemetry?.lamps} />
        {step > 0 && (
          <div className="ans">
            {options.map((x, i) => (
              <button key={x} className="sec" disabled={blocked} onClick={() => answer(i)}>
                <kbd>{i + 1}</kbd>
                {x}
              </button>
            ))}
          </div>
        )}
      </>
    )
    foot = (
      <>
        <span className="say2 num">
          {view.comparing
            ? 'あと' + Math.max(0, 8 - elapsed) + '秒で戻ります'
            : look
              ? elapsed < 20
                ? 'あと' + (20 - elapsed) + '秒'
                : step
                  ? '答えると次へ進みます'
                  : '次へ進めます'
              : step < 12
                ? 'このあと、いちばん明るい時を30%、50%、70%の順に見ます'
                : ''}
        </span>
        {look && step > 0 && sec('ひとつ前と見比べる', 'compare')}
        {sec('もう一度見る', 'replay')}
        {step === 0 && (
          <button className="go" disabled={blocked} onClick={() => answer(0)}>
            次へ
          </button>
        )}
      </>
    )
  }
  return (
    <main className="trial">
      <section className="task">
        <p className="step num">
          {label}
          <small>{version}</small>
        </p>
        <h1>{title}</h1>
        <p className="lead">{lead}</p>
        {status && (
          <div role="alert">
            {status}
            {state?.restore && (
              <button
                className="sec"
                onClick={() => void c.run('v1_restore', { restore_id: state.restore!.id, action: 'retry' })}
              >
                復元を再試行
              </button>
            )}
            {id && !blackout && state?.state === 'degraded' && state.output_state === 'ready' && (
              <button
                className="sec"
                onClick={() => void c.run('v1_live', { session_id: id, action: { kind: 'rearm' } })}
              >
                再開
              </button>
            )}
          </div>
        )}
        <div className="body">{body}</div>
        <div className="foot">{foot}</div>
      </section>
      <aside>
        <button className={'off' + (blackout ? ' on' : '')} onClick={toggle}>
          <b>{blackout ? '消灯中' : '消灯'}</b>
          <small>{blackout ? '押すと解除' : '押すと全部消える'}</small>
          <kbd>B</kbd>
        </button>
        <button className="sec" onClick={() => void stop()}>
          {done ? (
            '準備に戻る'
          ) : (
            <>
              やめて
              <br />
              元の明かりに戻す
            </>
          )}
        </button>
      </aside>
    </main>
  )
}
