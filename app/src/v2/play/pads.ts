import { css, type Place } from './draw'
// Static button legends from the design. Never used as performance data.
const clamp = (x: number, a = 0, b = 1) => Math.min(b, Math.max(a, x)),
  mix = (a: number, b: number, t: number) => a + (b - a) * t
const smooth = (x: number, a: number, b: number) => {
  x = clamp((x - a) / (b - a))
  return x * x * (3 - 2 * x)
}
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
type KeyLamp = Place & { i: number; n: number; N: number; all: number; none: boolean }
type Pattern = {
  name: string
  in: string[]
  beat: number
  f: (
    L: KeyLamp,
    k: number,
    s: { t: number; swell: number; tension: number; pick: number; accent: boolean },
  ) => number[]
}
const wave = (x: number) => 0.5 - 0.5 * Math.cos(2 * Math.PI * x),
  hit = (k: number, d: number) => {
    const p = k - Math.floor(k)
    return p < 0.12
      ? Math.sin(((p / 0.12) * Math.PI) / 2)
      : Math.exp(-(p - 0.12) * d) * clamp((1 - p) * 8)
  }
const noise = (x: number, y: number) =>
  0.5 + 0.25 * (Math.sin(x * 1.7 + y * 2.3) + Math.sin(x * 0.73 - y * 3.1 + 1.9))
// 灯: {strip, i(同じ種類の中の順), n(同じ種類の数), all(全体の順), N}。戻り値 [強さ0..1, 地→主 0..1, 差し色 0..1]
export const LOOKS: Record<string, Pattern> = {
  drift: {
    name: '漂う',
    in: ['idle', 'quiet', 'break', 'groove'],
    beat: 0,
    f: (L, _k, s) => [0.45 + 0.55 * noise(s.t / 7, L.all * 1.3), noise(s.t / 11 + 4, L.all * 0.9), 0],
  },
  rest: {
    name: '余白',
    in: ['quiet', 'break'],
    beat: 0,
    f: (L, _k, s) => {
      const p = (s.t / 9) % L.N,
        d = Math.min(Math.abs(p - L.all), L.N - Math.abs(p - L.all))
      return [0.1 + 0.9 * smooth(1.1 - d, 0, 1), 0.35 + 0.5 * smooth(1.1 - d, 0, 1), 0]
    },
  },
  tide: {
    name: '満ち引き',
    in: ['groove', 'break', 'drive'],
    beat: 0,
    f: (L, _k, s) => {
      const u = 0.35 * s.swell + 0.65 * wave(s.t / 6.5)
      return L.strip
        ? [0.2 + 0.75 * u, 0.15 + 0.3 * u, 0]
        : [0.9 - 0.68 * u * (0.7 + 0.3 * (L.i % 2)), 0.55 + 0.4 * noise(s.t / 9, L.i), 0]
    },
  },
  pass: {
    name: '受け渡し',
    in: ['groove', 'drive'],
    beat: 1,
    f: (L, k, s) => {
      if (L.strip) return [0.4 + 0.12 * wave(k / 8), 0.1, 0]
      const n = Math.max(2, L.n),
        u = k / 2,
        p = (((Math.floor(u) + smooth(u % 1, 0.7, 1)) % n) + n) % n,
        d = Math.min(Math.abs(p - L.i), n - Math.abs(p - L.i))
      return [
        0.22 + 0.78 * smooth(1 - d, 0, 1),
        0.6 + 0.4 * (1 - d),
        L.n > 2 && L.i === s.pick % L.n && s.accent ? 0.85 : 0,
      ]
    },
  },
  swap: {
    name: '入れ替え',
    in: ['groove', 'break', 'drive'],
    beat: 1,
    f: (L, k, _s) => {
      const u = k / 8,
        side = Math.floor(u) + smooth(u % 1, 0.82, 1)
      const a = 0.5 - 0.5 * Math.cos(Math.PI * (side + (L.all % 2)))
      return [0.3 + 0.56 * a + 0.1 * hit(k / 2, 2), a, 0]
    },
  },
  heart: {
    name: '鼓動',
    in: ['drive', 'groove', 'peak'],
    beat: 1,
    f: (L, k, s) =>
      L.strip || (L.none && L.i === 0)
        ? [0.16 + 0.84 * hit(k, 3.2), 0.25, 0]
        : [0.46 + 0.15 * wave(k / 16 + L.i / L.n), 0.85, L.i === s.pick % L.n && s.accent ? 0.9 : 0],
  },
  call: {
    name: '掛け合い',
    in: ['drive', 'peak'],
    beat: 1,
    f: (L, k, _s) => {
      const u = (k / 4) % 1,
        on = L.strip || (L.none && L.i % 2 === 0) ? u < 0.5 : u >= 0.5,
        v = on ? hit(k, 2) : 0
      return [0.26 + 0.5 * v + (on ? 0.2 : 0), L.strip ? 0.1 : 0.9, 0]
    },
  },
  full: {
    name: '全景',
    in: ['peak'],
    beat: 1,
    f: (L, k, _s) => {
      const h = hit(k, 3),
        a = Math.floor(k / 4) % Math.max(1, L.n)
      return [0.28 + 0.72 * h, L.strip ? 0.3 : 0.75, !L.strip && L.n > 1 && L.i === a ? 0.95 : 0]
    },
  },
  rise: {
    name: 'せり上がり',
    in: ['build'],
    beat: 0,
    f: (L, _k, s) => [
      0.3 + 0.35 * s.tension + 0.12 * noise(s.t / 3, L.all * 2),
      mix(0.2, 0.95, s.tension),
      0,
    ],
  },
}
export const ids = Object.keys(LOOKS).slice(0, 8)
export function drawPads(nodes: NodeListOf<HTMLCanvasElement>, places: Place[], palette: string) {
  const order = places.slice().sort((a, b) => a.x - b.x)
  const lamps = places.map((l) => {
    const group = order.filter((q) => q.strip === l.strip)
    return {
      ...l,
      i: group.indexOf(l),
      n: group.length,
      N: order.length,
      all: order.indexOf(l),
      none: !order.some((q) => q.strip),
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
      cs = pal.c.map(tint)
    o.forEach((i, r) => {
      for (let x = 0; x < w; x += 4) {
        const k = (x / w) * 8,
          st = {
            t: (x / w) * 16,
            swell: 0.5 + 0.5 * Math.cos(k * 2 * Math.PI),
            tension: 0.5,
            pick: 1,
            accent: true,
          },
          v = LOOKS[ids[n]].f(C[i], LOOKS[ids[n]].beat ? k : k / 2.4, st),
          c = cs[0].map((q, j) => mix(mix(q, cs[1][j], v[1]), cs[2][j], v[2]))
        g.fillStyle = css(c, clamp(v[0]) ** 1.5 * 0.8)
        g.fillRect(x, (r * (h + 4)) / o.length, 4.5, (h + 4) / o.length - 4)
      }
    })
  })
}
export const swatch = (c: number[]) => css(tint(c), 0.75)
