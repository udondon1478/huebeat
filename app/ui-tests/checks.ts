import type { mockTransport } from './mock'

const wait = (ms: number) => new Promise(resolve => setTimeout(resolve, ms))
const assert = (condition: unknown, message: string) => {
  if (!condition) throw new Error(message)
}
const key = (code: string, options: KeyboardEventInit = {}, target: EventTarget = window) => {
  target.dispatchEvent(new KeyboardEvent('keydown', { code, bubbles: true, cancelable: true, ...options }))
  target.dispatchEvent(new KeyboardEvent('keyup', { code, bubbles: true }))
}
const button = (text: string) => {
  const match = [...document.querySelectorAll('button')].find(item => item.textContent?.trim() === text)
  if (!match) throw new Error('Button not found: ' + text)
  return match
}
const wheel = () => document.querySelector<HTMLElement>('.fader')!
const overflow = () => document.documentElement.scrollWidth > document.documentElement.clientWidth
const open = async (label: string) => { button(label).click(); await wait(50) }

export async function checkInteractions(mock: ReturnType<typeof mockTransport>) {
  await wait(800)
  const results: string[] = []
  const pass = (name: string, condition: unknown) => { assert(condition, name); results.push(name) }
  pass('8 scene pads and 8 color pads', document.querySelectorAll('.scene').length === 8 && document.querySelectorAll('.colors button').length === 8)
  pass('live room and score built from valid IPC', document.querySelectorAll('.luminous').length === 5 && document.querySelectorAll('.score-row').length === 40)
  pass('normal send acceptance does not raise a warning', !document.querySelector('.show-header')?.textContent?.includes('送信未確認'))
  const source = () => document.querySelector('.tempo-source')?.textContent
  pass('audio tempo visible', source() === '自動')
  key('KeyT'); await wait(120)
  pass('tap shows manual tempo', source() === '手動')
  key('KeyI'); await wait(120)
  pass('keyboard returns to audio tempo', source() === '自動' && mock.snapshot.grid.source === 'audio')
  key('KeyT'); await wait(120)
  button('自動に戻す I').click(); await wait(120)
  pass('button releases manual tempo', source() === '自動' && mock.snapshot.grid.source === 'audio')
  key('Digit2'); await wait(40)
  pass('scene queued', mock.snapshot.pending_cue?.scene_id === 'floor_kick' && document.querySelectorAll('.queued').length === 1)
  mock.update({ pending_cue: { ...mock.snapshot.pending_cue!, due_ms: null } }); await wait(60)
  pass('unresolved bar cue explains Y', document.querySelector('.queued-label')?.textContent?.includes('1拍目で Y'))
  const lockedGrid = mock.snapshot.grid
  mock.update({ grid: { ...lockedGrid, sync: 'free', bpm: null, beat_in_bar: null, next_bar_ms: null, next_beat_ms: null, phase: null } })
  await wait(500)
  const hint = document.querySelector('.queued-label')?.textContent
  pass('searching does not ask for Y', hint?.includes('拍を探索中') && !hint.includes('Y') && button('1拍目に合わせる Y').disabled)
  const marks = () => mock.calls.filter(entry => entry.name === 'v1_live' && JSON.stringify(entry.args).includes('mark_downbeat')).length
  const marksBeforeSearchKey = marks()
  key('KeyY'); await wait(40)
  pass('Y is ignored while searching', marks() === marksBeforeSearchKey)
  mock.update({ grid: lockedGrid }); await wait(500)
  pass('bar prompt returns when locked', document.querySelector('.queued-label')?.textContent?.includes('1拍目で Y'))
  key('Digit4'); await wait(40)
  pass('active scene cancels', mock.snapshot.pending_cue === null)
  key('Digit2'); await wait(40)
  key('Digit2'); await wait(40)
  pass('queued pad pressed twice fires immediately', mock.snapshot.active_scene_id === 'floor_kick')
  key('Digit3', { shiftKey: true }); await wait(40)
  pass('shift fires immediately', mock.snapshot.active_scene_id === 'left_to_right')
  key('KeyU'); await wait(40)
  key('KeyR'); await wait(40)
  pass('immediate mode', mock.snapshot.active_scene_id === 'all_in')
  const fader = wheel()
  const box = fader.getBoundingClientRect()
  let captured = false
  fader.setPointerCapture = () => { captured = true }
  fader.hasPointerCapture = () => captured
  fader.dispatchEvent(new PointerEvent('pointerdown', { pointerId: 7, clientY: box.top + 3, bubbles: true }))
  await wait(40)
  pass('fader does not jump on contact', mock.snapshot.master === .68)
  fader.dispatchEvent(new PointerEvent('pointermove', { pointerId: 7, clientY: box.top + 3 + box.height * .1, bubbles: true }))
  await wait(40)
  pass('fader moves relative to the captured starting value', Math.abs(mock.snapshot.master - .58) < .005)
  fader.dispatchEvent(new PointerEvent('lostpointercapture', { pointerId: 7, bubbles: true }))
  key('KeyB'); await wait(30); key('KeyB'); await wait(30)
  pass('400 ms blackout guard', mock.snapshot.blackout)
  await wait(440)
  key('KeyB', { repeat: true }); await wait(30)
  pass('held key cannot release blackout', mock.snapshot.blackout)
  key('KeyZ'); key('KeyC'); key('KeyF'); key('ArrowDown'); key('KeyE'); await wait(80)
  pass('blackout dominates all live commands', mock.snapshot.blackout && !mock.snapshot.freeze &&
    !mock.snapshot.hold && document.querySelectorAll('.luminous').length === 0 &&
    mock.snapshot.color.kind === 'fixed' && mock.snapshot.active_scene_id === 'afterglow')
  key('KeyB'); await wait(40)
  pass('explicit blackout release', !mock.snapshot.blackout)
  window.dispatchEvent(new KeyboardEvent('keydown', { code: 'KeyZ', bubbles: true }))
  await wait(300)
  pass('white hold refreshed', mock.snapshot.hold?.kind === 'white' && mock.calls.some(entry =>
    entry.name === 'v1_live' && JSON.stringify(entry.args).includes('"phase":"refresh"')))
  window.dispatchEvent(new Event('blur'))
  await wait(40)
  pass('white ends on blur', !mock.snapshot.hold)
  mock.update({ state: 'degraded', output_state: 'lost', armed: false }); await wait(30)
  pass('no glow and truthful communication loss', document.querySelectorAll('.luminous').length === 0 && document.body.textContent?.includes('通信断'))
  key('KeyB'); await wait(450)
  mock.update({ state: 'degraded', output_state: 'connecting', recovery: { deadline_ms: 30000 } }); await wait(30)
  pass('automatic recovery status', document.body.textContent?.includes('自動復帰中'))
  mock.update({ state: 'degraded', output_state: 'ready', armed: false, recovery: null }); await wait(30)
  pass('recovery preserves blackout', mock.snapshot.blackout && document.querySelectorAll('.luminous').length === 0)
  key('KeyB'); await wait(30)
  pass('manual rearm remains available when required', Boolean(button('出力を再開')))
  await open('出力を再開')
  pass('manual rearm', mock.snapshot.armed)
  document.body.style.filter = 'grayscale(1)'
  key('Digit1'); await wait(40)
  key('KeyU'); await wait(40)
  key('Digit2'); await wait(40)
  pass('selected and queued remain distinguishable in grayscale', Boolean(document.querySelector('.scene[aria-pressed=true]')) &&
    getComputedStyle(document.querySelector('.queued')!).outlineStyle !== 'none')
  document.body.style.filter = ''
  await open('停止')
  await open('準備を開く')
  await open('指紋の確認・ペアリング')
  const field = document.querySelector<HTMLInputElement>('input[placeholder]')!
  field.focus()
  const before = mock.snapshot.blackout
  key('KeyB', {}, field)
  key('KeyB', { isComposing: true }, field)
  document.dispatchEvent(new CompositionEvent('compositionstart'))
  key('KeyB')
  document.dispatchEvent(new CompositionEvent('compositionend'))
  await wait(40)
  pass('text-field and Japanese composition shortcuts suppressed', before === mock.snapshot.blackout)
  pass('setup has no horizontal overflow', !overflow())
  await open('演奏画面')
  pass('performance has no horizontal overflow', !overflow())
  return results
}

