import { useCallback, useEffect, useRef, useState } from 'react'
import { call, subscribe } from './ipc/client'
import type { Area, ColorChoice, Commands, Fault, Monitor, Scene, Palette, ScenePreview, SettingsState, Snapshot, Telemetry } from './ipc/types'

export type Transport = { call: typeof call; subscribe: typeof subscribe }
export const desktop = { call, subscribe }
export const displayInterval = 360

export function useConsole(transport: Transport) {
  const warnings = useRef<[number, Fault['code']][]>([])
  const [snapshot, setSnapshot] = useState<Snapshot>()
  const [telemetry, setTelemetry] = useState<Telemetry>()
  const [settings, setSettings] = useState<SettingsState>()
  const [scenes, setScenes] = useState<Scene[]>([])
  const [palettes, setPalettes] = useState<Palette[]>([])
  const [previews, setPreviews] = useState<ScenePreview[]>([])
  const [faults, setFaults] = useState<Record<string, Fault>>({})
  const [monitor, setMonitor] = useState<Monitor | null>(null)
  const [area, setArea] = useState<Area>()
  const latest = useRef<Snapshot>(undefined)
  const latestFrame = useRef<{ frame: Telemetry; received: number } | undefined>(undefined)
  const monitorRef = useRef<Monitor | null>(null)

  const receive = useCallback((next: Snapshot) => {
    if (latest.current && next.seq <= latest.current.seq) return
    if (latest.current?.session_id !== next.session_id) latestFrame.current = undefined
    for (const fault of next.faults) {
      if (!latest.current?.faults.some(f => f.code === fault.code && f.message === fault.message))
        warnings.current = [...warnings.current.slice(-99), [Date.now(), fault.code]]
    }
    latest.current = next
    setSnapshot(next)
  }, [])

  const report = useCallback((key: string, fault?: Fault) => {
    if (fault) warnings.current = [...warnings.current.slice(-99), [Date.now(), fault.code]]
    setFaults(previous => {
      if (!fault && !previous[key]) return previous
      const next = { ...previous }
      if (fault) next[key] = fault
      else delete next[key]
      return next
    })
  }, [])

  const request = useCallback(async <K extends keyof Commands>(key: K, args: Commands[K]['args']): Promise<Extract<Commands[K]['result'], { ok: true }>['value'] | undefined> => {
    const result = await transport.call(key, args)
    report(key, result.ok ? undefined : result.error)
    return result.ok ? result.value as Extract<Commands[K]['result'], { ok: true }>['value'] : undefined
  }, [transport, report])

  const refreshSettings = useCallback(async () => {
    const next = await request('v1_get_settings', {})
    if (next) setSettings(current => !current || next.revision >= current.revision ? next : current)
  }, [request])

  useEffect(() => {
    let disposed = false
    const subscriptions = [
      transport.subscribe('huebeat:v1:state', value => { if (!disposed) receive(value) }),
      transport.subscribe('huebeat:v1:telemetry', frame => {
        if (disposed) return
        const matches = frame.monitor_id !== null
          ? frame.monitor_id === monitorRef.current?.id
          : frame.session_id !== null && frame.session_id === latest.current?.session_id
        if (matches) {
          const previous = latestFrame.current
          const received = performance.now()
          latestFrame.current = { frame, received }
          if (!previous || previous.frame.grid.source !== frame.grid.source || previous.frame.monitor_id !== frame.monitor_id ||
              previous.frame.session_id !== frame.session_id || received - previous.received >= 1000) {
            setTelemetry(frame)
          }
        }
      }),
    ]
    void Promise.all(subscriptions).then(async () => {
      if (disposed) return
      const next = await request('v1_snapshot', {})
      if (next && !disposed) receive(next)
    }).catch(() => {
      if (!disposed) report('subscription', {
        code: 'transport', source: 'session', retryable: true,
        message: '状態通知に接続できませんでした。', lamp_ids: [],
      })
    })
    void refreshSettings()
    void request('v1_list_scenes', {}).then(value => { if (value && !disposed) setScenes(value) })
    void request('v1_list_palettes', {}).then(value => { if (value && !disposed) setPalettes(value) })
    const timer = window.setInterval(() => {
      const entry = latestFrame.current
      setTelemetry(entry && performance.now() - entry.received < 1000 ? entry.frame : undefined)
    }, displayInterval)
    return () => {
      disposed = true
      window.clearInterval(timer)
      for (const sub of subscriptions) void sub.then(unlisten => unlisten()).catch(() => {})
    }
  }, [transport, request, receive, report, refreshSettings])

  const color: ColorChoice | undefined = snapshot?.session_id ? snapshot.color : settings?.settings.show.initial_color
  const colorKind = color?.kind
  const paletteId = color?.kind === 'fixed' ? color.palette_id : undefined
  const scoreLayout = JSON.stringify([
    snapshot?.target ?? settings?.settings.target,
    snapshot?.area?.lamps ?? area?.lamps,
    settings?.settings.layout.lamps,
  ])
  useEffect(() => {
    let disposed = false
    if (!scenes.length || !colorKind) return
    setPreviews([])
    const choice: ColorChoice = colorKind === 'fixed' ? { kind: 'fixed', palette_id: paletteId! } : { kind: colorKind }
    void request('v1_scene_previews', { scene_ids: scenes.map(scene => scene.id), color: choice })
      .then(value => { if (value && !disposed) setPreviews(value) })
    return () => { disposed = true }
  }, [scenes, colorKind, paletteId, scoreLayout, request])

  const run = useCallback(async <K extends 'v1_start' | 'v1_stop' | 'v1_blackout' | 'v1_live' | 'v1_restore' | 'v1_test_pattern'>(name: K, args: Commands[K]['args']) => {
    const next = await request(name, args)
    if (next) receive(next)
  }, [request, receive])

  const monitorInput = useCallback(async (input: Monitor['input'] | null) => {
    if (input === null) {
      monitorRef.current = null
      setMonitor(null)
    }
    const value = await request('v1_monitor_input', { input })
    if (value !== undefined) {
      monitorRef.current = value
      setMonitor(value)
    }
  }, [request])

  return { snapshot, latest, telemetry: telemetry?.monitor_id === monitor?.id && monitor
    ? telemetry : telemetry?.monitor_id === null && telemetry.session_id === snapshot?.session_id ? telemetry : undefined,
    settings, setSettings, refreshSettings, scenes, palettes, previews, warnings, faults, report, request, run,
    monitor, monitorInput, transport, area, setArea }
}
export type Console = ReturnType<typeof useConsole>
