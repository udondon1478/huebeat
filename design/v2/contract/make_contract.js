// 移植の答え合わせ用の入力と期待値を作る。   node make_contract.js         作り直す
//                                             node make_contract.js --check  今のファイルと同じ結果になるかだけ見る
// 期待値は、書き出した入力ファイルを読み直して計算する。移植側も同じファイルだけで同じ答えになる。
const fs = require('fs'), path = require('path'), H = require('../prototype/conductor.js'), { Guard, Desk } = require('../prototype/guard.js')
const CHECK = process.argv.includes('--check'), RUST = !process.argv.includes('--no-rust'); let bad = 0 // --no-rust: 移植前に試作と答えだけを直す時。Rust の定数は書かない
const put = (name, text) => {
  const p = path.join(__dirname, name)
  if (CHECK) {
    let actual = fs.existsSync(p) && fs.readFileSync(p, 'utf8')
    // The app fixtures and generated Rust live outside the LF-only contract directory.
    if (actual && name.startsWith('../')) actual = actual.replace(/\r\n/g, '\n')
    const same = actual === text
    if (!same) bad++
    console.log(same ? '同じ ' : '違う ', name)
  } else {
    fs.writeFileSync(p, text)
    console.log(name, (text.length / 1024).toFixed(0) + 'KB')
  }
  if (name === 'audition-heard.csv' || name === 'expected-audition.csv') {
    put('../../../crates/conductor/' + name, text)
  }
  return text
}
if (RUST) put('../../../crates/conductor/src/tuning.rs', require('./tuning.js')(H))
const csv = (head, rows) => head + '\n' + rows.map(r => r.join(',')).join('\n') + '\n'
const read = text => { const [h, ...r] = text.trim().split('\n').map(l => l.split(',')); return r.map(x => Object.fromEntries(h.map((k, i) => [k, x[i] === '' ? null : isNaN(x[i]) ? x[i] : +x[i]]))) }
const LAMPS = [{ x: 0, strip: true }, { x: -.8 }, { x: .2 }, { x: .8 }]

// ---- 1. 10分の曲 ----
let s = 20261226; const r = () => (s = s * 48271 % 2147483647) / 2147483647
const N = { bpm: 126, low: -13, mid: -20, high: -28, kick: 14, conf: .95, bar: 1, gain: 0 }
const PLAN = [['無音', 12, { silent: 1 }], ['曲の前の雑音', 14, { low: -62, mid: -57, high: -62, kick: 0, conf: .05 }], ['曲A', 75, { wobble: 1 }], ['休み', 24, { low: -46, mid: -26, high: -40, kick: 0, conf: .8 }], ['盛り上げ', 15, { low: -44, mid: -24, high: z => -38 + 20 * z, kick: 0 }], ['山場', 45, { low: -11, mid: -16, high: -23 }],
  ['拍を見失う', 20, { conf: .2 }], ['1拍目が不明', 40, { bar: 0 }], ['低音だけ抜く', 8, { low: -42, kick: 0 }], ['曲Aに戻る', 30, {}], ['曲B 174', 60, { bpm: 174, low: -15, mid: -18, high: -25 }], ['音量だけ12dB下げる', 70, { bpm: 174, low: -15, mid: -18, high: -25, gain: -12 }],
  ['音量を戻す', 45, { bpm: 174, low: -15, mid: -18, high: -25 }], ['間違った拍', 12, { bpm: 128, off: .4 }], ['曲C', 50, { bpm: 128, mid: -17, high: -30 }], ['短い途切れ', 1.4, { bpm: 128, silent: 1 }], ['曲C続き', 30, { bpm: 128, mid: -17, high: -30 }], ['曲の後の雑音', 25, { low: -62, mid: -57, high: -62, kick: 0, conf: .05 }], ['無音', 23.6, { silent: 1 }]]
