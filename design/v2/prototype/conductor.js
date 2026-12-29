// huebeat v2 自動演出の試作。DESIGN.md の値を確かめるための参考実装で、製品コードではない。
// 入力: Heard {at_ms, low, mid, high, loud(dBFS), signal, hits: [低,中,高] それぞれ {at_ms, strength(0..1)}, grid: null | {period_ms, anchor_ms, downbeat: null|0..3, confidence}} と output_at_ms
// hits は帯域ごとの最後の立ち上がり(onset.js)。at_ms が変わったら新しい立ち上がり。動き方 cue は 'beat'(拍に合わせる) か 'sound'(音に反応)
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

// ---- 無音の門 ---- 音が止まったら1.7秒で真っ暗。戻ったら最初の音で開く。曲が来る前だけ小さな灯を保つ
const GATE = { hold: .35, fade: 1.35, steady: 4.5, under: 25 }
class Gate {
  constructor(noiseFloor = null) { this.floor = Math.max(-60, noiseFloor === null ? -60 : noiseFloor + 6); this.open = false; this.ever = false; this.calm = 9; this.air = 1; this.music = null; this.hist = []; this.loudFor = 0; this.shut = 0; this.woke = false }
  step(f, dt, fresh) {
    this.hist.push([f.loud, f.mid, f.high]); if (this.hist.length > 30) this.hist.shift()
    const range = i => { let a = 1e9, b = -1e9; for (const x of this.hist) { a = Math.min(a, x[i]); b = Math.max(b, x[i]) } return b - a }
    // 一定の強さが0.6秒続き、今夜の曲よりずっと小さい音は、ノイズかハム
    const low = this.music === null ? -45 : this.music - GATE.under, steady = this.hist.length === 30 && f.loud < low && range(0) < GATE.steady && range(1) < 4 && range(2) < 4
    const none = !f.signal || f.loud < this.floor; this.faint = none || steady
    this.calm = this.faint ? Math.max(this.calm + dt, steady && !none ? .6 : 0) : 0; this.loudFor = this.faint ? 0 : this.loudFor + dt; this.woke = false
    if (this.open) { if (this.calm > GATE.hold + GATE.fade) { this.open = false; this.shut = 0 } }
    else { this.shut += dt; if (this.loudFor > (f.loud > low + (this.ever ? 0 : 10) || (fresh && f.loud > low) ? 0 : f.loud > low ? .3 : this.ever ? 1 : 3)) { this.open = this.ever = this.woke = true } }
    if (!this.faint && this.open) this.music = ema(this.music ?? f.loud, f.loud, dt, f.loud > (this.music ?? f.loud) ? 5 : 120)
    this.air = this.open ? 1 - smooth(this.calm, GATE.hold, GATE.hold + GATE.fade) : this.ever ? 0 : 1
    return !this.faint && this.open }
}

