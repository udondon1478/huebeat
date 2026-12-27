// 音の立ち上がりを見つける試作。listen に足す計算の正。外部依存なし。
// 5msごとに3帯域の強さを測り、直前より急に大きくなった所を「立ち上がり」とする。20msごとに、帯域ごとの最後の立ち上がり {at_ms, strength} を出す。
;(function (root) {
const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x))
// 双2次フィルタ(RBJ)。q=.7071
function biquad(type, hz, rate) {
  const w = 2 * Math.PI * hz / rate, c = Math.cos(w), al = Math.sin(w) / (2 * Math.SQRT1_2), a0 = 1 + al
  const b = type === 'lp' ? [(1 - c) / 2, 1 - c, (1 - c) / 2] : [(1 + c) / 2, -(1 + c), (1 + c) / 2]
  return { b0: b[0] / a0, b1: b[1] / a0, b2: b[2] / a0, a1: -2 * c / a0, a2: (1 - al) / a0, x: 0, y: 0 }
}
const BANDS = [
  { chain: [['hp', 30], ['lp', 130], ['lp', 130]], win: 4, rise: 4.5, back: 14, under: 10, delay: 10 },   // 低音: キック、ベース
  { chain: [['hp', 400], ['hp', 400], ['lp', 3000]], win: 2, rise: 6, back: 12, under: 15, delay: 5 },    // 中音: スネア、クラップ、声
  { chain: [['hp', 5000], ['hp', 5000]], win: 2, rise: 7, back: 10, under: 14, delay: 4 },                 // 高音: ハイハット
]
const FLOOR = -58, GAP = 18, FALL = 1.5   // 絶対の下限dBFS、次までの最短(5ms×18=90ms)、目安の強さが下がる速さ dB/秒
class Onset {
  constructor(rate, first_ms = 0) { this.rate = rate; this.hop = rate / 50; this.at = first_ms; this.n = 0
    this.b = BANDS.map(s => ({ s, f: s.chain.map(([t, hz]) => biquad(t, hz, rate)), e: new Float64Array(s.win), L: new Float64Array(s.back + 1).fill(-100), top: -100, wait: 0, armed: true, hit: { at_ms: -1e9, strength: 0 } })) }
  // mono: 20ms分(rate/50個)。戻り値は帯域ごとの最後の立ち上がり
  push(mono) { const start = this.at; this.at += 20
    for (const b of this.b) { const { s } = b; let fresh = false
      for (let q = 0; q < 4; q++) { const i0 = Math.floor(q * this.hop / 4), i1 = Math.floor((q + 1) * this.hop / 4); let sum = 0
        for (let i = i0; i < i1; i++) { let v = mono[i]; for (const f of b.f) { const y = f.b0 * v + f.x; f.x = f.b1 * v - f.a1 * y + f.y; f.y = f.b2 * v - f.a2 * y; v = y } sum += v * v }
        const k = this.n + q; b.e[k % s.win] = sum / (i1 - i0); let m = 0; for (const x of b.e) m += x
        const L = 10 * Math.log10(m / s.win * 2 + 1e-10)
        // 比べる相手: 今の窓と重ならない、少し前の一番小さい所
        let low = 1e9; for (let j = s.win - 1; j < s.back; j++) low = Math.min(low, b.L[(k - 1 - j + 1000 * (s.back + 1)) % (s.back + 1)])
        b.L[k % (s.back + 1)] = L; const rise = L - low
        b.top = Math.max(L, b.top - FALL * .005, -70); if (b.wait > 0) b.wait--; if (rise < s.rise * .5) b.armed = true
        if (b.armed && !b.wait && rise > s.rise && L > FLOOR && L > b.top - s.under) { b.armed = false; b.wait = GAP; fresh = true; b.hit = { at_ms: start + 5 * (q + 1) - s.delay, strength: 0 } }
        if (fresh) b.hit.strength = Math.max(b.hit.strength, clamp((L - b.top + 14) / 14) * clamp(rise / 12, .3)) } }
    this.n += 4; return this.b.map(b => b.hit) }
}
root.HuebeatOnset = { Onset, BANDS }
if (typeof module !== 'undefined') module.exports = root.HuebeatOnset
})(typeof globalThis !== 'undefined' ? globalThis : this)