const heard = [], grids = [], secs = []; let t = 0, beat = 0, due = 1000
for (const [name, sec, o] of PLAN) { const g = { ...N, ...o }, n = Math.round(sec * 50); secs.push([t, name]); for (let i = 0; i < n; i++) { const z = i / n, bpm = g.bpm * (g.wobble ? 1 + .004 * Math.sin(t / 5000) : 1); beat += bpm / 3000; const p = beat % 1, kick = p < .25 ? 0 : -g.kick * Math.min(1, (p - .25) * 4)
  const low = g.silent ? -90 : g.low + kick + g.gain, mid = g.silent ? -90 : g.mid + r() - .5 + g.gain, high = g.silent ? -90 : (typeof g.high === 'function' ? g.high(z) : g.high) + 2 * r() - 1 + g.gain, loud = 10 * Math.log10(10 ** (low / 10) + 10 ** (mid / 10) + 10 ** (high / 10))
  heard.push([t, low.toFixed(2), mid.toFixed(2), high.toFixed(2), loud.toFixed(2), loud > -60 ? 1 : 0])
  if (t >= due) { due += 1000; const b = beat + (g.off || 0), whole = Math.floor(b - .3), period = 60000 / bpm * (1 + (r() - .5) * .002); grids.push(g.silent ? [t, '', '', '', 0] : [t, period.toFixed(3), (t - (b - whole) * 60000 / bpm + (r() - .5) * 12).toFixed(2), g.bar ? ((whole % 4) + 4) % 4 : '', (g.conf - .03 * r()).toFixed(3)]) }
  t += 20 } }
const OPS = [[90000, 'master', .6], [96000, 'master', 1], [130000, 'blackout', ''], [130200, 'blackout', ''], [133000, 'blackout', ''], [245000, 'next', ''], [262000, 'keep', 1], [290000, 'keep', 0], [300000, 'look', 'call'], [330000, 'bias', 1.3], [350000, 'bias', 1], [410000, 'strobe', 1], [417000, 'strobe', 0], [420000, 'strobe', 1], [421000, 'strobe', 0]]
const fHeard = put('heard.csv', csv('at_ms,low,mid,high,loud,signal', heard)), fGrid = put('grids.csv', csv('at_ms,period_ms,anchor_ms,downbeat,confidence', grids)), fOps = put('ops.csv', csv('at_ms,op,value', OPS))

const K = read(fHeard), Gr = read(fGrid), O = read(fOps), c = new H.Conductor(LAMPS, 7), desk = new Desk(.5), gd = new Guard(4); desk.strobe_allowed = true
let gi = -1, oi = 0; const e1 = [], e2 = []; const f4 = v => v.toFixed(5)
for (const h of K) { const at = h.at_ms; while (gi + 1 < Gr.length && Gr[gi + 1].at_ms <= at) gi++
  while (oi < O.length && O[oi].at_ms <= at) { const { op, value } = O[oi++]; if (op === 'next') c.next(); else if (op === 'keep') c.keep = !!value; else if (op === 'look') c.manual(value); else if (op === 'bias') c.bias = value; else if (op === 'blackout') desk.black(at); else if (op === 'master') desk.master = value; else if (op === 'strobe') desk.strobe_held = !!value }
  const g = gi >= 0 && Gr[gi].period_ms ? Gr[gi] : null, want = c.step({ ...h, signal: !!h.signal, grid: g }, at), out = gd.shape(at, want, desk.policy()); gd.sent(at)
  if (at % 100 === 0) { e1.push([at, c.sec.kind, c.look, c.pal.id, f4(c.clock.K), f4(c.w), ...want.flat().map(f4)]); e2.push([at, out.held ? 1 : 0, out.strobe ? 1 : 0, ...out.out.flat().map(f4)]) } }
const cols = [0, 1, 2, 3].flatMap(i => ['r', 'g', 'b'].map(x => x + i)).join(',')
put('expected-conductor.csv', csv('at_ms,kind,look,palette,k,w,' + cols, e1)); put('expected-guard.csv', csv('at_ms,held,strobe,' + cols, e2))

// ---- 2. 拍の時計だけ ---- 揺れるテンポ、位相の飛び、半分の速さへの出入り、見失い
{ const inp = [], g = []; let b = 0, at = 0; const seg = [[20, 120, 0, .95], [20, 120, .3, .95], [15, 120, .3, 0], [20, 141, .3, .95], [20, 150, .3, .95], [20, 139, .3, .95], [20, 134, -.2, .95], [10, 174, 0, .95]]
  for (const [sec, bpm, off, conf] of seg) for (let i = 0; i < sec * 50; i++) { const q = bpm * (1 + .006 * Math.sin(at / 3000)); if (at % 1000 === 0) { const w = Math.floor(b + off); g.push([at, (60000 / q).toFixed(3), (at - (b + off - w) * 60000 / q).toFixed(2), ((w % 4) + 4) % 4, conf]) } b += q / 3000; at += 20 }
  const Q = read(put('clock-grids.csv', csv('at_ms,period_ms,anchor_ms,downbeat,confidence', g))), k = new H.BeatClock(); let j = -1; const e = []
  for (let u = 0; u < at; u += 20) { while (j + 1 < Q.length && Q[j + 1].at_ms <= u) j++; k.step(Q[j], u); if (u % 100 === 0) { const bar = k.bar(Q[j]); e.push([u, k.K.toFixed(5), k.half, bar.toFixed(5)]) } }
  let back = 0, jump = 0; for (let i = 1; i < e.length; i++) { const d = e[i][1] - e[i - 1][1]; if (d < 0) back++; jump = Math.max(jump, d) } if (back || jump > 1) { bad++; console.log('時計が逆走か飛び', back, jump) }
  put('expected-clock.csv', csv('at_ms,k,half,bar', e)) }