// ---- 曲の流れ ----
const quant = (rows, i, p) => { const s = rows.map(x => x[i]).sort((x, y) => x - y); return s[Math.floor(p * (s.length - 1))] }
const APART = 4 // 秒。門が閉じてからこれより長い無音(鳴り止んでから約5.7秒)だけ、曲の流れを初めからにする
const EVENLY = 4.5 // dB。音量を下げた時の、低中高の下がり方の差はこれより小さい
// 曲の強弱を、判定の区切りを待たずに明るさへ掛ける。env: 打と打の間で下がらない強さ。top: 今夜(10分)の強い所の env。その差(dB)が from を超えた分だけ、per dBごとに1/10へ
// peak: 山場は、さらにこれだけ小さくても明るいまま(2回目のドロップが1回目より小さい曲)
// hold: 低音と全体の釣り合いがふつうの間は、ここより暗くしない。曲の中のブレイクは低音が抜け、音量を下げた時や録音の小さい曲は低音が残る
const DIM = { from: 5, per: 14, least: .12, peak: 6, hold: .7, near: 1.5, reach: 8, still: 12, stay: 20, up: 3, follow: 12, down: 12, fall: .5, rise: .4, drop: .09, calm: 8, bulb: .5, woke: .6 }
// 山場の見分け。低音が戻った、または一段強くなった瞬間(入り)は、山場かどうかを決めずに強く光らせ(ev.hit)、trial 秒のあいだ山場と同じ明るさで待つ
// 入り: 低音が hole 秒途切れてから戻った、または直前 span 秒の一番強い所より low/loud dB 強くなった。低音と全体は同じコマで越えなくてよく、join 秒の中でそれぞれ越えればよい。比べる相手には late 秒より新しい音を入れない(今の入り自身の立ち上がりと比べて、打ち消さないため)
// apart 秒は続けて数えない。ただし、低音が gap 秒以上途切れて戻ったか、span 秒の中のどこよりも強くなった時で、前の入りが弱く終わった(光らなかった、続く音が弱かった)か調べ終わっていれば、anew 秒で次を数え、前の光を引き継ぐ。ドロップの数秒前の弱い低音や、直前の一発で、本物を待たせない
// 山場にするのは、強さ(1秒の平均)が最近の強い所から near dB 以内で、次のどちらか:
//  (1) 直前に低音が gap 秒以上途切れていた。rise dB 以上強くなったなら hole 秒でよい(1回目の山場)
//  (2) この曲で、この強さとこの鳴り方(中高の割合の差が tone dB 以内)をもう same 秒以上聞いていて、直前 back 秒のうち rest 秒以上はそれより弱かった(2回目からの山場。溜めが無くても分かる)
// どちらも、曲が始まって age 秒を過ぎてから。最初の低音の入りを山場にしない。曲の始まりは、音が mute 秒完全に切れた所。ただし、溜め(tension)が tense を超えたまま切れた時は、ドロップの前の間とみなす。重ねてつないだ時は分からない
// どちらでもない一段目の盛り上がりや、最初の低音の入りは「力強く」。前の山場から soon 秒は、それより over dB 以上強くなければ山場にしない。again 秒までは、それと同じくらい(under dB 以内)なら山場にする
// resume: 山場の途中で低音が抜けて(DJが切って)、この秒数のうちに by dB 以内の強さで戻ったら、ほかの手がかりを見ずに山場へ戻す
// going: 直前 look 秒のうち、これ以上強い所が続いていたら、その中の短い抜きとみなし (1) を使わない
// 光らせるのは、入りから prompt 秒(2つ目は doubt が2以上の時)のうちに音が最近の強い所 hi へ近づき(faint: hi との差dB。まん中で半分)、前の光から fill 秒たったか、強くなったか gap 秒途切れていて calm 秒(手前が hi より soft dB 以上静かか、前の入りが空振りでなく低音が void 秒以上途切れていたら apart 秒)たっている時
// doubt: 前の入りが空振り(光っただけで続かなかった、または疑って光らせなかった)で、それから vain 秒たっていない。静かな所に一発だけの音が並ぶ時に、何度も光らせないため。入りからの平均を、同じく平均で測った強い所 crest と比べ、sure[0] 秒で held[0] dB 以内なら光らせる
//  2回以上続いたら、sure[0] 秒で held[1] dB 以内(すぐ分かるほど強い)か、sure[1] 秒で held[2] dB 以内(長く続く)の時だけ。前の光の引き継ぎも、それまで待つ。瞬間の強さで測った hi とは比べない(強弱の波が大きい曲では、本物でも平均が4〜5dB低い)。山場の途中では、手前が静かでも calm 秒あける
// 待つ間の明るさは、音が弱くなれば sink 秒で引く。early 秒たって平均が強い所より short dB 以上小さければ、待たずに下ろす。弱い低音の戻りは、音の強さに見合った明るさのまま
// 山場の明るさは full 秒は弱めず、stay 秒までに力強くと同じ明るさへ少しずつ下ろす。山場の途中の入りは、renew 秒たっているか over dB 以上強い時だけ、数え直す
const PEAK = { mute: .8, tense: .5, hole: .75, deep: 10, span: 6, late: .31, join: .21, low: 3.5, loud: .5, apart: 5, fill: 20, calm: 10, soft: 4, void: 3, faint: [-7, -3], sink: 1.2, anew: 1, resume: 20, renew: 20, prompt: [.6, 1.3], vain: 9, sure: [.36, .8], held: [3, .5, 2], early: 1.2, short: 3.5, trial: 3.5, near: 3, same: 8, tone: 3, by: 2, back: 8, rest: 5, thin: 9, age: 40, gap: 1.15, look: 40, going: 29, rise: 2, again: 45, soon: 8, over: 1.4, under: -1, full: 28, stay: 38 }
const db = x => 10 * Math.log10(x + 1e-10)
class Section {
  constructor() { this.t = 0; this.hist = []; this.next = 0; this.lo = -34; this.hi = -14; this.lowHi = -16; this.e = .3; this.fast = -40; this.avg3 = -40; this.low = -60; this.lowSlow = -60
    this.bass = true; this.out = 0; this.offFor = 0; this.tension = 0; this.hSlow = -50; this.hFast = -50; this.kind = 'quiet'; this.since = 0; this.peakUntil = -1; this.power = 0; this.topAt = this.cutAt = -99; this.last = null; this.long = null; this.short = null; this.far = 0; this.lastTrack = 0; this.quietFor = 0; this.heat = .5; this.relHi = -3; this.env = -40; this.lenv = -60; this.pw = 1e-4; this.rec = []; this.hole = this.back = this.mute = 0; this.pm = this.ph = 1e-6; this.songAt = 0; this.lastLit = -99; this.lastHit = -99; this.trial = this.verdict = null; this.lastDrop = -99; this.lastLev = 0; this.top = null; this.base = null; this.dim = 1; this.stillFor = 0 }
  rank(m) { return this.hist.reduce((a, x) => a + clamp(.5 + (m - x[2]) / 6), 0) / this.hist.length } // 今夜(10分)の中での強さ 0..1。3dB以内の差は少しだけ効く
  shift(dl, db, upto) { const H = this.hist; for (const x of H.slice(0, upto)) { x[0] += dl; x[2] += dl; x[5] += dl; x[6] += dl; x[1] += db; x[7] += db }
    if (this.top !== null) this.top = quant(H, 5, .9)
    this.hi = quant(H, 0, .95); this.lo = Math.min(quant(H, 0, .08), this.hi - 9); this.lowHi = quant(db < 0 ? H.slice(-80) : H, 1, .85); if (!this.bass) { this.bass = true; this.out = this.offFor = this.inFor = 0 } }
  step(f, dt) {
    this.t += dt; const t = this.t, ev = {} // f.signal は門が決める。音が無い間は時間だけ進め、曲の記憶は止めておく
    if (!f.signal) { this.hole += dt; this.back = 0; this.mute = f.loud < -60 ? this.mute + dt : 0; if (this.mute > PEAK.mute) { this.trial = null; if (this.tension < PEAK.tense) this.songAt = t } if (f.closed && this.kind !== 'idle') { ev.section = [this.kind, 'idle']; this.kind = 'idle'; this.since = t; this.peakUntil = -1; this.trial = null; this.power = 0 } return ev }
    if (f.woke) { this.bass = true; this.out = this.offFor = this.inFor = this.quietFor = 0; this.e = .4; this.low = this.lowSlow = f.low; this.avg3 = this.fast = this.avg12 = this.env = f.loud; this.lenv = f.low; this.pw = 10 ** (f.loud / 10); this.rec = []; this.hole = 0; this.songAt = this.lastHit = this.lastLit = t; this.trial = null; this.kind = 'groove'; this.since = t; ev.section = ['idle', 'groove'] } // 無音明けを、低音が戻った山場と取り違えない
    this.env = Math.max(f.loud, this.env - DIM.down * dt); this.lenv = Math.max(f.low, this.lenv - DIM.down * dt); this.pw = ema(this.pw, 10 ** (f.loud / 10), dt, .5); this.pm = ema(this.pm, 10 ** (f.mid / 10), dt, 1); this.ph = ema(this.ph, 10 ** (f.high / 10), dt, 1)
    {
      if (t >= this.next) { this.next = t + .5; this.hist.push([f.loud, f.low, this.avg12 ?? f.loud, f.mid, f.high, this.env, db(this.pw), this.lenv, t, db(this.pm / this.pw), db(this.ph / this.pw)]); if (this.hist.length > 1200) this.hist.shift()
        if (this.hist.length > 40 && this.hist.length % 4 === 0) { const q = (i, p) => { const a = this.hist.map(x => x[i]).sort((x, y) => x - y); return a[Math.floor(p * (a.length - 1))] }
          const hi = q(0, .95), lo = Math.min(q(0, .08), hi - 9); this.hi = ema(this.hi, hi, 2, 12); this.lo = ema(this.lo, lo, 2, 12); this.lowHi = ema(this.lowHi, q(1, .85), 2, 8); this.top = ema(this.top ?? q(5, .9), q(5, .9), 2, 12); const rel = this.hist.map(x => x[1] - x[0]).sort((x, y) => x - y); this.relHi = rel[Math.floor(.85 * (rel.length - 1))] }
        this.heat = this.hist.length < 60 ? .5 : this.rank(this.avg3); this.strong = this.strong ? this.heat > .45 : this.heat > .58 }
    }
    // 低音と全体の釣り合いはふつうなのに小さい音が続き、低中高がそろって下がった: 音量を下げた。過去の側をずらして、今の音をふつうとみなす。ばらばらに下がったのは弱い曲や場面なので、ずらさない。拍の確信は使わない
    const full = this.lowSlow - this.avg3 > this.relHi - 5
    this.lull = f.signal && full && (this.kind === 'quiet' || this.kind === 'break' || this.heat < .22) ? (this.lull ?? 0) + dt : Math.max(0, (this.lull ?? 0) - 3 * dt)
    if (this.lull > 25 && this.hist.length > 90) { const now = this.hist.slice(-50), dl = quant(now, 0, .5) - quant(this.hist.slice(0, -50), 0, .5), db = Math.min(0, quant(now, 1, .85) - this.lowHi)
      const down = [1, 3, 4].map(i => quant(now, i, .5) - quant(this.hist.slice(0, -50), i, .5)) // 低・中・高の中央の変化
      this.lull = 0; if (dl < -3 && Math.abs(db - dl) < 6 && Math.max(...down) - Math.min(...down) < EVENLY) { this.shift(dl, db, this.hist.length - 50); this.moved = { dl, db, at: t - 25, n: 0 } } }
    // 低音だけ無い時間が長い: そういう曲
    if (!this.bass && this.out > 90 && this.e > .35 && this.build < .1 && !this.thin) { this.thin = true; this.shift(0, Math.min(0, quant(this.hist.slice(-80), 1, .85) - this.lowHi), this.hist.length - 80) }
    // 元の大きさに戻ったら、ずらした分も戻す(静かな部分を音量の変化と取り違えた時も、ここで直る)
    if (this.moved) { const b = this.moved; b.n = this.avg3 > this.hi - .5 * b.dl ? b.n + dt : 0; if (b.n > 2) { this.shift(-b.dl, -b.db, t - b.at > 90 ? this.hist.length : Math.max(0, this.hist.length - Math.floor((t - b.at) * 2))); this.moved = null } }
    const n = clamp((f.loud - this.lo) / (this.hi - this.lo))
    this.e = ema(this.e, f.signal ? n : 0, dt, n > this.e ? .9 : 2.2)
    this.fast = Math.max(f.loud, this.fast - 26 * dt); this.avg3 = ema(this.avg3, f.loud, dt, 3); this.avg12 = ema(this.avg12 ?? f.loud, f.loud, dt, 8)
    this.low = Math.max(f.low, this.low - 26 * dt); this.lowSlow = ema(this.lowSlow, this.low, dt, .5)
    this.hFast = ema(this.hFast, f.high, dt, 1); this.hSlow = ema(this.hSlow, f.high, dt, 7)
    // 比べる相手 base は、低音が鳴っている間の強さ。低音のある所だけで動くので、音量を下げた曲には十数秒で追いつき、ブレイクの間は止まったまま(長く続いても慣れない)
    const bassy = smooth(this.lowSlow - this.avg3, this.relHi - 9, this.relHi - 5)
    // still: 強い所よりこれ以上小さければ、低音があっても静かな場面とみなして止める。それが stay 秒続いたら、音量を下げたとみなして動かす
    const deep = this.top !== null && this.top - this.env >= DIM.still
    this.stillFor = bassy > .5 && deep ? this.stillFor + dt : Math.max(0, this.stillFor - (deep ? .5 : 2) * dt)
    if (bassy > .5 && (!deep || this.stillFor > DIM.stay)) this.base = ema(this.base ?? this.env, this.env, dt, this.env > (this.base ?? this.env) ? DIM.up : DIM.follow)
    const under = this.top === null ? 0 : Math.max(0, Math.min(this.top, (this.base ?? 0) + DIM.near) - this.env - DIM.from - DIM.peak * mix(.3, 1, bassy) * this.power)
    this.dim = Math.max(DIM.least, 10 ** (-under / DIM.per), DIM.hold * bassy * (1 - smooth(this.top - this.env, DIM.reach, DIM.reach + 6)))
    // 低音の有無。切る判定は遅く、入る判定は速い。
    if (this.bass) { this.offFor = this.lowSlow < this.lowHi - 11 && (this.hist.length < 60 || this.lowSlow - this.avg3 < this.relHi - 5) ? this.offFor + dt : 0; if (this.offFor > 1.1) { this.bass = false; this.out = 1.1; } }
    else { this.out += dt
      if (this.low > this.lowHi - 6) { this.inFor = (this.inFor || 0) + dt } else this.inFor = 0
      this.inRel = this.hist.length > 60 && this.lowSlow - this.avg3 > this.relHi - 4 ? (this.inRel ?? 0) + dt : 0; if (this.inRel > 4) { this.bass = true; this.offFor = this.out = this.inRel = this.inFor = 0 } // 小さいままだが低音は戻っている: 山場にせず続ける
      if (this.inFor > .06) { this.bass = true; this.offFor = this.out = 0 } }
    if (this.thin && this.bass && this.low > this.lowHi + 8) { this.thinFor = (this.thinFor ?? 0) + dt; if (this.thinFor > .06) { this.lowHi = this.low - 1; this.thin = false; this.thinFor = 0 } }
    const rising = smooth(this.hFast - this.hSlow, 1, 5)
    this.build = Math.max(this.bass ? 0 : rising, (this.build ?? 0) - dt / 8) // 直前の盛り上げ。8秒で忘れる
    this.tension = ema(this.tension, this.bass ? 0 : clamp(.25 * smooth(this.out, 3, 12) + .75 * rising), dt, this.bass ? .3 : 1.5)
    // 曲の変わり目: 音色の長短の平均の差
    const v = [f.low - f.loud, f.mid - f.loud, f.high - f.loud]
    if (!this.long) { this.long = v.slice(); this.short = v.slice() }
    if (f.signal && this.bass) for (let i = 0; i < 3; i++) { this.short[i] = ema(this.short[i], v[i], dt, 8); this.long[i] = ema(this.long[i], v[i], dt, 70) }
    const d = Math.hypot(...this.short.map((x, i) => x - this.long[i])); if (this.bass) this.far = d > 5 ? this.far + dt : 0
    if (this.far > 8 && t - this.lastTrack > 180) { ev.track = true; this.lastTrack = t; this.long = this.short.slice(); this.far = 0 }
    if (this.out > 2.5 || this.quietFor > 3) { if (t < this.peakUntil) this.cutAt = t; this.peakUntil = -1 } // 音が引いたら山場は終わり。残り時間で入り直さない
    this.arrive(f, t, dt, ev)
    if (ev.drop) { this.lastDrop = t; this.peakUntil = t + PEAK.stay; this.topAt = t; this.quietFor = 0 }
    // 山場の明るさの強さ。full 秒は1のまま、そこから stay 秒までに力強くと同じ明るさへ、少しずつ下りる
    const lit = !!this.trial?.lit && !this.trial.weak && this.trial.p >= .5; this.power = Math.max(t < this.peakUntil ? 1 - smooth(t - this.topAt, PEAK.full, PEAK.stay) : 0, this.trial?.lit && !this.trial.weak ? smooth(this.trial.p, 0, .6) : 0)
    this.quietFor = this.e < .22 ? this.quietFor + dt : 0
    const want = t < this.peakUntil ? 'peak' : lit ? 'drive' : !this.bass && this.tension > .5 ? 'build' : !this.bass && this.out > 2.5 ? 'break' : this.quietFor > 3 ? 'quiet' : this.strong ? 'drive' : 'groove'
    if (want !== this.kind && (want === 'peak' || lit || t - this.since > (want === 'drive' || (want === 'groove' && this.kind === 'drive') ? 12 : 4))) { ev.section = [this.kind, want]; this.kind = want; this.since = t }
    this.flatFor = this.kind === 'groove' || this.kind === 'drive' ? (this.flatFor ?? 0) + dt : 0
    this.mood = [clamp((this.long[2] - this.long[0] + 26) / 24), clamp(this.e)]
    return ev
  }
  // 今の曲で、at より前の強い所(1秒の平均と低音)。曲が始まったばかりなら、前の曲も入れる
  crest(at) { const old = this.hist.filter(x => x[8] < at).slice(-480), own = old.filter(x => x[8] > this.songAt), now = own.length > 60 ? own : old; return now.length ? [quant(now, 6, .9), quant(now, 7, .9)] : [-100, -100] }
  arrive(f, t, dt, ev) {
    this.mute = 0
    const Q = PEAK, H = this.hist; let r = -100, l = -100, p = 0, m = 0, lo = f.low, up = f.loud // 比べる相手(late 秒より前)と、今の入りの強さ(join 秒の中の一番)
    for (const x of this.rec) { if (x[0] < t - Q.late) { if (x[1] > r) r = x[1]; if (x[2] > l) l = x[2]; p += x[3]; m++ } if (x[0] > t - Q.join) { if (x[1] > lo) lo = x[1]; if (x[2] > up) up = x[2] } }
    const ref = Math.max(r, H.length > 40 ? this.lowHi : -100), full = m > 0 && t - this.rec[0][0] > 1
    this.rec.push([t, f.low, f.loud, 10 ** (f.loud / 10)]); while (this.rec[0][0] < t - Q.span) this.rec.shift()
    const back = this.hole >= Q.hole && f.low > ref - Q.deep + 5, step = lo > r + Q.low && up > l + Q.loud
    const P = this.last, spent = P && (!P.lit || P.weak || P.p < .5), big = step || this.hole >= (this.trial && spent ? Q.hole : Q.gap) // 一発だけ鳴ってまた途切れるのは、ドロップの直前の埋め
    const soon = big && (spent || !this.trial) // 調べている途中の、光っている入りは数え直さない
    if (full && (back || step) && t - this.lastHit > (soon ? Q.anew : Q.apart)) { this.lastHit = t
      const kept = !!P && P.lit && t - P.at < Q.apart, doubt = spent && (P.hit || P.doubt) && t - P.at < Q.vain ? P.doubt + 1 : 0
      this.trial = this.last = { at: t, lit: kept && doubt < 2, kept, hit: false, again: !!spent && P.hit && !P.again && t - P.at < Q.apart, doubt, s: 0, c: 0, p: 0, big, wait: !(kept && !spent) && ((this.avg3 < this.hi - Q.soft && t >= this.peakUntil) || (!spent && this.hole >= Q.void)) ? Q.apart : Q.calm, hole: this.hole, pre: db(p / m), crest: this.crest(t)[0], e: 0, m: 0, h: 0, n: 0 } }
    // 光らせるのは、音が曲の強い所に近い時だけ(弱く始まったら、近づいた瞬間)。弱いままの低音の戻りは、光を使い切らず、音の強さに見合った明るさのままにする
    { const T = this.trial; if (T) { const p = smooth(f.loud - this.hi, ...Q.faint); T.p = Math.max(p, T.p - dt / Q.sink); T.s += 10 ** (f.loud / 10); T.c++
      const mean = db(T.s / T.c) - T.crest, since = t - T.at, more = T.doubt > 1, sure = !T.doubt || (since > Q.sure[0] && mean > -Q.held[more ? 1 : 0]) || (more && since > Q.sure[1] && mean > -Q.held[2])
      if (T.kept && sure && p >= .5) T.lit = true
      // 強い所の途中の短い抜き(fill)では、続けて何度も光らせない。山場かどうかは同じように調べる
      if (!T.hit && sure && p >= .5 && since < Q.prompt[more ? 1 : 0] && (t - this.lastLit > Q.fill || (T.big && t - this.lastLit > (T.again ? Q.anew : T.wait)))) { T.lit = T.hit = true; this.lastLit = t; ev.hit = 1 } } }
    // 戻り始めの数コマで途切れの長さを忘れない
    if (f.low < ref - Q.deep) { this.hole = (this.back > .05 ? 0 : this.hole) + dt; this.back = 0 } else { this.back += dt; if (this.back > .15) this.hole = 0 }
    const T = this.trial; if (!T) return
    // 鳴り始めだけ強く、続く音が山場に届かないと分かったら、待たずに下ろし始める
    if (T.lit && !T.weak && t - T.at > Q.early && db(T.e / Math.max(1, T.n)) < T.crest - Q.short) T.weak = true
    if (t - T.at > .5) { T.e += 10 ** (f.loud / 10); T.m += 10 ** (f.mid / 10); T.h += 10 ** (f.high / 10); T.n++ }
    if (t - T.at < Q.trial) return
    this.trial = null; const lev = db(T.e / Math.max(1, T.n)), rise = lev - T.pre, old = H.filter(x => x[8] < T.at); if (!old.length) return
    const [crest, lc] = this.crest(T.at), strong = x => x[6] > lev - Q.by && x[7] > lc - Q.thin, secs = (from, f) => old.filter(x => x[8] > from && f(x)).length / 2
    const tone = x => Math.hypot(x[9] - db(T.m / T.e), x[10] - db(T.h / T.e)) < Q.tone, same = secs(this.songAt, x => strong(x) && tone(x)), rest = secs(T.at - Q.back, x => !strong(x)), going = secs(T.at - Q.look, strong), aged = T.at - this.songAt > Q.age
    const near = lev > crest - Q.near
    const first = going < Q.going && ((T.hole >= Q.gap && rise > -.5) || (T.hole >= Q.hole && rise > Q.rise)), again = same >= Q.same && rest >= Q.rest
    this.verdict = { at: T.at, hole: T.hole, lev: lev - crest, rise, same, rest, going, age: T.at - this.songAt, since: T.at - this.lastDrop }
    const resume = this.cutAt > this.songAt && T.at - this.cutAt < Q.resume && lev > this.lastLev - Q.by // 山場の途中で低音を切って戻した
    if (this.bass && this.hole < Q.hole && (resume || (near && aged && (first || again)))) { if (t < this.peakUntil) { if (t - this.topAt > Q.renew || lev > this.lastLev + Q.over) { this.peakUntil = t + Q.stay; this.topAt = t } this.lastLev = Math.max(this.lastLev, lev) } else if (resume || T.at - this.lastDrop > Q.again || lev > this.lastLev + (T.at - this.lastDrop > Q.soon ? Q.under : Q.over)) { ev.drop = 1; this.lastLev = lev } }
  }
}

