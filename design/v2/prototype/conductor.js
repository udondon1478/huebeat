// huebeat v2 自動演出の試作。DESIGN.md の値を確かめるための参考実装で、製品コードではない。
// 入力: Heard {at_ms, low, mid, high, loud(dBFS), signal, grid: null | {period_ms, anchor_ms, downbeat: null|0..3, confidence}} と output_at_ms
// 出力: 灯ごとの線形RGB(0..1)。画面の明るさ、上限、点滅、消灯は guard.js が後で掛ける。外部依存なし。乱数は種つき。
(function (root) {
'use strict'
const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x)), mix = (a, b, t) => a + (b - a) * t
const smooth = (x, a, b) => { x = clamp((x - a) / (b - a)); return x * x * (3 - 2 * x) }
const ema = (y, x, dt, tau) => y + (x - y) * (1 - Math.exp(-dt / tau))

// ---- 色 (OKLCH で決め、線形RGBで出す) ----
function lab2lin(L, a, b) {
  const l = (L + .3963377774 * a + .2158037573 * b) ** 3, m = (L - .1055613458 * a - .0638541728 * b) ** 3, s = (L - .0894841775 * a - 1.291485548 * b) ** 3
  return [4.0767416621 * l - 3.3077115913 * m + .2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - .3413193965 * s, -.0041960863 * l - .7034186147 * m + 1.707614701 * s]
}
// 色相と鮮やかさだけの「色」。明るさは最大成分を1にそろえ、別に掛ける。
function tint([h, c]) {
  const r = h * Math.PI / 180; let v
  for (let k = c; ; k *= .94) { v = lab2lin(.72, k * Math.cos(r), k * Math.sin(r)); if (Math.min(...v) >= -.002 || k < .01) break }
  const m = Math.max(...v); return v.map(x => clamp(x / m))
}
const P = (id, name, mood, ground, key, accent) => ({ id, name, mood, c: [ground, key, accent] })
// mood: [明るい曲調 0..1, 激しさ 0..1]。[色相, 鮮やかさ]
const PALETTES = [
  P('embers', '熾火', [.4, .7], [28, .24], [58, .19], [350, .20]), P('dusk', '夕暮れ', [.6, .4], [318, .20], [38, .20], [80, .15]),
  P('deepsea', '深海', [.2, .3], [258, .22], [212, .14], [62, .17]), P('wisteria', '藤', [.5, .3], [298, .19], [338, .17], [85, .14]),
  P('moss', '苔と灯', [.4, .2], [158, .13], [84, .15], [40, .19]), P('ice', '氷', [.8, .5], [236, .15], [205, .06], [352, .19]),
  P('garnet', 'ざくろ', [.1, .9], [14, .24], [32, .22], [215, .13]), P('amber', '琥珀', [.7, .3], [48, .19], [76, .15], [250, .18]),
  P('mist', '夜霧', [.2, .1], [268, .10], [292, .13], [55, .16]), P('neon', '路地', [.5, .9], [345, .24], [268, .23], [190, .13]),
  P('citrus', '柑橘', [.9, .7], [55, .19], [98, .17], [345, .21]), P('candle', 'ろうそく', [.5, .0], [52, .13], [72, .10], [28, .20]),
]

