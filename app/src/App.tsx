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
  const [side, setSide] = useState<'left' | 'right'>(() => {
    try { return localStorage.getItem(sideKey) === 'left' ? 'left' : 'right' }
    catch { return 'right' }
  })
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
      : <Setup console={console} side={side} setSide={value => {
          setSide(value)
          try { localStorage.setItem(sideKey, value) }
          catch {
            console.report('control-side', { code: 'save_failed', source: 'settings', retryable: true,
              message: 'マスターと消灯の位置を保存できませんでした。', lamp_ids: [] })
            return
          }
          console.report('control-side')
        }} perform={() => setPage('performance')}/>}
  </>
}