// ---- 合図の時計 ---- 振り付けは位置 k だけを見る。k が整数を越えた所が「光る合図」。違いは、誰が k を進めるか。
//  格子(grid): 拍の推定。先に分かるので遅れない。 音(sound): 実際の立ち上がりが来たら次の整数へ進め、来るまで手前で待つ。 息(free): 音はあるが立ち上がりが無い。
//  「拍に合わせる」は 格子 → 短い途切れは前の格子のまま → それでも無ければ音。「音に反応」はいつも音。
// 143BPMより速いと、毎拍の明暗は「毎秒3回+いつでも消灯」に収まらない。そこから上は2拍に1回にする(137まで戻らない)
// same: 時刻の補正(アプリの sync)で、同じ立ち上がりの時刻も毎コマ少しずつ動く。これより新しくなければ同じもの。同じ帯域の立ち上がりは90ms以上空く
// 拍ごとの合図のうち、実際に光らせるのは every 拍に1回。小節の頭が分かればそこへそろえ、分からなければ数え続ける。143BPMより速い曲は、2拍を1と数える
const BAR = 4
const CUE = { lock: .72, keep: .3, near: .12, hold: 12, blind: 6, off: -.2, join: -.1, sure: .9, trust: -.5, other: 2, firm: .55, turn: .13, early: .5, weak: .5, faint: 2, fast: .35, gap: 400, wait: .92, start: .1, loud: .6, same: 45, tempo: 30000 }
class BeatClock {
  constructor() { this.K = 0; this.off = 0; this.P = 500; this.half = 1; this.at = null; this.held = null; this.seen = -1e9; this.recent = []; this.fresh0 = -1e9; this.slip = []; this.src = 'free'; this.lastCue = -1e9; this.lastAny = -1e9; this.last = [-1e9, -1e9, -1e9]; this.top = [.5, .5, .5]; this.iv = []; this.prevHit = -1e9; this.pace = 560; this.amp = 1; this.why = 'free'; this.lastHit = -1e9; this.badFor = 0; this.every = 1; this.span = 1; this.run = 0; this.litAt = -1e9; this.barAt = null; this.tick = false; this.swift = false; this.backAt = -1e9 }
  fresh(f) { return (f.hits || []).map((h, i) => { const n = h.at_ms > this.last[i] + CUE.same && f.at_ms - h.at_ms < 150; this.last[i] = Math.max(this.last[i], h.at_ms); return n ? h.strength : 0 }) }
  // 直近3秒の立ち上がり(低音は重く、中音は軽く)が、格子の拍の上にどれだけ乗っているか。-1..1。足りなければ null
  fit(g) { let c = 0, s = 0, w = 0, n = 0; for (const [t, k] of this.recent) { const a = 2 * Math.PI * (t - g.anchor_ms) / g.period_ms; c += k * Math.cos(a); s += k * Math.sin(a); w += k; n++ }
    if (n < 3 || w <= .8) return null; const r = Math.hypot(c, s) / w, turn = Math.abs(Math.atan2(s, c)) / (2 * Math.PI); return r > CUE.firm && turn > CUE.turn ? -1 : c / w } // 立ち上がりがそろって同じだけずれている: 位置の違う格子
  // 格子を持ち続けるか、手放すか。gone: 音が 止まって0.5秒を過ぎた
  follow(f, dt, hit, gone) { const g = f.grid, now = f.at_ms; let H = this.held
    if (gone) { this.recent = []; this.held = null; this.fresh0 = now; return null } // 曲が替わるかもしれないので、前の格子は使い回さない
    for (const [i, k] of [[0, 1], [1, .6]]) if (hit[i]) this.recent.push([f.hits[i].at_ms, k * hit[i]])
    if (hit[0] >= CUE.loud * this.top[0]) { this.slip.push(f.hits[0].at_ms); if (this.slip.length > 3) this.slip.shift() }
    while (this.recent.length && now - this.recent[0][0] > 3000) this.recent.shift()
    if (g && g.period_ms > 0) { let same = false
      if (H) { const d = (g.anchor_ms - H.anchor_ms) / H.period_ms; same = Math.abs(d - Math.round(d)) < CUE.near && Math.abs(g.period_ms / H.period_ms - 1) < .02 }
      const take = () => { this.held = { ...g, downbeat: g.downbeat ?? null }; this.seen = now }
      this.weakFor = H && g.confidence < CUE.weak ? (this.weakFor ?? 0) + dt : 0 // 推定が自分で怪しいと言っている時間
      this.other = H && !same && g.confidence >= .2 ? (this.other ?? 0) + dt : 0 // 推定が別の格子を言い続けている時間
      if (same && g.confidence >= CUE.keep) take()
      else if (g.confidence >= CUE.early) { const n = this.fit(g), o = H ? this.fit(H) : null // 新しい格子は、今の立ち上がりに合っている時だけ使う。よく合っていれば、確信度が上がるのを待たない
        // 裏打ちの多い曲では、正しい格子でも合い具合は-0.4まで下がる。確信度が0.9以上なら、はっきり合わない時だけ断る
        const ok = g.confidence >= CUE.lock, join = g.confidence >= CUE.sure ? CUE.trust : CUE.join; if (n === null ? ok && (!f.hits || now - this.fresh0 > 4000) : n >= (ok ? join : CUE.fast) && (o === null || g.confidence >= CUE.sure || n > o + (ok ? -.1 : .2))) { take(); this.badFor = 0 } } }
    H = this.held; if (!H) return null
    const C = this.score = this.fit(H); const age = (now - this.seen) / 1000, sure = g && g.confidence >= CUE.sure && age < .1; this.badFor = C !== null && C < (sure ? CUE.trust : CUE.off) ? this.badFor + dt : 0
    // 強い低音が3回続けて、同じ向きに同じくらいずれた: テンポが変わった。平均を待たずに手放す
    const z = this.slip.map(t => { const x = (t - H.anchor_ms) / H.period_ms; return x - Math.round(x) }), run = z[1] - z[0] > .03 && z[2] - z[1] > .03 || z[1] - z[0] < -.03 && z[2] - z[1] < -.03 // 確信度が高い間は、ずれが広がり続けている時だけ。同じ所の裏打ちはテンポの変化ではない
    if (z.length === 3 && (!sure || run) && now - this.slip[0] < 2500 && (Math.min(...z) > CUE.turn || Math.max(...z) < -CUE.turn) && Math.max(...z) - Math.min(...z) < .22) this.badFor = 9
    // 手放すのは: 途切れたまま長い(立ち上がりと合っていれば12秒、合うか分からなければ6秒) / 立ち上がりと合わない
    if (age > (C === null || C < .1 ? CUE.blind : CUE.hold) || this.badFor > (age > .1 ? .4 : 1) || (this.other > CUE.other && (C === null || C < .3)) || this.weakFor > CUE.faint) { this.held = null; this.badFor = this.other = this.weakFor = 0; this.slip = [] }
    return this.held }
  // 格子の拍に来た。光らせる番なら true。間隔は、狭める時は光る番から、広げる時は小節の頭から替わる
  due(at, unit, want, swift) {
    const n = BAR / this.half, b = this.bar(), pos = b === null ? null : Math.floor(Math.round(b) % BAR / this.half)
    if (pos !== null) this.barAt = at - pos * unit; else if (swift) this.barAt = at - Math.round((at - this.backAt) / unit) * unit // 低音が戻った所は小節の頭とみなす
    else if (this.barAt === null) this.barAt = at
    const since = Math.round((at - this.barAt) / unit), head = pos === null ? since % BAR === 0 : pos === 0, u = Math.round((at - this.litAt) / unit)
    if (pos === null && head) this.barAt = at
    const on = e => e <= 1 || u >= e + 3 || (u >= Math.min(e, 3) && (pos === null ? since % e === 0 : pos % Math.min(e, n) === 0))
    let lit = on(this.every)
    if (swift) { this.every = Math.min(this.every, want); lit = true } else if (lit && want < this.every) this.every = want
    else if (head && want > this.every) { this.every = want; lit = u >= 1 }
    return lit }
  // 音で進む時の1拍の長さ。30秒以内に格子があればその長さ、無ければ強い低音の間隔、それも無ければ0.5秒。倍か半分にして430〜860msへ入れる
  beatLength(at, sound) { const S = this.iv.slice().sort((a, b) => a - b); let u = !sound && at - this.seen < CUE.tempo ? this.P : S.length > 3 ? S[S.length >> 1] : 500; while (u < 430) u *= 2; while (u >= 860) u /= 2; return u }
  step(f, at, o = {}) { // o: {every: 光らせたい間隔(拍), swift: 次の拍ですぐ光る, cue:'beat'|'sound', ahead: 予告, still: 無音か、おだやか出力, quiet: 音が切れて0.12秒, hush: 0.3秒(拍は音より先に出すので、歯切れのよい曲の打と打の間では止めない), gone: 0.5秒}
    const dt = this.at === null ? 0 : clamp(at - this.at, 0, 100); this.at = at; const hit = this.fresh(f), g = o.ahead ? this.held : this.follow(f, dt / 1000, hit, !!o.gone)
    for (let i = 0; i < 3; i++) { this.top[i] = Math.max(.25, this.top[i] * Math.exp(-dt / 5000)); if (hit[i]) this.top[i] = Math.max(this.top[i], hit[i]) }
    const big = i => hit[i] > 0 && hit[i] >= CUE.loud * this.top[i], low = big(0), mid = big(1); if (low || mid) this.lastHit = at; if (hit[0] || hit[1]) this.lastAny = at
    if (low) { const d = f.hits[0].at_ms - this.prevHit; this.prevHit = f.hits[0].at_ms; if (d > 200 && d < 2000) { this.iv.push(d); if (this.iv.length > 8) this.iv.shift() } }
    this.cued = this.tick = false; const from = this.K + this.off, since = at - this.lastCue, want = o.every ?? 1
    const cue = (amp, why, span, run) => { this.cued = this.tick = true; this.amp = amp; this.why = why; this.lastCue = this.litAt = at; this.span = span; this.run = run }
    const beat = o.cue !== 'sound' && g && !o.still
    if (o.swift) this.backAt = at; this.swift = (this.swift || !!o.swift) && !o.still
    if (beat) { if (this.src !== 'grid') this.src = 'grid'
      this.P = g.period_ms; const bpm = 60000 / this.P; if (bpm > 143) this.half = 2; else if (bpm < 137) this.half = 1
      const adv = dt / (this.P * this.half), phi = (at - g.anchor_ms) / g.period_ms, x = phi - (this.K + this.off) * this.half, e = (x - Math.round(x)) / this.half, fix = clamp(e * (1 - Math.exp(-dt / 150)), -.6 * adv, 3 * adv)
      let k = from + adv + fix
      if (Math.floor(k) > Math.floor(from)) { const p = phi - Math.floor(phi) // 整数を越えてよいのは、拍の所で、前の合図から間があり、音が鳴っている時だけ
        if ((p > .2 && p < .97) || since < Math.max(300, .55 * this.P * this.half) || o.hush) k = Math.floor(from) + .985
        else if (this.due(at, this.P * this.half, want, this.swift)) { this.swift = false; cue(o.ahead || at - this.lastAny < 1500 || !f.hits ? 1 : .4, this.seen < f.at_ms - 100 ? 'hold' : 'beat', this.every, k - Math.floor(k)) }
        else { this.tick = true; this.lastCue = at } }
      if (!this.cued) this.run += Math.max(0, k - from); this.K = Math.max(from, k) - this.off
    } else { const u = Math.floor(from), p = from - u; this.half = 1
      const S = this.iv.slice().sort((a, b) => a - b), med = S.length > 3 ? S[S.length >> 1] : 500, E = this.span, unit = this.beatLength(f.at_ms, o.cue === 'sound'), gap = med < 430 && med > 330 ? 1.6 * med : CUE.gap
      const high = big(2) && at - this.lastHit > 1000
      // 間を空ける時は、every 拍の長さの8割から待ち、はじめは強い立ち上がりだけ、遅れるほど弱いものも使う
      const lit = at - this.litAt, x = lit / (this.every * unit), power = low ? hit[0] / this.top[0] : mid ? .8 * hit[1] / this.top[1] : .5
      const pass = this.every <= 1 || (this.swift && (low || mid)) || (x >= .8 && power >= .95 * (1 - smooth(x, .8, 1.25)))
      if (!o.still && !o.quiet && lit >= gap && since >= Math.min(gap, 300) && pass && (low || mid || (high && lit >= 850))) {
        if (E <= 1) this.pace = mix(this.pace, clamp(lit, 400, 1000), .3); this.K = (E > 1 ? Math.max(u, Math.round(from - this.run) + E - 1) : u) + 1 + CUE.start - this.off; this.src = 'sound'; this.barAt = at
        this.every = this.swift ? Math.min(this.every, want) : want; this.swift = false; cue(low ? mix(.8, 1, hit[0]) : mid ? .7 : .45, low ? 'low' : mid ? 'mid' : 'high', this.every, CUE.start) }
      else { if (low && lit < 60 && this.why === 'mid') { this.amp = mix(.8, 1, hit[0]); this.why = 'low' } // 同じ一打の低音が少し遅れて見つかった
        const alone = o.still || at - Math.max(this.lastHit, this.lastCue) > 1500; if (alone) this.src = 'free'
        const far = !alone && E > 1, lim = alone ? Infinity : far ? Math.round(from - this.run) + E - 1 + CUE.wait : u + CUE.wait
        let k = from + (alone ? dt / 2600 : far ? dt / unit * (this.run < .7 * E ? 1 : .5) : dt / this.pace * (p < .7 ? 1 : .5)); if (alone && Math.floor(k) > u) { if (o.quiet) k = u + .985; else cue(.35, 'free', 1, k - Math.floor(k)) }
        k = Math.max(from, Math.min(k, lim)); if (!this.cued) this.run += k - from; this.K = k - this.off } }
    return this.K }
  bar(g = this.held) { // 小節の中の拍 0..4 (小数)。分からなければ null
    if (!g || g.downbeat === null || g.downbeat === undefined) return null; const b = (this.at - g.anchor_ms) / g.period_ms + g.downbeat; return ((b % 4) + 4) % 4 }
  origin() { // 新しい振り付けを小節の頭(不明なら近い拍)から始めるための、K に足す量。音で進む時は、合図の位置を崩さないよう整数だけ
    if (this.src !== 'grid') return Math.round(this.off) + (this.off - Math.round(this.off)) - Math.floor(this.K + this.off)
    const b = this.bar(), n = 4 / this.half; if (b === null) return this.off - Math.round(this.K + this.off); const want = b / this.half, m = want - this.K; return Math.round(m * this.half) / this.half - n * Math.round((this.K + Math.round(m * this.half) / this.half - want) / n) }
}

