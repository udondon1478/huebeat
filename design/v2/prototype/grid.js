// 拍のモデル(Beat This!)の出力から、拍と小節の格子を決める試作。crates/listen/src/grid.rs の Tracker を置き換える計算の正。外部依存なし。
// 入力: 毎秒1回、直前6秒の拍と小節の頭の出力(logit、20msごと300個ずつ)。出力: {period_ms, anchor_ms, downbeat, confidence} か null
// 考え方: モデルの山は、難しい曲でも7割以上が本当の拍に乗る。抜けや余分な山があっても、
//  1. テンポを1オクターブ(110〜220BPM)に絞って全部試し、拍の所に山が集まる格子を選ぶ。倍と半分で迷わない
//  2. 今の格子を持ち続け、別の格子が続けて勝った時だけ乗り換える
//  3. 1つおきの拍しか鳴っていない時だけ、半分の速さで出す(どちらの拍が強いかが分かる)
//  4. 小節の頭は、長い時間の投票で決める
;(function (root) {
const FR = 20, WIN = 300, KEEP = 1000            // 1コマのms、モデルの窓、つなげて覚える長さ(20秒)
const G = {
  slow: 550, fast: 270, step: .002,               // 試す拍の長さ(ms)と刻み
  tau: 5, span: 12,                               // 新しい方を重く見る時定数と、見る長さ(秒)
  recent: 3, doubt: .35, quick: 2.5,               // 最近の山がこの割合より格子を外れたら、短い時定数で比べ直す(秒、割合、秒)
  join: .5, lost: .2,                             // 新しい格子の下限、手放す下限
  beat: .06, clear: .85, swap: .35,               // 差とみなす下限、はっきりした格子の点、乗り換えるまでにためる勝ち差
  turn: .2, ratio: .3,                            // 起きにくい乗り換え(半拍ずれ、3対2など)の割引
  keep: .1,                                       // 当てはめに混ぜる、今までの格子の拍の重さ
  hole: 300,                                      // 窓の終わりがこのコマ数(窓の長さ)より長く空いたら、間を聴いていないので、はじめからやり直す
  brief: 15, blank: 20, since: 100, few: 2, apart: .45, settle: 200, regret: 750, // 音が途切れた後。brief コマ以下の途切れは疑わない。それより長ければ、続きの音が since コマ、山の強さの和が few たまった時に、格子を外れる割合が apart を超えれば別の曲とみなす。blank コマより長い途切れの後は、見分けるまで使わない。別の曲なら、settle コマ聴くまで使わない。同じ曲とみなした後も、regret コマの間に外れが times 回続けば、別の曲だったとみなす
  young: .1, old: .25, wary: .3, forget: 5, faint: [.5, .6], // 確信度: できたばかりの引き算、10秒続いた時の足し算、起きにくい乗り換えの後の引き算(はっきりするか、別の格子に負けずに forget 秒続くまで)、使わない山の高さとふつうに使う高さ
  astray: .55, times: 2, cap: .3,                 // 最近の山がこの割合より格子を外れた回が続いたら(回数)、確信度をここまで下げて早く手放す。曲が替わった直後のため
  half: .35, full: .6,                            // 弱い拍が強い拍のこの割合を下回れば半分の速さ、上回れば戻す
  bar: 15, share: .5, lead: 1.35,                 // 小節の投票の時定数(秒)、頭と認める割合、2番目との比
}
const sig = x => 1 / (1 + Math.exp(-x)), mod = (a, n) => ((a % n) + n) % n
class Tracker {
  constructor() { this.reset() }
  reset() { this.windows = []; this.cur = null; this.rival = null; this.votes = new Float64Array(8); this.half = null; this.low = 0; this.lag = 0; this.off = 0; this.dt = 1; this.from = -Infinity; this.cut = null; this.past = null; this.seen = -Infinity }
  // 窓の重なりを、端を軽くして平均する(今までと同じ)
  stitch(end) {
    const start = Math.max(0, end - KEEP), n = end - start, b = new Float64Array(n), d = new Float64Array(n), w = new Float64Array(n)
    for (const [e, y] of this.windows) { const first = e - WIN
      for (let j = Math.max(0, start - first); j < WIN; j++) { const i = first + j - start, k = (Math.min(j + 1, 314 - j, 50) / 50) ** 2 + .001; b[i] += y[j] * k; d[i] += y[WIN + j] * k; w[i] += k } }
    for (let i = 0; i < n; i++) if (w[i] > 0) { b[i] = sig(b[i] / w[i]); d[i] = sig(d[i] / w[i]) }
    return { start, n, b, d } }
  // 格子(周期 p コマ、位置 a コマ)の点。拍の所の強さの平均と、山のうち拍に乗る割合の、調和平均
  score(p, a) { let s = 0, w = 0
    for (let x = this.n - 1 - mod(this.n - 1 - a, p); x >= this.lo; x -= p) { const i = Math.round(x); s += this.near[i] * this.wt[i]; w += this.wt[i] }
    return w > 0 && s > 0 ? 2 / (w / s + this.mass / s) : 0 }
  search(p0, p1, step) { let best = null
    for (let p = p0; p <= p1; p *= 1 + step) { const m = Math.ceil(p); for (let a = 0; a < m; a++) { const x = this.n - 1 - a, e = this.score(p, x); if (!best || e > best.e) best = { e, p, a: x } } }
    return best }
  // 新しい山ほど重くする。tau: 秒
  weigh(tau) { const { n, b } = this, wt = this.wt = new Float64Array(n); let sq = 0; this.peaks = []; this.mass = 0
    for (let i = this.lo; i < n; i++) wt[i] = Math.exp((i - n) / 50 / tau)
    for (let i = this.lo; i < n - 1; i++) if (b[i] > .1 && b[i] >= b[i - 1] && b[i] > b[i + 1] && b[i] >= (b[i - 2] ?? 0) && b[i] >= (b[i + 2] ?? 0)) { const q = b[i - 1] - 2 * b[i] + b[i + 1]; this.peaks.push([i + (q < 0 ? .5 * (b[i - 1] - b[i + 1]) / q : 0), b[i] * wt[i], b[i]]); this.mass += b[i] * wt[i]; sq += b[i] * b[i] * wt[i] }
    this.firm = sq / Math.max(1e-9, this.mass) } // 山の高さの平均。高い山ほど重い
  best() { const g = this.peaks.length > 3 ? this.search(G.fast / FR, G.slow / FR, G.step) : null; return g && this.refine(g) }
  // 最近の山のうち、格子(と、その真ん中)に乗らない割合。曲が急に替わると、ここが先に上がる
  miss(g) { let off = 0, all = 0; for (const [t, , k] of this.peaks) if (t > this.n - G.recent * 50) { const z = (t - g.a) / g.p; all += k; if (Math.abs(z - Math.round(z)) * g.p > 3) off += k } return off / Math.max(all, 2) }
  // 途切れの後の音が、今までの格子に乗っているか。乗っていなければ別の曲なので、途切れより前を忘れる
  judge(start) { const { at, p, was } = this.cut, from = at - start
    if (p && this.n - from > WIN) { this.cut = null; return } // 6秒たっても山が足りない。ふつうの決まりに任せる
    let off = 0, all = 0; if (p) { if (this.n - from < G.since) return
      for (const [t, , k] of this.peaks) if (t > from + 5) { const z = (t + start - was) / p; all += k; if (Math.abs(z - Math.round(z)) * p > 2) off += k }
      if (all < G.few) return }
    this.cut = null; if (p && off <= G.apart * all) { this.past = { at, until: start + this.n + G.regret }; return } // 同じ曲の続き
    this.forget(at, start) }
  forget(at, start) { this.from = at; this.cur = this.rival = this.past = null; this.lo = Math.max(this.lo, at - start); this.weigh(G.tau) }
  // 山の時刻に直線を当て、周期と位置を細かく直す。old: 今までの格子。その直近の拍も弱い山として混ぜ、山の少ない所で流されないようにする
  refine(g, old) { let { p, a } = g; const m = old ? Array.from({ length: 12 }, (_, i) => [old.a - i * old.p, G.keep]) : []
    for (const tol of [2.6, 2]) { let n = 0, sx = 0, sy = 0, xx = 0, xy = 0
      for (const [t, k] of this.peaks.concat(m)) { const i = Math.round((t - a) / p); if (Math.abs(t - a - i * p) < tol) { n += k; sx += k * i; sy += k * t; xx += k * i * i; xy += k * i * t } }
      const q = xx * n - sx * sx; if (n < 1.5 || q < 1e-6) return g; const p2 = (xy * n - sx * sy) / q; if (Math.abs(p2 / p - 1) > .015) return g; p = p2; a = (sy - p * sx) / n }
    a += Math.round((this.n - 1 - a) / p) * p; return { p, a, e: this.score(p, a) } }
  // 同じ曲の中では起きにくい乗り換え(同じテンポのまま半拍ずれる、3対2や4対3のテンポになる)は、勝ち差を割り引く
  odd(r, z) { if (Math.abs(r - 1) < .02) return Math.abs(Math.abs(z - Math.round(z)) - .5) < .15 ? G.turn : 1; return [3 / 4, 2 / 3, 4 / 3, 3 / 2, 4 / 5, 5 / 4].some(x => Math.abs(r / x - 1) < .02) ? G.ratio : 1 }
  // cut: 最後の途切れの後、音が戻ったコマ。hush: その途切れの長さ(コマ)。途切れが無ければ省く
  update(end, out, cut = null, hush = 0) {
    const last = this.windows[this.windows.length - 1]; if (last && (end <= last[0] || end - last[0] > G.hole)) this.reset()
    this.dt = this.windows.length ? (end - last[0]) / 50 : 1 // 前の窓からの秒。続いた長さ、小節の投票、印の期限は回数でなく時間で数える(遅いPCでは2秒おき)
    while (this.windows.length && end - this.windows[0][0] >= KEEP) this.windows.shift(); this.windows.push([end, out])
    if (cut !== null && cut > this.seen && hush > G.brief) { this.seen = cut; this.cut = { at: cut, hush, p: this.cur?.p, was: this.cur?.at } } // was, p: 途切れる前の格子。にじり寄る前のもので見分ける
    const { start, n, b, d } = this.stitch(end); this.n = n; this.lo = Math.max(1, n - G.span * 50, this.from - start)
    this.near = new Float64Array(n); this.b = b; for (let i = this.lo; i < n; i++) this.near[i] = Math.max(b[i - 1], b[i], b[i + 1] ?? 0)
    this.weigh(G.tau); if (this.cut) this.judge(start)
    else if (this.past) { if (end > this.past.until) this.past = null; else if (this.off >= G.times) this.forget(this.past.at, start) } // 同じ曲とみなしたのが見誤りだった
    this.heard = end - this.from
    let best = this.best(), cur = this.cur, odd = false
    if (cur) { const a = cur.at - start, back = a + Math.round((n - 1 - a) / cur.p) * cur.p; let q = { p: cur.p, a: back, e: 0 } // 今の格子のまわりだけを試す
      for (const f of [-.004, 0, .004]) for (let o = -2; o <= 2; o++) { const p = cur.p * (1 + f), e = this.score(p, back + o); if (e > q.e) q = { p, a: back + o, e } }
      q = this.refine(q, { p: cur.p, a: back }); if (this.miss(q) > G.doubt) { this.weigh(G.quick); const fast = this.best(); if (fast && fast.e > G.clear) { best = fast; q.e = this.score(q.p, q.a) } else this.weigh(G.tau) } // 疑わしい時は、最近だけで比べ直す。はっきりした別の格子が無ければ元のまま
      cur = { ...q, at: q.a + start, odd: q.e < G.clear ? cur.odd : 0, n: cur.n + this.dt, k: Math.round((q.a + start - cur.at) / cur.p) }
      const z = best && (best.a - q.a) / q.p, same = best && Math.abs(best.p / q.p - 1) < .02 && Math.abs(z - Math.round(z)) < .15
      // 別の格子の勝ち差をためる。はっきりした格子ほど早くたまる。静かな所で一瞬だけ勝つ裏拍や3対2には乗らない
      const gain = best && !same && best.e > G.join ? Math.max(0, best.e - q.e - G.beat) * Math.min(1, Math.max(.2, (best.e - G.join) / (G.clear - G.join))) * this.odd(best.p / q.p, z) : 0
      const again = gain > 0 && this.rival && Math.abs(best.p / this.rival.p - 1) < .02
      this.rival = gain > 0 ? { p: best.p, sum: (again ? this.rival.sum : 0) + gain } : null; this.lag = gain > 0 ? best.e - q.e : 0; if (!(gain > 0)) cur.odd = Math.max(0, cur.odd - this.dt)
      this.low = q.e < G.lost ? this.low + 1 : 0
      if ((this.rival && this.rival.sum >= G.swap) || this.low > 2) { odd = this.rival && this.odd(best.p / q.p, z) < 1; cur = null } }
    if (!cur) { this.cur = null; this.votes.fill(0); this.half = null; this.rival = null; this.low = 0; this.lag = 0
      if (!best || best.e < G.join) return null; cur = { ...best, at: best.a + start, n: 0, k: 0, odd: odd ? G.forget : 0 } }
    this.cur = cur
    // 強い拍と弱い拍。偶数番目は anchor から数える
    this.turn(cur.k); const s = [0, 0], w = [0, 0], v = new Float64Array(8)
    for (let i = 0, x = cur.a; x >= this.lo; x -= cur.p, i--) { const j = Math.round(x), m = mod(i, 2); if (j >= n) continue; s[m] += this.near[j] * this.wt[j]; w[m] += this.wt[j]
      if (cur.n === 0 || x > n - 1 - 50 * this.dt) v[mod(i, 8)] += Math.max(d[j - 1], d[j], d[j + 1] ?? 0) }
    const m = s.map((x, i) => x / Math.max(1e-9, w[i])), strong = m[0] >= m[1] ? 0 : 1, r = m[1 - strong] / Math.max(1e-9, m[strong])
    // 838: 時計が2拍を1と数えるのは143BPMより上だけ。それより遅い曲を半分にすると、光の間隔が倍と半分を行き来する
    if (this.half === null ? r < G.half : r > G.full) this.half = this.half === null && r < G.half && cur.p * 2 * FR < 838 ? strong : null
    // 小節の投票
    for (let i = 0; i < 8; i++) this.votes[i] = this.votes[i] * Math.exp(-this.dt / G.bar) + v[i]
    return this.output(end, cur, start) }
  turn(k) { if (!k) return; const v = this.votes.slice(); for (let i = 0; i < 8; i++) this.votes[mod(i - k, 8)] = v[i]; if (this.half !== null) this.half = mod(this.half - k, 2) }
  output(end, cur, start) {
    const h = this.half !== null, c = [0, 0, 0, 0]; if (h) for (let i = 0; i < 4; i++) c[i] = this.votes[mod(this.half + 2 * i, 8)]; else for (let i = 0; i < 8; i++) c[i % 4] += this.votes[i]
    const sum = c.reduce((a, b) => a + b, 0), o = [0, 1, 2, 3].sort((a, b) => c[b] - c[a]), ok = sum > .8 && c[o[0]] > G.share * sum && c[o[0]] > G.lead * c[o[1]]
    // c[j]: anchor から j 拍あと(モデル4で)が小節の頭
    return { period_ms: cur.p * FR * (h ? 2 : 1), anchor_ms: (cur.at + (h ? this.half * cur.p : 0)) * FR, downbeat: ok ? mod(-o[0], 4) : null, confidence: this.sure(cur) } }
  // 確信度。続いているほど確かで、別の格子に負けている間は下げる
  // 山がどれも低い(モデル自身が拍と思っていない)間は、どんなにそろっていても使わない。伸びる和音だけの所で、無い拍を信じないため
  sure(cur) { this.off = this.miss(cur) > G.astray ? this.off + 1 : 0; const top = this.off >= G.times || (this.cut && this.cut.hush > G.blank) || this.heard < G.settle ? G.cap : 1
    const z = Math.min(1, Math.max(0, (this.firm - G.faint[0]) / (G.faint[1] - G.faint[0])))
    return Math.min(top, z * Math.max(0, Math.min(1, cur.e - G.young + (G.young + G.old) * Math.min(1, cur.n / 10) - Math.max(0, this.lag) - (cur.odd ? G.wary : 0)))) }
}
root.HuebeatGrid = { Tracker, G }
if (typeof module !== 'undefined') module.exports = root.HuebeatGrid
})(typeof globalThis !== 'undefined' ? globalThis : this)
