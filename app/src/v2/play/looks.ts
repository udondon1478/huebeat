// Static pad previews. The prototype and Rust tuning use the same T.
type KeyLamp = {
  lead: boolean
  i: number
  n: number
  N: number
  all: number
}
type State = {
  t: number
  low: boolean
  still: number
  n: number
  span: number
  k: number
  hit: (d: number) => number
  tension: number
  pick: number
  accent: boolean
}
type Pattern = {
  name: string
  in: string[]
  beat: number
  f: (lamp: KeyLamp, state: State) => number[]
}
export const clamp = (x: number, a = 0, b = 1) => Math.min(b, Math.max(a, x)),
  mix = (a: number, b: number, t: number) => a + (b - a) * t
const smooth = (x: number, a: number, b: number) => {
  x = clamp((x - a) / (b - a))
  return x * x * (3 - 2 * x)
}
export const wave = (x: number) => 0.5 - 0.5 * Math.cos(2 * Math.PI * x),
  hit = (k: number, d: number) => {
    const p = k - Math.floor(k)
    return p < 0.12
      ? Math.sin(((p / 0.12) * Math.PI) / 2)
      : Math.exp(-(p - 0.12) * d) * clamp((1 - p) * 8)
  }
export const SOLO: Record<string, number> = {
  drift: 4, rest: 4, tide: 2, pass: 2, swap: 2, heart: 1, call: 1, full: 1, rise: 2, wipe: 1,
}
export function tail(run: number, span: number, d: number) {
  const p = Math.min(run / span, 0.985)
  const a = 0.12 / span
  return p < a ? Math.sin(((p / a) * Math.PI) / 2) : Math.exp(-(p - a) * d) * clamp((1 - p) * 8)
}
const noise = (x: number, y: number) =>
  0.5 + 0.25 * (Math.sin(x * 1.7 + y * 2.3) + Math.sin(x * 0.73 - y * 3.1 + 1.9))