// ---- 曲の流れ ----
const quant = (rows, i, p) => { const s = rows.map(x => x[i]).sort((x, y) => x - y); return s[Math.floor(p * (s.length - 1))] }
class Section {
  constructor(noiseFloor = null) { this.noiseFloor = noiseFloor; this.midEnv = -60; this.t = 0; this.hist = []; this.next = 0; this.lo = -34; this.hi = -14; this.lowHi = -16; this.e = .3; this.fast = -40; this.avg3 = -40; this.low = -60; this.lowSlow = -60
    this.bass = true; this.out = 0; this.offFor = 0; this.tension = 0; this.hSlow = -50; this.hFast = -50; this.kind = 'quiet'; this.since = 0; this.peakUntil = -1; this.long = null; this.short = null; this.far = 0; this.lastTrack = 0; this.quietFor = 0 }
  // 無音と雑音の見分け。生の音量で決める
  level(f, dt, conf) {
    const raw = f.loud; this.rawSlow = ema(this.rawSlow ?? raw, raw, dt, 1); this.rawVar = ema(this.rawVar ?? 0, Math.abs(raw - this.rawSlow), dt, 3)
    this.music ??= null; this.idle ??= true; this.calm ??= 9
    const beat = conf > .72, floor = Math.max(-60, this.noiseFloor !== null ? this.noiseFloor + 6 : -60)
    const faint = !f.signal || (!beat && raw < floor) || (!beat && (this.music !== null ? this.rawSlow < this.music - 30 : this.rawSlow < -45 && this.rawVar < 3))
    this.calm = faint ? this.calm + dt : 0; this.loudFor = faint ? 0 : (this.loudFor ?? 0) + dt
    if (this.idle) { if (this.loudFor > (beat || this.rawSlow > -45 ? .3 : 6)) this.idle = false } // 小さい音だけなら、動きのある音が6秒続くまで曲とみなさない
     else if (this.calm > (f.signal ? 10 : 3)) this.idle = true
    if (this.idle) return { ...f, signal: false }
    if (!faint) this.music = ema(this.music ?? raw, Math.max(raw, this.rawSlow), dt, this.rawSlow > (this.music ?? raw) ? 5 : 120)
    f = { ...f, signal: true, loud: f.signal ? f.loud : Math.max(f.loud, this.rawSlow - 12) }
    return f }
  shift(dl, db, upto) { const H = this.hist; for (const x of H.slice(0, upto)) { x[0] += dl; x[2] += dl; x[1] += db }
    this.hi = quant(H, 0, .95); this.lo = Math.min(quant(H, 0, .08), this.hi - 9); this.lowHi = quant(db < 0 ? H.slice(-80) : H, 1, .85); if (!this.bass) { this.bass = true; this.out = this.offFor = this.inFor = 0 } }
  step(f, dt) {
    this.t += dt; const t = this.t, ev = {}, conf = f.grid ? f.grid.confidence : 0
    f = this.level(f, dt, conf)
    if (f.signal) {
      if (t >= this.next) { this.next = t + .5; this.hist.push([f.loud, f.low, this.avg12 ?? f.loud, f.mid, f.high]); if (this.hist.length > 1200) this.hist.shift()
        if (this.hist.length > 40 && this.hist.length % 4 === 0) { const q = (i, p) => { const a = this.hist.map(x => x[i]).sort((x, y) => x - y); return a[Math.floor(p * (a.length - 1))] }
          const hi = q(0, .95), lo = Math.min(q(0, .08), hi - 9); this.hi = ema(this.hi, hi, 2, 12); this.lo = ema(this.lo, lo, 2, 12); this.lowHi = ema(this.lowHi, q(1, .85), 2, 8) }
        const m = this.avg12 ?? f.loud; this.rk = this.hist.length < 60 ? .5 : this.hist.reduce((a, x) => a + (x[2] < m - .3 ? 1 : x[2] > m + .3 ? 0 : .5), 0) / this.hist.length; this.strong = this.strong ? this.rk > .38 : this.rk > .58 }
    }
    // 拍がはっきり続いているのに「しずか」「休み」が長い: 音量を下げたか、低音の薄い曲。今の音をふつうとみなし、過去の側をずらす
    this.lull = f.signal && conf > .72 && (!this.bass || this.kind === 'quiet' || this.kind === 'break') ? (this.lull ?? 0) + dt : Math.max(0, (this.lull ?? 0) - 3 * dt)
    if (this.lull > 75 && this.hist.length > 90) { const now = this.hist.slice(-80), dl = Math.min(0, quant(now, 0, .5) - quant(this.hist.slice(0, -80), 0, .5)), db = Math.min(0, quant(now, 1, .85) - this.lowHi)
      if (Math.abs(db - dl) < 6) { this.shift(dl, db, this.hist.length - 80); this.moved = { dl, db, at: t, n: 0 }; this.lull = 0 }       // 低音も全体も同じだけ下がった: 音量
      else if (this.out > 90 && this.e > .35 && this.build < .1) { this.thin = true; this.shift(0, db, this.hist.length - 80); this.lull = 0 } }                // 低音だけ無い: そういう曲
    // 元の大きさに戻ったら、ずらした分も戻す(静かな部分を音量の変化と取り違えた時も、ここで直る)
    if (this.moved) { const b = this.moved; b.n = this.avg3 > this.hi - .5 * b.dl ? b.n + dt : 0; if (b.n > 2) { this.shift(-b.dl, -b.db, t - b.at > 90 ? this.hist.length : Math.max(0, this.hist.length - Math.floor((t - b.at) * 2) - 80)); this.moved = null } }
    const n = clamp((f.loud - this.lo) / (this.hi - this.lo))
    this.e = ema(this.e, f.signal ? n : 0, dt, n > this.e ? .9 : 2.2)
    this.fast = Math.max(f.loud, this.fast - 26 * dt); this.avg3 = ema(this.avg3, f.loud, dt, 3); this.avg12 = ema(this.avg12 ?? f.loud, f.loud, dt, 8)
    this.low = Math.max(f.low, this.low - 26 * dt); this.lowSlow = ema(this.lowSlow, this.low, dt, .5)
    this.midEnv = Math.max(f.mid, this.midEnv - 26 * dt); this.hFast = ema(this.hFast, f.high, dt, 1); this.hSlow = ema(this.hSlow, f.high, dt, 7)
    // 低音の有無。切る判定は遅く、入る判定は速い。
    if (this.bass) { this.offFor = this.lowSlow < this.lowHi - 11 ? this.offFor + dt : 0; if (this.offFor > 1.1) { this.bass = false; this.out = 1.1; this.outLow = this.lowSlow; this.midOut = [this.midEnv, this.hFast] } }
    else { this.out += dt; this.outLow = ema(this.outLow ?? f.low, Math.min(f.low, this.lowHi - 6), dt, 1.5); this.midOut = [ema(this.midOut[0], this.midEnv, dt, 8), ema(this.midOut[1], this.hFast, dt, 8)]
      if (this.low > this.lowHi - 6) { this.inFor = (this.inFor || 0) + dt } else this.inFor = 0
      if (this.inFor > .06) { this.bass = true; this.offFor = 0; const rise = this.low - this.outLow, jump = this.fast - this.avg3
        if (this.out > 3.5) ev.drop = mix(.35, 1, smooth(this.out, 3, 14)) * smooth(rise, 8, 18) * mix(.75, 1, smooth(jump, 0, 4)) * smooth(this.fast, this.hi - 9, this.hi - 3)
        if (ev.drop) { const wide = Math.max(smooth(Math.max(this.midEnv - this.midOut[0], f.high - this.midOut[1]), 1, 3.5), smooth(this.build, .3, .6)); if (wide < .5 && ev.drop > .45) { ev.back = ev.drop; ev.drop = .4 } } // 低音だけ戻った: 山場にせず、短く持ち上げる
        this.out = 0 } }
    if (this.thin && this.bass && this.low > this.lowHi + 8) { this.thinFor = (this.thinFor ?? 0) + dt; if (this.thinFor > .06) { this.lowHi = this.low - 1; this.thin = false; this.thinFor = 0; ev.drop = .7 } }
    const rising = smooth(this.hFast - this.hSlow, 1, 5)
    this.build = Math.max(this.bass ? 0 : rising, (this.build ?? 0) - dt / 8) // 直前の盛り上げ。8秒で忘れる
    this.tension = ema(this.tension, this.bass ? 0 : clamp(.25 * smooth(this.out, 3, 12) + .75 * rising), dt, this.bass ? .3 : 1.5)
    // 曲の変わり目: 音色の長短の平均の差
    const v = [f.low - f.loud, f.mid - f.loud, f.high - f.loud]
    if (!this.long) { this.long = v.slice(); this.short = v.slice() }
    if (f.signal && this.bass) for (let i = 0; i < 3; i++) { this.short[i] = ema(this.short[i], v[i], dt, 8); this.long[i] = ema(this.long[i], v[i], dt, 70) }
    const d = Math.hypot(...this.short.map((x, i) => x - this.long[i])); if (this.bass) this.far = d > 5 ? this.far + dt : 0
    if (this.far > 8 && t - this.lastTrack > 150) { ev.track = true; this.lastTrack = t; this.long = this.short.slice(); this.far = 0 }
    if (ev.drop) { if (t - (this.lastDrop ?? -99) < 45) ev.drop *= .5; else if (ev.drop > .45) this.lastDrop = t } // 山場の連発を防ぐ
    if (ev.drop > .45) this.peakUntil = t + mix(24, 48, ev.drop)
    this.quietFor = this.e < .22 ? this.quietFor + dt : 0
    const want = !f.signal ? 'idle' : t < this.peakUntil && this.bass ? 'peak' : !this.bass && this.tension > .5 ? 'build' : !this.bass && this.out > 2.5 ? 'break' : this.quietFor > 3 ? 'quiet' : this.strong ? 'drive' : 'groove'
    if (want !== this.kind && (want === 'peak' || t - this.since > (want === 'idle' ? 1 : want === 'drive' || (want === 'groove' && this.kind === 'drive') ? 12 : 4))) { ev.section = [this.kind, want]; this.kind = want; this.since = t }
    this.flatFor = this.kind === 'groove' || this.kind === 'drive' ? (this.flatFor ?? 0) + dt : 0
    this.mood = [clamp((this.long[2] - this.long[0] + 26) / 24), clamp(this.e)]
    return ev
  }
}

