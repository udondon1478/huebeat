export type Choice = 'Good' | 'Different'
export const choices = { Good: 'よかった', Different: 'ちがう' }
const events = { Peak: '山場の始まり', Palette: '配色替え', Look: '光り方の変化', Hit: '一打', Swap: '色の入れ替え' }
export type Moment = {
  ms: number
  flow: string
  look: string
  palette: string
  nearest: [number, keyof typeof events | { Pull: number }] | null
  choice: Choice | null
}
export type Snapshot = { peaks: number[], point: Moment | null, saved: Moment[], version: string }

export function elapsed(ms: number) {
  const s = Math.floor(ms / 1000)
  return [Math.floor(s / 3600), Math.floor(s / 60) % 60, s % 60]
    .map(n => String(n).padStart(2, '0')).join(':')
}
export function near(n: Moment) {
  if (!n.nearest) return 'なし'
  const [at, event] = n.nearest
  const label = typeof event === 'string' ? events[event] : '暗くした時間 ' + (event.Pull / 1000).toFixed(1) + '秒'
  return label + ' ' + elapsed(at)
}
export function feedback(saved: Moment[], version: string, scene: (n: Moment) => string) {
  return saved.map(n => [elapsed(n.ms), choices[n.choice!], scene(n), near(n), 'v' + version].join('　')).join('\n')
}
export function position(x: number, width: number, duration: number) {
  return Math.round(Math.max(0, Math.min(1, x / width)) * duration)
}
export function seek(key: string, ms: number, end: number, peaks: number[]) {
  switch (key) {
    case 'Home': return 0
    case 'End': return end
    case 'ArrowLeft': case 'ArrowDown': return Math.max(0, ms - 1000)
    case 'ArrowRight': case 'ArrowUp': return Math.min(end, ms + 1000)
    case 'PageUp': return peaks.find(t => t > ms) ?? end
    case 'PageDown': return peaks.filter(t => t < ms).pop() ?? 0
    case 'Enter': case ' ': return ms
  }
}