// ---- 3. 関所だけ ---- 1灯〜4灯の短い並び。全コマの答えを持つ
{ const sq = (t, hz) => (t * hz / 1000) % 1 < .5, P = { cap: 1, master: 1, blackout: false, strobe_allowed: false, strobe_held: false }
  const cases = [['赤 上限10% 毎秒8回', 1, t => [[sq(t, 8) ? 1 : 0, 0, 0]], () => ({ cap: .1 })], ['青 100%と76% 毎秒10回', 1, t => [[0, 0, sq(t, 10) ? 1 : .76]]], ['赤と青の往復 毎秒4回', 2, t => Array(2).fill(sq(t, 4) ? [1, 0, 0] : [0, 0, 1])], ['4灯の位相ずらし 毎秒2回', 4, t => [0, 1, 2, 3].map(i => sq(t + i * 125, 2) ? [.2, .3, 1] : [.02, .03, .1])],
    ['点滅の途中で消灯', 1, t => [sq(t, 3) ? [0, 0, 1] : [0, 0, .1]], t => ({ blackout: t >= 1240 && t < 1900 })], ['ストロボ 5秒と終わり', 1, () => [[.1, .1, .4]], t => ({ cap: .5, strobe_allowed: true, strobe_held: t >= 500 && t < 7000 })], ['許可の無いストロボ', 1, () => [[.1, .1, .4]], t => ({ strobe_held: t >= 500 })]]
  put('guard-cases.json', JSON.stringify(cases.map(([name, lamps, want, pol]) => { const g = new Guard(lamps), T = name.startsWith('ストロボ') ? 7000 : 3000, rows = []; for (let t = 0; t < T; t += 20) { const w = want(t), p = { ...P, ...(pol ? pol(t) : {}) }, q = g.shape(t, w, p); g.sent(t); rows.push({ at_ms: t, want: w, policy: p, out: q.out.map(c => c.map(v => +v.toFixed(6))), held: q.held }) } return { name, lamps, rows } })).replace(/\},\{"at_ms"/g, '},\n{"at_ms"') + '\n') }
// ---- 4. 段階0.5 ---- 1つの光り方を20秒。光り方ごとに新しい Conductor で、同じ入力を最初から流す
{ const h = []; for (let t = 0; t < 20000; t += 20) { const b = t / (60000 / 126), w = Math.floor(b); h.push([t, (b % 1 < .25 ? -13 : -20).toFixed(2), '-20.00', '-28.00', '-12.00', 1, (60000 / 126).toFixed(3), (w * 60000 / 126).toFixed(2), w % 4, .95]) }
  const Q = read(put('audition-heard.csv', csv('at_ms,low,mid,high,loud,signal,period_ms,anchor_ms,downbeat,confidence', h))), e = []
  for (const id of ['drift', 'rest', 'tide', 'pass', 'swap', 'heart', 'call', 'full', 'rise']) { const c = new H.Conductor(LAMPS, 7); c.audition(id, .56, 'embers'); for (const q of Q) { const o = c.step({ at_ms: q.at_ms, low: q.low, mid: q.mid, high: q.high, loud: q.loud, signal: true, grid: q }, q.at_ms); if (q.at_ms % 100 === 0) e.push([id, q.at_ms, ...o.flat().map(f4)]) } }
  put('expected-audition.csv', csv('look,at_ms,' + cols, e)) }
put('sections.csv', csv('from_ms,name', secs))
if (!CHECK) { const k = {}; e1.forEach(x => k[x[1]] = (k[x[1]] || 0) + 1); console.log('長さ', t / 1000, '秒 / 流れ', k, '/ 光り方', [...new Set(e1.map(x => x[2]))].join(' '), '/ 配色', new Set(e1.map(x => x[3])).size, '/ 止めた', e2.filter(x => x[1]).length, '/ ストロボ', e2.filter(x => x[2]).length) }
if (CHECK) console.log(bad ? `${bad}件 違います` : 'すべて同じです'); process.exit(bad ? 1 : 0)