export async function checkSetup(mock: ReturnType<typeof mockTransport>) {
  await wait(500)
  const results: string[] = []
  const pass = (name: string, condition: unknown) => { assert(condition, name); results.push(name) }
  function select(label: string, value: string) {
    const element = [...document.querySelectorAll('label')].find(item => item.firstChild?.textContent === label)?.querySelector('select')
    if (!element) throw new Error('Select not found: ' + label)
    element.value = value
    element.dispatchEvent(new Event('change', { bubbles: true }))
  }
  pass('no audio device opened on first entry', mock.calls.every(entry => entry.name !== 'v1_monitor_input') && button('入力を確認').disabled)
  pass('first step highlights audio setup', document.querySelector('[aria-current=step]')?.getAttribute('href') === '#setup-input')
  select('入力機器', 'mixer'); await wait(50)
  pass('line input requires an explicit channel pair', button('入力を確認').disabled)
  select('チャンネル対', '2,3'); await wait(50)
  await open('入力を確認'); await wait(620)
  pass('selected pair supplies the monitor', mock.calls.some(entry => entry.name === 'v1_monitor_input' &&
    JSON.stringify(entry.args).includes('"channels":[2,3]')) && document.body.textContent?.includes('信号あり'))
  pass('active meter exposes dBFS, four bands and the next step',
    document.querySelector('.input-level strong')?.textContent?.includes('-14.0') &&
    document.querySelectorAll('.meter-bands meter').length === 4 &&
    document.querySelector('[aria-current=step]')?.getAttribute('href') === '#setup-bridge')
  await open('入力確認を終了')
  await open('ブリッジを探す')
  await open('Hue Bridge · 192.0.2.10')
  await open('指紋を取得')
  pass('pairing requires explicit fingerprint consent', button('ペアリング').disabled)
  const trust = document.querySelector<HTMLInputElement>('.trust input')!
  trust.click(); await wait(30)
  await open('ペアリング')
  select('エンターテインメントエリア', 'dj-room'); await wait(70)
  pass('bridge and area selected', !button('演奏をはじめる').disabled && document.querySelectorAll('.layout .lamp').length === 5)
  select('反応する音', 'high'); await wait(30)
  await open('配置を保存')
  pass('layout persisted by bridge, area and lamp', mock.calls.some(entry => entry.name === 'v1_update_settings' &&
    JSON.stringify(entry.args).includes('"lamp_id":"left"') && JSON.stringify(entry.args).includes('"role":"high"')))
  await open('この灯だけ光らせる')
  pass('one-lamp identify command', mock.calls.some(entry => entry.name === 'v1_test_pattern' &&
    JSON.stringify(entry.args).includes('"kind":"identify","lamp_id":"left"')))
  await wait(1600)
  await open('左')
  pass('control side uses persisted public settings', mock.calls.some(entry => entry.name === 'v1_update_settings' &&
    JSON.stringify(entry.args).includes('"master_side":"left"')))
  await open('演奏をはじめる')
  pass('selected input starts the show', Boolean(mock.snapshot.session_id) && document.querySelectorAll('.scene').length === 8)
  return results
}

