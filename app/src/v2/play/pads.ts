import { LOOKS, SOLO, tail, hit, clamp, mix } from './looks'
export { LOOKS }
import { css, type Place } from './draw'
// Static button legends from the design. Never used as performance data.
function lab2lin(L: number, a: number, b: number) {
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3,
    m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3,
    s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ]
}
// 色相と鮮やかさだけの「色」。明るさは最大成分を1にそろえ、別に掛ける。
function tint([h, c]: number[]) {
  const r = (h * Math.PI) / 180
  let v
  for (let k = c; ; k *= 0.94) {
    v = lab2lin(0.72, k * Math.cos(r), k * Math.sin(r))
    if (Math.min(...v) >= -0.002 || k < 0.01) break
  }
  const m = Math.max(...v)
  return v.map((x) => clamp(x / m))
}
const P = (
  id: string,
  name: string,
  mood: number[],
  ground: number[],
  key: number[],
  accent: number[],
) => ({ id, name, mood, c: [ground, key, accent] })
// mood: [明るい曲調 0..1, 激しさ 0..1]。[色相, 鮮やかさ]
export const PALETTES = [
  P('embers', '熾火', [0.4, 0.7], [28, 0.24], [58, 0.19], [350, 0.2]),
  P('dusk', '夕暮れ', [0.6, 0.4], [318, 0.2], [38, 0.2], [80, 0.15]),
  P('deepsea', '深海', [0.2, 0.3], [258, 0.22], [212, 0.14], [62, 0.17]),
  P('wisteria', '藤', [0.5, 0.3], [298, 0.19], [338, 0.17], [85, 0.14]),
  P('moss', '苔と灯', [0.4, 0.2], [158, 0.13], [84, 0.15], [40, 0.19]),
  P('ice', '氷', [0.8, 0.5], [236, 0.15], [205, 0.06], [352, 0.19]),
  P('garnet', 'ざくろ', [0.1, 0.9], [14, 0.24], [32, 0.22], [215, 0.13]),
  P('amber', '琥珀', [0.7, 0.3], [48, 0.19], [76, 0.15], [250, 0.18]),
  P('mist', '夜霧', [0.2, 0.1], [268, 0.1], [292, 0.13], [55, 0.16]),
  P('neon', '路地', [0.5, 0.9], [345, 0.24], [268, 0.23], [190, 0.13]),
  P('citrus', '柑橘', [0.9, 0.7], [55, 0.19], [98, 0.17], [345, 0.21]),
  P('candle', 'ろうそく', [0.5, 0.0], [52, 0.13], [72, 0.1], [28, 0.2]),
]
export const ids = Object.keys(LOOKS)
export function drawPads(nodes: NodeListOf<HTMLCanvasElement>, places: Place[], palette: string) {
  const order = places.slice().sort((a, b) => a.x - b.x)
  const strips = places.filter((l) => l.strip)
  const leads = strips.length ? strips : order.slice(0, 1)
  const others = order.filter((l) => !leads.includes(l))
  const lamps = places.map((l) => {
    const lead = leads.includes(l)
    const group = lead ? leads : others
    return {
      ...l,
      i: group.indexOf(l),
      n: group.length,
      N: order.length,
      all: order.indexOf(l),
      lead,
    }
  })
  const pal = PALETTES.find((p) => p.id === palette)!
  nodes.forEach((cv, n) => {
    const w = (cv.width = cv.clientWidth * 2),
      h = (cv.height = cv.clientHeight * 2),
      g = cv.getContext('2d')!,
      C = lamps,
      o = C.map((_, i) => i).sort(
        (a, b) => (C[b].strip ? 1 : 0) - (C[a].strip ? 1 : 0) || C[a].x - C[b].x,
      ),
      span = SOLO[ids[n]],
      cs = pal.c.map(tint)
    o.forEach((i, r) => {
      for (let x = 0; x < w; x += 4) {
        const kk = (x / w) * 8,
          m = Math.floor(kk / span),
          st = {
            t: (x / w) * 16,
            n: m,
            k: m * span,
            span,
            hit: (d: number) => span > 1 ? tail(kk - m * span, span, d) : hit(kk, d),
            still: 0,
            low: false,
            tension: 0.5,
            pick: 1,
            accent: true,
          },
          v = LOOKS[ids[n]].f(C[i], st),
          c = cs[0].map((q, j) => mix(mix(q, cs[1][j], v[1]), cs[2][j], v[2]))
        g.fillStyle = css(c, clamp(v[0]) ** 1.5 * 0.8)
        g.fillRect(x, (r * (h + 4)) / o.length, 4.5, (h + 4) / o.length - 4)
      }
    })
  })
}
export const swatch = (c: number[]) => css(tint(c), 0.75)