// ---- 拍時計 ---- BeatGrid は位相と周期だけを教える。拍の番号はここで進め、決して飛ばさない。
// 143BPMより速いと、毎拍の明暗は「毎秒3回+いつでも消灯」に収まらない。そこから上は2拍に1回にする(137まで戻らない)
class BeatClock {
  constructor() { this.K = 0; this.P = 500; this.half = 1; this.at = null }   // K: 振り付けの拍。half=2 なら2拍で1進む
  step(g, at) {
    const dt = this.at === null ? 0 : clamp(at - this.at, 0, 100); this.at = at
    if (g) { this.P = g.period_ms; const bpm = 60000 / this.P; if (bpm > 143) this.half = 2; else if (bpm < 137) this.half = 1 }
    const adv = dt / (this.P * this.half); let fix = 0
    if (g && g.confidence > 0) { const phi = (at - g.anchor_ms) / g.period_ms, x = phi - this.K * this.half, e = (x - Math.round(x)) / this.half; fix = clamp(e * (1 - Math.exp(-dt / 150)), -.6 * adv, 3 * adv) }
    this.K += adv + fix; return this.K }
  bar(g) { // 小節の中の拍 0..4 (小数)。分からなければ null
    if (!g || g.downbeat === null || g.downbeat === undefined) return null; const b = (this.at - g.anchor_ms) / g.period_ms + g.downbeat; return ((b % 4) + 4) % 4 }
  origin(g) { // 新しい振り付けを小節の頭(不明なら近い拍)から始めるための、K に足す量
    const b = this.bar(g), n = 4 / this.half; if (b === null) return -Math.round(this.K); const want = b / this.half, m = want - this.K; return Math.round(m * this.half) / this.half - n * Math.round((this.K + Math.round(m * this.half) / this.half - want) / n) - 0 }
}

