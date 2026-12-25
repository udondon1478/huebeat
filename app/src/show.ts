import type { ColorChoice, CueWhen, Input, LampFrame, LiveAction, Snapshot } from './ipc/types'

export const sceneKeys = ['Digit1', 'Digit2', 'Digit3', 'Digit4', 'KeyQ', 'KeyW', 'KeyE', 'KeyR']
export const colorKeys = ['KeyA', 'KeyS', 'KeyD', 'KeyF', 'KeyG', 'KeyH', 'KeyJ', 'KeyK']
export const keyLabel = (code: string) => code.replace(/^(Digit|Key)/, '')
export const clamp = (value: number, min = 0, max = 1) => Math.min(max, Math.max(min, value))
export const inputSelected = (input: Input) => input.kind !== 'line' || Boolean(input.device_id && input.channels)
export const sameColor = (a: ColorChoice, b: ColorChoice) =>
  a.kind === b.kind && (a.kind !== 'fixed' || (b.kind === 'fixed' && a.palette_id === b.palette_id))

export type ShowCommand =
  | { kind: 'scene'; slot: number; immediate?: boolean }
  | { kind: 'color'; slot: number }
  | { kind: 'master'; value?: number; delta?: number }
  | { kind: 'white'; pressed: boolean }
  | { kind: 'blackout' | 'freeze' | 'tap' | 'auto_tempo' | 'mark_downbeat' | 'switch_mode' | 'rearm' | 'stop' }

export function keyboardCommand(event: Pick<KeyboardEvent, 'code' | 'repeat' | 'ctrlKey' | 'altKey' | 'metaKey' | 'shiftKey' | 'isComposing' | 'keyCode'>): ShowCommand | undefined {
  if (event.isComposing || event.keyCode === 229 || event.ctrlKey || event.altKey || event.metaKey || event.repeat) return
  const slot = sceneKeys.indexOf(event.code)
  if (slot >= 0) return { kind: 'scene', slot, immediate: event.shiftKey }
  if (event.shiftKey) return
  const color = colorKeys.indexOf(event.code)
  if (color >= 0) return { kind: 'color', slot: color }
  switch (event.code) {
    case 'KeyZ': return { kind: 'white', pressed: true }
    case 'KeyB': return { kind: 'blackout' }
    case 'KeyC': return { kind: 'freeze' }
    case 'KeyT': return { kind: 'tap' }
    case 'KeyY': return { kind: 'mark_downbeat' }
    case 'KeyU': return { kind: 'switch_mode' }
    case 'KeyI': return { kind: 'auto_tempo' }
    case 'ArrowUp': return { kind: 'master', delta: 0.05 }
    case 'ArrowDown': return { kind: 'master', delta: -0.05 }
  }
}

export function cueAction(snapshot: Snapshot, scene: string, when: CueWhen, immediate = false): LiveAction {
  if (snapshot.active_scene_id === scene) return { kind: 'cancel_cue' }
  return { kind: 'cue', scene_id: scene, when: immediate || snapshot.pending_cue?.scene_id === scene ? 'now' : when }
}

export function lampColor(frame: LampFrame | undefined, preview = false) {
  if (!frame || (!preview && !['sent_unconfirmed', 'simulated'].includes(frame.delivery))) return
  const count = frame.channels.length
  if (!count) return
  const rgb = [0, 1, 2].map(index => frame.channels.reduce((sum, c) => sum + c.rgb[index], 0) / count)
  return 'rgb(' + rgb.map(value => Math.round(value)).join(',') + ')'
}
