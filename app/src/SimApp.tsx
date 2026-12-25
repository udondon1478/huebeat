import { useEffect, useRef, useState } from 'react'
import { call, subscribe } from './ipc/client'
import type { Commands, Fault, Snapshot, Telemetry } from './ipc/types'

export default function SimApp() {
  const [snapshot, setSnapshot] = useState<Snapshot>()
  const [telemetry, setTelemetry] = useState<Telemetry>()
  const [fault, setFault] = useState<Fault>()
  const [previousId, setPreviousId] = useState<string>()
  const latest = useRef<Snapshot>(undefined)

  function apply(next: Snapshot) {
    const current = latest.current
    if (current && current.seq >= next.seq) return
    if (current?.session_id && current.session_id !== next.session_id) {
      setPreviousId(current.session_id)
    }
    latest.current = next
    setSnapshot(next)
  }

  useEffect(() => {
    let disposed = false
    const subscriptions = [
      subscribe('huebeat:v1:state', next => { if (!disposed) apply(next) }),
      subscribe('huebeat:v1:telemetry', next => {
        if (!disposed && next.session_id === latest.current?.session_id) setTelemetry(next)
      }),
    ]
    void Promise.all(subscriptions).then(async () => {
      if (disposed) return
      const result = await call('v1_snapshot', {})
      if (disposed) return
      if (result.ok) apply(result.value)
      else setFault(result.error)
    }).catch(() => {
      if (!disposed) setFault({
        code: 'transport', source: 'session', message: 'Could not subscribe to the simulator',
        retryable: true, lamp_ids: [],
      })
    })
    return () => {
      disposed = true
      for (const subscription of subscriptions) void subscription.then(unlisten => unlisten()).catch(() => {})
    }
  }, [])

  async function act<K extends 'v1_start' | 'v1_stop' | 'v1_blackout' | 'v1_live'>(name: K, args: Commands[K]['args']) {
    const result = await call(name, args)
    if (result.ok) {
      setFault(undefined)
      apply(result.value)
    } else {
      setFault(result.error)
    }
  }

  const sessionId = snapshot?.session_id ?? null
  const currentTelemetry = telemetry?.session_id === sessionId ? telemetry : undefined
  const channel = currentTelemetry?.lamps[0]?.channels[0]
  const rgb = snapshot?.blackout || !snapshot?.armed ? [0, 0, 0] : channel?.rgb ?? [0, 0, 0]
  const grid = currentTelemetry?.grid ?? snapshot?.grid

  return (
    <main style={{ padding: 24, font: '16px system-ui', color: '#222', maxWidth: 760 }}>
      <h1>huebeat simulator</h1>
      <p aria-live="polite">Session {sessionId ?? '—'} · {snapshot?.state ?? 'connecting'} · {snapshot?.blackout ? 'blackout' : 'clear'}</p>
      <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
        <button disabled={snapshot?.state !== 'idle' && snapshot?.state !== 'faulted'}
          onClick={() => void act('v1_start', { input: { kind: 'synthetic', fixture: 'click' }, target: { kind: 'sim' } })}>START</button>
        <button disabled={!sessionId || snapshot?.state === 'stopping'} onClick={() => void act('v1_stop', {})}>STOP</button>
        <button onClick={() => void act('v1_blackout', { enabled: true, session_id: sessionId })}>BLACKOUT</button>
        <button disabled={!snapshot?.blackout} onClick={() => void act('v1_blackout', { enabled: false, session_id: sessionId })}>Clear blackout</button>
        <button disabled={!sessionId || snapshot?.state !== 'running' || snapshot.armed || snapshot.blackout}
          onClick={() => sessionId && void act('v1_live', { session_id: sessionId, action: { kind: 'rearm' } })}>Rearm</button>
      </div>
      <p>Tempo {grid?.bpm ?? '—'} BPM · Beat {grid?.beat_in_bar ?? '—'} / 4</p>
      <div aria-label="Simulated lamp color" style={{ width: 200, height: 90, border: '1px solid #bbb', backgroundColor: 'rgb(' + rgb.join(', ') + ')' }} />
      <p>RGB [{rgb.join(', ')}] · {currentTelemetry?.lamps[0]?.delivery ?? 'not_sent'}</p>
      <fieldset disabled={!previousId || !sessionId}>
        <legend>Previous session ID {previousId ?? '—'}</legend>
        <button onClick={() => previousId && void act('v1_blackout', { enabled: true, session_id: previousId })}>Blackout with previous ID</button>
        {' '}
        <button onClick={() => previousId && void act('v1_blackout', { enabled: false, session_id: previousId })}>Clear with previous ID</button>
      </fieldset>
      {fault && <p role="alert">{fault.code} · {fault.message}</p>}
    </main>
  )
}