interface HeapPerformance extends Performance { memory?: { usedJSHeapSize: number } }

export async function checkSustained(mock: ReturnType<typeof mockTransport>, duration: number, collectHeap = false) {
  const samples: number[] = []
  const memory: Array<number | null> = []
  const start = performance.now()
  const initialCount = mock.telemetryCount
  const interval = 3000
  let frames = 0
  let box = document.querySelector('.room')!.getBoundingClientRect()
  const mutation = new MutationObserver(() => { frames++ })
  mutation.observe(document.querySelector('.beat')!, { subtree: true, childList: true, attributes: true })
  try {
    while (performance.now() - start < duration) {
      await wait(interval)
      const before = performance.now()
      key('KeyC')
      await new Promise<void>(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve())))
      const elapsed = performance.now() - before
      samples.push(elapsed)
      if (samples.length % 5 === 0) {
        const collect = (globalThis as typeof globalThis & { gc?: () => void }).gc
        if (collectHeap) {
          assert(collect, 'Chrome must expose GC for retained heap measurements')
          collect?.()
          collect?.()
        }
        memory.push((performance as HeapPerformance).memory?.usedJSHeapSize ?? null)
      }
      const nextBox = document.querySelector('.room')!.getBoundingClientRect()
      assert(nextBox.width === box.width && nextBox.height === box.height, 'Unexpected layout shift')
      box = nextBox
    }
  } finally { mutation.disconnect() }
  return { elapsedMs: performance.now() - start, samples: samples.length,
    p95Ms: [...samples].sort((a, b) => a - b)[Math.floor(samples.length * .95)],
    maxMs: Math.max(...samples), heapBytes: memory, beatMutations: frames,
    telemetryEvents: mock.telemetryCount - initialCount, boundedCallLog: mock.calls.length, gcBeforeHeapSample: collectHeap }
}