// ---- 振り付け ----  k: 拍(または自由時計)の位置, bar: 小節内の位置
const wave = x => .5 - .5 * Math.cos(2 * Math.PI * x), hit = (k, d) => { const p = k - Math.floor(k); return p < .12 ? Math.sin(p / .12 * Math.PI / 2) : Math.exp(-(p - .12) * d) * clamp((1 - p) * 8) }
// 間を空けた時の余韻。立ち上がりの速さは1拍ごとの時と同じで、次の合図まで長く引く
const tail = (run, span, d) => { const p = Math.min(run / span, .985), a = .12 / span; return p < a ? Math.sin(p / a * Math.PI / 2) : Math.exp(-(p - a) * d) * clamp((1 - p) * 8) }
const noise = (x, y) => .5 + .25 * (Math.sin(x * 1.7 + y * 2.3) + Math.sin(x * .73 - y * 3.1 + 1.9))
// 灯: {lead(主役: リボン。無ければ1つ目の電球), i(同じ役の中の順), n(同じ役の数), all(全体の順), N}。戻り値 [強さ0..1, 地→主 0..1, 差し色 0..1]
// s: {t, k(今の合図の番号), hit(下がる速さ)=今の合図の余韻 0..1、合図の強さを含む, still(0..1 立ち上がりが無い・おだやか出力), tension, pick, accent}
// hit 以外は合図の瞬間にだけ新しくなる(Conductor の latch)。合図の間に灯が行き来すると、点滅の上限に当たって止まるため
// 主役は、どの光り方でも合図ごとに一番大きく動く。光り方の違いは、余韻の長さ、拍ごとの強弱(beat)、色の替わり方(hue)、暗い側の明るさ、電球の役で付ける。
// beat と hue は拍の番号で順に回る。s.n は光った番号で、間を空けた時も1つずつ進む。Edit the look parameters here, then run node design/v2/contract/make_contract.js.
const T = {
  breath: { base: 0.42, depth: 0.42, period: 4.8, low: 13, tint: 0.4 },
  drift: { lead: 0.24, leadDepth: 0.63, decay: 2, leadKey: 0.1, leadTint: 0.9, base: 0.46, depth: 0.45, period: 7, spread: 1.3, colorPeriod: 11, offset: 4, colorSpread: 0.9 },
  rest: { lead: 0.22, leadDepth: 0.6, decay: 2.2, beat: [1, .8], leadKey: 0.15, fade: 0.5, period: 9, width: 1.1, base: 0.1, depth: 0.6, key: 0.35, tint: 0.5 },
  tide: { lead: 0.1, leadRise: 0.3, leadDepth: 0.6, decay: 2.4, leadKey: 0, leadTint: 1, period: 13, move: 0.4, high: 0.12, steps: 4, overlap: 1.5, base: 0.16, depth: 0.5, key: 0.1, tint: 0.55 },
  pass: { lead: 0.18, leadDepth: 0.82, decay: 2.6, away: 0.7, leadKey: 0.1, ball: 1, base: 0.6, peak: 0.18, bulbKey: 0.45 },
  swap: { lead: 0.2, leadDepth: 0.8, decay: 2.8, beats: 4, base: 0.28, depth: 0.42 },
  heart: { base: 0.12, depth: 0.88, decay: 3.8, key: 0, bulb: 0.44, wave: 0.12, period: 16, bulbKey: 0.05, accent: 0.9 },
  call: { beats: 4, decay: 3, lead: 0.2, leadDepth: 0.8, beat: [1, 0.85, 0.45, 0.45], hue: [0.2, 0.2, 1, 1], reply: 0.24, base: 0.32, bulbKey: 1, accent: 0.6 },
  full: { decay: 3, beats: 4, lead: 0.26, leadDepth: 0.74, base: 0.46, depth: 0.34, key: 0.55, flash: [0.8, 0, 0, 0], bulbKey: 0.75, accent: 0.95 },
  rise: { lead: 0.18, leadSlope: 0.18, leadDepth: 0.55, decay: 3, base: 0.16, slope: 0.36, depth: 0.1, period: 3, spread: 2, key: 0.55, tint: 1 },
  wipe: { decay: 3, beats: 4, lead: 0.2, leadDepth: 0.8, base: 0.5, depth: 0.28 },
}
const turn = (a, k) => a[((k % a.length) + a.length) % a.length]
// 主役の形。立ち上がりが無い時は、ゆっくりした息に替わる
const lead = (base, depth, decay, s, key, accent = 0) => [mix(base + depth * s.hit(decay), T.breath.base + T.breath.depth * wave(s.t / (s.low ? T.breath.low : T.breath.period)), s.still), key, accent]
const LOOKS = {
  drift: { name: '漂う', in: ['idle', 'quiet', 'break', 'groove'], beat: 0, f: (L, s) => { const q = T.drift, c = noise(s.t / q.colorPeriod + q.offset, L.all * q.colorSpread); return L.lead ? lead(q.lead, q.leadDepth, q.decay, s, q.leadKey + q.leadTint * c * (s.low ? T.breath.tint : 1)) : [q.base + q.depth * noise(s.t / q.period, L.all * q.spread), c, 0] } },
  rest: { name: '余白', in: ['quiet', 'break'], beat: 0, f: (L, s) => { const q = T.rest; if (L.lead) return lead(q.lead, q.leadDepth * turn(q.beat, s.n), q.decay, s, q.leadKey + (s.span > 1 ? q.fade * (1 - s.hit(.9)) : 0)); const p = s.t / q.period % L.n, d = Math.min(Math.abs(p - L.i), L.n - Math.abs(p - L.i)), a = smooth(q.width - d, 0, 1); return [q.base + q.depth * a, q.key + q.tint * a, 0] } },
  // 端の灯から順に点いてたまり、全部満ちたら逆の順に引く。隣へ移る「受け渡し」「余白」と違い、点いた灯は残る
  tide: { name: '満ち引き', in: ['groove', 'drive'], beat: 0, f: (L, s) => { const q = T.tide, u = s.t / q.period % 1, G = Math.min(q.steps, L.N), h = clamp(Math.min(u, 2 * q.move + q.high - u) / q.move), a = smooth((h * (G - 1 + q.overlap) - Math.floor(L.all * G / L.N)) / q.overlap, 0, 1); return L.lead ? lead(q.lead + q.leadRise * a, q.leadDepth, q.decay, s, q.leadKey + q.leadTint * a * (s.low ? T.breath.tint : 1)) : [q.base + q.depth * a, q.key + q.tint * a, 0] } },
  // 差し色の光が、リボン → 電球 → 次の電球、と合図ごとに1つずつ渡っていく
  pass: { name: '受け渡し', in: ['groove', 'drive'], beat: 1, f: (L, s) => { const q = T.pass, n = L.lead ? L.N - L.n : L.n, m = n ? Math.min(n, 3) : 3, at = ((s.n % (m + 1)) + m + 1) % (m + 1); if (L.lead) return lead(q.lead, q.leadDepth * (at ? q.away : 1), q.decay, s, q.leadKey, at ? 0 : q.ball); const mine = at === L.i % m + 1; return [q.base + (mine ? q.peak : 0), q.bulbKey, mine ? q.ball : 0] } },
  swap: { name: '入れ替え', in: ['groove', 'drive'], beat: 1, f: (L, s) => { const q = T.swap, side = Math.floor(s.k / q.beats), a = ((side + (L.lead ? 0 : 1)) % 2 + 2) % 2; return L.lead ? lead(q.lead, q.leadDepth, q.decay, s, a) : [q.base + q.depth * a, a, 0] } },
  heart: { name: '鼓動', in: ['drive', 'groove', 'peak'], beat: 1, f: (L, s) => { const q = T.heart; return L.lead ? lead(q.base, q.depth, q.decay, s, q.key) : [q.bulb + q.wave * wave(s.k / q.period + L.i / L.n), q.bulbKey, L.i === s.pick % L.n && s.accent ? q.accent : 0] } },
  call: { name: '掛け合い', in: ['drive', 'peak'], beat: 1, f: (L, s) => { const q = T.call, on = (((s.k % q.beats) + q.beats) % q.beats) < q.beats / 2; return L.lead ? lead(q.lead, q.leadDepth * turn(q.beat, s.k), q.decay, s, turn(q.hue, s.k)) : [q.base + (on ? 0 : q.reply * s.hit(q.decay)), q.bulbKey, q.accent] } },
  full: { name: '全景', in: ['peak'], beat: 1, f: (L, s) => { const q = T.full; return L.lead ? lead(q.lead, q.leadDepth, q.decay, s, q.key, turn(q.flash, s.k)) : [q.base + q.depth * s.hit(q.decay), q.bulbKey, L.n > 1 && L.i === ((Math.floor(s.k / q.beats) % L.n) + L.n) % L.n ? q.accent : 0] } },
  rise: { name: 'せり上がり', in: ['build'], beat: 0, f: (L, s) => { const q = T.rise, c = mix(q.key, q.tint, s.tension); return L.lead ? lead(q.lead + q.leadSlope * s.tension, q.leadDepth, q.decay, s, c) : [q.base + q.slope * s.tension + q.depth * noise(s.t / q.period, L.all * q.spread), c, 0] } },
  // 塗り替え: 4拍で、リボン、電球1、2、3の順に、もう一方の色へ替わっていく。次の4拍で戻る。「型」が入の時だけ自動で選ぶ。今ある9つの番号と試し画面の順を変えないよう、必ず一番後ろに置く
  wipe: { name: '塗り替え', in: ['drive', 'peak'], beat: 1, f: (L, s) => { const q = T.wipe, b = ((s.k % q.beats) + q.beats) % q.beats, side = ((Math.floor(s.k / q.beats) % 2) + 2) % 2, c = b >= (L.lead ? 0 : 1 + L.i % (q.beats - 1)) ? side : 1 - side; return L.lead ? lead(q.lead, q.leadDepth, q.decay, s, c) : [q.base + q.depth * s.hit(q.decay), c, 0] } },
}
// 光る間隔(拍)。静か・休みと、流れの中でも弱い所(今夜の中での強さが low 未満。high を超えるまで続ける)は小節に1回。盛り上げは2拍、続いて強まれば1拍へ詰める
// 広げるのは、求めが WAIT 秒続いてから。低音が抜けて休みに入った時だけはすぐ。判定の揺れで行き来しないように
// solo: 試し画面で1つだけ見る時の間隔。SLOW: 「流れ」の強さが slow 未満の時だけ、既定と違う間隔の光り方
const EVERY = { idle: 4, quiet: 4, break: 4, build: 2, groove: 2, drive: 1, peak: 1 }, SOFT = { low: .22, high: .38, slow: .5 }, WAIT = 4, RISE = { bars: 1.5, tension: .6 }
const SOLO = { drift: 4, rest: 4, tide: 2, pass: 2, swap: 2, heart: 1, call: 1, full: 1, rise: 2, wipe: 1 }, SLOW = { drift: 4, rest: 4 }
const LEVEL = { idle: .07, quiet: .14, break: .17, build: .26, peak: 1 }, HEAT = [.3, .78] // 流れ・力強く: 今夜の中での強さに比例
// TIER: 力強くと山場の差。今夜の中での強さが from から to へ上がるほど、拍の頭はそのままで、拍の間のリボンを low 倍、電球を bulb 倍へ引く。おだやか出力では引かない(上限が毎秒1回なので、引くと Guard が止める時間が増える)。山場では引かない。fall, slow: 山場の明るさから下りる速さ(秒)。今の音が強い所より thin dB 小さければ、残さずに早く下りる
const TIER = { from: .35, to: .7, low: .7, bulb: .78, fall: 7, slow: 8, thin: [4, 7] }
// 光り方ごとの平均の明るさの差をならす。試し画面では使わない
// 山場の拍の頭だけ白を混ぜる割合、細かい音で電球の色を広げる幅、スネアで隣の色へ寄せる幅
const SPARK = .4, FINE = .22, SNARE = .4
const GLIDE = .12 // 秒×拍
const CALM = [0, .7] // 間を空けている時は、休みの浅さをこれだけに減らす(主役、ほかの灯)。間も空け、動きも浅くすると、二重に弱くなる
const EVEN = { drift: .85, rest: 1.12, tide: 1.17, pass: .92, swap: 1, heart: 1.04, call: 1.38, full: 1, rise: 1.18, wipe: 1.1 }

