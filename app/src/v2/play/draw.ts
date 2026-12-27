import { roomLayout } from './room'
import type { Lamp, RGB } from '../../ipc/types'
export type Place = { x: number; strip: boolean }
export type Forecast = { at_ms: number; frames: RGB[][] }
export type Sample = { at_ms: number; end_ms: number; rgb: RGB[]; flow: string }
export function layout(lamps: Lamp[]): Place[] {
  return lamps.map((l, i) => {
    const strip = !!l.archetype?.includes('lightstrip')
    const x = (l.bridge_position ?? l.position)?.[0] ?? (2 * i + 1) / lamps.length - 1
    return { strip, x: x }
  })
}
export const srgb = (v: number) =>
    255 * (v <= 0 ? 0 : v < 0.0031308 ? 12.92 * v : 1.055 * Math.min(1, v) ** (1 / 2.4) - 0.055),
  css = (c: number[], g = 1) => `rgb(${c.map((v) => Math.round(srgb(v * g)))})`
const RW = 176,
  RH = 84
const rc = document.createElement('canvas')
rc.width = RW
rc.height = RH
const rx = rc.getContext('2d')!,
  rimg = rx.createImageData(RW, RH)
let maps: Float32Array[] = [],
  mapKey = ''
const lampY = (l: Place) => (l.strip ? 0.17 : 0.27)
function lampMaps(L: ReturnType<typeof roomLayout>, asp: number) {
  const key = JSON.stringify(L) + asp.toFixed(2)
  if (key === mapKey) return maps
  mapKey = key
  return (maps = L.map((l) => {
    const m = new Float32Array(RW * RH),
      cx = 0.5 + l.x * 0.46,
      cy = lampY(l),
      pts = l.strip ? [...Array(15)].map((_, i) => [cx + (i / 14 - 0.5) * 2 * l.radius, cy]) : [[cx, cy]]
    for (let y = 0; y < RH; y++)
      for (let x = 0; x < RW; x++) {
        let s = 0
        const X = x / RW,
          Y = y / RH,
          fl = Y > 0.86
        for (const [px, py] of pts) {
          const yy = fl ? 0.86 + (Y - 0.86) * 0.4 : Y,
            dx = (X - px) * asp,
            dy = (yy - py) * (yy > py ? 0.62 : 1.25)
          s += 1 / (1 + (dx * dx + dy * dy) * (l.strip ? 52 : 34)) ** 1.55
        }
        m[y * RW + x] =
          (s / pts.length) * (l.strip ? 1.9 : 1.12) * (fl ? 0.42 * (1 - (Y - 0.86) * 3.4) : 1)
      }
    return m
  }))
}
export function drawRoom(cv: HTMLCanvasElement, places: Place[], cols: RGB[]) {
  const d = devicePixelRatio || 1,
    w = cv.clientWidth,
    h = cv.clientHeight
  if (!w) return
  if (cv.width !== ((w * d) | 0) || cv.height !== ((h * d) | 0)) {
    cv.width = w * d
    cv.height = h * d
  }
  const g = cv.getContext('2d')!,
    asp = w / h,
    L = roomLayout(places, w, h),
    M = lampMaps(L, asp),
    D = rimg.data
  for (let i = 0; i < RW * RH; i++) {
    let r = 0,
      gg = 0,
      b = 0
    for (let l = 0; l < L.length; l++) {
      const m = M[l][i],
        c = cols[l]
      r += m * c[0]
      gg += m * c[1]
      b += m * c[2]
    }
    const q = i * 4,
      n = ((i * 7919) % 13) / 13 - 0.5,
      T = (v: number) => {
        v *= 1.15
        return v / (1 + 0.35 * v)
      }
    D[q] = srgb(T(r)) + n
    D[q + 1] = srgb(T(gg)) + n
    D[q + 2] = srgb(T(b)) + n
    D[q + 3] = 255
  }
  rx.putImageData(rimg, 0, 0)
  g.setTransform(1, 0, 0, 1, 0, 0)
  g.imageSmoothingEnabled = true
  g.imageSmoothingQuality = 'high'
  g.drawImage(rc, 0, 0, cv.width, cv.height)
  g.setTransform(d, 0, 0, d, 0, 0)
  g.fillStyle = 'rgba(238,237,232,.16)'
  g.fillRect(0, h * 0.86, w, 1)
  L.forEach((l, i) => {
    const x = (0.5 + l.x * 0.46) * w,
      y = lampY(l) * h,
      c = cols[i],
      m = Math.max(...c),
      core = c.map((v) => Math.min(1, v * 1.5 + m * 0.16))
    g.beginPath()
    l.strip
      ? g.roundRect(x - w * l.radius, y - 5, w * 2 * l.radius, 10, 5)
      : g.arc(x, y, w * l.radius, 0, 7)
    g.fillStyle = css(core)
    g.fill()
    g.strokeStyle = 'rgba(238,237,232,.4)'
    g.lineWidth = 1.2
    g.stroke()
  })
}

