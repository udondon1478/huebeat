import { useEffect, useState } from 'react'
import { Performance } from './Performance'
import { Setup } from './Setup'
import { desktop, useConsole, type Transport } from './useConsole'
import { useControls } from './useControls'
import type { ColorChoice } from './ipc/types'
import './App.css'

const motionQuery = window.matchMedia('(prefers-reduced-motion: reduce)')
const sideKey = 'huebeat.v1.control-side'

export function App({ transport = desktop, initialPage = 'performance', demo = false }: {
  transport?: Transport; initialPage?: 'performance' | 'setup'; demo?: boolean
}) {
  const console = useConsole(transport)
  const [page, setPage] = useState(initialPage)
  const [legacySide, setLegacySide] = useState<'left' | 'right' | null>(() => {
    try {
      const value = localStorage.getItem(sideKey)
      return value === 'left' || value === 'right' ? value : null
    } catch { return null }
  })
  const { settings, request, setSettings } = console
  const side = legacySide ?? settings?.settings.ui.master_side ?? 'right'
  useEffect(() => {
    if (!settings || !legacySide || console.snapshot?.session_id) return
    let current = true
    async function migrate() {
      if (!settings || !legacySide) return
      if (settings.settings.ui.master_side !== legacySide) {
        const result = await request('v1_update_settings', {
          expected_rev: settings.revision, patch: { ui: { ...settings.settings.ui, master_side: legacySide } }, persist: true,
        })
        if (!result || !current) return
        setSettings(previous => previous && previous.revision > result.revision ? previous : result)
      }
      try { localStorage.removeItem(sideKey) } catch { /* the saved setting takes precedence */ }
      setLegacySide(null)
    }
    void migrate()
    return () => { current = false }
  }, [settings, legacySide, request, setSettings, console.snapshot?.session_id])
  const [reduced, setReduced] = useState(motionQuery.matches)
  const show = console.settings?.settings.show
  const configured = show?.scene_pad_ids ?? []
  const sceneIds = (configured.length ? configured : console.scenes.filter(scene => scene.builtin).map(scene => scene.id)).slice(0, 8)
  const colors: ColorChoice[] = [
    { kind: 'scene' }, { kind: 'genre' },
    ...(show?.color_pad_ids ?? []).slice(0, 6).map(palette_id => ({ kind: 'fixed' as const, palette_id })),
  ]
  const controls = useControls(console, page === 'performance', sceneIds, colors)
  useEffect(() => {
    const change = () => setReduced(motionQuery.matches)
    motionQuery.addEventListener('change', change)
    return () => motionQuery.removeEventListener('change', change)
  }, [])
  useEffect(() => {
    document.documentElement.lang = 'ja'
    document.title = page === 'performance' ? 'huebeat 演奏' : 'huebeat 準備'
  }, [page])

  return <>
    {demo && <p className="demo-flag">UI検証用 · すべて模擬データ</p>}
    {page === 'performance'
      ? <Performance console={console} controls={controls} sceneIds={sceneIds} colors={colors} side={side}
          motion={!reduced && !console.settings?.settings.ui.reduce_motion} openSetup={() => setPage('setup')}/>
      : <Setup console={console} side={side} perform={() => setPage('performance')}/>}
  </>
}