const SEEN = .008 // 音がある間の、一番明るい灯の下限

// ---- 光り方の3つの入り切り ---- 作った時は全部切(今までの光り方)。アプリが演奏の最初のコマで、保存した値(初期値は全部入)を渡す。切の時は乱数も引かないので、始めから全部切なら今までと全コマ同じ
const PLAIN = { color: false, duck: false, looks: false }
// duck は溜めの対象。false=切、'bulb'=電球、'ribbon'=リボン(主役の灯)、'both'=両方。true は 'bulb' と同じ(記録の 1 と同じ)
// COLOR 色: 強い一打(trial.big)で、前の配色から gap 秒たっていれば配色を替え、まだなら地の色と相棒の色を入れ替える。dur: 替わる速さ。静かな所と休みに入ったら、back 秒でゆっくり元の並びへ戻す
const COLOR = { gap: 60, dur: .14, back: 4 }
// DUCK 溜め: 低音が from 秒抜けたら、span 秒かけて電球だけを 1-depth 倍まで引く(速さ pull)。一打ならすぐ(open)、流れ・力強く・山場でそのまま戻る時は次の拍の合図から、静かな所と高まりに入った時は calm の速さで開く
const DUCK = { from: .6, span: .3, depth: .7, pull: .12, open: .03, calm: .4, back: .03 }
// SINK 主役の灯の溜め: 低音が from 秒抜け、しかも直前 mem 秒のいつもの抜けの usual 倍を超えたら、その時の色のまま、主役を floor まで(速さ pull)沈めて待つ。いつもの抜けは、小節に1回だけ低音が鳴るような曲で毎小節引かないため。long 秒以上の抜けは休みなので数えない。
// 待つ間は全部の灯の拍の光と色替えを止める。点滅の回数は灯ごとに数えるが、1つでも使い切ると全部の灯が止まるので、電球が拍を続けるとドロップの瞬間に主役が光れない。残す灯は bulb まで、両方なら both までゆっくり(ease)下ろす
// 小節の頭と、抜け始めから4拍ごとの合図では、いつもの拍の光に戻す。ドロップがそこに来れば先回りの光がそのまま当たり、来なくても拍が残る。lead: 抜けに気づくまでの遅れと先回りの分(秒)
// 1回の抜けで引くのは合わせて most 秒まで。一打が来なければ calm の速さで拍へ戻し、低音が戻るまで引き直さない。合図から after 秒は握り始めない(ドロップへ先回りした光を消さないため)
const SINK = { from: .45, usual: 1.15, long: 4, mem: 12, floor: .05, pull: .08, bulb: .8, both: .1, ease: .25, calm: .4, lead: .13, most: 2.5, after: .3 }

