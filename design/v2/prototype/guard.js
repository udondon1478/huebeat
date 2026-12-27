// 光の最後の関所。どの演出も、手の操作も、試し点灯も、必ずここを通ってから送る。外部依存なし。
// 順番: 演出の光(線形RGB 0..1) → 画面の明るさ → 上限 → 点滅の数 → 消灯。sRGBへの変換は送信側の既存の処理のまま。
;(function (root) {
const WINDOW = 1000, CATCH_UP = 200, STROBE_MS = 285, STROBE_MAX = 5000, STROBE_REST = 10000, STROBE_BACK = 1000, SPREAD = 60
const STROBE_COLOR = [1, .62, .30]                     // 暖かい白。飽和した赤にならない
const max = Math.max, abs = Math.abs
const luma = c => .2126 * c[0] + .7152 * c[1] + .0722 * c[2]
// 「大きく変わった」の決まり。a=低い側、b=高い側
const ANY = (a, b) => b - a > 8 * 2 ** -23 * b
const LUM = (a, b) => b - a >= .1 && a < .8             // 輝度: 0.1以上で、暗い側が0.8未満
const RED = (a, b) => b - a > .5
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
const saturated = c => c[0] > 0 && c[0] >= .8 * (c[0] + c[1] + c[2]) ? 1 : 0
const SERIES = [[c => c[0], ANY], [c => c[1], ANY], [c => c[2], ANY], [c => max(...c), ANY], [luma, LUM], [saturated, RED]]
const F = Math.fround, mul = (x,y) => F(F(x)*y)
const oldLuma = ([r,g,b]) => F(F(mul(.2126,r)+mul(.7152,g))+mul(.0722,b))
const oldRed = ([r,g,b]) => r>0 && r>=mul(.8,F(F(r+g)+b)) ? 1 : 0
const OLD = [...SERIES.slice(0,4).map(([v]) => [v,(a,b)=>F(b-a)>mul(8*2**-23,b)]),
  [oldLuma,(a,b)=>F(b-a)>=F(.1)&&a<F(.8)], [oldRed,RED]]
const axes = [...SERIES,...OLD,[redness,(a,b)=>b-a>.0625]]

// 送信の16ビット化で消える変化や遅れる変化もある。元の判定を残し、
// 受信側の上がり・下がりを別々に数え、伝送の揺れに20msを残す。
const wireValue = v => {
  const x = F(v)
  const y = x <= F(.0031308) ? mul(12.92,x) : F(mul(1.055,F(x ** F(1/2.4))) - F(.055))
  const s = F(Math.round(F(y * 65535)) / 65535)
  return s <= F(.04045) ? F(s / F(12.92)) : F(F(F(s + F(.055)) / F(1.055)) ** F(2.4))
}
function wirePush(q,t,v,edge) {
  const up=q.up.filter(a=>t-a<1020), down=q.down.filter(a=>t-a<1020)
  if(q.dir!==1 && F(v-q.lo)>=F(edge)) return {lo:v,hi:v,dir:1,up:[...up,t],down}
  if(q.dir!==-1 && F(q.hi-v)>=F(edge)) return {lo:v,hi:v,dir:-1,up,down:[...down,t]}
  return {lo:Math.min(q.lo,v),hi:max(q.hi,v),dir:q.dir,up,down}
}
class Guard {
  constructor(n) { this.n = n; this.s = { wire:Array.from({length:n*3+10},()=>({lo:0,hi:0,dir:0,up:[],down:[]})), at: null, out: Array.from({ length: n }, () => [0, 0, 0]), big: [], rise: [], marks: [], jumps: [], recent: Array.from({length:n}, () => ({last:-Infinity, samples:[]})) }
    for (let i = 0; i <= n; i++) { this.s.big.push(axes.map(newTrack)) } for (let i = 0; i < n; i++) this.s.rise.push(newTrack())
    this.ramp = 0; this.strobe = { from: null, until: -1e9, back: -1e9 }; this.next = null }
  count(s, t, f) { // 光 f を時刻 t に出した後の数
    const mean = [0, 1, 2].map(j => f.reduce((a, c) => a + c[j], 0) / this.n), all = [...f, mean]
    const old = f.map(c=>c.map(F))
    old.push([0,1,2].map(j=>F(old.reduce((sum,c)=>F(sum+c[j]),0)/this.n)))
    const big = all.map((c, i) => axes.map(([v, b], k) => push(s.big[i][k], b, t, v(k>=6 && k<12?old[i]:c))))
    let marks = s.marks.length && t - s.marks[0] >= WINDOW ? s.marks.filter(x => t - x < WINDOW) : s.marks
    const rise = f.map((c, i) => { const q = push(s.rise[i], BIG, t, max(...c)); if (q.dir === 1 && s.rise[i].dir !== 1 && (!marks.length || t - marks[marks.length - 1] > SPREAD)) marks = [...marks, t]; return q })
    const jumps = s.jumps.filter(x => t - x < WINDOW)
    const recent = f.map((c, i) => {
      let {last, samples} = s.recent[i]
      samples = samples.filter(([at]) => t - at <= 200)
      const v = max(...c)
      if (t - last > 200 && samples.some(([, low]) => BIG(low, v))) {
        samples = []; last = t
        if (!jumps.length || t - jumps.at(-1) > SPREAD) jumps.push(t)
      }
      samples.push([t, v]); return {last, samples}
    })
    // A held level can itself trigger a jump once the 200 ms cooldown expires.
    const pending = recent.filter(({last, samples}, i) => samples.some(([at, low]) => at > last && BIG(low, max(...f[i])))).map(q=>q.last+201)
    // 受信側と同じ順で16ビットから戻し、全灯平均のRGB・最大成分・輝度も数える。
    const decoded = f.map(c => c.map(wireValue))
    const area = [0,1,2].map(j => decoded.reduce((a,c) => F(a + F(c[j]/this.n)), 0))
    const values = [...area, max(...area), oldLuma(area)]
    const wire = decoded.flat().map((v,i) => wirePush(s.wire[i],t,v,1e-6))
    // 大きな変化は境目を越える時刻が違うため、別の履歴を使う。
    for (const edge of [.004,.05]) {
      for (const v of values) wire.push(wirePush(s.wire[wire.length],t,v,edge))
    }
    return { wire, at: t, out: f, big, rise, marks, jumps, recent, pending } }
  static most(rows) { let m = 0; for (const r of rows) for (const q of r) m = max(m, q.done.length); return m }
  fits(s, t, f, limit) { const a = this.count(s, t, f)
    const z = this.count(a, t, f.map(() => [0, 0, 0]))
    const start = this.strobe.back
    const fits = events => events.length <= limit && !(this.strobe.from===null && events.filter(x=>x>=start).length>3)
    if (z.wire.some(q=>!fits(q.up)||!fits(q.down))) return null
    if (!fits(a.marks) || !fits(a.jumps) || z.big.some(row=>row.some(q=>!fits(q.done)))) return null
    // A delayed submission may fall outside a 60 ms group.
    const split = (events, fresh) => fresh && events.length && t-events.at(-1)<=SPREAD &&
      !fits([...events.filter(x=>events.at(-1)+61-x<WINDOW),events.at(-1)+61])
    if(split(s.marks,a.rise.some((q,i)=>q.dir===1&&s.rise[i].dir!==1)))return null
    if(split(s.jumps,a.recent.some((q,i)=>q.last!==s.recent[i].last)))return null
    let future=a.jumps.slice()
    if (a.recent.some((q,i)=>q.last!==s.recent[i].last) && s.jumps.length && t-s.jumps.at(-1)<=SPREAD) future.push(s.jumps.at(-1)+61)
    for (const due of [...new Set(a.pending)].sort((x,y)=>x-y)) {
      const at=max(due,(future.at(-1)??-Infinity)+61)
      future=future.filter(x=>at-x<WINDOW);future.push(at)
      if (!fits(future))return null
    }
    return a }
  // policy: {cap, master, blackout, strobe_allowed, strobe_held}。戻り値は送る光。送れたら sent(時刻) を呼ぶ
  shape(t, want, p) {
    const S = this.strobe, dt = this.s.at === null ? 20 : max(0, t - this.s.at); let limit = 3, ramp = this.ramp
    if (!p.low_stimulation && p.strobe_allowed && p.strobe_held && !p.blackout) { if (S.from === null && !S.used && t >= S.until + STROBE_REST) { S.from = t; S.used = true } } else { if (S.from !== null) { S.until = S.back = t; S.from = null } S.used = !!p.strobe_held && S.used }
    if (S.from !== null && t - S.from >= STROBE_MAX) { S.until = S.back = t; S.from = null }
    let f = want.map(c => c.map(v => Math.min(1, max(0, v * p.master)) * p.cap)), hold = false
    if (p.blackout) { f = want.map(() => [0, 0, 0]); this.nextRamp = 0; this.next = this.count(this.s, t, f); return { out: f, held: false, strobe: false } }
    if (S.from !== null) { limit = 4; const on = (t - S.from) % STROBE_MS < 100; f = want.map(() => STROBE_COLOR.map(v => on ? v * p.cap : 0)) }
    else if (t - S.back < STROBE_BACK) { limit = 4; ramp = max(ramp, STROBE_BACK - (t - S.back)) }
    if (p.low_stimulation) limit=1
    const aim = f; if (S.from === null && ramp > 0) { const a = Math.min(1, dt / ramp); f = f.map((c, i) => c.map((v, j) => this.s.out[i][j] + (v - this.s.out[i][j]) * a)) }
    let next = this.fits(this.s, t, f, limit)
    if (!next) { hold = true; f = this.s.out; next = this.count(this.s, t, f); ramp = max(CATCH_UP, t - S.back < STROBE_BACK ? STROBE_BACK - (t - S.back) : 0) } else if (S.from === null) ramp = max(0, ramp - dt)
    this.nextRamp = ramp; this.next = next; this.aim = aim; return { out: f, held: hold, strobe: S.from !== null } }
  sent(t) { if (!this.next) return
    this.ramp = this.nextRamp
    this.s = t > this.next.at ? this.count(this.s,t,this.next.out) : this.next
    this.next = null }
}
// 操作の置き場所。時計は外から渡す
class Desk { constructor(cap = .5) { this.cap = cap; this.master = 1; this.blackout = false; this.last = -1e9; this.low_stimulation = false; this.strobe_allowed = false; this.strobe_held = false }
  black(t) { if (!this.blackout) { this.blackout = true; this.strobe_held = false; this.last = t }
    else if (t - this.last >= 400) this.blackout = false; return this.blackout }
  policy() { return { low_stimulation: this.low_stimulation, cap: this.cap, master: this.master, blackout: this.blackout, strobe_allowed: this.strobe_allowed, strobe_held: this.strobe_held } } }
root.HuebeatGuard = { Guard, Desk, luma, redness }
if (typeof module !== 'undefined') module.exports = root.HuebeatGuard
})(typeof globalThis !== 'undefined' ? globalThis : this)