export const T = {
  breath: { base: 0.42, depth: 0.42, period: 4.8, low: 13, tint: 0.4 },
  drift: {
    lead: 0.24,
    leadDepth: 0.63,
    decay: 2,
    leadKey: 0.1,
    leadTint: 0.9,
    base: 0.46,
    depth: 0.45,
    period: 7,
    spread: 1.3,
    colorPeriod: 11,
    offset: 4,
    colorSpread: 0.9,
  },
  rest: {
    lead: 0.22,
    leadDepth: 0.6,
    decay: 2.2,
    beat: [1, 0.8],
    leadKey: 0.15,
    fade: 0.5,
    period: 9,
    width: 1.1,
    base: 0.1,
    depth: 0.6,
    key: 0.35,
    tint: 0.5,
  },
  tide: {
    lead: 0.1,
    leadRise: 0.3,
    leadDepth: 0.6,
    decay: 2.4,
    leadKey: 0,
    leadTint: 1,
    period: 13,
    move: 0.4,
    high: 0.12,
    steps: 4,
    overlap: 1.5,
    base: 0.16,
    depth: 0.5,
    key: 0.1,
    tint: 0.55,
  },
  pass: {
    lead: 0.18,
    leadDepth: 0.82,
    decay: 2.6,
    away: 0.7,
    leadKey: 0.1,
    ball: 1,
    base: 0.6,
    peak: 0.18,
    bulbKey: 0.45,
  },
  swap: { lead: 0.2, leadDepth: 0.8, decay: 2.8, beats: 4, base: 0.28, depth: 0.42 },
  heart: {
    base: 0.12,
    depth: 0.88,
    decay: 3.8,
    key: 0,
    bulb: 0.44,
    wave: 0.12,
    period: 16,
    bulbKey: 0.05,
    accent: 0.9,
  },
  call: {
    beats: 4,
    decay: 3,
    lead: 0.2,
    leadDepth: 0.8,
    beat: [1, 0.85, 0.45, 0.45],
    hue: [0.2, 0.2, 1, 1],
    reply: 0.24,
    base: 0.32,
    bulbKey: 1,
    accent: 0.6,
  },
  full: {
    decay: 3,
    beats: 4,
    lead: 0.26,
    leadDepth: 0.74,
    base: 0.46,
    depth: 0.34,
    key: 0.55,
    flash: [0.8, 0, 0, 0],
    bulbKey: 0.75,
    accent: 0.95,
  },
  rise: {
    lead: 0.18,
    leadSlope: 0.18,
    leadDepth: 0.55,
    decay: 3,
    base: 0.16,
    slope: 0.36,
    depth: 0.1,
    period: 3,
    spread: 2,
    key: 0.55,
    tint: 1,
  },
  wipe: { decay: 3, beats: 4, lead: 0.2, leadDepth: 0.8, base: 0.5, depth: 0.28 },
}
const turn = (a: number[], k: number) => a[((k % a.length) + a.length) % a.length]
// 主役の形。立ち上がりが無い時は、ゆっくりした息に替わる
const lead = (base: number, depth: number, decay: number, s: State, key: number, accent = 0) => [
  mix(
    base + depth * s.hit(decay),
    T.breath.base + T.breath.depth * wave(s.t / (s.low ? T.breath.low : T.breath.period)),
    s.still,
  ),
  key,
  accent,
]
export const LOOKS: Record<string, Pattern> = {
  drift: {
    name: '漂う',
    in: ['idle', 'quiet', 'break', 'groove'],
    beat: 0,
    f: (L, s) => {
      const q = T.drift,
        c = noise(s.t / q.colorPeriod + q.offset, L.all * q.colorSpread)
      return L.lead
        ? lead(
            q.lead,
            q.leadDepth,
            q.decay,
            s,
            q.leadKey + q.leadTint * c * (s.low ? T.breath.tint : 1),
          )
        : [q.base + q.depth * noise(s.t / q.period, L.all * q.spread), c, 0]
    },
  },
  rest: {
    name: '余白',
    in: ['quiet', 'break'],
    beat: 0,
    f: (L, s) => {
      const q = T.rest
      if (L.lead) return lead(q.lead, q.leadDepth * turn(q.beat, s.n), q.decay, s, q.leadKey + (s.span > 1 ? q.fade * (1 - s.hit(0.9)) : 0))
      const p = (s.t / q.period) % L.n,
        d = Math.min(Math.abs(p - L.i), L.n - Math.abs(p - L.i)),
        a = smooth(q.width - d, 0, 1)
      return [q.base + q.depth * a, q.key + q.tint * a, 0]
    },
  },
  // 端の灯から順に点いてたまり、全部満ちたら逆の順に引く。隣へ移る「受け渡し」「余白」と違い、点いた灯は残る
  tide: {
    name: '満ち引き',
    in: ['groove', 'drive'],
    beat: 0,
    f: (L, s) => {
      const q = T.tide,
        u = (s.t / q.period) % 1,
        G = Math.min(q.steps, L.N),
        h = clamp(Math.min(u, 2 * q.move + q.high - u) / q.move),
        a = smooth((h * (G - 1 + q.overlap) - Math.floor((L.all * G) / L.N)) / q.overlap, 0, 1)
      return L.lead
        ? lead(
            q.lead + q.leadRise * a,
            q.leadDepth,
            q.decay,
            s,
            q.leadKey + q.leadTint * a * (s.low ? T.breath.tint : 1),
          )
        : [q.base + q.depth * a, q.key + q.tint * a, 0]
    },
  },
  // 差し色の光が、リボン → 電球 → 次の電球、と合図ごとに1つずつ渡っていく
  pass: {
    name: '受け渡し',
    in: ['groove', 'drive'],
    beat: 1,
    f: (L, s) => {
      const q = T.pass,
        n = L.lead ? L.N - L.n : L.n,
        m = n ? Math.min(n, 3) : 3,
        at = ((s.n % (m + 1)) + m + 1) % (m + 1)
      if (L.lead)
        return lead(q.lead, q.leadDepth * (at ? q.away : 1), q.decay, s, q.leadKey, at ? 0 : q.ball)
      const mine = at === (L.i % m) + 1
      return [q.base + (mine ? q.peak : 0), q.bulbKey, mine ? q.ball : 0]
    },
  },
  swap: {
    name: '入れ替え',
    in: ['groove', 'drive'],
    beat: 1,
    f: (L, s) => {
      const q = T.swap,
        side = Math.floor(s.k / q.beats),
        a = (((side + (L.lead ? 0 : 1)) % 2) + 2) % 2
      return L.lead ? lead(q.lead, q.leadDepth, q.decay, s, a) : [q.base + q.depth * a, a, 0]
    },
  },
  heart: {
    name: '鼓動',
    in: ['drive', 'groove', 'peak'],
    beat: 1,
    f: (L, s) => {
      const q = T.heart
      return L.lead
        ? lead(q.base, q.depth, q.decay, s, q.key)
        : [
            q.bulb + q.wave * wave(s.k / q.period + L.i / L.n),
            q.bulbKey,
            L.i === s.pick % L.n && s.accent ? q.accent : 0,
          ]
    },
  },
  call: {
    name: '掛け合い',
    in: ['drive', 'peak'],
    beat: 1,
    f: (L, s) => {
      const q = T.call,
        on = ((s.k % q.beats) + q.beats) % q.beats < q.beats / 2
      return L.lead
        ? lead(q.lead, q.leadDepth * turn(q.beat, s.k), q.decay, s, turn(q.hue, s.k))
        : [q.base + (on ? 0 : q.reply * s.hit(q.decay)), q.bulbKey, q.accent]
    },
  },
  full: {
    name: '全景',
    in: ['peak'],
    beat: 1,
    f: (L, s) => {
      const q = T.full
      return L.lead
        ? lead(q.lead, q.leadDepth, q.decay, s, q.key, turn(q.flash, s.k))
        : [
            q.base + q.depth * s.hit(q.decay),
            q.bulbKey,
            L.n > 1 && L.i === ((Math.floor(s.k / q.beats) % L.n) + L.n) % L.n ? q.accent : 0,
          ]
    },
  },
  rise: {
    name: 'せり上がり',
    in: ['build'],
    beat: 0,
    f: (L, s) => {
      const q = T.rise,
        c = mix(q.key, q.tint, s.tension)
      return L.lead
        ? lead(q.lead + q.leadSlope * s.tension, q.leadDepth, q.decay, s, c)
        : [q.base + q.slope * s.tension + q.depth * noise(s.t / q.period, L.all * q.spread), c, 0]
    },
  },
  wipe: {
    name: '塗り替え',
    in: ['drive', 'peak'],
    beat: 1,
    f: (L, s) => {
      const q = T.wipe
      const b = ((s.k % q.beats) + q.beats) % q.beats
      const side = ((Math.floor(s.k / q.beats) % 2) + 2) % 2
      const c = b >= (L.lead ? 0 : 1 + L.i % (q.beats - 1)) ? side : 1 - side
      return L.lead ? lead(q.lead, q.leadDepth, q.decay, s, c) : [q.base + q.depth * s.hit(q.decay), c, 0]
    },
  },
}