class Conductor {
  constructor(lamps, seed = 7, noiseFloor = null) {
    const S = lamps.filter(l => l.strip), B = lamps.filter(l => !l.strip).sort((a, b) => a.x - b.x), M = S.length ? S : B.slice(0, 1), R = S.length ? B : B.slice(1)
    const order = lamps.slice().sort((a, b) => a.x - b.x)
    this.lamps = lamps.map(l => { const lead = M.includes(l), g = lead ? M : R; return { ...l, lead, i: g.indexOf(l), n: g.length, all: order.indexOf(l), N: lamps.length } })
    this.gate = new Gate(noiseFloor); this.sec = new Section(); this.clock = new BeatClock(); this.prevOff = 0; this.lastAt = null; this.waveAt = null; this.lastBar = null; this.seed = seed; this.t = 0; this.pal = PALETTES[11]; this.palFrom = this.pal; this.palT = 1; this.palDur = 1; this.palHist = ['candle']; this.palAt = 0
    this.look = 'drift'; this.prev = 'drift'; this.lookAt = 0; this.x = 1; this.xDur = 2; this.lookHist = []; this.dwell = 30; this.level = .05; this.out = lamps.map(() => [0, 0, 0]); this.pick = 0; this.accent = false; this.keep = false; this.bias = 1; this.manualUntil = -1; this.tier = 0; this.settled = -99; this.rest = 0; this.dropAt = -9; this.anim = 0; this.started = false; this.log = []; this.cue = 'beat'; this.low = false; this.ahead = false; this.still = 1; this.fine = 0; this.fineN = 0; this.back = [0, 0, 0, 0]; this.slot = 0; this.now = null; this.soft = false; this.tight = false; this.snap = 0; this.widen = 0; this.built = -99; this.dim = 1; this.style = { ...PLAIN }; this.flip = this.flipFrom = false; this.duck = 1; this.pulled = this.returning = false; this.gap = 0; this.gaps = []; this.pass = false; this.grip = null; this.sunk = 0; this.spent = false; this.cuedAt = -9; this.sunkFor = 0
    for (let i = 0; i < 3; i++) this.rnd() } // 種は 1〜2147483646。演奏ごとに変える
  // 動き方の切り替え。光り方、配色、流れ、時計の位置は続くので、暗転も飛びも無い
  setCue(cue) { if (cue === this.cue) return; this.cue = cue; this.log.push([this.t, 'cue', cue, 'hand']) }
  // 3つの入り切り。配色、時計、乱数は続く。塗り替えの途中で「型」を切ると、次のコマで別の光り方へ移る
  setStyle(style) { this.style = { ...this.style, ...style }; if (this.style.duck === true) this.style.duck = 'bulb' }
  // 溜めの倍率。1 は引いていない。主役を引く時は、沈めている灯の明るさが握った時の何倍か
  get pull() { return this.grip ? 1 - this.sunk * (1 - this.grip[this.lamps.findIndex(l => l.lead)].v) : this.duck }
  // 引いている間(途中で通す拍も含む)。記録と振り返りの始まりと終わりに使う
  get pulling() { return this.pulled || !!this.grip }
  // 主役の灯の溜め。grip: 握った時の色と、その何倍まで沈めたか(v)。sunk: 握りの効き(1=握ったまま、0=いつもの光)。gaps: 直前の抜けの長さ。spent: この抜けの一打はもう来た。sunkFor: この抜けで引いた秒
  sink(dt, out, strike, rest, free, fixed) {
    const C = this.clock, S = this.sec, B = C.bar(), bar = B === null ? 2 : B % 4, on = (this.style.duck === 'ribbon' || this.style.duck === 'both') && !this.low && !fixed
    if (out) this.gap = S.hole; else { if (this.gap >= SINK.from && this.gap < SINK.long) this.gaps.push([this.t, this.gap]); this.gap = 0 }
    this.gaps = this.gaps.filter(g => this.t - g[0] < SINK.mem)
    if (strike) this.spent = true; else if (!out) this.spent = false // 一打は低音の戻りより先に決まることがある。同じ抜けで握り直すと、明るくなりかけた灯が止まる
    const can = on && out && !rest && !this.spent, deep = can && S.hole >= Math.max(SINK.from, SINK.usual * Math.max(0, ...this.gaps.map(g => g[1]))), take = () => { this.grip = this.out.map(rgb => ({ rgb, v: 1 })) }
    this.sunkFor = out ? this.sunkFor + (this.grip ? dt : 0) : 0; const over = this.sunkFor >= SINK.most
    if (C.cued) { this.cuedAt = this.t; this.pass = bar < .5 || bar > 3.5 || Math.round((S.hole + SINK.lead) * 1000 / C.P) % 4 === 0 }
    this.pass = this.pass && can
    if (deep && !over && !this.grip && this.t - this.cuedAt > SINK.after) { take(); this.pass = false }
    if (!this.grip) return
    if (this.pass) { take(); this.sunk = 0 }
    else if (deep && !over) { this.sunk = 1; this.grip.forEach((q, i) => { const lead = this.lamps[i].lead, peak = Math.max(...q.rgb, 1e-9), to = (lead ? SINK.floor : this.style.duck === 'both' ? SINK.both : SINK.bulb) * this.level * this.dim; q.v = Math.min(q.v, ema(q.v, to / peak, dt, lead ? SINK.pull : SINK.ease)) }) }
    else if (on && (rest || over) && !strike) { this.sunk *= Math.exp(-dt / SINK.calm); if (this.sunk < .02) this.grip = null } // 静かな所と高まりに入ったら、または most 秒を過ぎたら、ゆっくり渡す
    else if (!on || can || strike || free || C.cued) this.grip = null // 一打ならすぐ、低音だけ戻ったら次の合図か、低音がまた途切れた時から
    if (!this.grip) this.sunk = 0 }
  // おだやか出力。拍の格子も立ち上がりも使わず、毎拍光る光り方は、ゆっくりした光り方へすぐ替える
  setLow(on) { if (on === this.low) return; this.low = on; if (!on) return; this.clock.held = null; this.lastBar = null
    if (LOOKS[this.look].beat) { this.look = this.sec.kind === 'peak' || this.sec.kind === 'drive' ? 'tide' : 'drift'; this.lookAt = this.t }
    this.prev = this.look; this.hold = null; this.x = 1; this.now = null }
  // 予告用の写しに使う。同じ音を繰り返して先へ進めるので、新しい立ち上がりが来ないのを「音が止まった」と取り違えない。門、持っている格子、スネアと細かい音の記憶を、今のまま止める
  foresee() { const G = this.gate; this.ahead = true; G.woke = false; if (G.open) { G.calm = 0; G.air = 1 } }
  // この流れと光り方で、何拍ごとに光らせるか。ひかえめ・つよめは、流れと力強くの間隔も1段替える
  every(kind, dt) {
    const n = this.spacing(kind), C = this.clock; if (kind === 'build') this.built = this.t
    this.widen = n > C.every ? this.widen + dt : 0
    return n > C.every && this.fixed === undefined && this.widen < WAIT && !((kind === 'break' || kind === 'quiet') && this.t - this.built > WAIT) ? C.every : n }
  spacing(kind) {
    if (this.fixed !== undefined) return SOLO[this.look]
    const h = this.sec.heat; this.soft = h < (this.soft ? SOFT.high : SOFT.low)
    if (kind !== 'build') this.tight = false; else if (this.sec.tension > RISE.tension && (this.sec.t - this.sec.since) * 1000 > RISE.bars * BAR * this.clock.P * this.clock.half) this.tight = true
    let n = EVERY[kind]; if (kind === 'build') return this.tight ? 1 : n
    if (kind === 'groove' && this.soft) return 4
    if (kind === 'groove' || kind === 'drive') { if (kind === 'groove' && h < SOFT.slow) n = SLOW[this.look] ?? n; if (this.bias < 1) n = Math.min(4, n * 2); else if (this.bias > 1) n = Math.max(1, n / 2) }
    return n }
  rnd() { this.seed = (this.seed * 16807) % 2147483647; return this.seed / 2147483647 }
  choosePalette(dur, why) {
    const m = this.sec.mood || [.5, .3]
    const cand = PALETTES.filter(p => !this.palHist.slice(-7).includes(p.id)).map(p => [(why === 'start' ? 0 : Math.hypot(p.mood[0] - m[0], p.mood[1] - m[1])) + .5 * this.rnd() + (Math.abs(((p.c[0][0] - this.pal.c[0][0] + 540) % 360) - 180) < 40 ? .4 : 0), p]).sort((a, b) => a[0] - b[0])
    this.palFrom = this.pal; this.flipFrom = this.returning && this.palT < .5 ? this.flipFrom : this.flip; this.flip = this.returning = false; this.pal = cand[0][1]; this.palT = 0; this.palDur = dur; this.palHist.push(this.pal.id); this.palAt = this.t; this.log.push([this.t, 'palette', this.pal.name, why]) }
  // 同じ配色のまま、地の色と相棒の色を入れ替える。配色の履歴、前の色替えの時刻、乱数には触らない
  swapColors(dur, why) {
    if (!(this.returning && this.palT < .5)) { this.palFrom = this.pal; this.flipFrom = this.flip; this.flip = !this.flip; this.palT = 0 } // 静かな所で戻し始めたばかりなら、もう一度入れ替えても見た目が変わらない。残りの戻しを一打の速さで済ませる
    this.palDur = dur; this.returning = why === 'back'; this.log.push([this.t, 'swap', this.pal.name, why]) }
  chooseLook(kind, dur, why) {
    const cand = Object.entries(LOOKS).filter(([id, l]) => id === 'wipe' && !this.style.looks ? false : this.low ? !l.beat && (l.in.includes(kind) || (id === 'tide' && (kind === 'peak' || kind === 'strike'))) : kind === 'strike' ? l.in.includes('peak') && l.in.includes('drive') : l.in.includes(kind)).map(([id]) => { const r = this.lookHist.slice(-4).lastIndexOf(id); return [(id === this.look ? 3 : 0) + (r < 0 ? 0 : .5 + r * .4) + this.rnd() + (kind === 'peak' && id !== 'full' && !this.style.looks ? .8 : 0), id] }).sort((a, b) => a[0] - b[0])
    const id = cand[0][1]; this.lookAt = this.t; this.dwell = mix(28, 64, this.rnd()); if (id === this.look) return
    this.enter(id, dur); this.lookHist.push(id); this.log.push([this.t, 'look', LOOKS[id].name, why]) }
  enter(id, dur) { this.hold = this.x < 1 ? this.val : null; this.prev = this.look; this.prevOff = this.clock.off; this.look = id; this.clock.off = this.clock.origin(); this.x = 0; this.xDur = dur }
  // 段階0.5「光り方を試す」: 流れに関係なく、1つの光り方を決めた明るさで続ける
  audition(id, level, paletteId) { this.keep = true; this.look = this.prev = id; this.x = 1; this.fixed = this.level = level; if (paletteId) { this.pal = this.palFrom = PALETTES.find(p => p.id === paletteId); this.flip = this.flipFrom = false; this.palT = 1 } }
  // ---- 保険の操作 ----
  next() { this.keep = false; this.manualUntil = -1; this.chooseLook(this.sec.kind, 1.2, 'hand'); this.choosePalette(2.5, 'hand') }
  manual(id) { this.manualUntil = this.t + 120; this.enter(id, .4); this.lookAt = this.t; this.log.push([this.t, 'look', LOOKS[id].name, 'hand']) }
  step(f, at = f.at_ms) { // at: 灯に届く時刻(ms)。拍の位相だけがこれを使う
    const dt = this.lastAt === null ? .02 : clamp((f.at_ms - this.lastAt) / 1000, 0, .1); this.lastAt = f.at_ms
    this.t += dt; const G = this.gate, fixed = this.fixed !== undefined, first = !G.ever, sound = fixed || (this.ahead ? G.open && f.signal : G.step(f, dt, (f.hits || []).some(h => h.at_ms > f.at_ms - 60 && h.strength > .3)))
    if (this.low) f = { ...f, grid: null }
    // 門が閉じて4秒までの無音は曲の中の間とみなし、流れを戻さない。盛り上げの後の間から、山場に入れるように
    const away = first || G.shut > APART, quiet = !fixed && (!G.open || G.calm > .12), ev = this.sec.step({ ...f, signal: sound, closed: !G.open && away, woke: G.woke && away }, dt), kind = this.sec.kind
    if (G.woke) { this.level = Math.max(this.level, .45) } // 無音明けは、最初の音ですぐ見える明るさから
    // 低音が戻った時と、間を空けたまま力強くに替わった時は、番を待たずに次の拍で光る。入り(ev.hit)は、山場になるかどうかに関係なく、すぐ光る
    const strike = !fixed && !!(ev.hit || ev.drop), power = fixed ? 0 : this.sec.power, hot = !fixed && (kind === 'peak' || power >= .5)
    const C = this.clock, enter = !fixed && !!ev.section && kind === 'drive' && C.every > 1
    const K = C.step(f, at, { every: this.every(hot ? 'peak' : kind, dt), swift: strike || enter, cue: this.cue, ahead: this.ahead, still: this.low || (!fixed && !G.ever), quiet, hush: !fixed && (!G.open || G.calm > .3), gone: !fixed && (!G.open || G.calm > .5) }), g = C.held, free = C.src === 'free'
    const still = kind === 'idle' || kind === 'quiet' || kind === 'break'; const calm = fixed || hot || kind === 'build' ? 0 : still ? 1 : 1 - smooth(this.sec.heat, .12, .4); this.rest = fixed ? 0 : ema(this.rest, calm, dt, calm > this.rest ? 2.5 : .8)
    this.still = ema(this.still, free ? 1 : 0, dt, free ? .5 : .06)
    // 細かい音(ハイハット)の多さと、スネアの色。どちらも点滅にせず、電球の色と広がりにする
    const hh = f.hits && f.hits[2].at_ms > (this.hatAt ?? -1e9) + CUE.same && f.at_ms - f.hits[2].at_ms < 150; if (f.hits) this.hatAt = Math.max(this.hatAt ?? -1e9, f.hits[2].at_ms)
    if (!this.ahead) this.fineN = this.fineN * Math.exp(-dt / 1.5) + (hh ? 1 / 1.5 : 0); this.fine = ema(this.fine, this.low ? 0 : smooth(this.fineN, 3, 8), dt, 2)
    const sn = f.hits && f.hits[1].at_ms > (this.midAt ?? -1e9) + CUE.same && f.at_ms - f.hits[1].at_ms < 150; if (f.hits) this.midAt = Math.max(this.midAt ?? -1e9, f.hits[1].at_ms)
    // 拍に合わせる時は合図が音より先なので、スネアが来る拍を小節の中の位置で覚えておく。音に反応する時は、その場で分かる
    if (sn && f.hits[1].strength > .55 && f.hits[1].at_ms > C.lastCue - 120 && f.hits[1].at_ms < C.lastCue + 120) this.heardMid = true
    if (C.tick) { if (!this.ahead) this.back[this.slot] += .4 * ((this.heardMid ? 1 : 0) - this.back[this.slot]); this.slot = ((Math.floor(K + C.off + 1e-6) % 4) + 4) % 4; this.heardMid = false }
    const snap = this.low ? 0 : C.src === 'grid' ? smooth(this.back[this.slot], .45, .75) : C.src === 'sound' && f.hits && f.hits[1].strength > .55 && f.at_ms - f.hits[1].at_ms < 90 ? 1 : 0
    const pace = 1 - ((C.span > 1 || free) && !this.low ? .2 : .6) * this.rest; this.anim += dt * pace
    const bar = C.bar(), boundary = bar !== null ? this.lastBar !== null && bar < this.lastBar - 2 : true; this.lastBar = bar
    const auto = !this.keep && this.t > this.manualUntil // 続ける・手で出す間は振り付けと配色を替えない。明るさの流れは続く
    if (ev.hit && !fixed) this.dropAt = this.t
    if (!auto) {}
    else if (ev.hit) { if (this.style.color && !this.low && this.sec.trial && this.sec.trial.big) { if (this.t - this.palAt > COLOR.gap) this.choosePalette(COLOR.dur, 'hit'); else if (this.palT >= 1 || this.returning) this.swapColors(COLOR.dur, 'hit') }
      const l = LOOKS[this.look].in; if (!(l.includes('peak') && l.includes('drive')) || this.low) this.chooseLook('strike', .14, 'hit') } // 山場でも力強くでも使える光り方で始める。後でどちらに決まっても、替えなくて済む
    else if (ev.drop && !this.low) { this.chooseLook('peak', 1.2, 'drop'); if (this.t - this.palAt > 180) this.choosePalette(1.2, 'drop') }
    else if (this.look === 'wipe' && !this.style.looks) this.chooseLook(kind, 1.2, 'style')
    else if (ev.section && kind !== 'idle' && !LOOKS[this.look].in.includes(kind)) this.chooseLook(kind, kind === 'groove' || kind === 'drive' ? 1.2 : 3, kind)
    else if (this.t - this.lookAt > this.dwell && boundary && kind !== 'idle') { this.chooseLook(kind, 2, 'time'); this.pick = Math.floor(this.rnd() * 99); this.accent = kind !== 'quiet' && this.rnd() < .45 }
    if (!auto) {} else if (!this.started && G.open) { this.started = true; this.choosePalette(3, 'start') } else if (ev.track && this.t - this.palAt > 90) this.choosePalette(14, 'track'); else if (this.t - this.palAt > 240 && kind !== 'peak' && (ev.section || this.lookAt === this.t)) this.choosePalette(8, 'time') // 曲の流れか光り方が替わる所で、色も替える
    if (auto && this.flip && this.palT >= 1 && (still || this.low || !this.style.color)) this.swapColors(COLOR.back, 'back') // 静かな所の色は、地の色を広く使うように選んである
    // 平坦な曲が続いたら、時間で波を作る: 210秒ごとに、少し上げる32秒、少し引く16秒
    if (this.sec.flatFor < .1) this.waveAt = null
    if (this.waveAt === null && this.sec.flatFor > 210 && boundary) { this.waveAt = this.t; if (auto) this.chooseLook(kind, 2, 'wave') }
    let swell2 = 1; if (this.waveAt !== null) { const u = this.t - this.waveAt; swell2 = u < 32 ? 1.25 : u < 48 ? .75 : 1; if (u > 48 + 162 && boundary) { this.waveAt = this.t; if (auto) this.chooseLook(kind, 2, 'wave') } }
    let target = kind !== 'peak' && LEVEL[kind] ? LEVEL[kind] * mix(.85, 1.1, this.sec.e) : mix(...HEAT, this.sec.heat); target = mix(target, LEVEL.peak * mix(.85, 1.1, this.sec.e), power); target = Math.min(1, target * this.bias * swell2)
    if (kind === 'idle' && G.ever) target = this.level // 無音で消える間は、門の余韻だけで下げる
    if (power > 0) this.settled = this.t
    const thin = smooth(this.sec.hi - this.sec.avg3, ...TIER.thin) // 曲の強い所より小さい音なら、明るさを残さず早く下りる
    this.tier = ema(this.tier, power, dt, power > this.tier ? .09 : mix(TIER.fall, 2.2, thin))
    this.level = ema(this.level, target, dt, strike || (power > 0 && target > this.level) ? .09 : target > this.level ? 1.4 : still ? 2.2 : mix(TIER.slow, 2.2, Math.max(thin, smooth(this.t - this.settled, 8, 14))))
    if (G.woke) this.dim = Math.max(this.dim, DIM.woke); this.dim = ema(this.dim, this.sec.dim, dt, (this.low ? DIM.calm : 1) * (strike ? DIM.drop : this.sec.dim > this.dim ? DIM.rise : DIM.fall)) // おだやか出力は明滅の上限が1回なので、ゆっくり動かす
    // 溜め。引き始めたら pulled、開き始めたら戻し切るまで開き続ける(合図の1コマだけで止まらない)
    const S = this.sec, rest = still || kind === 'build', deep = this.style.duck === 'bulb' && !this.low && !fixed && !rest && !strike && S.hole > 0 && S.back < DUCK.back ? 1 - DUCK.depth * smooth(S.hole, DUCK.from, DUCK.from + DUCK.span) : 1
    if (deep < 1) this.pulled = true; else if (this.pulled && (strike || rest || free || C.cued || this.low || fixed)) this.pulled = false
    if (deep < this.duck) this.duck = ema(this.duck, deep, dt, DUCK.pull); else if (!this.pulled) this.duck = ema(this.duck, 1, dt, rest && !strike ? DUCK.calm : DUCK.open)
    this.sink(dt, S.hole > 0 && S.back < DUCK.back, strike, rest, free, fixed)
    if (fixed) { this.level = this.fixed; this.dim = 1 }
    this.x = clamp(this.x + dt / this.xDur); this.palT = clamp(this.palT + dt / this.palDur)
    const open = 1 - smooth(this.t - this.dropAt, .7, 1.5) // 山場の入りは、開いたまま約1秒保ってから拍を刻む。続けて刻むと点滅の上限に当たって止まる
    // 合図の瞬間にだけ新しくなる値(latch)。なめらかさは最後の灯の追従だけで付ける。ここで長く移すと、リボンが下がり始めた後も電球が上がり、部屋の平均が1拍に2回上下する。立ち上がりが無い間と、開いている間は、毎回新しくする
    const flow = this.still > .02 || open > 0 || G.woke || !this.now, X = smooth(this.x, 0, 1), PT = smooth(this.palT, 0, 1)
    // 間を空けている時は、色と明るさの下地をゆっくり動かし続ける。止まって見えないように。合図で替わる番号と、スネアの色は次の合図まで動かさない
    const E = C.span, far = E > 1, base = far ? K - C.run + .25 : K, k = K + C.off, kn = base + C.off, kp = base + this.prevOff // 光り方が替わると足す量も変わるので、替えた後に決める
    if (C.cued || flow) this.aim = { level: this.level, tier: this.tier, firm: kind === 'groove' || kind === 'drive' || kind === 'peak' ? smooth(this.sec.heat, TIER.from, TIER.to) : 0, rest: this.rest, fine: this.fine, tension: this.sec.tension }
    if (C.cued) this.snap = snap
    const A = this.aim, m = this.now, glide = key => far && m && !flow ? ema(m[key], A[key], dt, GLIDE * E) : A[key]
    if (C.cued || flow || far)
      this.now = { span: E, n: Math.floor((kn + 1e-6) / E), np: Math.floor((kp + 1e-6) / E), low: this.low, t: this.anim, k: Math.floor(kn + 1e-6), kp: Math.floor(kp + 1e-6), still: this.still, tension: glide('tension'), pick: this.pick, accent: this.accent, level: glide('level'), tier: glide('tier'), firm: glide('firm'), dim: C.cued || flow ? this.dim : m.dim, rest: glide('rest'), fine: glide('fine'), snap: far && m ? ema(m.snap, this.snap, dt, GLIDE * E) : snap, X, look: this.look, prev: this.prev, held: this.hold,
        cols: [0, 1, 2].map(i => { const at = on => on && i < 2 ? 1 - i : i, a = tint(this.palFrom.c[at(this.flipFrom)]), b = tint(this.pal.c[at(this.flip)]); return a.map((v, j) => mix(v, b[j], PT)) }) }
    const n = this.now, ph = far ? tail.bind(null, C.run, E) : hit.bind(null, k), amp = C.amp, live = d => amp * ph(d)
    const dim = n.dim = Math.min(n.dim, this.dim) // 合図の間は、暗くなる方だけ動く。明るくなるのは合図から。行き来すると関所が止める
    const air = fixed ? 1 : G.air, spark = this.low ? 0 : SPARK * n.tier * live(7) * (1 - this.still)
    const pose = (L, i) => { const s = { ...n, hit: live }
      const one = (id, k, m) => { s.k = k; s.n = m; const b = LOOKS[id].f(L, s)
        if (!L.lead && !fixed) { b[1] = clamp(b[1] + FINE * n.fine * (L.i % 2 ? 1 : -1)); if (id !== 'full' && id !== 'call' && id !== 'heart') { b[1] += (b[1] > .5 ? -1 : 1) * SNARE * n.snap; if (id !== 'pass') b[0] *= 1 + .25 * n.snap } } // 細かい音は色の広がり、スネアは隣の色への行き来と少しの明るさ。離れた差し色を混ぜると濁る。電球も合図で光る全景と掛け合い、1色で通す鼓動では使わない
        const firm = fixed || n.low ? 0 : n.firm * (1 - n.tier); b[0] *= L.lead ? 1 - (1 - TIER.low) * firm * (1 - live(3)) : 1 - (1 - TIER.bulb) * firm
        if (!fixed) b[0] = mix(mix(b[0] * EVEN[id], L.lead ? .42 : .5, (L.lead ? .4 : .55) * n.rest * (far ? CALM[L.lead ? 0 : 1] : 1)), .9, id === this.look ? open : 0); return b } // 休みと弱い所では、動きをゆっくり、浅くする
      const b = one(n.look, n.k, n.n); if (n.X >= 1) return b; const a = n.held ? n.held[i] : one(n.prev, n.kp, n.np); return a.map((x, j) => mix(x, b[j], n.X)) }
    const val = []; this.frame = this.lamps.map((L, i) => {
      const v = val[i] = pose(L, i), c = n.cols[0].map((x, j) => mix(mix(mix(x, n.cols[1][j], v[1]), n.cols[2][j], v[2]), 1, spark))
      const y = clamp(n.level * dim * (L.lead ? 1 : dim ** DIM.bulb * this.duck) * v[0]), warm = smooth(.02 - y, 0, .02) * .5, w0 = tint([60, .12]), o = this.out[i]
      const q = this.grip && this.grip[i]
      return this.out[i] = o.map((p, j) => { let x = mix(c[j], w0[j], warm) * y; if (q) x = mix(x, q.rgb[j] * q.v, this.sunk); return ema(p, x, dt, x > p ? .02 : .07) }) }); this.val = val // 灯具より速い変化を作らない
    if (!fixed && this.bias > 0) { // 音がある間と、最初の音を待つ間は、見える下限を保つ。無音なら門が消す
      const max = Math.max(...this.out.flat())
      if (max > 0 && max < SEEN) for (const rgb of this.out) for (let j = 0; j < 3; j++) rgb[j] *= SEEN / max
      if (air < 1) this.frame = this.frame.map(rgb => rgb.map(v => v * air)) }
    return this.frame }
}