function surface(cv: HTMLCanvasElement) {
  const d = devicePixelRatio || 1,
    w = cv.clientWidth,
    h = cv.clientHeight
  if (cv.width !== ((w * d) | 0) || cv.height !== ((h * d) | 0)) {
    cv.width = w * d
    cv.height = h * d
  }
  const g = cv.getContext('2d')!
  g.setTransform(cv.width / w, 0, 0, cv.height / h, 0, 0)
  g.fillStyle = '#000'
  g.fillRect(0, 0, w, h)
  return { w, h, g }
}
export function drawScore(
  cv: HTMLCanvasElement,
  L: Place[],
  hist: Sample[],
  at: number,
  ahead: Forecast | null,
  label: string,
) {
  const { w, h, g } = surface(cv)
  const now = Math.round(w * 0.76),
    // Keep context on the left even during an outage longer than the score.
    elapsed = hist.length ? Math.max(0, at - hist[hist.length - 1].end_ms) : 0,
    pps = w / 40000,
    past = now / Math.max(30400, elapsed + 20000),
    top = 24
  const ord = L.map((l, i) => ({ l, i })).sort((a, b) => +b.l.strip - +a.l.strip || a.l.x - b.l.x)
  const weight = (l: Place) => (l.strip && L.length < 6 ? 1.7 : 1)
  const u = (h - top - (ord.length - 1) * 2) / ord.reduce((a, { l }) => a + weight(l), 0)
  let y = top
  for (const { l, i } of ord) {
    const hh = u * weight(l)
    for (let k = hist.length - 1; k >= 0; k--) {
      const q = hist[k],
        x0 = now - (at - q.at_ms) * past,
        x1 = now - (at - Math.min(at, q.end_ms)) * past
      if (x1 < 0) break
      if (!q.rgb[i] || q.at_ms > at) continue
      g.fillStyle = css(q.rgb[i])
      g.fillRect(x0, y, x1 - x0 + (q.end_ms === hist[k + 1]?.at_ms ? 0.7 : 0), hh)
    }
    ahead?.frames.forEach((frame, k) => {
      const x = now + (ahead.at_ms + 80 * k - at) * pps
      const left = Math.max(now, x)
      if (x < w && x + 80 * pps > left && frame[i]) {
        g.fillStyle = css(frame[i], 0.3)
        g.fillRect(left, y, x + 80 * pps - left + 0.7, hh)
      }
    })
    y += hh + 2
  }
  g.font = "400 14px 'LINE Seed JP'"
  g.textBaseline = 'middle'
  let last = now
  for (let i = hist.length - 1; i >= 0; i--) {
    const q = hist[i]
    if (q.flow === hist[i - 1]?.flow) continue
    const lx = now - (at - q.at_ms) * past,
      x = Math.max(8, lx + 8),
      tx = q.flow === '待つ' ? '音を待っています' : q.flow
    if (x + g.measureText(tx).width + 10 < last) {
      g.fillStyle = '#bdbdb9'
      g.fillText(tx, x, 12)
      if (lx > 0) {
        g.fillStyle = 'rgba(238,237,232,.55)'
        g.fillRect(lx, 3, 1, h - 3)
      }
      last = x
    }
    if (x === 8) break
  }
  g.fillStyle = '#dad9d2'
  g.fillRect(now - 1, 0, 3, h)
  g.fillStyle = '#bdbdb9'
  g.fillText(label, now + 12, 12)
}
export function drawNight(
  cv: HTMLCanvasElement,
  L: Place[],
  night: Sample[],
  start: number,
  at: number,
  ended = false,
) {
  const { w, h, g } = surface(cv)
  const t = (at - start) / 1000,
    span = ended ? Math.max(0.02, t) : Math.max(3600, t * 1.02),
    pps = w / (span * 1000),
    bh = (ended ? h : h - 20) / L.length
  night.forEach((q, k) =>
    q.rgb.forEach((c, i) => {
      g.fillStyle = css(c)
      const overlap = q.end_ms === night[k + 1]?.at_ms ? 0.6 : 0
      g.fillRect(
        (q.at_ms - start) * pps,
        i * bh,
        (Math.min(q.end_ms, at) - q.at_ms) * pps + overlap,
        bh + 0.5,
      )
    }),
  )
  if (ended) return
  const x = (t / span) * w
  g.fillStyle = '#dad9d2'
  g.fillRect(x - 1, 0, 3, h - 18)
  g.font = "400 13px 'LINE Seed JP'"
  g.textBaseline = 'alphabetic'
  g.fillStyle = '#bdbdb9'
  const origin = Date.now() - t * 1000
  for (let m = 0; m < span / 60; m += Math.max(15, 15 * Math.ceil(((span / 3600) * 230) / w))) {
    const X = ((m * 60) / span) * w,
      s = new Date(origin + m * 60000)
    g.fillText(s.getHours() + ':' + String(s.getMinutes()).padStart(2, '0'), X + 8, h - 4)
    g.fillRect(X, h - 16, 1, 16)
  }
}
