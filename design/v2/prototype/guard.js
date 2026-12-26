// 光の最後の関所。どの演出も、手の操作も、試し点灯も、必ずここを通ってから送る。外部依存なし。
// 順番: 演出の光(線形RGB 0..1) → 画面の明るさ → 上限 → 点滅の数 → 消灯。sRGBへの変換は送信側の既存の処理のまま。
;(function (root) {
const WINDOW = 1000, CATCH_UP = 200, STROBE_HZ = 4, STROBE_MAX = 5000, STROBE_REST = 10000, STROBE_BACK = 1000, SPREAD = 60
const STROBE_COLOR = [1, .62, .30]                     // 暖かい白。飽和した赤にならない
const max = Math.max, abs = Math.abs
const luma = c => .2126 * c[0] + .7152 * c[1] + .0722 * c[2]
// 「大きく変わった」の決まり。a=低い側、b=高い側
const ANY = (a, b) => b - a > 8 * 1.1920929e-7 * b       // 成分ごと: 丸め誤差を除く、どんなに小さな上下も数える (b72fd86 と同じ)
const LUM = (a, b) => b - a >= .1 && a < .8             // 輝度: 0.1以上で、暗い側が0.8未満
const RED = (a, b) => b - a > .0625                     // 飽和した赤らしさの変化
const BIG = (a, b) => b - a > .004 && b - a > .50 * b   // 灯をまたいで数える「明」: 50%超
// 上がりと下がりを1組と数える。値は不変に扱い、候補の計算では元を変えない
const newTrack = () => ({ lo: 0, hi: 0, dir: 0, half: false, done: [] })
function push(q, big, t, v) {
  const done = q.done.length && t - q.done[0] >= WINDOW ? q.done.filter(x => t - x < WINDOW) : q.done
  const up = q.dir !== 1 && big(q.lo, v), down = !up && q.dir !== -1 && big(v, q.hi)
  if (up || down) return { lo: v, hi: v, dir: up ? 1 : -1, half: !q.half, done: q.half ? [...done, t] : done }
  return { lo: Math.min(q.lo, v), hi: max(q.hi, v), dir: q.dir, half: q.half, done }
}
const redness = c => { const s = c[0] + c[1] + c[2]; return s > 0 && c[0] / s >= .8 ? max(0, c[0] - c[1] - c[2]) : 0 }
const SERIES = [[c => c[0], ANY], [c => c[1], ANY], [c => c[2], ANY], [c => max(...c), ANY], [luma, LUM], [redness, RED]]

class Guard {
  constructor(n) { this.n = n; this.s = { at: null, out: Array.from({ length: n }, () => [0, 0, 0]), big: [], rise: [], marks: [] }
    for (let i = 0; i <= n; i++) { this.s.big.push(SERIES.map(newTrack)) } for (let i = 0; i < n; i++) this.s.rise.push(newTrack())
    this.ramp = 0; this.strobe = { from: null, until: -1e9, back: -1e9 }; this.next = null }
  count(s, t, f) { // 光 f を時刻 t に出した後の数
    const mean = [0, 1, 2].map(j => f.reduce((a, c) => a + c[j], 0) / this.n), all = [...f, mean]
    const big = all.map((c, i) => SERIES.map(([v, b], k) => push(s.big[i][k], b, t, v(c))))
    let marks = s.marks.length && t - s.marks[0] >= WINDOW ? s.marks.filter(x => t - x < WINDOW) : s.marks
    const rise = f.map((c, i) => { const q = push(s.rise[i], BIG, t, max(...c)); if (q.dir === 1 && s.rise[i].dir !== 1 && (!marks.length || t - marks[marks.length - 1] > SPREAD)) marks = [...marks, t]; return q })
    return { at: t, out: f, big, rise, marks } }
  static most(rows) { let m = 0; for (const r of rows) for (const q of r) m = max(m, q.done.length); return m }
  fits(s, t, f, limit) { const a = this.count(s, t, f); if (Guard.most(a.big) > limit || a.marks.length > limit) return null
    const z = this.count(a, t, f.map(() => [0, 0, 0])); return Guard.most(z.big) <= limit ? a : null } // 次の瞬間に消灯しても収まる
  // policy: {cap, master, blackout, strobe_allowed, strobe_held}。戻り値は送る光。送れたら sent(時刻) を呼ぶ
  shape(t, want, p) {
    const S = this.strobe, dt = this.s.at === null ? 20 : max(0, t - this.s.at); let limit = 3
    if (p.strobe_allowed && p.strobe_held && !p.blackout) { if (S.from === null && !S.used && t >= S.until + STROBE_REST) { S.from = t; S.used = true } } else { if (S.from !== null) { S.until = S.back = t; S.from = null } S.used = !!p.strobe_held && S.used }
    if (S.from !== null && t - S.from >= STROBE_MAX) { S.until = S.back = t; S.from = null }
    let f = want.map(c => c.map(v => Math.min(1, max(0, v * p.master)) * p.cap)), hold = false
    if (p.blackout) { f = want.map(() => [0, 0, 0]); this.ramp = 0; this.next = this.count(this.s, t, f); return { out: f, held: false, strobe: false } }
    if (S.from !== null) { limit = 4; const on = ((t - S.from) * STROBE_HZ / 1000) % 1 < .4; f = want.map(() => STROBE_COLOR.map(v => on ? v * p.cap : 0)) }
    else if (t - S.back < STROBE_BACK) { limit = 4; this.ramp = max(this.ramp, STROBE_BACK - (t - S.back)) }
    const aim = f; if (S.from === null && this.ramp > 0) { const a = Math.min(1, dt / this.ramp); f = f.map((c, i) => c.map((v, j) => this.s.out[i][j] + (v - this.s.out[i][j]) * a)) }
    let next = this.fits(this.s, t, f, limit)
    if (!next) { hold = true; f = this.s.out; next = this.count(this.s, t, f); this.ramp = max(CATCH_UP, t - S.back < STROBE_BACK ? STROBE_BACK - (t - S.back) : 0) } else if (S.from === null) this.ramp = max(0, this.ramp - dt)
    this.next = next; this.aim = aim; return { out: f, held: hold, strobe: S.from !== null } }
  sent(t) { if (!this.next) return; const n = this.next, late = t - n.at // 送り終えた時刻を、点滅の時刻とする
    if (late > 0) { const fix = q => q.done[q.done.length - 1] === n.at ? { ...q, done: [...q.done.slice(0, -1), t] } : q; n.big = n.big.map(r => r.map(fix)); if (n.marks[n.marks.length - 1] === n.at) n.marks = [...n.marks.slice(0, -1), t]; n.at = t }
    this.s = n; this.next = null }
}
// 操作の置き場所。時計は外から渡す
class Desk { constructor(cap = .5) { this.cap = cap; this.master = 1; this.blackout = false; this.last = -1e9; this.strobe_allowed = false; this.strobe_held = false }
  black(t) { if (t - this.last < 400) return this.blackout; this.last = t; this.blackout = !this.blackout; if (this.blackout) this.strobe_held = false; return this.blackout }
  policy() { return { cap: this.cap, master: this.master, blackout: this.blackout, strobe_allowed: this.strobe_allowed, strobe_held: this.strobe_held } } }
root.HuebeatGuard = { Guard, Desk, luma, redness }
if (typeof module !== 'undefined') module.exports = root.HuebeatGuard
})(typeof globalThis !== 'undefined' ? globalThis : this)
