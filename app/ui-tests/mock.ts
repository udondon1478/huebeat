import fixtures from '../ipc-fixtures/v1/examples.json'
import { validArgs, validEvent, validResult } from '../src/ipc/client'
import type { Area, Commands, Events, Fault, Grid, Input, LampFrame, LiveAction, Monitor, Palette, RGB, Scene, SettingsState, Snapshot, Target } from '../src/ipc/types'
import type { Transport } from '../src/useConsole'

const bridge = { id: 'bridge-1', ip: '192.0.2.10', label: 'Hue Bridge' }
const target: Extract<Target, { kind: 'hue' }> = { kind: 'hue', bridge_id: bridge.id, area_id: 'dj-room' }
const input: Input = { kind: 'line', device_id: 'mixer', channels: [0, 1] }
const inputNone: Input = { kind: 'line', device_id: null, channels: null }
const initial = fixtures[0].result?.value as Snapshot
const grid: Grid = { ...initial.grid, source: 'audio', sync: 'locked', bpm: 126.4, confidence: .9,
  beat_in_bar: 3, phase: .4, next_bar_ms: 2200, next_beat_ms: 1800 }
const samples = [
  ['left', '左の床', [-.88, 0, -.75]], ['floor', 'フロアランプ', [-.31, 0, .25]],
  ['desk', '机の裏', [.06, 0, -.45]], ['top', '吊り下げ灯', [.43, 0, .82]], ['right', '右の床', [.88, 0, -.75]],
] as const
const referenceArea: Area = { id: 'dj-room', name: 'DJ部屋', availability: 'available',
  lamps: samples.map(([id, name, position], index) => ({ id, name, channels: [index],
    archetype: id === 'desk' ? 'hue_lightstrip' : id === 'top' ? null : 'classic_bulb',
    bridge_position: [...position], position: [...position], role: null })) }
const specs = [
  ['quiet', 'しずか', 'breathe', 'ambient'], ['floor_kick', '床でキック', 'pulse', 'house'],
  ['left_to_right', '左から右', 'chase', 'techno'], ['by_height', '高さで分担', 'split', 'reggaeton'],
  ['sparse', 'まばら', 'pulse', 'drum_and_bass'], ['together', 'いっせい', 'pulse', 'trance'],
  ['afterglow', '余韻', 'wash', 'rnb'], ['all_in', '全開', 'build', 'hardstyle'],
] as const
const scenes: Scene[] = specs.map(([id, name, effect, palette_id]) => ({
  id, name, effect, palette_id, strength: .8, period_beats: effect === 'breathe' ? 4 : id === 'afterglow' ? 2 : 1,
  group: id === 'floor_kick' ? { kind: 'lowest', count: 2 } : { kind: 'all' },
  crossfade_ms: 250, builtin: true, brightness_min: .05, brightness_max: .9,
  fade_ms: 260, chase_ms: id === 'left_to_right' || id === 'afterglow' ? null : 320,
  probability: 1, bands: ['low', 'low_mid', 'high_mid', 'high'],
}))
const hex = (value: string): RGB => [0, 2, 4].map(start => Number.parseInt(value.slice(start, start + 2), 16)) as RGB
const palettes: Palette[] = [
  ['house', 'House', 'ff9e18', 'ffd06a', 'ef4868', 'ffedd4'],
  ['techno', 'Techno', '8600ff', '00ddee', '400066', 'e4dcfe'],
  ['reggaeton', 'Reggaeton', 'ff9a21', 'e62240', '29c4b7', 'fff6b1'],
  ['drum_and_bass', 'D&B', '00d25b', 'aade00', '00bda6', 'dcff91'],
  ['trance', 'Trance', '184aff', '970ce3', '32d5fa', 'e7cbff'],
  ['hardstyle', 'Hardstyle', 'ff0938', 'ff6d00', 'e41b3e', 'fcb0af'],
  ['ambient', 'Ambient', '37a7b6', 'a3e7ed', 'a0a3d7', 'ededff'],
  ['rnb', 'R&B', '8834c2', 'd59bdf', '740d89', 'd3baf2'],
].map(([id, name, ...colors]) => ({ id, name, colors: colors.map(hex) as Palette['colors'] }))
const color = (paletteId: string, i: number): RGB => palettes.find(palette => palette.id === paletteId)?.colors[i % 4] ?? [0, 0, 0]
const multiply = (rgb: RGB, scale: number): RGB => rgb.map(value => Math.round(value * scale)) as RGB
const fault = (code: Fault['code'], source: Fault['source'], message: string): Fault =>
  ({ code, source, message, retryable: true, lamp_ids: [] })