// ---- 振り付け ----  k: 拍(または自由時計)の位置, bar: 小節内の位置
const wave = x => .5 - .5 * Math.cos(2 * Math.PI * x), hit = (k, d) => { const p = k - Math.floor(k); return p < .12 ? Math.sin(p / .12 * Math.PI / 2) : Math.exp(-(p - .12) * d) * clamp((1 - p) * 8) }
const noise = (x, y) => .5 + .25 * (Math.sin(x * 1.7 + y * 2.3) + Math.sin(x * .73 - y * 3.1 + 1.9))
// 灯: {strip, i(同じ種類の中の順), n(同じ種類の数), all(全体の順), N}。戻り値 [強さ0..1, 地→主 0..1, 差し色 0..1]
const LOOKS = {
  drift: { name: '漂う', in: ['idle', 'quiet', 'break', 'groove'], beat: 0, f: (L, k, s) => [.45 + .55 * noise(s.t / 7, L.all * 1.3), noise(s.t / 11 + 4, L.all * .9), 0] },
  rest: { name: '余白', in: ['quiet', 'break'], beat: 0, f: (L, k, s) => { const p = s.t / 9 % L.N, d = Math.min(Math.abs(p - L.all), L.N - Math.abs(p - L.all)); return [.10 + .9 * smooth(1.1 - d, 0, 1), .35 + .5 * smooth(1.1 - d, 0, 1), 0] } },
  tide: { name: '満ち引き', in: ['groove', 'break', 'drive'], beat: 0, f: (L, k, s) => { const u = .35 * s.swell + .65 * wave(s.t / 6.5); return L.strip ? [.20 + .75 * u, .15 + .3 * u, 0] : [.90 - .68 * u * (.7 + .3 * (L.i % 2)), .55 + .4 * noise(s.t / 9, L.i), 0] } },
  pass: { name: '受け渡し', in: ['groove', 'drive'], beat: 1, f: (L, k, s) => { if (L.strip) return [.40 + .12 * wave(k / 8), .1, 0]; const n = Math.max(2, L.n), u = k / 2, p = ((Math.floor(u) + smooth(u % 1, .7, 1)) % n + n) % n, d = Math.min(Math.abs(p - L.i), n - Math.abs(p - L.i)); return [.22 + .78 * smooth(1 - d, 0, 1), .6 + .4 * (1 - d), L.n > 2 && L.i === s.pick % L.n && s.accent ? .85 : 0] } },
  swap: { name: '入れ替え', in: ['groove', 'break', 'drive'], beat: 1, f: (L, k, s) => { const u = k / 8, side = (Math.floor(u) + smooth(u % 1, .82, 1)); const a = .5 - .5 * Math.cos(Math.PI * (side + (L.all % 2))); return [.30 + .56 * a + .10 * hit(k / 2, 2), a, 0] } },
  heart: { name: '鼓動', in: ['drive', 'groove', 'peak'], beat: 1, f: (L, k, s) => L.strip || (L.none && L.i === 0) ? [.16 + .84 * hit(k, 3.2), .25, 0] : [.46 + .15 * wave(k / 16 + L.i / L.n), .85, L.i === s.pick % L.n && s.accent ? .9 : 0] },
  call: { name: '掛け合い', in: ['drive', 'peak'], beat: 1, f: (L, k, s) => { const u = (k / 4) % 1, on = L.strip || (L.none && L.i % 2 === 0) ? u < .5 : u >= .5, v = on ? hit(k, 2) : 0; return [.26 + .5 * v + (on ? .2 : 0), L.strip ? .1 : .9, 0] } },
  full: { name: '全景', in: ['peak'], beat: 1, f: (L, k, s) => { const h = hit(k, 3), a = Math.floor(k / 4) % Math.max(1, L.n); return [.28 + .72 * h, L.strip ? .3 : .75, !L.strip && L.n > 1 && L.i === a ? .95 : 0] } },
  rise: { name: 'せり上がり', in: ['build'], beat: 0, f: (L, k, s) => [.30 + .35 * s.tension + .12 * noise(s.t / 3, L.all * 2), mix(.2, .95, s.tension), 0] },
}
const LEVEL = { idle: .07, quiet: .11, break: .17, build: .26, groove: .38, drive: .56, peak: 1 }

