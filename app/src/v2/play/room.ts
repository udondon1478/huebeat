import type { Place } from './draw'

// Pack in screen order, then return in channel order so colours stay attached.
export function roomLayout(places: Place[], width: number, height: number) {
  const bulb = Math.max(11, Math.min(width, height * 2) * 0.017) / width
  const lamps = places.map(l => ({ ...l, radius: l.strip ? 0.2 : bulb }))
  const sorted = [...lamps].sort((a,b) => a.x - b.x)
  const gap = 0.014
  const scale = Math.min(1, (0.98 - gap * lamps.length) /
    lamps.reduce((sum,l) => sum + 2 * l.radius, 0))
  let left = 0.01
  for (const l of sorted) {
    l.radius *= scale
    l.x = Math.max(0.5 + l.x * 0.46, left + l.radius)
    left = l.x + l.radius + gap
  }
  let right = 0.99
  for (const l of sorted.reverse()) {
    l.x = Math.min(l.x, right - l.radius)
    right = l.x - l.radius - gap
    l.x = (l.x - 0.5) / 0.46
  }
  return lamps
}
