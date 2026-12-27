// 移植の答え合わせ用の入力と期待値を作る。   node make_contract.js         作り直す
//                                             node make_contract.js --check  今のファイルと同じ結果になるかだけ見る
// 期待値は、書き出した入力ファイルを読み直して計算する。移植側も同じファイルだけで同じ答えになる。
const fs = require('fs'), path = require('path'), H = require('../prototype/conductor.js'), { Guard, Desk } = require('../prototype/guard.js'), { Onset } = require('../prototype/onset.js')
const CHECK = process.argv.includes('--check'), RUST = !process.argv.includes('--no-rust'); let bad = 0 // --no-rust: 移植前に試作と答えだけを直す時。Rust の定数は書かない
const put = (name, text) => {
  const p = path.join(__dirname, name)
  if (CHECK) {
    if (Buffer.isBuffer(text)) { const same = fs.existsSync(p) && text.equals(fs.readFileSync(p)); if (!same) bad++; console.log(same ? '同じ ' : '違う ', name); return text }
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
// 帯域ごとの「最後の立ち上がり」。hits.csv は見つけた順の知らせで、見つけた時刻 at_ms を過ぎたコマから見える
const NONE = () => [0, 1, 2].map(() => ({ at_ms: -1e9, strength: 0 })), HITS = 'at_ms,band,hit_ms,strength'
const follow = rows => { let i = 0; const last = NONE(); return at => { while (i < rows.length && rows[i].at_ms <= at) { const h = rows[i++]; last[h.band] = { at_ms: h.hit_ms, strength: h.strength } } return last.map(h => ({ ...h })) } }
const LAMPS = [{ x: 0, strip: true }, { x: -.8 }, { x: .2 }, { x: .8 }]

// ---- 1. 10分の曲 ----
let s = 20261226; const r = () => (s = s * 48271 % 2147483647) / 2147483647
const N = { bpm: 126, low: -13, mid: -20, high: -28, kick: 14, conf: .95, bar: 1, gain: 0 }
const PLAN = [['無音', 12, { silent: 1 }], ['曲の前の雑音', 14, { low: -62, mid: -57, high: -62, kick: 0, conf: .05 }], ['曲A', 75, { wobble: 1 }], ['休み', 24, { low: -46, mid: -26, high: -40, kick: 0, conf: .8 }], ['盛り上げ', 15, { low: -44, mid: -24, high: z => -38 + 20 * z, kick: 0 }], ['山場の前の間', 1.9, { silent: 1 }], ['山場', 43.1, { low: -11, mid: -16, high: -23 }],
  ['拍を見失う', 20, { conf: .2 }], ['1拍目が不明の弱い曲', 40, { bar: 0, snare: 0, low: -19, mid: -28, high: -44 }], ['低音だけ抜く', 8, { low: -42, kick: 0 }], ['曲Aに戻る', 30, {}], ['曲B 174', 60, { bpm: 174, low: -15, mid: -18, high: -25 }], ['音量を下げる', 70, { bpm: 174, low: -11, mid: -15, high: -23, gain: -14 }],
  ['音量を戻す', 19, { bpm: 174, low: -15, mid: -18, high: -25 }], ['低音だけ抜く2', 11.7, { bpm: 174, low: -42, mid: -18, high: -25, kick: 0 }], ['低音だけ戻る', 14.3, { bpm: 174, low: -15, mid: -18, high: -25 }], ['間違った拍', 12, { bpm: 128, off: .4 }], ['曲C', 50, { bpm: 128, mid: -17, high: -30 }], ['短い途切れ', 1.4, { bpm: 128, silent: 1 }], ['曲C続き', 10, { bpm: 128, mid: -17, high: -30 }], ['2秒の無音', 2, { silent: 1 }], ['曲C続き2', 8, { bpm: 128, mid: -17, high: -30 }], ['6秒の無音', 6, { silent: 1 }], ['曲D', 4, { bpm: 128, mid: -17, high: -30 }], ['曲の後の雑音', 25, { low: -62, mid: -57, high: -62, kick: 0, conf: .05 }], ['無音', 23.6, { silent: 1 }]]
let s2 = 77; const r2 = () => (s2 = s2 * 48271 % 2147483647) / 2147483647 // 立ち上がりは別の乱数で作り、heard.csv と grids.csv は前と同じに保つ
const heard = [], grids = [], secs = [], hits = []; let t = 0, beat = 0, due = 1000
for (const [name, sec, o] of PLAN) { const g = { ...N, ...o }, n = Math.round(sec * 50); secs.push([t, name]); for (let i = 0; i < n; i++) { const z = i / n, bpm = g.bpm * (g.wobble ? 1 + .004 * Math.sin(t / 5000) : 1); const was = Math.floor(beat * 2); beat += bpm / 3000; const step = Math.floor(beat * 2)
  if (step !== was && !g.silent && g.conf > .1) { const on = step % 2 === 0, hit = t - Math.round((beat * 2 - step) / 2 * 60000 / bpm), add = (band, after, strength) => hits.push([(Math.floor((hit + after) / 20) + 1) * 20, band, hit + Math.round(6 * r2()), (strength - .15 * r2()).toFixed(3)])
    if (on && g.kick) { add(0, 25, .95); if (step / 2 % 2 === (g.snare ?? 1)) add(1, 10, .8) } if (g.kick || name === '盛り上げ') add(2, 8, .55) }
  const p = beat % 1, kick = p < .25 ? 0 : -g.kick * Math.min(1, (p - .25) * 4)
  const low = g.silent ? -90 : g.low + kick + g.gain, mid = g.silent ? -90 : g.mid + r() - .5 + g.gain, high = g.silent ? -90 : (typeof g.high === 'function' ? g.high(z) : g.high) + 2 * r() - 1 + g.gain, loud = 10 * Math.log10(10 ** (low / 10) + 10 ** (mid / 10) + 10 ** (high / 10))
  heard.push([t, low.toFixed(2), mid.toFixed(2), high.toFixed(2), loud.toFixed(2), loud > -60 ? 1 : 0])
  if (t >= due) { due += 1000; const b = beat + (g.off || 0), whole = Math.floor(b - .3), period = 60000 / bpm * (1 + (r() - .5) * .002); grids.push(g.silent ? [t, '', '', '', 0] : [t, period.toFixed(3), (t - (b - whole) * 60000 / bpm + (r() - .5) * 12).toFixed(2), g.bar ? ((whole % 4) + 4) % 4 : '', (g.conf - .03 * r()).toFixed(3)]) }
  t += 20 } }
const OPS = [[90000, 'master', .6], [96000, 'master', 1], [130000, 'blackout', ''], [130200, 'blackout', ''], [133000, 'blackout', ''], [245000, 'next', ''], [262000, 'keep', 1], [290000, 'keep', 0], [300000, 'look', 'call'], [330000, 'bias', 1.3], [350000, 'bias', 1], [378000, 'bias', .7], [391000, 'bias', 1.3], [404000, 'bias', 1], [410000, 'strobe', 1], [417000, 'strobe', 0], [420000, 'strobe', 1], [421000, 'strobe', 0],
  [150000, 'cue', 'sound'], [160000, 'cue', 'beat'], [310000, 'cue', 'sound'], [325000, 'cue', 'beat'], [480000, 'cue', 'sound'], [495000, 'cue', 'beat'], [500000, 'low', 1], [505000, 'low', 0], [238000, 'cue', 'sound'], [250000, 'cue', 'beat'], [112000, 'low', 1], [122000, 'low', 0],
  ...[[61240, 'heart'], [64660, 'swap'], [67380, 'pass'], [70120, 'call'], [73340, 'full'], [76060, 'tide'], [78900, 'drift']].map(([t, id]) => [t, 'look', id]), [81000, 'next', '']].sort((a, b) => a[0] - b[0])
const fHeard = put('heard.csv', csv('at_ms,low,mid,high,loud,signal', heard)), fGrid = put('grids.csv', csv('at_ms,period_ms,anchor_ms,downbeat,confidence', grids)), fOps = put('ops.csv', csv('at_ms,op,value', OPS)), fHits = put('hits.csv', csv(HITS, hits.sort((a, b) => a[0] - b[0] || a[1] - b[1])))

// 20msごとに答えを持つ所: 光り方を替えた後の2.4秒、無音とその明けの前後。ほかは100msごと。出力時刻は入力+50ms(LEAD)。同じにすると、先出しの写し忘れに気づけない
const LEAD = 50, DENSE = [...OPS.filter(x => x[1] === 'look' || x[1] === 'cue' || x[1] === 'low').map(x => [x[0], x[0] + 2400]), ...secs.map((x, i) => [x, secs[i + 1]]).filter(([x, y]) => x[1].includes('間') || x[1].includes('無音') || x[1] === '短い途切れ').flatMap(([x, y]) => [[x[0], x[0] + 2200], ...(y ? [[y[0] - 200, y[0] + 2400]] : [])])], dense = at => at % 100 === 0 || DENSE.some(([a, b]) => at >= a && at < b)
const K = read(fHeard), Gr = read(fGrid), O = read(fOps), c = new H.Conductor(LAMPS, 7), desk = new Desk(.5), gd = new Guard(4); desk.strobe_allowed = true
const seen = follow(read(fHits)); let gi = -1, oi = 0; const e1 = [], e2 = []; const f4 = v => v.toFixed(5)
for (const h of K) { const at = h.at_ms; while (gi + 1 < Gr.length && Gr[gi + 1].at_ms <= at) gi++
  while (oi < O.length && O[oi].at_ms <= at) { const { op, value } = O[oi++]; if (op === 'next') c.next(); else if (op === 'keep') c.keep = !!value; else if (op === 'look') c.manual(value); else if (op === 'bias') c.bias = value; else if (op === 'blackout') desk.black(at); else if (op === 'master') desk.master = value; else if (op === 'strobe') desk.strobe_held = !!value; else if (op === 'cue') c.setCue(value); else if (op === 'low') { c.setLow(!!value); desk.low_stimulation = !!value } }
  const g = gi >= 0 && Gr[gi].period_ms ? Gr[gi] : null, want = c.step({ ...h, signal: !!h.signal, hits: seen(at), grid: g }, at + LEAD), out = gd.shape(at, want, desk.policy()); gd.sent(at)
  if (dense(at)) { e1.push([at, c.sec.kind, c.look, c.pal.id, f4(c.clock.K), c.clock.src, c.clock.why, f4(c.gate.air), ...want.flat().map(f4), c.clock.every, c.clock.span, f4(c.clock.run)]); e2.push([at, out.held ? 1 : 0, out.strobe ? 1 : 0, ...out.out.flat().map(f4)]) } }
const cols = [0, 1, 2, 3].flatMap(i => ['r', 'g', 'b'].map(x => x + i)).join(',')
put('expected-conductor.csv', csv('at_ms,kind,look,palette,k,src,why,air,' + cols + ',every,span,run', e1)); put('expected-guard.csv', csv('at_ms,held,strobe,' + cols, e2))

// ---- 1b. ほかの部屋 ---- 同じ10分の入力の 26〜89秒を、灯の違う部屋で。光り方は7秒ごとに順に出す。答えは100msごと
const TRY = ['drift', 'rest', 'tide', 'pass', 'swap', 'heart', 'call', 'full', 'rise']
{ const e = [], ROOMS = { bulbs: [{ x: -.7 }, { x: 0 }, { x: .7 }], ribbons: [{ x: -.4, strip: true }, { x: .5, strip: true }, { x: -.9 }, { x: .9 }], ribbon: [{ x: 0, strip: true }], many: [{ x: 0, strip: true }, ...[-.9, -.5, -.1, .3, .7].map(x => ({ x }))] }
  for (const [name, lamps] of Object.entries(ROOMS)) { const c = new H.Conductor(lamps, 7), seen = follow(read(fHits)); let gi = -1
    for (const h of K) { const at = h.at_ms; if (at < 26000 || at >= 89000) continue; while (gi + 1 < Gr.length && Gr[gi + 1].at_ms <= at) gi++; if ((at - 26000) % 7000 === 0) c.manual(TRY[(at - 26000) / 7000])
      const o = c.step({ ...h, signal: !!h.signal, hits: seen(at), grid: Gr[gi].period_ms ? Gr[gi] : null }, at + LEAD); if (at % 100 === 0) e.push([name, at, c.look, o.map(v => v.map(f4).join(' ')).join(' ')]) } }
  put('expected-rooms.csv', csv('room,at_ms,look,rgb', e)) }

// ---- 1c. 予告 ---- 10分の入力を from の所まで流し、foresee の後、最後の入力を繰り返して10.4秒先まで。beat: 拍で進んでいる80秒、calm: 4拍に1回の休み、gap: 短い途切れの0.2秒後、hold: 拍を見失って3秒後。答えは100msごと
{ const e = [], at0 = n => secs.find(x => x[1] === n)[0]; for (const [name, from] of [['beat', 80000], ['calm', at0('休み') + 9000], ['gap', at0('短い途切れ') + 200], ['hold', at0('拍を見失う') + 3000]]) { const c = new H.Conductor(LAMPS, 7), seen = follow(read(fHits)); let gi = -1, f = null
  for (const h of K) { const at = h.at_ms; if (at > from) break; while (gi + 1 < Gr.length && Gr[gi + 1].at_ms <= at) gi++; f = { ...h, signal: !!h.signal, hits: seen(at), grid: gi >= 0 && Gr[gi].period_ms ? Gr[gi] : null }; c.step(f, at + LEAD) }
  c.foresee(); for (let i = 1; i <= 520; i++) { f = { ...f, at_ms: f.at_ms + 20 }; const o = c.step(f, f.at_ms + LEAD); if (i % 5 === 0) e.push([name, f.at_ms, f4(c.clock.K), c.clock.src, ...o.flat().map(f4), c.clock.every, f4(c.clock.run)]) } }
  put('expected-ahead.csv', csv('from,at_ms,k,src,' + cols + ',every,run', e)) }

// ---- 2. 合図の時計だけ ---- 揺れるテンポ、位相の飛び、半分の速さへの出入り、短い途切れ、長い見失い、音だけで進む、立ち上がりが無い、音が止まる、推定が古いテンポや別の位置を言い続ける、同じ一打を何度も知らせる、4拍や2拍に1回だけ光らせる
{ const inp = [], g = [], hs = [], ops = []; let b = 0, at = 0, told = 0
  // [秒, BPM, 格子のずれ(拍), 確信度(0は格子なし), 立ち上がり(1=格子どおり 2=裏打ち 0=なし), 時計への指示(空白で複数)。eN = N拍に1回、swift = 次の拍ですぐ]。9番目は小節の頭: 1=不明、2と3=2拍と1拍ずらす
  const seg = [[20, 120, 0, .95, 1], [20, 120, .3, .95, 1], [5, 120, 0, 0, 1], [20, 120, 0, .95, 1], [20, 120, 0, 0, 1], [20, 141, 0, .95, 1], [20, 150, 0, .95, 1], [20, 139, 0, .95, 1], [20, 134, 0, .95, 2], [10, 174, 0, .5, 1], [15, 126, 0, .95, 1, 'sound'], [15, 126, 0, .95, 1, 'beat'], [12, 126, 0, 0, 0], [8, 126, 0, .95, 1, 'stop'], [15, 100, 0, .95, 1, 'go'],
    // 曲だけが急に速くなり、推定は前のテンポを言い続ける(6番目 = 推定のBPM)。確信度が高い間と、低い間
    [12, 124, 0, .95, 1], [9, 140, 0, .95, 1, '', 124], [14, 140, 0, .95, 1], [12, 124, 0, .8, 1], [9, 131, 0, .8, 1, '', 124], [14, 124, 0, .95, 1],
    // 立ち上がりが無いまま、推定が別の位置を言い続ける(2秒で手放す)。戻ってから、推定が途切れて音も無い(6秒で手放す)
    [8, 124, .35, .5, 0], [14, 124, 0, .95, 1], [9, 124, 0, 0, 0], [14, 124, 0, .95, 1],
    // 裏の一打を、時刻の補正で1msずつ動かして何度も知らせる(7番目)。同じ一打と数える
    [12, 124, 0, .6, 1, '', 0, 1], [10, 124, 0, .95, 1],
    // 推定が無く、立ち上がりの知らせも0.12秒遅れる。新しさは、出力時刻でなく入力の時刻で数える
    [12, 124, 0, 0, 0], [12, 124, 0, 0, 1, '', 0, 2],
    // 間を空ける。小節の頭が分かる時、頭がずれた時、分からない時(数え続ける)、途中で 1 → 4 → 2 → 1、すぐ光る(swift)、頭が分からないままテンポが変わる、頭が何度もずれる、光らせない間(still)の swift は持ち越さない、143BPMより速い時、奇数の拍で進んでいる時
    [9.3, 120, 0, .95, 1, 'e4'], [13, 120, 0, .95, 1, '', 0, 0, 2], [11, 120, 0, .95, 1, '', 0, 0, 3], [14.2, 120, 0, .95, 1, '', 0, 0, 1], [3.1, 120, 0, .95, 1, 'e2'], [7.7, 120, 0, .95, 1, 'e1'], [6.3, 120, 0, .95, 1, 'e4', 0, 0, 1], [6.1, 120, 0, .95, 1, 'e1 swift', 0, 0, 1], [9, 120, 0, .95, 1, 'e4', 0, 0, 1], [15, 125, 0, .95, 1, '', 0, 0, 1], [15, 119, 0, .95, 1, '', 0, 0, 1],
    [4, 119, 0, .95, 1], ...[1, 2, 3, 4].flatMap(() => [[3, 120, 0, .95, 1, '', 0, 0, 2], [2, 120, 0, .95, 1]]), [6, 119, 0, .95, 1], [2.3, 119, 0, .95, 1, 'still swift'], [9, 119, 0, .95, 1, 'beat'],
    [14, 160, 0, .95, 1], [9.4, 160, 0, .95, 1, 'e2'], [12, 160, 1, .95, 1, 'e4'],
    // 格子が無い時と「音に反応」。低音の間隔から長さを決める。強い立ち上がりだけを待つ。途中で 4 → 2 → 1、すぐ光る
    [14, 126, 0, 0, 1], [12, 126, 0, 0, 1, 'sound e4'], [12, 100, 0, 0, 2], [9, 100, 0, 0, 2, 'e2'], [7, 126, 0, 0, 1, 'e1'], [9, 126, 0, 0, 1, 'e4'], [5.2, 126, 0, 0, 1, 'e2 swift'], [6, 126, 0, 0, 0, 'e4'], [12, 126, 0, .95, 1, 'beat e4'],
    // テンポが替わり、推定が30秒より長く途切れる。覚えていた拍の長さは30秒で忘れ、低音の間隔を使う
    [14, 100, 0, .95, 1], [38, 126, 0, 0, 1]]
  for (const [sec, bpm, off, conf, on, op, say, again, bar] of seg) { if (op) for (const x of op.split(' ')) ops.push([at, x]); for (let i = 0; i < Math.round(sec * 50); i++) { const q = bpm * (1 + .004 * Math.sin(at / 3000)); if (say) told += say / 3000; else told = b + off; if (at % 1000 === 0) { const w = Math.floor(told), z = say || q; g.push(conf ? [at, (60000 / z).toFixed(3), (at - (told - w) * 60000 / z).toFixed(2), bar === 1 ? '' : (((w + (bar === 2 ? 2 : bar === 3 ? 1 : 0)) % 4) + 4) % 4, conf] : [at, '', '', '', 0]) }
    const was = Math.floor(b * 2); b += q / 3000; at += 20; const now = Math.floor(b * 2); if (now !== was && on && op !== 'stop') { const hit = Math.round(at - (b * 2 - now) / 2 * 60000 / q), found = (Math.floor((hit + (again === 2 ? 115 : 25)) / 20) + 1) * 20; if (now % 2 === 0 || on === 2) hs.push([found, 0, hit, now % 2 ? .6 : .9]); if (now % 4 === 2) hs.push([found, 1, hit + 4, .7]); if (again === 1 && now % 16 === 8) for (let z = 0; z < 5; z++) hs.push([found + 200 + 20 * z, 0, hit + 180 + z, .95]) } } }
  const Q = read(put('clock-grids.csv', csv('at_ms,period_ms,anchor_ms,downbeat,confidence', g))), H2 = follow(read(put('clock-hits.csv', csv(HITS, hs.sort((a, b) => a[0] - b[0] || a[1] - b[1]))))), P = read(put('clock-ops.csv', csv('at_ms,op', ops))), k = new H.BeatClock(); let j = -1, n = 0, o = { cue: 'beat' }; const e = []
  for (let u = 0; u < at; u += 20) { while (j + 1 < Q.length && Q[j + 1].at_ms <= u) j++
    while (n < P.length && P[n].at_ms <= u) { const { op } = P[n++], stop = op === 'stop'; if (op[0] === 'e') o = { ...o, every: +op.slice(1) }; else if (op === 'swift') o = { ...o, swift: true }; else if (op === 'still') o = { ...o, still: true }; else o = op === 'sound' || op === 'beat' ? { every: o.every, cue: op } : { cue: 'beat', quiet: stop, hush: stop, gone: stop } }
    k.step({ at_ms: u, hits: H2(u), grid: Q[j].period_ms ? Q[j] : null }, u + 50, o); if (o.swift) o = { ...o, swift: false }; if (u % 100 === 0) { const bar = k.bar(); e.push([u, k.K.toFixed(5), k.half, k.src, k.why, bar === null ? '' : bar.toFixed(5), k.every, k.span, k.run.toFixed(5)]) } }
  let back = 0, jump = 0; for (let i = 1; i < e.length; i++) { const d = e[i][1] - e[i - 1][1]; if (d < 0) back++; jump = Math.max(jump, d) } if (back || jump > 4.2) { bad++; console.log('時計が逆走か飛び', back, jump) }
  put('expected-clock.csv', csv('at_ms,k,half,src,why,bar,every,span,run', e)); if (!CHECK) console.log('時計', [...new Set(e.map(x => x[3] + '/' + x[4]))].join(' '), '1コマ5つ分の最大', jump.toFixed(2)) }

// ---- 2a. 間隔の決め方だけ ---- 流れ、強さ、盛り上がり、光り方、ひかえめ・つよめ、1つだけ見る時から、何拍ごとかを決める。0.1秒ずつ。clock.every には前の答えを入れる。拍は120BPM
{ const e = [], c = new H.Conductor(LAMPS, 7); c.t = 0; c.clock.P = 500; c.clock.half = 1; let at = 0
  // [秒, 流れ, 強さ, 盛り上がり, 光り方, ひかえめ・つよめ]
  const rows = [[2, 'idle', .1, 0, 'drift', 1], [6, 'groove', .5, 0, 'pass', 1], [5, 'groove', .3, 0, 'pass', 1], [6, 'groove', .2, 0, 'pass', 1], [5, 'groove', .3, 0, 'pass', 1], [3, 'groove', .4, 0, 'pass', 1], [6, 'groove', .5, 0, 'rest', 1], [6, 'groove', .45, 0, 'rest', 1], [6, 'groove', .5, 0, 'rest', 1], [6, 'groove', .5, 0, 'pass', .7], [6, 'groove', .5, 0, 'pass', 1.3], [6, 'drive', .7, 0, 'full', 1], [6, 'drive', .7, 0, 'full', .7], [6, 'drive', .7, 0, 'drift', 1.3], [3, 'drive', .7, 0, 'full', 1], [6, 'drive', .4, 0, 'drift', 1], [6, 'drive', .4, 0, 'rest', .7],
    [2, 'break', .3, 0, 'rest', 1], [6, 'build', .4, .3, 'rise', 1], [3, 'build', .4, .7, 'rise', 1], [2, 'break', .3, 0, 'rest', 1], [5, 'quiet', .1, 0, 'rest', 1], [2, 'build', .4, .7, 'rise', 1.3], [3, 'build', .4, .4, 'rise', .7], [1, 'peak', 1, 0, 'full', .7], [7, 'groove', .2, 0, 'pass', 1.3], [6, 'quiet', .1, 0, 'rest', 1.3]]
  let was = null; const one = (kind, heat, tension, look, bias) => { if (kind !== was) { c.sec.since = c.sec.t; was = kind } c.sec.kind = kind; c.sec.heat = heat; c.sec.tension = tension; c.look = look; c.bias = bias; c.clock.every = c.every(kind, .1); e.push([at, kind, heat, tension, look, bias, c.fixed === undefined ? 0 : 1, c.clock.every]); at += 100; c.t += .1; c.sec.t += .1 }
  c.sec.t = 0; for (const [sec, ...x] of rows) for (let i = 0; i < Math.round(sec * 10); i++) one(...x)
  c.audition('full', 1, 'embers'); for (const id of TRY) for (let i = 0; i < 3; i++) one('drive', .7, 0, id, 1)
  put('expected-every.csv', csv('at_ms,kind,heat,tension,look,bias,fixed,every', e)) }

// ---- 2a-2. 静かな所で引く量だけ ---- 50msごと。拍と立ち上がりは無し。入力と答えを1つのファイルに。答えは、入力を書いた値から計算し、行ごとに env,top,base,still(低音が鳴ったまま深く小さい秒数),sec.dim,dim(灯へ掛ける方),lit(一番明るい灯)
// dim-start.csv は、低音の無い曲から始めて、比べる相手 base がまだ無いまま静かになる夜
{ let s5 = 41; const q = () => (s5 = s5 * 48271 % 2147483647) / 2147483647 - .5
  // [秒, 低, 中, 高, 打の深さ, 全体に足すdB(終わりのdB)]
  const G = [-6, -12, -18, 14], B = [-40, -20, -30, 0]
  const night = (name, plan) => { const c = new H.Conductor(LAMPS, 7), rows = []; let at = 0; for (const [sec, low, mid, high, kick, gain = 0, end = gain] of plan)
    for (let i = 0, n = sec * 20; i < n; i++) { const p = (at % 500) / 500, d = gain + (end - gain) * i / n, l = low + d - (p < .25 ? 0 : kick * Math.min(1, (p - .25) * 4)), m = mid + d + q(), h = high + d + 2 * q(), row = [at, l.toFixed(2), m.toFixed(2), h.toFixed(2), (10 * Math.log10(10 ** (l / 10) + 10 ** (m / 10) + 10 ** (h / 10))).toFixed(2)], v = row.map(Number)
      const lit = c.step({ at_ms: v[0], low: v[1], mid: v[2], high: v[3], loud: v[4], signal: v[4] > -60, hits: NONE(), grid: null }, at + LEAD), S = c.sec; rows.push([...row, v[4] > -60 ? 1 : 0, S.kind, f4(S.env), S.top === null ? '' : f4(S.top), S.base === null ? '' : f4(S.base), f4(S.stillFor), f4(S.dim), f4(c.dim), f4(Math.max(...lit.flat()))]); at += 50 }
    put(name, csv('at_ms,low,mid,high,loud,signal,kind,env,top,base,still,want,dim,lit', rows)) }
  night('dim.csv', [[45, ...G], [40, ...B], [25, ...G], [35, ...G, -6], [18, ...B, -6], [20, ...G, -6], [50, ...G, -14], [25, ...G], [12, -24, -13, -19, 0], [4, ...B, -10], [20, ...G, -4], [16, ...G, 0, -34], [6, -90, -90, -90, 0], [22, -60, -28, -40, 0], [30, ...G], [70, -26, -24, -32, 4], [20, ...G], [30, ...G, -10.5], [12, ...B, -10.5], [14, ...G], [8, -90, -90, -90, 0], [12, -60, -28, -40, 0], [4, ...G],
    [15, ...G, -14], [15, ...G], // 低音あり・20秒より短い
    [16, ...G, -14], [8, ...B, -14], [14, ...G, -14], [15, ...G], // 低音が抜けている間は半分の速さで戻る。続きで20秒を超える
    [16, ...G, -14], [5, ...G], [12, ...G, -14], [15, ...G], // 大きい音が挟まると、早く戻る。続きでも20秒を超えない
    [45, ...B, -6], [15, ...G, -14], [15, ...G]]) // 低音なしの長い静けさは数えない
  night('dim-start.csv', [[20.4, -22, -10, -16, 0], [30, -60, -30, -36, 0], [10, -22, -10, -16, 0], [15, -60, -30, -36, 0], [20, ...G], [12, ...B]]) }

// ---- 2a-3. 山場の見分けと、入りの光り方 ---- 50msごと。拍の格子はずっと period 470、anchor 0、小節の頭は不明、確信度 .95。立ち上がりは無し。入力と答えを1つのファイルに。hit: 入り、drop: 山場に決めた、at から since: 決めた時の手がかり(決めたコマだけ)、level と tier: 明るさと山場の度合い、want: 静かな所で引く目標、every から cued: 拍の時計、firm: 力強い所の引き込み
{ let s6 = 97; const q = () => (s6 = s6 * 48271 % 2147483647) / 2147483647 - .5
  // [秒, 低, 中, 高, 打の深さ, 全体に足すdB(終わりのdB)]  G 強い所  W 弱い低音  I 低音の無い始まり  B 休み  X 強さは同じで鳴り方の違う所
  const G = [-6, -12, -18, 14], W = [-10, -17, -23, 14], I = [-40, -18, -26, 0], B = [-40, -20, -30, 0], X = [-6, -20, -30, 14], N = [-90, -90, -90, 0]
  const first = [[20, ...I], [27, ...W], [14, ...G], [.7, ...B], [13, ...G], [30, ...B], [26, ...W], [12, ...G], [1.3, ...B], [30, ...G], // 1曲目: 始まり、最初の低音、一段強く(溜めなし)、1秒の抜き、休み、弱い低音(上がり幅が大きいので山場)、一段強く(山場が延びる)、山場の途中の抜きで延びる
    [1.2, ...N], [18, ...I], [15, ...G], [14, ...W], [1.3, ...B], [16, ...G], [6, ...B], [14, ...G, 2], [45, ...W], // 2曲目: 早すぎる入り、溜めのある最初の山場、すぐ後のもっと強い山場
    [58, ...G], [1.3, ...B], [12, ...G], [12, ...B], [16, ...G, -4.5], [10, ...B], [14, ...G, -3], [30, ...W], [9, ...B], [2, ...G], [9, ...B], [8, ...G], // 長い強い所の中の抜き、小さいが上がり幅の大きい入り、調べている間に低音が消える
    [1.1, ...N], [20, ...I], [12, ...X], [12, ...W], [16, ...G], [20, ...B], [2, ...G], [1, ...N], [14, ...G], [30, ...W], [12, ...G], // 3曲目: 同じ強さで鳴り方の違う所は2回目と数えない、調べている間に音が切れる
    [9, ...N], [24, ...G]] // 長い無音
  // 音量を下げて25秒ほどで過去をずらし、小さいまま山場を見分け、音量を戻して過去も戻す
  const turned = [[30, ...I], [40, ...G], [20, ...W], [50, ...G], [70, ...G, -14], [9, ...B, -14], [16, ...G, -14], [40, ...W, -14], [14, ...G, -14], [20, ...G], [9, ...B], [30, ...G]]
  // 低音を切る、戻す。ドロップの6秒前の弱い低音、長いドロップの後半、2秒前の弱い低音、山場の途中で6秒と4秒切って戻す、直前の一発、弱いままの低音、一発だけ強くて続かない音、切った後に曲が替わる、2発続いた後、すぐ後、弱く始まって一段上がる、低音は弱いまま中高音だけ後から強くなる
  const C = [-32, -12, -18, 14], cuts = [[30, ...I], [27, ...W], [30, ...G], [24, ...B], [1.5, ...G, -3], [4.5, ...B], [48, ...G], [24, ...B], [1, ...G, -7], [1, ...B], [12, ...G], [6, ...C], [14, ...G, -1.5], [4, ...C], [24, ...G],
    [14, ...B], [.4, ...G], [1.3, ...B], [12, ...G], [25, ...B], [7, ...G, -7], [9, ...B], [.6, ...G], [2.6, ...B], [8, ...G, -4.5], [16, ...B], [14, ...G], [3.5, ...C], [1.2, ...N], [16, ...G], [12, ...W], [22, ...G],
    [20, ...B], [.4, ...G], [1.6, ...B], [.4, ...G], [1.6, ...B], [12, ...G], [20, ...B], [.3, ...G], [.8, ...B], [12, ...G], [20, ...B], [2.5, ...G, -3.9], [12, ...G], [20, ...B], [1, -14, -20, -26, 14], [2.5, -14, -6, -12, 14], [4, ...B], [10, ...G],
    // 静かな所で、一発だけの重い音が5.5秒おきに並ぶ(光るのは1回目だけ)。その後の本物。山場の途中で5.5秒おきに低音が抜ける(光り直すのは10秒以上あけて)。一発の24秒後の一発(また光る)、その後の少し弱く続く音と、もっと弱く続く音
    [24, ...B], ...Array(5).fill([[.3, ...G], [5.2, ...B]]).flat(), [15, ...G], ...Array(4).fill([[2.5, ...C], [3, ...G]]).flat(), [30, ...B], [.3, ...G], [23.7, ...B], [.3, ...G], [6, ...B], [1.5, ...G, -1], [7, ...B], [2, ...G, -2.5], [9, ...B], [12, ...G],
    // 空振りの後に続く音の、強さと立ち上がり方を変える。1回の後(すぐ確かめられる、弱めで確かめられない)、2回の後(すぐ分かるほど強い、長く続いて分かる、長く続いても弱い、ゆっくり強くなる)。最後は、長く続いた音の後の一発(空振りの後ではないので、すぐ光る)
    ...[[1, 0, 3, -1.6], [1, 0, 3, -3.2], [1, 0, 3, -2.6], [2, 0, 3, 0], [2, 0, 3, -1.2], [2, 0, 3, -2.6], [2, 1, 3, 0], [2, .7, 3, 0]].flatMap(([n, slow, sec, gain]) => [[21, ...B], ...Array(n).fill([[.3, ...G], [5.2, ...B]]).flat(), [slow, ...G, -5], [sec, ...G, gain], [10, ...B], [12, ...G]]), [21, ...B], [5, ...G], [5.5, ...B], [.3, ...G], [6, ...B], [12, ...G]]
  // 乱数で並べた12分。境目の近くの強さ、抜きの長さ、間隔をまぜる。種は、値をわざと変えた時に一番多く気づくものを選んだ
  s6 = 46414
  const mixed = [[12, ...I]], pick = (...a) => a[Math.floor((q() + .5) * a.length)], any = (a, b) => a + (b - a) * (q() + .5)
  for (let sum = 12; sum < 720;) { const kind = pick('hole', 'hole', 'hole', 'break', 'weak', 'song'), gap = kind === 'hole' ? any(.4, 1.7) : kind === 'break' ? any(3, 14) : kind === 'weak' ? any(3, 12) : any(.6, 1.1)
    const next = [any(4, 26), ...pick(G, G, G, X), any(-5, 1)]; mixed.push([gap, ...(kind === 'weak' ? W : kind === 'song' ? N : B)], next); sum += gap + next[0] }
  const from = s6
  for (const [name, plan] of [['peak.csv', first], ['peak-low.csv', turned], ['peak-cut.csv', cuts], ['peak-mix.csv', mixed]]) { s6 = name === 'peak-mix.csv' ? from : 97
  const c = new H.Conductor(LAMPS, 7), rows = []; let at = 0, was = null
  for (const [sec, low, mid, high, kick, gain = 0] of plan) for (let i = 0, n = Math.round(sec * 20); i < n; i++) { const p = (at % 470) / 470, l = low + gain - (p < .25 ? 0 : kick * Math.min(1, (p - .25) * 4)), m = mid + gain + q(), h = high + gain + 2 * q()
    const row = [at, l.toFixed(2), m.toFixed(2), h.toFixed(2), (10 * Math.log10(10 ** (l / 10) + 10 ** (m / 10) + 10 ** (h / 10))).toFixed(2)], v = row.map(Number), S = c.sec, d0 = S.lastDrop, l0 = S.lastLit
    c.step({ at_ms: v[0], low: v[1], mid: v[2], high: v[3], loud: v[4], signal: v[4] > -60, hits: NONE(), grid: { period_ms: 470, anchor_ms: 0, downbeat: null, confidence: .95 } }, at + LEAD); const V = S.verdict !== was && S.verdict; was = S.verdict
    rows.push([...row, v[4] > -60 ? 1 : 0, S.kind, S.lastLit !== l0 && S.trial?.lit ? 1 : 0, S.lastDrop !== d0 ? 1 : 0, f4(S.hole), ...(V ? [V.at, V.hole, V.lev, V.rise, V.same, V.rest, V.going, V.age, V.since].map(f4) : Array(9).fill('')), f4(c.level), f4(c.tier), f4(S.dim), c.look, c.clock.every, c.clock.span, c.clock.cued ? 1 : 0, f4(c.aim.firm)]); at += 50 }
  put(name, csv('at_ms,low,mid,high,loud,signal,kind,hit,drop,out,at,hole,lev,rise,same,rest,going,age,since,level,tier,want,look,every,span,cued,firm', rows)) } }

// ---- 2b. 無音の門だけ ---- 入力と答えを1つのファイルに。曲の前の雑音、曲、無音、雑音、短い間、小さい曲、ハム。gate-noise は、準備で測った雑音が -45dB の時
{ let s3 = 5; const q = () => (s3 = s3 * 48271 % 2147483647) / 2147483647 - .5, N4 = [[null, 'gate.csv'], [-45, 'gate-noise.csv']]; for (const [floor, file] of N4) { s3 = 5; const G = new H.Gate(floor), rows = []; let at = 0
  for (const [sec, db, sway] of [[4, -90, 0], [6, -52, 1], [12, -12, 12], [5, -90, 0], [8, -14, 12], [5, -58, 1], [6, -13, 12], [.7, -90, 0], [6, -13, 12], [12, -34, 9], [5, -13, 12], [5, -48, .4], [5, -13, 12], ...(floor === null ? [] : [[6, -42, 8], [5, -13, 12], [5, -36, 9]])]) for (let i = 0; i < sec * 50; i++) { const p = (at % 480) / 480, v = db - sway * p + (sway && sway < 2 ? 2 * q() : 0), row = [at, (v - 2).toFixed(2), (v - 6 + 2 * q()).toFixed(2), (v - 12 + 2 * q()).toFixed(2), v.toFixed(2), v > -60 ? 1 : 0, sway > 2 && p < .125 ? 1 : 0], n = row.map(Number)
    const music = G.step({ low: n[1], mid: n[2], high: n[3], loud: n[4], signal: !!n[5] }, i || at ? .02 : .02, !!n[6]); rows.push([...row, music ? 1 : 0, G.open ? 1 : 0, f4(G.air)]); at += 20 }
  put(file, csv('at_ms,low,mid,high,loud,signal,fresh,music,open,air', rows)) } }

// ---- 2c. 立ち上がりを見つける所だけ ---- 音は合成。16bit 48kHz モノラル。1/32768 を掛けて f32 にして入れる
{ const R = 48000, N3 = 4 * R, x = new Float64Array(N3); let s4 = 9; const q = () => (s4 = s4 * 48271 % 2147483647) / 2147483647 * 2 - 1
  const put1 = (at, sec, f) => { for (let i = 0; i < sec * R && at + i < N3; i++) x[at + i] += f(i / R) }
  for (let b = 0; b < 8; b++) { const at = Math.round((.25 + b * .4615) * R), gain = b < 6 ? .7 : .25; put1(at, .25, t => gain * Math.sin(2 * Math.PI * (52 * t + 4 * (1 - Math.exp(-t * 30)))) * Math.exp(-t * 14)); if (b % 2) put1(at, .12, t => .28 * q() * Math.exp(-t * 28)); put1(at + Math.round(.2307 * R), .04, () => .06 * q()) }
  put1(0, 4, t => .02 * Math.sin(2 * Math.PI * 440 * t))
  const pcm = Buffer.alloc(N3 * 2); for (let i = 0; i < N3; i++) pcm.writeInt16LE(Math.max(-32768, Math.min(32767, Math.round(x[i] * 32767))), i * 2); put('onset.pcm', pcm)
  const o = new Onset(R, 0), e = []; let last = NONE(); for (let i = 0; i < N3; i += R / 50) { const m = new Float32Array(R / 50); for (let j = 0; j < m.length; j++) m[j] = pcm.readInt16LE((i + j) * 2) / 32768; const h = o.push(m); h.forEach((v, b) => { if (v.at_ms !== last[b].at_ms) e.push([i / R * 1000 + 20, b, v.at_ms, v.strength.toFixed(5)]) }); last = h.map(v => ({ ...v })) }
  put('expected-onset.csv', csv(HITS, e)) }

// ---- 3. 関所だけ ---- 1灯〜4灯の短い並び。全コマの答えを持つ
{ const sq = (t, hz) => (t * hz / 1000) % 1 < .5, P = { cap: 1, master: 1, blackout: false, strobe_allowed: false, strobe_held: false }
  const cases = [['赤 上限10% 毎秒8回', 1, t => [[sq(t, 8) ? 1 : 0, 0, 0]], () => ({ cap: .1 })], ['青 100%と76% 毎秒10回', 1, t => [[0, 0, sq(t, 10) ? 1 : .76]]], ['赤と青の往復 毎秒4回', 2, t => Array(2).fill(sq(t, 4) ? [1, 0, 0] : [0, 0, 1])], ['4灯の位相ずらし 毎秒2回', 4, t => [0, 1, 2, 3].map(i => sq(t + i * 125, 2) ? [.2, .3, 1] : [.02, .03, .1])],
    ['点滅の途中で消灯', 1, t => [sq(t, 3) ? [0, 0, 1] : [0, 0, .1]], t => ({ blackout: t >= 1240 && t < 1900 })], ['ストロボ 5秒と終わり', 1, () => [[.1, .1, .4]], t => ({ cap: .5, strobe_allowed: true, strobe_held: t >= 500 && t < 7000 })], ['許可の無いストロボ', 1, () => [[.1, .1, .4]], t => ({ strobe_held: t >= 500 })]]
  put('guard-cases.json', JSON.stringify(cases.map(([name, lamps, want, pol]) => { const g = new Guard(lamps), T = name.startsWith('ストロボ') ? 7000 : 3000, rows = []; for (let t = 0; t < T; t += 20) { const w = want(t), p = { ...P, ...(pol ? pol(t) : {}) }, q = g.shape(t, w, p); g.sent(t); rows.push({ at_ms: t, want: w, policy: p, out: q.out.map(c => c.map(v => +v.toFixed(6))), held: q.held }) } return { name, lamps, rows } })).replace(/\},\{"at_ms"/g, '},\n{"at_ms"') + '\n') }
// ---- 4. 段階0.5 ---- 1つの光り方を20秒。光り方ごとに新しい Conductor で、同じ入力を最初から流す
{ const h = []; for (let t = 0; t < 20000; t += 20) { const b = t / (60000 / 126), w = Math.floor(b); h.push([t, (b % 1 < .25 ? -13 : -20).toFixed(2), '-20.00', '-28.00', '-12.00', 1, (60000 / 126).toFixed(3), (w * 60000 / 126).toFixed(2), w % 4, .95, ...[0, 1, 2].flatMap(b => { const n = b === 2 ? Math.floor((t - 30) / 238.0952381) * 238.0952381 : (b ? Math.floor(((t - 30) / 476.1904762 - 1) / 2) * 2 + 1 : Math.floor((t - 30) / 476.1904762)) * 476.1904762; return n < 0 || t < 30 ? ['', ''] : [n.toFixed(2), [.9, .7, .5][b]] })]) }
  const Q = read(put('audition-heard.csv', csv('at_ms,low,mid,high,loud,signal,period_ms,anchor_ms,downbeat,confidence,low_ms,low_hit,mid_ms,mid_hit,high_ms,high_hit', h))), e = []
  for (const id of TRY) { const c = new H.Conductor(LAMPS, 7); c.audition(id, .56, 'embers'); for (const q of Q) { const o = c.step({ at_ms: q.at_ms, low: q.low, mid: q.mid, high: q.high, loud: q.loud, signal: true, hits: ['low', 'mid', 'high'].map(b => q[b + '_ms'] === null ? { at_ms: -1e9, strength: 0 } : { at_ms: q[b + '_ms'], strength: q[b + '_hit'] }), grid: q }, q.at_ms); if (q.at_ms % 100 === 0) e.push([id, q.at_ms, ...o.flat().map(f4)]) } }
  put('expected-audition.csv', csv('look,at_ms,' + cols, e)) }
put('sections.csv', csv('from_ms,name', secs))
if (!CHECK) { const k = {}; e1.forEach(x => k[x[1]] = (k[x[1]] || 0) + 1); console.log('長さ', t / 1000, '秒 / 流れ', k, '/ 光り方', [...new Set(e1.map(x => x[2]))].join(' '), '/ 配色', new Set(e1.map(x => x[3])).size, '/ 止めた', e2.filter(x => x[1]).length, '/ ストロボ', e2.filter(x => x[2]).length) }
if (CHECK) console.log(bad ? `${bad}件 違います` : 'すべて同じです'); process.exit(bad ? 1 : 0)