class Conductor {
  constructor(lamps, seed = 7, noiseFloor = null) {
    const S = lamps.filter(l => l.strip), B = lamps.filter(l => !l.strip).sort((a, b) => a.x - b.x)
    const order = lamps.slice().sort((a, b) => a.x - b.x)
    this.lamps = lamps.map(l => ({ ...l, none: !S.length, i: (l.strip ? S : B).indexOf(l), n: (l.strip ? S : B).length, all: order.indexOf(l), N: lamps.length }))
    this.sec = new Section(noiseFloor); this.clock = new BeatClock(); this.off = 0; this.prevOff = 0; this.lastAt = null; this.waveAt = null; this.lift = 0; this.lastBar = null; this.seed = seed; this.t = 0; this.free = 0; this.w = 0; this.swell = 0; this.pal = PALETTES[11]; this.palFrom = this.pal; this.palT = 1; this.palDur = 1; this.palHist = ['candle']; this.palAt = 0
    this.look = 'drift'; this.prev = 'drift'; this.lookAt = 0; this.x = 1; this.xDur = 2; this.lookHist = []; this.dwell = 30; this.level = .05; this.fatigue = 0; this.out = lamps.map(() => [0, 0, 0]); this.pick = 0; this.accent = false; this.keep = false; this.bias = 1; this.manualUntil = -1; this.lastBeat = 0; this.bloom = 0; this.log = [] }
  rnd() { this.seed = (this.seed * 16807) % 2147483647; return this.seed / 2147483647 }
  choosePalette(dur, why) {
    const m = this.sec.mood || [.5, .3]
    const cand = PALETTES.filter(p => !this.palHist.slice(-5).includes(p.id)).map(p => [Math.hypot(p.mood[0] - m[0], p.mood[1] - m[1]) + .5 * this.rnd() + (Math.abs(((p.c[0][0] - this.pal.c[0][0] + 540) % 360) - 180) < 40 ? .4 : 0), p]).sort((a, b) => a[0] - b[0])
    this.palFrom = this.pal; this.pal = cand[0][1]; this.palT = 0; this.palDur = dur; this.palHist.push(this.pal.id); this.palAt = this.t; this.log.push([this.t, 'palette', this.pal.name, why]) }
  chooseLook(kind, dur, why) {
    const cand = Object.entries(LOOKS).filter(([id, l]) => l.in.includes(kind) && (this.w > .35 || !l.beat || kind === 'peak')).map(([id]) => { const r = this.lookHist.slice(-4).lastIndexOf(id); return [(id === this.look ? 3 : 0) + (r < 0 ? 0 : .5 + r * .4) + this.rnd() + (kind === 'peak' && id !== 'full' ? .8 : 0), id] }).sort((a, b) => a[0] - b[0])
    const id = cand[0][1]; this.lookAt = this.t; this.dwell = mix(28, 64, this.rnd()); if (id === this.look) return
    this.enter(id, dur); this.lookHist.push(id); this.log.push([this.t, 'look', LOOKS[id].name, why]) }
  enter(id, dur) { this.snap = this.x < 1 ? this.val : null; this.prev = this.look; this.prevOff = this.off; this.look = id; this.off = this.clock.origin(this.grid); this.x = 0; this.xDur = dur }
  // 段階0.5「光り方を試す」: 流れに関係なく、1つの光り方を決めた明るさで続ける
  audition(id, level, paletteId) { this.keep = true; this.look = this.prev = id; this.x = 1; this.w = 1; this.fixed = this.level = level; if (paletteId) { this.pal = this.palFrom = PALETTES.find(p => p.id === paletteId); this.palT = 1 } }
  // ---- 保険の操作 ----
  next() { this.keep = false; this.manualUntil = -1; this.chooseLook(this.sec.kind, 1.2, 'hand'); this.choosePalette(2.5, 'hand') }
  manual(id) { this.manualUntil = this.t + 120; this.enter(id, .4); this.lookAt = this.t; this.log.push([this.t, 'look', LOOKS[id].name, 'hand']) }
  step(f, at = f.at_ms) { // at: 灯に届く時刻(ms)。拍の位相だけがこれを使う
    const dt = this.lastAt === null ? .02 : clamp((f.at_ms - this.lastAt) / 1000, 0, .1); this.lastAt = f.at_ms
    this.t += dt; const g = this.grid = f.grid, K = this.clock.step(g, at), ev = this.sec.step(f, dt), kind = this.sec.kind
    // 拍を信じる度合い。上げるのは遅く、下げるのは速い。
    const trust = smooth(g ? g.confidence : 0, .72, .9); this.w = ema(this.w, trust, dt, trust > this.w ? 1.6 : .5)
    this.free += dt / 2.6; const k = K + this.off, kp = K + this.prevOff
    const s0 = clamp((this.sec.low - (this.sec.lowHi - 16)) / 16); this.swell = ema(this.swell, s0, dt, s0 > this.swell ? .8 : 2)
    const bar = this.clock.bar(g), boundary = this.w > .4 && bar !== null ? this.lastBar !== null && bar < this.lastBar - 2 : true; this.lastBar = bar
    const auto = !this.keep && this.t > this.manualUntil // 続ける・手で出す間は振り付けと配色を替えない。明るさの流れは続く
    if (ev.back) this.lift = 1
    if (!auto) { if (ev.drop > .45) this.bloom = ev.drop }
    else if (ev.drop > .45) { this.chooseLook('peak', .14, 'drop'); this.bloom = ev.drop; if (this.t - this.palAt > 150) this.choosePalette(.25, 'drop') }
    else if (ev.section && !LOOKS[this.look].in.includes(kind)) this.chooseLook(kind, kind === 'groove' || kind === 'drive' ? 1.2 : 3, kind)
    else if (this.t - this.lookAt > this.dwell && boundary) { this.chooseLook(kind, 2, 'time'); this.pick = Math.floor(this.rnd() * 99); this.accent = kind !== 'quiet' && this.rnd() < .45 }
    if (!auto) {} else if (ev.track) this.choosePalette(14, 'track'); else if (this.t - this.palAt > 330 && kind !== 'peak') this.choosePalette(40, 'time')
    // 疲れ: 強い時間が続くほど天井を下げる
    this.fatigue = ema(this.fatigue, kind === 'peak' || kind === 'drive' ? 1 : 0, dt, kind === 'peak' || kind === 'drive' ? 150 : 70)
    // 平坦な曲が続いたら、時間で波を作る: 210秒ごとに、上げる32秒、引く16秒
    if (this.sec.flatFor < .1) this.waveAt = null
    if (this.waveAt === null && this.sec.flatFor > 210 && boundary) { this.waveAt = this.t; if (auto) this.chooseLook(kind, 2, 'wave') }
    let swell2 = 1; if (this.waveAt !== null) { const u = this.t - this.waveAt; swell2 = u < 32 ? 1.5 : u < 48 ? .65 : 1; if (u > 48 + 162 && boundary) { this.waveAt = this.t; if (auto) this.chooseLook(kind, 2, 'wave') } }
    this.lift = ema(this.lift, 0, dt, 8); this.bloom = ema(this.bloom, 0, dt, 5)
    let target = LEVEL[kind] * mix(.85, 1.1, this.sec.e) * (1 - .32 * this.fatigue * (kind === 'peak' ? .5 : 1)); if (kind === 'peak') target *= mix(.62, 1, smooth(this.bloom, 0, .5)); if (kind === 'drive') target = Math.max(target, 1.3 * LEVEL.groove * mix(.85, 1.1, this.sec.e)); target = Math.min(1, target * this.bias * swell2 * (1 + .35 * this.lift))
    this.level = ema(this.level, target, dt, ev.drop > .45 || (kind === 'peak' && target > this.level) ? .09 : target > this.level ? 1.4 : 2.2)
    if (this.fixed !== undefined) this.level = this.fixed
    this.x = clamp(this.x + dt / this.xDur); this.palT = clamp(this.palT + dt / this.palDur)
    const st = { t: this.t, swell: this.swell, tension: this.sec.tension, pick: this.pick, accent: this.accent }, X = smooth(this.x, 0, 1), PT = smooth(this.palT, 0, 1)
    const cols = [0, 1, 2].map(i => { const a = tint(this.palFrom.c[i]), b = tint(this.pal.c[i]); return a.map((v, j) => mix(v, b[j], PT)) })
    const val = []; this.frame = this.lamps.map((L, i) => {
      const at = (id, k) => { const lk = LOOKS[id], b = lk.f(L, lk.beat ? k : this.free, st); if (!lk.beat || this.w > .995) return b; const q = lk.f(L, this.free, st); return b.map((v, j) => mix(j ? q[j] : .5 + (q[j] - .5) * .55, v, this.w)) }
      const a = this.snap ? this.snap[i] : at(this.prev, kp), b = at(this.look, k), v = val[i] = a.map((x, j) => mix(x, b[j], X)), c = cols[0].map((x, j) => mix(mix(x, cols[1][j], v[1]), cols[2][j], v[2]))
      const y = clamp(this.level * v[0]), warm = smooth(.05 - y, 0, .05) * .5, w0 = tint([60, .12])
      const lin = c.map((x, j) => mix(x, w0[j], warm) * y), o = this.out[i]
      return this.out[i] = o.map((p, j) => ema(p, lin[j], dt, lin[j] > p ? .035 : .07)) }); this.val = val // 灯具より速い変化を作らない
    return this.frame }
}