// ---- 点滅の数え方 (灯ごと・全体平均)。小さい明るさでも相対変化で数える ----
class Flash { constructor() { this.lo = this.hi = 0; this.dir = 0; this.edge = false; this.done = [] }
  push(t, v) { this.done = this.done.filter(x => t - x < 1); const big = (a, b) => b - a > .02 && (b - a) / b > .25
    if (this.dir !== 1 && big(this.lo, v)) { if (this.edge) this.done.push(t); this.edge = !this.edge; this.dir = 1; this.lo = this.hi = v }
    else if (this.dir !== -1 && big(v, this.hi)) { if (this.edge) this.done.push(t); this.edge = !this.edge; this.dir = -1; this.lo = this.hi = v }
    else { this.lo = Math.min(this.lo, v); this.hi = Math.max(this.hi, v) } return this.done.length } }
// 旧い評価用の入力(連続した拍番号)を契約の形に直す
function heard(f) { const g = f.grid; return { hits: f.hits, at_ms: f.t * 1000, low: f.low, mid: f.mid, high: f.high, loud: f.loud, signal: f.signal, grid: g && g.conf > 0 && g.bpm > 0 ? { period_ms: 60000 / g.bpm, anchor_ms: f.t * 1000 - (g.beat - Math.floor(g.beat)) * 60000 / g.bpm, downbeat: g.bar == null ? null : ((Math.floor(g.beat) % 4) + 4) % 4, confidence: g.conf } : null } }
root.Huebeat = { heard, BAR, EVERY, SOFT, RISE, WAIT, SOLO, SLOW, CALM, GLIDE, DIM, PEAK, TIER, SEEN, APART, EVENLY, Gate, BeatClock, GATE, CUE, SPARK, FINE, SNARE, PLAIN, COLOR, DUCK, SINK, Conductor, Section, Flash, T, LOOKS, PALETTES, LEVEL, HEAT, EVEN, tint, clamp, mix, smooth }
if (typeof module !== 'undefined') module.exports = root.Huebeat
})(typeof globalThis !== 'undefined' ? globalThis : this)
