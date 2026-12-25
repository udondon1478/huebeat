import { useCallback, useEffect, useRef, useState } from 'react'
import type { ColorChoice, CueWhen } from './ipc/types'
import type { Console } from './useConsole'
import { clamp, cueAction, keyboardCommand, type ShowCommand } from './show'

type WhiteHold = { session_id: string; id: string; timer: number }

export function useControls(console: Console, performing: boolean, scenes: string[], colors: ColorChoice[]) {
  const { latest, run } = console
  const [mode, setMode] = useState<CueWhen>('bar')
  const [draftMaster, setDraftMaster] = useState<number>()
  const hold = useRef<WhiteHold | null>(null)
  const blackoutTime = useRef(-Infinity)
  const blackoutPending = useRef(false)
  const masterQueue = useRef<{ session_id: string; value: number } | undefined>(undefined)
  const writingMaster = useRef(false)

  const endWhite = useCallback(() => {
    const active = hold.current
    if (!active) return
    hold.current = null
    window.clearInterval(active.timer)
    void run('v1_live', { session_id: active.session_id,
      action: { kind: 'hold', effect: 'white', phase: 'end', hold_id: active.id } })
  }, [run])

  async function writeMaster(session_id: string, value: number) {
    masterQueue.current = { session_id, value }
    setDraftMaster(value)
    if (writingMaster.current) return
    writingMaster.current = true
    while (masterQueue.current) {
      const pending = masterQueue.current
      masterQueue.current = undefined
      if (latest.current?.session_id === pending.session_id) {
        await run('v1_live', { session_id: pending.session_id, action: { kind: 'master', value: pending.value } })
      }
    }
    writingMaster.current = false
    setDraftMaster(undefined)
  }

  function dispatch(command: ShowCommand) {
    const state = latest.current
    const session_id = state?.session_id
    if (command.kind === 'switch_mode') {
      setMode(current => current === 'bar' ? 'now' : 'bar')
      return
    }
    if (command.kind === 'white' && !command.pressed) return endWhite()
    if (!state) return
    if (command.kind === 'blackout') {
      const now = performance.now()
      if (state.blackout && (blackoutPending.current || now - blackoutTime.current < 400)) return
      blackoutTime.current = now
      blackoutPending.current = true
      endWhite()
      void run('v1_blackout', { enabled: !state.blackout, session_id: state.session_id })
        .finally(() => { blackoutPending.current = false })
      return
    }
    if (command.kind === 'stop') {
      endWhite()
      void run('v1_stop', {})
      return
    }
    if (!session_id || state.state === 'starting' || state.state === 'stopping') return
    if (command.kind === 'mark_downbeat' && (console.telemetry?.grid ?? state.grid).sync === 'free') return
    switch (command.kind) {
      case 'scene':
        if (scenes[command.slot]) void run('v1_live', { session_id, action: cueAction(state, scenes[command.slot], mode, command.immediate) })
        break
      case 'color':
        if (colors[command.slot]) void run('v1_live', { session_id, action: { kind: 'color', choice: colors[command.slot] } })
        break
      case 'master':
        void writeMaster(session_id, clamp(command.value ?? ((masterQueue.current?.value ?? draftMaster ?? state.master) + (command.delta ?? 0))))
        break
      case 'white': {
        if (hold.current || state.blackout || !state.armed || state.output_state !== 'ready') return
        const id = crypto.randomUUID()
        const started = performance.now()
        const maxHold = console.settings?.settings.output.white_max_hold_ms ?? 5000
        const timer = window.setInterval(() => {
          if (performance.now() - started >= maxHold) return endWhite()
          void run('v1_live', { session_id, action: { kind: 'hold', effect: 'white', phase: 'refresh', hold_id: id } })
        }, 250)
        hold.current = { session_id, id, timer }
        void run('v1_live', { session_id, action: { kind: 'hold', effect: 'white', phase: 'start', hold_id: id } })
          .then(() => {
            if (hold.current?.id !== id && latest.current?.hold?.hold_id === id) {
              void run('v1_live', { session_id, action: { kind: 'hold', effect: 'white', phase: 'end', hold_id: id } })
            }
          })
        break
      }
      case 'freeze':
        if (!state.blackout && state.armed) void run('v1_live', { session_id, action: { kind: 'freeze', enabled: !state.freeze } })
        break
      case 'auto_tempo':
        void run('v1_live', { session_id, action: { kind: 'tempo_override', bpm: null } })
        break
      case 'tap':
      case 'mark_downbeat':
      case 'rearm':
        void run('v1_live', { session_id, action: { kind: command.kind } })
        break
    }
  }

  const dispatchRef = useRef(dispatch)
  useEffect(() => { dispatchRef.current = dispatch })
  const state = console.snapshot
  useEffect(() => {
    if (!performing || !state?.armed || state.blackout || state.output_state !== 'ready' ||
        (hold.current && hold.current.session_id !== state.session_id)) endWhite()
  }, [performing, state, endWhite])

  useEffect(() => {
    const pressed = new Set<string>()
    let composing = false
    const keydown = (event: KeyboardEvent) => {
      const target = event.target
      if (event.defaultPrevented || composing || (target instanceof Element &&
          target.closest('input, textarea, select, [contenteditable]:not([contenteditable=false]), [role=textbox]'))) return
      if (pressed.has(event.code)) return
      const command = keyboardCommand(event)
      if (!command || (!performing && command.kind !== 'blackout')) return
      event.preventDefault()
      pressed.add(event.code)
      dispatchRef.current(command)
    }
    const keyup = (event: KeyboardEvent) => {
      if (pressed.delete(event.code) && event.code === 'KeyZ') endWhite()
    }
    const blur = () => { pressed.clear(); endWhite() }
    const hidden = () => { if (document.hidden) blur() }
    const compositionStart = () => { composing = true; endWhite() }
    const compositionEnd = () => { composing = false }
    window.addEventListener('keydown', keydown)
    window.addEventListener('keyup', keyup)
    window.addEventListener('blur', blur)
    document.addEventListener('visibilitychange', hidden)
    document.addEventListener('compositionstart', compositionStart)
    document.addEventListener('compositionend', compositionEnd)
    return () => {
      blur()
      window.removeEventListener('keydown', keydown)
      window.removeEventListener('keyup', keyup)
      window.removeEventListener('blur', blur)
      document.removeEventListener('visibilitychange', hidden)
      document.removeEventListener('compositionstart', compositionStart)
      document.removeEventListener('compositionend', compositionEnd)
    }
  }, [performing, endWhite])

  return { dispatch, mode, master: draftMaster ?? state?.master ?? 0 }
}
export type Controls = ReturnType<typeof useControls>