// ---- 点滅の数え方 (灯ごと・全体平均)。小さい明るさでも相対変化で数える ----
class Flash { constructor() { this.lo = this.hi = 0; this.dir = 0; this.edge = false; this.done = [] }
  push(t, v) { this.done = this.done.filter(x => t - x < 1); const big = (a, b) => b - a > .02 && (b - a) / b > .25
    if (this.dir !== 1 && big(this.lo, v)) { if (this.edge) this.done.push(t); this.edge = !this.edge; this.dir = 1; this.lo = this.hi = v }
    else if (this.dir !== -1 && big(v, this.hi)) { if (this.edge) this.done.push(t); this.edge = !this.edge; this.dir = -1; this.lo = this.hi = v }
    else { this.lo = Math.min(this.lo, v); this.hi = Math.max(this.hi, v) } return this.done.length } }
// 旧い評価用の入力(連続した拍番号)を契約の形に直す
function heard(f) { const g = f.grid; return { at_ms: f.t * 1000, low: f.low, mid: f.mid, high: f.high, loud: f.loud, signal: f.signal, grid: g && g.conf > 0 && g.bpm > 0 ? { period_ms: 60000 / g.bpm, anchor_ms: f.t * 1000 - (g.beat - Math.floor(g.beat)) * 60000 / g.bpm, downbeat: g.bar == null ? null : ((Math.floor(g.beat) % 4) + 4) % 4, confidence: g.conf } : null } }
root.Huebeat = { heard, BeatClock, Conductor, Section, Flash, LOOKS, PALETTES, LEVEL, tint, clamp, mix, smooth }
if (typeof module !== 'undefined') module.exports = root.Huebeat
})(typeof globalThis !== 'undefined' ? globalThis : this)
