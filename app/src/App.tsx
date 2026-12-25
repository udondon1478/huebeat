import { useEffect, useRef, useState } from 'react'
import { Performance } from './Performance'
import { Setup } from './Setup'
import { desktop, useConsole, type Transport } from './useConsole'
import { useControls } from './useControls'
import type { ColorChoice } from './ipc/types'
import './App.css'

const motionQuery = window.matchMedia('(prefers-reduced-motion: reduce)')
const sideKey = 'huebeat.v1.control-side'
const defaultColorPads = ['house', 'techno', 'reggaeton', 'drum_and_bass', 'trance', 'hardstyle']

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
  const { settings, request, setSettings, refreshSettings } = console
  const side = legacySide ?? settings?.settings.ui.master_side ?? 'right'
  const stopped = console.snapshot?.session_id === null
  const attemptedMigration = useRef<number | null>(null)
  useEffect(() => {
    if (!settings || !legacySide || !stopped) return
    async function migrate() {
      if (!settings || !legacySide) return
      if (settings.settings.ui.master_side !== legacySide) {
        if (attemptedMigration.current === settings.revision) return
        attemptedMigration.current = settings.revision
        const result = await request('v1_update_settings', {
          expected_rev: settings.revision, patch: { ui: { ...settings.settings.ui, master_side: legacySide } }, persist: true,
        })
        if (!result) {
          await refreshSettings()
          return
        }
        setSettings(previous => previous && previous.revision > result.revision ? previous : result)
      }
      try { localStorage.removeItem(sideKey) } catch { /* the saved setting takes precedence */ }
      setLegacySide(null)
    }
    void migrate()
  }, [settings, legacySide, stopped, request, setSettings, refreshSettings])
  const [reduced, setReduced] = useState(motionQuery.matches)
  const show = console.settings?.settings.show
  const configured = show?.scene_pad_ids ?? []
  const sceneIds = (configured.length ? configured : console.scenes.filter(scene => scene.builtin).map(scene => scene.id)).slice(0, 8)
  const paletteIds = show?.color_pad_ids.length ? show.color_pad_ids
    : defaultColorPads.filter(id => console.palettes.some(palette => palette.id === id))
  const colors: ColorChoice[] = [
    { kind: 'scene' }, { kind: 'genre' },
    ...paletteIds.slice(0, 6).map(palette_id => ({ kind: 'fixed' as const, palette_id })),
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