export function mockTransport(scenario: string, ticking: boolean, recordCalls = true) {
  const lampCount = Number(/^lamps-([234])$/.exec(scenario)?.[1])
  const area: Area = !lampCount ? referenceArea : {
    ...referenceArea, lamps: [referenceArea.lamps[0], { ...referenceArea.lamps[2], name: '棚の照明' },
      referenceArea.lamps[1], referenceArea.lamps[3]].slice(0, lampCount),
  }
  const fresh = scenario === 'first'
  const intermediate = scenario === 'progress'
  const unset = fresh || intermediate
  const setup = ['first', 'progress', 'configured', 'error'].includes(scenario)
  let state: Snapshot = { ...initial, grid, area: unset ? null : area, master: .68,
    session_id: setup ? null : 'show-1', mode: setup ? null : { kind: 'show' },
    target: unset ? null : target, state: setup ? 'idle' : 'running', armed: !setup,
    input_state: setup ? 'off' : 'signal', output_state: setup ? 'off' : 'ready',
    active_scene_id: 'by_height', palette_id: 'reggaeton', color: { kind: 'scene' } }
  if (scenario === 'queued') state.pending_cue = { id: 'cue', scene_id: 'all_in', when: 'bar', due_ms: grid.next_bar_ms }
  if (scenario === 'blackout') state.blackout = true
  if (scenario === 'lost' || scenario === 'recovering') Object.assign(state, {
    state: 'degraded', armed: false, output_state: scenario === 'lost' ? 'lost' : 'connecting',
    recovery: scenario === 'recovering' ? { deadline_ms: 30000 } : null,
    faults: [fault('stream_failed', 'hue', 'Hue Bridgeとの通信が途切れました。')],
  } satisfies Partial<Snapshot>)
  if (scenario === 'silent') Object.assign(state, { input_state: 'silent', grid: { ...grid, sync: 'holding' } } satisfies Partial<Snapshot>)
  if (scenario === 'restore') Object.assign(state, { session_id: null, state: 'faulted', output_state: 'restore_pending',
    input_state: 'off', armed: false, restore: { id: 'restore', target,
      pending: [{ lamp_id: 'left', name: '左の床', fault: fault('stream_failed', 'hue', '応答がありません。') }] } } satisfies Partial<Snapshot>)
  if (scenario === 'error') state.faults = [
    fault('input_lost', 'input', 'オーディオインターフェースを認識できません。'),
    fault('trust_changed', 'hue', 'ブリッジの指紋をもう一度確認してください。'),
    fault('save_failed', 'settings', 'デバイスの選択を保存できませんでした。'),
  ]

  let settings: SettingsState = { revision: 0, saved_revision: 0, dirty: scenario === 'error', settings: {
    schema_version: 1, input: fresh ? inputNone : input, target: unset ? null : target,
    analyzer: { sensitivity: [.5, .5, .5, .5], min_interval_ms: [340, 340, 340, 340], low_only: false,
      threshold_mode: 'auto', manual_threshold: [.5, .5, .5, .5], silence_dbfs: -60,
      silence_free_ms: 8000, hold_bars: 32, latency_offset_ms: 0 },
    output: { brightness_limit: 1, low_stimulation: true, general_flashes_per_second: 3,
      red_flashes_per_second: 3, allow_strobe: false, strobe_flashes_per_second: 3,
      strobe_max_hold_ms: 5000, white_max_hold_ms: 5000, reconnect_window_ms: 30000, recovery_fade_ms: 1000 },
    layout: { lamps: [] }, show: { initial_scene_id: 'by_height', scene_pad_ids: scenes.map(scene => scene.id),
      color_pad_ids: palettes.slice(0, 6).map(palette => palette.id), initial_color: { kind: 'scene' }, scenes, palettes, auto_sections: false },
    keyboard: [], midi: [], osc: { target: null }, ui: { reduce_motion: false, master_side: 'right' },
  } }
  let monitor: Monitor | null = null
  let detail = false
  let registered = !unset
  let telemetrySeq = 0
  let setupSeq = 0
  const since = performance.now()
  const now = () => Math.floor(performance.now() - since)
  const listeners = new Map<keyof Events, Set<(value: never) => void>>()
  const calls: Array<{ name: keyof Commands; args: unknown }> = []
  function emit<K extends keyof Events>(event: K, payload: Events[K]) {
    if (!validEvent(event, payload)) throw new Error('Invalid mock event ' + event)
    listeners.get(event)?.forEach(listener => listener(payload as never))
  }
  function update(patch: Partial<Snapshot>) {
    state = { ...state, ...patch, seq: state.seq + 1, t_ms: now() }
    emit('huebeat:v1:state', state)
    return state
  }

  function action(value: LiveAction) {
    switch (value.kind) {
      case 'cue': return value.when === 'now' ? update({ active_scene_id: value.scene_id, pending_cue: null }) :
        update({ pending_cue: { id: 'cue', scene_id: value.scene_id, when: value.when,
          due_ms: ticking ? now() + (value.when === 'bar' ? 1500 : 500) : 999999 } })
      case 'cancel_cue': return update({ pending_cue: null })
      case 'color': return update({ color: value.choice, palette_id: value.choice.kind === 'fixed' ? value.choice.palette_id : 'reggaeton' })
      case 'master': return update({ master: value.value })
      case 'freeze': return update({ freeze: value.enabled })
      case 'hold': return value.phase === 'start' ? update({ hold: { kind: value.effect, hold_id: value.hold_id, expires_at_ms: now() + 5000 } }) :
        value.phase === 'end' && value.hold_id === state.hold?.hold_id ? update({ hold: null }) : state
      case 'rearm': return update({ armed: !state.blackout, state: 'running', output_state: 'ready', input_state: 'signal', faults: [], recovery: null })
      case 'mark_downbeat': return update({ grid: { ...grid, beat_in_bar: 1, phase: 0 } })
      case 'tempo_override': return update({ grid: value.bpm == null ? grid : { ...grid, bpm: value.bpm, source: 'manual' } })
      case 'tap': return update({ grid: { ...grid, bpm: 128, source: 'manual' } })
      default: return state
    }
  }

  function fixture<K extends keyof Commands>(name: K, raw: Commands[K]['args']): unknown {
    switch (name) {
      case 'v1_snapshot': return state
      case 'v1_get_settings': return settings
      case 'v1_repair_files': return true
      case 'v1_update_settings': {
        const { patch, expected_rev } = raw as Commands['v1_update_settings']['args']
        if (expected_rev !== settings.revision) throw fault('stale_revision', 'settings', 'Revision changed')
        const rev = settings.revision + 1
        settings = { revision: rev, saved_revision: rev, dirty: false, settings: { ...settings.settings, ...patch } }
        return settings
      }
      case 'v1_list_scenes': return scenes
      case 'v1_list_palettes': return palettes
      case 'v1_scene_previews': {
        const { color: choice, scene_ids } = raw as Commands['v1_scene_previews']['args']
        return scenes.filter(scene => scene_ids.includes(scene.id)).map(scene => ({
          scene_id: scene.id, steps: Array.from({ length: 16 }, (_, step) => ({
            step, lamps: [...area.lamps].sort((a, b) => b.position![2] - a.position![2] || a.position![0] - b.position![0]).map((lamp, row): LampFrame => {
              const tint = choice.kind === 'fixed' ? choice.palette_id : choice.kind === 'genre' ? 'trance' : scene.palette_id
              const strength = scene.id === 'quiet' ? .30 + .12 * Math.sin(step / 2.6) :
                scene.id === 'floor_kick' && row < 3 ? .035 :
                scene.id === 'afterglow' ? .3 + .25 * Math.sin(step * .4 + row) :
                ((step + (scene.id === 'together' ? 0 : row * 3)) % (scene.id === 'sparse' ? 7 : 4) === 0 ? .9 : .23)
              return { lamp_id: lamp.id, delivery: 'simulated', last_sent_at_ms: null,
                channels: [{ channel_id: lamp.channels[0], rgb: multiply(color(tint, scene.id === 'by_height' ? row : Math.floor(step / 4)), strength) }] }
            }),
          })),
        }))
      }
      case 'v1_list_inputs': return [{
        id: 'mixer', label: 'DDJ-FLX4', kind: 'line', is_default: false,
        channels: Array.from({ length: 4 }, (_, index) => ({ index, label: 'Ch ' + (index + 1) })),
      }]
      case 'v1_monitor_input': {
        const { input: selection } = raw as Commands['v1_monitor_input']['args']
        if (selection?.kind === 'line' && (!selection.device_id || !selection.channels)) throw fault('invalid_argument', 'input', 'Select device and channels')
        monitor = selection ? { id: 'monitor-' + now(), input: selection } : null
        return monitor
      }
      case 'v1_list_saved_bridges': return registered ? [{ bridge, health: scenario === 'error' ? 'trust_changed' : 'reachable', checked_at_ms: 0 }] : []
      case 'v1_subscribe_analysis_detail':
        detail = (raw as Commands['v1_subscribe_analysis_detail']['args']).enabled
        return null
      case 'v1_discover_bridges': return [bridge]
      case 'v1_probe_bridge': return { probe_id: 'probe', ip: bridge.ip, fingerprint_sha256: 'a'.repeat(64), expires_at_ms: now() + 30000 }
      case 'v1_pair_bridge':
      case 'v1_confirm_bridge_trust': {
        const { operation_id } = raw as Commands['v1_pair_bridge']['args']
        emit('huebeat:v1:setup', { version: 1, seq: ++setupSeq, operation_id, stage: 'waiting_for_button', fault: null })
        registered = true
        return bridge
      }
      case 'v1_check_bridge': return { bridge, health: 'reachable', checked_at_ms: now() }
      case 'v1_list_areas': return [area]
      case 'v1_test_pattern': {
        const { pattern, duration_ms } = raw as Commands['v1_test_pattern']['args']
        setTimeout(() => update({ session_id: null, mode: null, output_state: 'off', state: 'idle', armed: false }), duration_ms)
        return update({ session_id: 'test-' + now(), area, mode: { kind: 'test', pattern }, output_state: 'ready', state: 'running', armed: true })
      }
      case 'v1_start': return update({ session_id: 'show-' + now(), mode: { kind: 'show' }, state: 'running', input_state: 'signal',
        output_state: 'ready', target, area, armed: !state.blackout })
      case 'v1_stop': return update({ session_id: null, mode: null, state: 'idle', input_state: 'off', output_state: 'off', armed: false, hold: null })
      case 'v1_blackout': return update({ blackout: (raw as Commands['v1_blackout']['args']).enabled, hold: null })
      case 'v1_live': return action((raw as Commands['v1_live']['args']).action)
      case 'v1_restore': return update({ state: 'idle', restore: null, output_state: 'off' })
      default: throw fault('unsupported', 'session', 'Unsupported fixture operation')
    }
  }

  const transport: Transport = {
    async call(name, args) {
      if (!validArgs(name, args)) throw new Error('Invalid mock args ' + name)
      if (recordCalls) {
        if (calls.length === 256) calls.shift()
        calls.push({ name, args })
      }
      let result: unknown
      try { result = { ok: true, value: fixture(name, args) } }
      catch (error) { result = { ok: false, error } }
      if (!validResult(name, result)) throw new Error('Invalid mock result ' + name)
      return result
    },
    async subscribe(event, callback) {
      const set = listeners.get(event) ?? new Set()
      listeners.set(event, set)
      const listener = callback as (value: never) => void
      set.add(listener)
      return () => { set.delete(listener) }
    },
  }

  const timer = window.setInterval(() => {
    if (ticking && state.pending_cue?.due_ms != null && state.pending_cue.due_ms <= now()) {
      update({ active_scene_id: state.pending_cue.scene_id, pending_cue: null })
    }
    if (state.hold && state.hold.expires_at_ms <= now()) update({ hold: null })
    if (!state.session_id && !monitor) return
    const lampTints = ['ff9a21', '29c4b7', '29c4b7', 'fff6b1', 'e62240']
    emit('huebeat:v1:telemetry', {
      version: 1, seq: ++telemetrySeq, t_ms: now(), session_id: monitor ? null : state.session_id, monitor_id: monitor?.id ?? null,
      meter: { input_state: state.input_state === 'silent' ? 'silent' : 'signal', rms_dbfs: -14, peak_dbfs: -5,
        clipping: false, energy: [.69, .22, .36, .19], audio_drops: 0 },
      grid: ticking ? { ...state.grid, beat_in_bar: 1 + Math.floor(now() / 475) % 4, phase: now() % 475 / 475 } : state.grid,
      lamps: monitor ? [] : area.lamps.map((lamp, index) => {
        const mode = state.mode
        const identified = mode?.kind === 'test' && mode.pattern.kind === 'identify' ? mode.pattern.lamp_id === lamp.id : true
        return { lamp_id: lamp.id, delivery: state.output_state === 'ready' ? 'sent_unconfirmed' : 'not_sent',
          last_sent_at_ms: state.output_state === 'ready' ? now() : null,
          channels: [{ channel_id: lamp.channels[0], rgb: state.blackout || !identified ? [0, 0, 0] :
            multiply(state.hold ? [255, 255, 255] : hex(lampTints[index]), state.master * (scenario === 'silent' ? .2 : 1)) }] }
      }),
      frame_drops: 0, pacing_skips: 0, scheduler_late_ms: 0, limited: false, section: 'unknown', section_confidence: 0,
    })
    if (monitor && detail && telemetrySeq % 2 === 0) emit('huebeat:v1:analysis_detail', {
      version: 1, seq: telemetrySeq, t_ms: now(), session_id: null, monitor_id: monitor.id,
      spectrum: [], band_flux: [.69, .22, .36, .19], band_threshold: [.36, .31, .44, .26],
      band_flux_max: [1, 1, 1, 1], band_flux_mean: [.4, .3, .3, .2],
      band_flux_std: [.1, .1, .1, .1], genre_scores: [],
    })
  }, 40)
  return { transport, calls, update, get snapshot() { return state }, get telemetryCount() { return telemetrySeq },
    dispose: () => clearInterval(timer) }
}
