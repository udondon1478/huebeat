// 移植の答え合わせ用の入力と期待値を作る。   node make_contract.js         作り直す
//                                             node make_contract.js --check  今のファイルと同じ結果になるかだけ見る
// 期待値は、書き出した入力ファイルを読み直して計算する。移植側も同じファイルだけで同じ答えになる。
const fs = require('fs'), path = require('path'), H = require('../prototype/conductor.js'), { Guard, Desk } = require('../prototype/guard.js'), { Onset } = require('../prototype/onset.js'), { Tracker } = require('../prototype/grid.js'), V = require('../prototype/live.js')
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
// 音の大きさは、アプリと同じ32ビットに丸めてから試作に渡す。境目にちょうど乗る値で、移植側と答えが割れないように
const F32 = q => ({ ...q, low: Math.fround(q.low), mid: Math.fround(q.mid), high: Math.fround(q.high), loud: Math.fround(q.loud) }), f32 = (x, i) => i ? Math.fround(x) : +x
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
const K = read(fHeard).map(F32), Gr = read(fGrid), O = read(fOps), c = new H.Conductor(LAMPS, 7), desk = new Desk(.5), gd = new Guard(4); desk.strobe_allowed = true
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
    [14, 100, 0, .95, 1], [38, 126, 0, 0, 1],
    // 推定が自分で怪しいと言う(確信度.5未満)格子は、立ち上がりに合っていても2秒で手放し、新しくも使わない。.5以上なら、合っていれば早めに使う
    [9, 120, 0, .95, 1], [3, 120, 0, .45, 1], [1, 120, 0, .95, 1], [1, 120, 0, .45, 1], [9, 120, 0, .95, 1], [7, 120, 0, .45, 1], [7, 120, 0, .55, 1]]
  for (const [sec, bpm, off, conf, on, op, say, again, bar] of seg) { if (op) for (const x of op.split(' ')) ops.push([at, x]); for (let i = 0; i < Math.round(sec * 50); i++) { const q = bpm * (1 + .004 * Math.sin(at / 3000)); if (say) told += say / 3000; else told = b + off; if (at % 1000 === 0) { const w = Math.floor(told), z = say || q; g.push(conf ? [at, (60000 / z).toFixed(3), (at - (told - w) * 60000 / z).toFixed(2), bar === 1 ? '' : (((w + (bar === 2 ? 2 : bar === 3 ? 1 : 0)) % 4) + 4) % 4, conf] : [at, '', '', '', 0]) }
    const was = Math.floor(b * 2); b += q / 3000; at += 20; const now = Math.floor(b * 2); if (now !== was && on && op !== 'stop') { const hit = Math.round(at - (b * 2 - now) / 2 * 60000 / q), found = (Math.floor((hit + (again === 2 ? 115 : 25)) / 20) + 1) * 20; if (now % 2 === 0 || on === 2) hs.push([found, 0, hit, now % 2 ? .6 : .9]); if (now % 4 === 2) hs.push([found, 1, hit + 4, .7]); if (again === 1 && now % 16 === 8) for (let z = 0; z < 5; z++) hs.push([found + 200 + 20 * z, 0, hit + 180 + z, .95]) } } }
  const Q = read(put('clock-grids.csv', csv('at_ms,period_ms,anchor_ms,downbeat,confidence', g))), H2 = follow(read(put('clock-hits.csv', csv(HITS, hs.sort((a, b) => a[0] - b[0] || a[1] - b[1]))))), P = read(put('clock-ops.csv', csv('at_ms,op', ops))), k = new H.BeatClock(); let j = -1, n = 0, o = { cue: 'beat' }; const e = []
  for (let u = 0; u < at; u += 20) { while (j + 1 < Q.length && Q[j + 1].at_ms <= u) j++
    while (n < P.length && P[n].at_ms <= u) { const { op } = P[n++], stop = op === 'stop'; if (op[0] === 'e') o = { ...o, every: +op.slice(1) }; else if (op === 'swift') o = { ...o, swift: true }; else if (op === 'still') o = { ...o, still: true }; else o = op === 'sound' || op === 'beat' ? { every: o.every, cue: op } : { cue: 'beat', quiet: stop, hush: stop, gone: stop } }
    k.step({ at_ms: u, hits: H2(u), grid: Q[j].period_ms ? Q[j] : null }, u + 50, o); if (o.swift) o = { ...o, swift: false }; if (u % 100 === 0) { const bar = k.bar(); e.push([u, k.K.toFixed(5), k.half, k.src, k.why, bar === null ? '' : bar.toFixed(5), k.every, k.span, k.run.toFixed(5)]) } }
  let back = 0, jump = 0; for (let i = 1; i < e.length; i++) { const d = e[i][1] - e[i - 1][1]; if (d < 0) back++; jump = Math.max(jump, d) } if (back || jump > 4.2) { bad++; console.log('時計が逆走か飛び', back, jump) }
  put('expected-clock.csv', csv('at_ms,k,half,src,why,bar,every,span,run', e)); if (!CHECK) console.log('時計', [...new Set(e.map(x => x[3] + '/' + x[4]))].join(' '), '1コマ5つ分の最大', jump.toFixed(2)) }

// ---- 2b. 拍のモデルの出力から格子を決める所だけ ---- 合成の出力(logit×1000 の i16、窓ごとに拍300個+小節の頭300個)。式と乱数だけで作る。grid-windows.csv の n 行目が n 番目の窓の終わりのコマ、最後の途切れで音が戻ったコマ、その長さ
{ let q = 9176; const u = () => (q = q * 48271 % 2147483647) / 2147483647, B = [], D = []; let b = 0, prev = -1; const peak = (A, x, h) => { for (let j = Math.max(0, Math.ceil(x) - 4); j <= x + 4; j++) A[j] = Math.max(A[j] ?? -7, h - 1.6 * (j - x) ** 2) }
  // [秒, BPM(終わりのBPM), 拍のずらし, 山の高さ, {miss: 抜ける割合, extra: 余分な山の割合, weak: 1つおきの弱い拍の高さ, bar: 小節の頭を出すか, shift: 小節の頭を何拍ずらすか}]
  const seg = [[9, 120, 0, null], [24, 124, 0, 5, { bar: 1 }], [26, 200, 0, 4, { weak: -3, bar: 1 }], [14, 200, 0, 4, { weak: 3, bar: 1 }], [26, 182, .3, 2, { miss: .3, extra: .25 }], [22, 137, .2, 5, { bar: 1 }], [5, 137, .5, 1.2, {}], [14, 137, .5, 4, {}], [24, 137, .5, 5, { bar: 1 }], [16, 205.5, 0, 1.5, { miss: .2 }],
    [26, 128, 0, 4, { bar: 1 }], [22, [128, 134], 0, 4, { bar: 1 }], [20, 150, .4, -.4, {}], [12, 150, 0, null], [16, 112, 0, 3, { bar: 1 }], [16, 216, 0, 3, { bar: 1 }], [14, 174, .37, 5, { bar: 1 }], [9, 174, 0, -3, {}], [18, 116, .1, 5, { bar: 1 }],
    [14, 204, .3, 4, { weak: -3 }], [16, 204, 0, 4, { weak: .7 }], [8, 204, 0, 4, { weak: 3 }], [26, 150, .2, 4, { bar: 1 }], [30, 150, 0, 4, { bar: 1, shift: 1 }], [8, 150, .5, 4, {}], [9, 141, .2, 4, {}], [9, 158, .2, 4, {}],
    // 拍はそのままで頭だけがずれる(投票の時定数)、急な曲替え、抜けと余分な山、138〜143BPMの弱い拍(半分にしない)
    [30, 150, 0, 4, { bar: 1 }], [34, 150, 0, 4, { bar: 1, shift: 2 }], [24, 174, .37, 5, { bar: 1 }], [24, 126, .2, 3, { miss: .35, extra: .3 }], [20, 171, .3, 2.5, { miss: .2, extra: .2 }], [20, 141, 0, 4, { weak: -3 }], [12, 150, 0, 4, { weak: -3 }],
    // 4/3 の速さに替わり、山が足りず点が .85 に届かない(印の期限)。2秒おき(続いた長さ、印、頭の投票)
    [16, 150, 0, 4, {}], [30, 200, 0, 2.2, { miss: .3, extra: .3, bar: 1 }], ['wide'], [14, 150, .3, 4, {}], [40, 200, 0, 2.2, { miss: .3, extra: .3, bar: 1 }], [40, 200, 0, 3, { miss: .2, bar: 1, shift: 2 }], ['step'],
    // 途切れ [音の無いコマ数, 続きのBPM]: 短くて疑わない、同じ曲の続き(余分な山あり)、長い無音の後の続き、別の曲、続きの山が少ない、格子が無い時、続けて2回。go: 拍は無音の間も続く
    [16, 128, 0, 4, { bar: 1 }], ['cut', 15, 128], [9, 150, .3, 4, {}], [12, 128, 0, 4, { bar: 1 }], ['cut', 16, 128], [12, 128, 0, 4, { bar: 1, extra: 1, go: 1 }], ['cut', 20, 128], [14, 171, .4, 4, { bar: 1 }], ['cut', 21, 171], [14, 171, 0, 4, { bar: 1, go: 1 }], ['cut', 75, 171], [14, 140, .3, 4, { bar: 1 }], ['cut', 50, 140], [9, 140, 0, 4, { miss: .85 }], [14, 140, 0, 4, {}], [16, 150, 0, null], ['cut', 40, 150], [12, 118, 0, 4, { bar: 1 }], ['cut', 90, 118], [12, 118, 0, 4, { bar: 1, go: 1, extra: .6 }], ['cut', 30, 118], [1, 118, 0, 4, { go: 1 }], ['cut', 30, 118], [12, 118, .15, 4, { bar: 1 }],
    // 同じ曲とみなした後に外れる: すぐ、15秒の少し前(どちらも途切れより前を忘れる)、15秒の後(ふつうの乗り換え)
    [14, 127, .2, 4, { bar: 1 }], ['cut', 75, 127], [2.8, 127, 0, 4, { go: 1 }], [22, 190.5, .3, 4, { bar: 1 }], [14, 127, .2, 4, { bar: 1 }], ['cut', 40, 127], [11.5, 127, 0, 4, { go: 1 }], [18, 190.5, .3, 4, {}], [14, 127, .2, 4, { bar: 1 }], ['cut', 40, 127], [16.5, 127, 0, 4, { go: 1 }], [18, 190.5, .3, 4, {}],
    // 音が戻ったコマと窓の終わりが同じ(end は、そこまで切れを延ばす): 格子がある時、無い時
    [14, 140, .3, 4, { bar: 1 }], ['cut', 'end', 140], [12, 140, 0, 4, { go: 1 }], [16, 150, 0, null], ['cut', 'end', 150], [12, 150, 0, 4, { bar: 1 }],
    // 推定が間隔より長くかかり、窓の間隔が半端になる
    ['odd'], [14, 150, 0, 4, {}], [28, 200, 0, 2.2, { miss: .3, extra: .3, bar: 1 }], [30, 200, 0, 3, { miss: .2, bar: 1, shift: 2 }], ['cut', 30, 200], [12, 171, .3, 4, { bar: 1 }]]
  const wide = [], cuts = []
  for (let [sec, bpm, off, h, o = {}] of seg) { if (sec === 'cut') { if (bpm === 'end') bpm = 100 - B.length % 50; cuts.push([B.length + bpm, bpm]); b += bpm * off / 3000; for (let i = 0; i < bpm; i++) { B.push(-7); D.push(-8) } continue } if (typeof sec === 'string') { wide.push(B.length); continue } const n = Math.round(sec * 50), at = B.length; if (!o.go) b = Math.ceil(b) + off - 1e-6; prev = Math.floor(b)
    for (let i = 0; i < n; i++) { const w = Array.isArray(bpm) ? bpm[0] + (bpm[1] - bpm[0]) * i / n : bpm, was = b; b += w / 3000; B[at + i] ??= -7; D[at + i] ??= -8
      if (h !== null && Math.floor(b) !== Math.floor(was)) { const k = Math.floor(b), x = at + i - (b - k) * 3000 / w + 1; if (u() >= (o.miss ?? 0)) peak(B, x, (k % 2 && o.weak !== undefined ? o.weak : h) + 1.2 * u() - .6); if (o.bar && k % 4 === (o.shift ?? 0)) peak(D, x, 2.5 + u()) } else if (h !== null && o.extra && u() < o.extra * w / 3000) peak(B, at + i, h - 1.5 * u()) } }
  const ends = []; for (let e = 300, i = 0; e <= B.length; e += e < wide[2] ? 50 : [63, 117, 50, 57, 101, 88][i++ % 6]) if (!(e > 8000 && e < 8300) && !(e > 21000 && e < 21400) && !(e > wide[0] && e < wide[1] && e % 100)) ends.push(e) // 窓が6秒空いても続ける。8秒空いたら、間を聴いていないのではじめからやり直す
  const raw = Buffer.alloc(ends.length * 1200), jitter = (e, j) => .15 * Math.sin(e * .7 + j * 1.3) - (j > 285 ? .08 * (j - 285) : 0) // 窓ごとに少し違い、端は弱い
  ends.forEach((e, i) => { for (let j = 0; j < 300; j++) { raw.writeInt16LE(Math.round(1000 * ((B[e - 300 + j] ?? -7) + jitter(e, j))), (i * 600 + j) * 2); raw.writeInt16LE(Math.round(1000 * ((D[e - 300 + j] ?? -8) + jitter(e, j + 50))), (i * 600 + 300 + j) * 2) } })
  const L = put('grid-logits.pcm', raw), W = read(put('grid-windows.csv', csv('end,cut,hush', ends.map(e => { const c = cuts.findLast(c => c[0] <= e); return [e, ...(c ?? ['', ''])] })))), tr = new Tracker(), e = []
  W.forEach(({ end, cut, hush }, i) => { const g = tr.update(end, Float64Array.from({ length: 600 }, (_, j) => L.readInt16LE((i * 600 + j) * 2) / 1000), cut, hush ?? 0); e.push(g ? [end, g.period_ms.toFixed(4), g.anchor_ms.toFixed(3), g.downbeat ?? '', g.confidence.toFixed(5)] : [end, '', '', '', 0]) })
  put('expected-grid.csv', csv('end,period_ms,anchor_ms,downbeat,confidence', e)) }

// ---- 2b-2. 実時間で推定を回す決まりだけ ---- live.js の4つを、入力と答えの表にする。移植側は同じ順に入れて、答えが同じになればよい
{ // 推定1回ごと: かかった時間(ms)、窓の終わり、答え(次の窓までの間隔、遅いか)。1回だけ重い、2回続く、本当に遅い、戻る、すぐまた遅くなる(戻りにくくなる)、境目、長く空いてから
  const p = new V.Pace(), e = []; let end = 300; const run = (n, ...ms) => { for (let i = 0; i < n; i++) { const v = ms[i % ms.length], step = p.done(v, end); e.push([v, end, step, p.slow ? 1 : 0]); end += step } }
  run(5, 400); run(1, 2600); run(3, 400); run(2, 950); run(3, 400); run(3, 800.5); run(4, 599.5); run(1, 700); run(6, 400); run(3, 950); run(9, 400); run(1, 600); run(12, 400); run(3, 950); run(22, 400); run(3, 950); run(40, 400); run(3, 950); run(42, 400); run(12, 900, 500); run(6, 800); end += 16000; run(3, 1200); run(5, 599.5); end += 14700; run(3, 1200); run(12, 300); end += 15100; run(3, 1200); run(8, 300); run(20, 900)
  put('expected-pace.csv', csv('ms,end,step,slow', e)) }
{ // 取り込みの知らせ1つごと: 種類、位置(block は標本の位置、silent は無音が続いた位置)、長さ、レート、チャンネル数。答え: block は足す無音の標本数(空なら聴き手を作り直す)、silent は聴き手を残すか。途中に、遅れてまとめて届いた音(silent の後に、それより前の位置の block)を含む
  const b = new V.Bridge(), e = []; let was = null; const put1 = (kind, at, frames, rate, ch) => { const n = kind === 'block' ? b.block(at, frames, rate, was === rate + '/' + ch) : b.silent(at, rate); if (kind === 'block') was = rate + '/' + ch; e.push([kind, at, frames, rate, ch, ...(kind === 'block' ? [n ?? '', ''] : ['', n ? 1 : 0])]) }, K = (at, f = 480, r = 48000, c = 2) => put1('block', at, f, r, c), S = (at, r = 48000) => put1('silent', at, 0, r, 2)
  S(100); K(1000); K(1480); K(2440); K(2920); S(2920); S(3400); S(12000); K(12000); K(12480); S(60000); S(108960); K(108960); K(109440); S(205919); K(205920); K(206400); S(302880); S(302881); S(303360); K(303360); K(303840); K(400320); K(400800); K(497281); K(497761); K(497760); K(498240); S(498000); K(498720); K(499200, 441, 44100); K(499641, 441, 44100); S(587841, 44100); S(588283, 44100); K(588283, 441, 44100); K(588724, 441, 44100, 1); K(589165, 441, 44100, 1)
  K(700000); for (const late of [700240, 703000, 712000, 760000]) S(late); for (let i = 1; i < 6; i++) K(700000 + 480 * i); S(798880); K(702880); S(799360); K(703360); S(703000); K(703840)
  put('expected-bridge.csv', csv('kind,at,frames,rate,channels,zeros,keep', e)) }
{ // 1コマごと: そのコマの標本の絶対値の最大。答え: 音が戻ったコマ、途切れの長さ、窓の終わりが hop-1, hop, hop-30 の格子を隠すか
  const h = new V.Hush(), e = []; let hop = 0; const run = (n, peak) => { for (let i = 0; i < n; i++) { hop++; h.step(hop, peak); e.push([hop, peak, h.cut ?? '', h.hush, ...[1, 0, 30].map(d => h.hides(hop - d) ? 1 : 0)]) } }
  run(10, 0); run(40, .5); run(15, 0); run(5, .2); run(16, .00099); run(35, .001); run(20, 0); run(35, .3); run(21, 0); run(35, .3); run(75, 0); run(1, .4); run(12, 0); run(40, .4); run(75, 0); run(8, .4); run(17, 0); run(40, .4)
  put('expected-hush.csv', csv('hop,peak,cut,hush,hides1,hides0,hides30', e)) }
{ // 結果の古さ: 今のコマ-窓の終わり、間隔、結果が届いた時の古さ。答え: 確信度に掛ける値(0なら格子は無し)
  const e = []; for (const step of [V.L.step, V.L.wide]) for (const lag of [5, 20, 45, 90, 130]) for (const more of [0, 25, 50, 74, 75, 76, 100, 125, 159, 160, 200]) { const age = lag + (more <= 74 ? more : step - 50 + more); e.push([age, step, lag, V.fresh(age, step, lag).toFixed(6)]) }
  put('expected-fresh.csv', csv('age,step,lag,factor', e)) }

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
    for (let i = 0, n = sec * 20; i < n; i++) { const p = (at % 500) / 500, d = gain + (end - gain) * i / n, l = low + d - (p < .25 ? 0 : kick * Math.min(1, (p - .25) * 4)), m = mid + d + q(), h = high + d + 2 * q(), row = [at, l.toFixed(2), m.toFixed(2), h.toFixed(2), (10 * Math.log10(10 ** (l / 10) + 10 ** (m / 10) + 10 ** (h / 10))).toFixed(2)], v = row.map(f32)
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
  // 20msごと。低音と全体の立ち上がりがずれる入り、余裕の小さい一段の入り。打は区切りの頭から数える。最後の数: 中高音が遅れるコマ数(負なら低音が遅れる)
  const S = [-17, -7, -14, 14], up = (low, mid, late = 0) => [[11, -17 - low, -7 - mid, -14 - mid, 14], [5, ...S, 0, late]], M = [-46, -8, -15, 0], Z = [-46, -26, -40, 0], hit = [.3, ...S]
  const steps = [[20, ...I], [20, ...S], ...[2, 3, 4, 5, -2, -3, -4, -5, 14, 20].flatMap(late => up(5.5, 1.1, late)), // 全体は 1.1dB しか上がらない。2〜5コマのずれは数える。14コマは低音の打が join の中に残るので数え、20コマは残らないので数えない
    ...up(4.5, 1.8, 8), ...up(3.8, .7), ...up(3.2, 2.5), ...up(5, -1), ...up(9, .6, 3), ...up(5.5, .34), ...up(5.5, .18), [11, -22.5, -8.1, -15.1, 14], [.04, -17, -8.1, -15.1, 14], [.2, -30, -8.1, -15.1, 0], [5, -22.5, -7, -14, 14], [11, -22.5, -8.1, -15.1, 14], [.06, -22.5, -7, -14, 0], [5, -17, -8.1, -15.1, 14], // 全体が8コマ遅れる、どちらも小さい、低音だけ大きい(数える)。片方が届かない2つ(数えない)。全体が .58dB(数える)と .42dB(数えない)。低音が .24秒前に一瞬だけ(数えない)、全体が .06秒前に一瞬だけ(数える)
    [20, ...Z], [1.5, ...S, -2], [2.4, ...M], [6, ...S, 1], [20, ...Z], [1.5, ...S], [3.4, ...M], [6, ...S], // 光った弱い低音の後の本物。調べている途中でもっと強くなる、調べ終わってから低音が戻る
    [20, ...Z], [1.4, ...S, -4], [5, ...S], [12, ...S, -5], [1.4, ...S, -1], [6, ...S, 3], // 光った本物の途中でもう一段上がっても、数え直さない(調べ終わりが遅れて、短い本物が山場にならなくなるため)
    [14, ...M], [4, ...S], [3.6, ...M], [6, ...S], [14, ...M], [5, ...S], [2.6, ...M], [6, ...S], [14, ...M], [4, ...S], [1.6, ...M], hit, [3.2, ...M], [6, ...S], // 前の一打から10秒たっていない本物: 低音が3秒以上途切れていれば光る、短ければ光らない。間に光らなかった入りがあれば光らない
    [14, ...M], [1, ...S], [1.4, ...M], [1, ...S], [1.4, ...M], [6, ...S], // 調べている途中の短い抜きでは、数え直さない
    ...[8.2, 8.7, 9.3].flatMap(wait => [[24, ...Z], hit, [wait, ...Z], [6, ...S]])] // 一発の空振りの後、9秒たてば疑わない
  for (const [name, plan, ms = 50] of [['peak.csv', first], ['peak-low.csv', turned], ['peak-cut.csv', cuts], ['peak-mix.csv', mixed], ['peak-step.csv', steps, 20]]) { s6 = name === 'peak-mix.csv' ? from : 97
  const c = new H.Conductor(LAMPS, 7), rows = []; let at = 0, was = null, prev = null
  for (const now of plan) { for (let i = 0, n = Math.round(now[0] * 1000 / ms); i < n; i++) { const [, low, mid, high, kick, gain = 0, late = 0] = now, old = i < Math.abs(late) ? prev : null, a = old && late < 0 ? old[1] + (old[5] ?? 0) : low + gain, b = old && late > 0 ? old[5] ?? 0 : gain, [y, z] = old && late > 0 ? [old[2], old[3]] : [mid, high], fine = ms === 20 ? .1 : 1
    const p = ((ms === 20 ? i * ms : at) % 470) / 470, l = a - (p < .25 ? 0 : kick * Math.min(1, (p - .25) * 4)), m = y + b + fine * q(), h = z + b + 2 * fine * q()
    const row = [at, l.toFixed(2), m.toFixed(2), h.toFixed(2), (10 * Math.log10(10 ** (l / 10) + 10 ** (m / 10) + 10 ** (h / 10))).toFixed(2)], v = row.map(f32), S = c.sec, d0 = S.lastDrop, l0 = S.lastLit
    c.step({ at_ms: v[0], low: v[1], mid: v[2], high: v[3], loud: v[4], signal: v[4] > -60, hits: NONE(), grid: { period_ms: 470, anchor_ms: 0, downbeat: null, confidence: .95 } }, at + LEAD); const V = S.verdict !== was && S.verdict; was = S.verdict
    rows.push([...row, v[4] > -60 ? 1 : 0, S.kind, S.lastLit !== l0 && S.trial?.lit ? 1 : 0, S.lastDrop !== d0 ? 1 : 0, f4(S.hole), ...(V ? [V.at, V.hole, V.lev, V.rise, V.same, V.rest, V.going, V.age, V.since].map(f4) : Array(9).fill('')), f4(c.level), f4(c.tier), f4(S.dim), c.look, c.clock.every, c.clock.span, c.clock.cued ? 1 : 0, f4(c.aim.firm)]); at += ms } prev = now }
  put(name, csv('at_ms,low,mid,high,loud,signal,kind,hit,drop,out,at,hole,lev,rise,same,rest,going,age,since,level,tier,want,look,every,span,cued,firm', rows)) } }

// ---- 2b. 無音の門だけ ---- 入力と答えを1つのファイルに。曲の前の雑音、曲、無音、雑音、短い間、小さい曲、ハム。gate-noise は、準備で測った雑音が -45dB の時
{ let s3 = 5; const q = () => (s3 = s3 * 48271 % 2147483647) / 2147483647 - .5, N4 = [[null, 'gate.csv'], [-45, 'gate-noise.csv']]; for (const [floor, file] of N4) { s3 = 5; const G = new H.Gate(floor), rows = []; let at = 0
  for (const [sec, db, sway] of [[4, -90, 0], [6, -52, 1], [12, -12, 12], [5, -90, 0], [8, -14, 12], [5, -58, 1], [6, -13, 12], [.7, -90, 0], [6, -13, 12], [12, -34, 9], [5, -13, 12], [5, -48, .4], [5, -13, 12], ...(floor === null ? [] : [[6, -42, 8], [5, -13, 12], [5, -36, 9]])]) for (let i = 0; i < sec * 50; i++) { const p = (at % 480) / 480, v = db - sway * p + (sway && sway < 2 ? 2 * q() : 0), row = [at, (v - 2).toFixed(2), (v - 6 + 2 * q()).toFixed(2), (v - 12 + 2 * q()).toFixed(2), v.toFixed(2), v > -60 ? 1 : 0, sway > 2 && p < .125 ? 1 : 0], n = row.map(f32)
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
  const Q = read(put('audition-heard.csv', csv('at_ms,low,mid,high,loud,signal,period_ms,anchor_ms,downbeat,confidence,low_ms,low_hit,mid_ms,mid_hit,high_ms,high_hit', h))).map(F32), e = []
  for (const id of TRY) { const c = new H.Conductor(LAMPS, 7); c.audition(id, .56, 'embers'); for (const q of Q) { const o = c.step({ at_ms: q.at_ms, low: q.low, mid: q.mid, high: q.high, loud: q.loud, signal: true, hits: ['low', 'mid', 'high'].map(b => q[b + '_ms'] === null ? { at_ms: -1e9, strength: 0 } : { at_ms: q[b + '_ms'], strength: q[b + '_hit'] }), grid: q }, q.at_ms); if (q.at_ms % 100 === 0) e.push([id, q.at_ms, ...o.flat().map(f4)]) } }
  put('expected-audition.csv', csv('look,at_ms,' + cols, e)) }

// ---- 5. 光り方の3つの入り切り ---- 1〜4 は全部切(作った時のまま)の答えで、1文字も変えない。ここから先が、入れた時の答え
{ let s7 = 2026; const q = () => (s7 = s7 * 48271 % 2147483647) / 2147483647 - .5, any = (a, b) => a + (b - a) * (q() + .5), pick = (...a) => a[Math.floor((q() + .5) * a.length)]
  // [秒, 低, 中, 高, 打の深さ, 全体に足すdB, 拍の格子]  G 強い所  W 弱い低音  I 低音の無い始まり  B 休み  C 低音だけ切る  N 無音
  const G = [-6, -12, -18, 14, 0, 1], W = [-10, -17, -23, 14, 0, 1], I = [-40, -18, -26, 0, 0, 1], B = [-40, -20, -30, 0, 0, 1], C = [-34, -12, -18, 0, 0, 1], N = [-90, -90, -90, 0, 0, 1], X = [-6, -12, -18, 14, 0, 0], Y = [-34, -12, -18, 0, 0, 0]
  // 低音の抜け .45〜1.3秒(溜めの深さの境目)と、そのまま戻る(次の合図で開く)・一打で戻る(すぐ開く)・休みへ入る(ゆっくり開く)・格子が無いまま戻る。色替えから60秒の前後の一打、戻している途中の一打
  const plan = [[16, ...I], [24, ...W], [16, ...G], ...[.45, .55, .62, .7, .8, .95].flatMap(x => [[x, ...C], [3.3, ...G]]), [1.3, ...C], [12, ...G], [12, ...B], [14, ...G], [9, ...B], [1.6, ...G], [2.4, ...B], [8, ...G], [6, ...C], [16, ...G], [1.2, ...C], [18, ...G], [5.3, ...B], [12, ...G],
    [9, ...X], ...[.7, 1.1].flatMap(x => [[x, ...Y], [4, ...X]]), [3, ...Y], [9, ...X], [10, ...G], [1.2, ...N], [20, ...I], [18, ...G], [1.4, ...C], [14, ...G],
    ...[3.4, 3.9, 4.4, 4.9, 5.4, 5.9].flatMap(x => [[x, ...B], [15, ...G]])] // 最後の行: 休みに入って色を戻し始めた直後の一打。前の色替えから60秒たっている時と、いない時
  for (let sum = 0; sum < 240;) { const kind = pick('hole', 'hole', 'break', 'weak'), gap = kind === 'hole' ? any(.4, 1.8) : any(3, 13), next = [any(4, 24), ...pick(G, G, W)]; next[5] = any(-3, 1); plan.push([gap, ...(kind === 'hole' ? pick(C, B) : kind === 'weak' ? W : B)], next); sum += gap + next[0] }
  const P = 60000 / 128, rows = []; let at = 0
  for (const [sec, low, mid, high, kick, gain, on] of plan) for (let i = 0, n = Math.round(sec * 20); i < n; i++) { const x = at % P / P, k = Math.floor(at / P), l = low + gain - (x < .25 ? 0 : kick * Math.min(1, (x - .25) * 4)), m = mid + gain + q(), h = high + gain + 2 * q(), was = kick ? [(k * P).toFixed(2), .9] : ['', '']
    rows.push([at, l.toFixed(2), m.toFixed(2), h.toFixed(2), (10 * Math.log10(10 ** (l / 10) + 10 ** (m / 10) + 10 ** (h / 10))).toFixed(2), l > -80 ? 1 : 0, ...(on ? [P.toFixed(3), (k * P).toFixed(2), k % 4, .95] : ['', '', '', 0]), ...was]); at += 50 }
  const Q = read(put('style-heard.csv', csv('at_ms,low,mid,high,loud,signal,period_ms,anchor_ms,downbeat,confidence,low_ms,low_hit', rows))).map(F32)
  const feed = last => q => { if (q.low_ms !== null) last[0] = { at_ms: q.low_ms, strength: q.low_hit }; return { at_ms: q.at_ms, low: q.low, mid: q.mid, high: q.high, loud: q.loud, signal: !!q.signal, hits: last.map(h => ({ ...h })), grid: q.period_ms ? { period_ms: q.period_ms, anchor_ms: q.anchor_ms, downbeat: q.downbeat, confidence: q.confidence } : null } }
  const STYLE = b => ({ color: b[0] === '1', duck: [false, 'bulb', 'ribbon', 'both'][+b[1]], looks: b[2] === '1' }), HEAD = 'at_ms,kind,look,palette,flip,returning,fade,duck,pulled,' + cols, state = (c, o) => [c.sec.kind, c.look, c.pal.id, c.flip ? 1 : 0, c.returning ? 1 : 0, f4(c.palT), f4(c.duck), c.pulled ? 1 : 0, ...o.flat().map(f4)]
  // 5a. 始めから入れておく。style は 色・溜め・型 の順の 1/0。全部切、全部入、1つずつ。400msごとと、色と溜めが動いている間の全コマ
  const e = [], seenLog = {}; for (const style of ['000', '111', '100', '010', '001']) { const c = new H.Conductor(LAMPS, 7), f = feed(NONE()); c.setStyle(STYLE(style)); let was = 1
    for (const q of Q) { const o = c.step(f(q), q.at_ms + LEAD); if (q.at_ms % 400 === 0 || (style !== '000' && c.palT < 1 && c.palDur < 1) || (style === '010' && c.duck !== was && c.duck < .999)) e.push([style, q.at_ms, ...state(c, o)]); was = c.duck }
    for (const [, k, , why] of c.log) if (k !== 'look') seenLog[style + k + '/' + why] = (seenLog[style + k + '/' + why] || 0) + 1 }
  put('expected-style.csv', csv('style,' + HEAD, e)); if (!CHECK) console.log('入り切り', JSON.stringify(seenLog))
  // 5b. 途中で切り替える。style の値は s のあとに 色・溜め・型 の順の 1/0。入れたまま、引いている途中、入れ替えた後、塗り替えの途中で切る。おだやか出力、音に反応、手で出す、次へ とまぜる
  const deepAt = Q[Math.round(20 * (16 + 24 + 16 + 5 * 3.3 + .45 + .55 + .62 + .7 + .8 + .7))].at_ms, ops = [[1000, 'style', '111'], [deepAt, 'style', '101'], [deepAt + 3000, 'style', '111'], [103000, 'style', '011'], [109000, 'style', '111'], [130000, 'look', 'wipe'], [131500, 'style', '110'], [133000, 'next', ''], [140000, 'look', 'wipe'], [146000, 'style', '000'], [147000, 'next', ''], [165000, 'style', '111'], [186000, 'low', '1'], [196000, 'low', '0'], [214000, 'cue', 'sound'], [232000, 'cue', 'beat'], [250000, 'keep', '1'], [285000, 'keep', '0'], [290000, 'style', '111']]
  // 全部入のまま、電球が引いている時と、色を入れ替えてある時に、おだやか出力を4秒
  { const c = new H.Conductor(LAMPS, 7), f = feed(NONE()); c.setStyle(STYLE('111')); let next = 300000, i = 0; for (const q of Q) { c.step(f(q), q.at_ms + LEAD); if (q.at_ms >= next && q.at_ms < 420000 && (i % 2 ? c.flip && c.palT >= 1 && c.sec.power > .5 : c.duck < .5)) { i++; ops.push([q.at_ms, 'low', '1'], [q.at_ms + 4000, 'low', '0']); next = q.at_ms + 15000 } } }
  for (let t = 430000; t < Q.at(-1).at_ms; t += 9000) ops.push([t, 'style', pick('111', '000', '101', '110', '011')])
  const Z = read(put('style-ops.csv', csv('at_ms,op,value', ops.sort((a, b) => a[0] - b[0])).replace(/,style,/g, ',style,s'))), e3 = [], c = new H.Conductor(LAMPS, 7), f = feed(NONE()), g = new Guard(4); let n = 0
  for (const q of Q) { let low = c.low; while (n < Z.length && Z[n].at_ms <= q.at_ms) { const { op, value } = Z[n++]; if (op === 'style') c.setStyle(STYLE(value.slice(1))); else if (op === 'look') c.manual(value); else if (op === 'next') c.next(); else if (op === 'low') c.setLow(low = !!value); else if (op === 'cue') c.setCue(value); else if (op === 'keep') c.keep = !!value }
    const o = c.step(f(q), q.at_ms + LEAD), out = g.shape(q.at_ms, o, { cap: .5, master: 1, blackout: false, strobe_allowed: false, strobe_held: false, low_stimulation: low }); g.sent(q.at_ms); if (q.at_ms % 100 === 0) e3.push([q.at_ms, ...state(c, o), out.held ? 1 : 0]) }
  put('expected-style-ops.csv', csv(HEAD + ',held', e3))
  // 5c. 予告。引いている途中、一打の0.3秒後、塗り替えの途中から、foresee の後に最後の入力を繰り返して10.4秒先まで。200msごと
  const e4 = [], probe = new H.Conductor(LAMPS, 7), pf = feed(NONE()), at0 = {}; probe.setStyle(STYLE('111')); for (const q of Q) { probe.step(pf(q), q.at_ms + LEAD); const u = q.at_ms; if (u > 60000 && probe.duck < .5) at0.pull ??= u; if (u > 60000 && u - probe.dropAt * 1000 > 300 && u - probe.dropAt * 1000 < 400 && probe.flip) at0.hit ??= u; if (u > 60000 && probe.look === 'wipe' && probe.x >= 1 && probe.duck > .999) at0.wipe ??= u }
  for (const [name, from] of Object.entries(at0)) { const c = new H.Conductor(LAMPS, 7), f = feed(NONE()); let h; c.setStyle(STYLE('111')); for (const q of Q) { if (q.at_ms > from) break; h = f(q); c.step(h, q.at_ms + LEAD) } c.foresee(); for (let i = 1; i <= 520; i++) { h = { ...h, at_ms: h.at_ms + 20 }; const o = c.step(h, h.at_ms + LEAD); if (i % 10 === 0) e4.push([name, h.at_ms, ...state(c, o)]) } }
  put('expected-style-ahead.csv', csv('from,' + HEAD, e4)); if (!CHECK) console.log('予告', JSON.stringify(at0))
  // 5e. 主役の灯の溜め。style の2桁目は 0 切、1 電球、2 リボン、3 両方。duck と pulled は「溜めの倍率」と「引いている間」。gap 直前の抜け、gaps いつもの抜けの数、pass 拍を通している、sunk 握りの効き
  // 前半は style-heard.csv。後半は、低音が4拍に1回だけの所(毎小節は引かない)、2拍に1回の所、4拍の抜けの後のドロップ、格子の無い所、静かな所へ入る所。最後に、音が強いまま8拍抜ける所(2.5秒で拍へ戻す)と、低音が一度だけ短く鳴り、また抜けている間に音量だけ戻って一打が決まる所(同じ抜けで握り直さない)を3回
  const more = []; { const P = 60000 / 128, beats = (n, low, on = 1) => { for (let i = 0; i < n * P / 20; i++) more.push([low, on, i === 0]) }
    beats(32, k => k % 1 < .4); beats(48, k => k % 4 < 1.5); beats(16, k => k % 1 < .4); beats(24, k => k % 2 < .5); beats(24, k => k % 1 < .4); beats(4, () => false); beats(32, k => k % 1 < .4); beats(3, () => false); beats(16, k => k % 1 < .4); beats(12, k => k % 1 < .4, 0); beats(3, () => false, 0); beats(24, k => k % 1 < .4, 0); beats(24, () => false); beats(32, k => k % 1 < .4)
    beats(8, () => false); beats(32, k => k % 1 < .4)
    for (const late of [.3, .4, .5]) { for (let i = 0; i < 310; i++) { const u = i / 50 - 4.6, on = u >= 0 && u < .08; more.push([() => on, 1, i === 0, u < late ? -12 : -5]) } beats(24, k => k % 1 < .4) }
    beats(24, k => k % 1 < .75); beats(3, () => false); beats(24, k => k % 1 < .75) // 引き始めが合図の .3 秒後より遅い
    let was = false, last = ['', '']; more.forEach((m, i) => { const t = i * 20, k = t / P, on = m[0](k + 1e-6); if (on && !was) last = [t, .9]; was = on; more[i] = [t, on ? -6 : -34, -13, -19, m[3] ?? (on ? -5 : -12), 1, ...(m[1] ? [P.toFixed(3), (Math.floor(k) * P).toFixed(2), Math.floor(k) % 4, .95] : ['', '', '', 0]), ...last] }) }
  const M = read(put('sink-heard.csv', csv('at_ms,low,mid,high,loud,signal,period_ms,anchor_ms,downbeat,confidence,low_ms,low_hit', more))).map(F32)
  const SH = 'at_ms,kind,look,palette,duck,pulled,gap,gaps,pass,sunk,' + cols, sunk = (c, o) => [c.sec.kind, c.look, c.pal.id, f4(c.pull), c.pulling ? 1 : 0, f4(c.gap), c.gaps.length, c.pass ? 1 : 0, f4(c.sunk), ...o.flat().map(f4)], e5 = [], count = {}
  for (const [name, frames] of [['style', Q], ['sink', M]]) for (const style of ['020', '030', '121', '131']) { const c = new H.Conductor(LAMPS, 7), f = feed(NONE()); c.setStyle(STYLE(style)); let was = false
    for (const q of frames) { const o = c.step(f(q), q.at_ms + LEAD), now = c.pulling; if (now && !was) count[name + style] = (count[name + style] || 0) + 1; if (q.at_ms % 400 === 0 || now !== was || (now && q.at_ms % 100 === 0)) e5.push([name, style, q.at_ms, ...sunk(c, o)]); was = now } }
  put('expected-sink.csv', csv('input,style,' + SH, e5)); if (!CHECK) console.log('主役の溜め', JSON.stringify(count))
  // 途中の切り替え: 引いている間に 切・電球・リボン・両方 を渡り、おだやか出力、手で出す、次へ、音に反応も混ぜる
  { const c = new H.Conductor(LAMPS, 7), f = feed(NONE()), ops = [[1000, 'style', '121']], turn = ['101', '121', '131', '111', '121', '000', '131', '121', '111', '131']; c.setStyle(STYLE('121')); let next = 20000, i = 0; for (const q of Q) { c.step(f(q), q.at_ms + LEAD); if (q.at_ms >= next && c.pulling && c.sunk > .9 && c.pull < .7) { if (i % 4 === 3) ops.push([q.at_ms, 'low', '1'], [q.at_ms + 4000, 'low', '0']); else ops.push([q.at_ms, 'style', turn[i % turn.length]], [q.at_ms + 6000, 'style', i % 2 ? '121' : '131']); i++; next = q.at_ms + 9000 } }
    ops.push([120500, 'look', 'wipe'], [122000, 'next', ''], [200500, 'cue', 'sound'], [230500, 'cue', 'beat']); const Z = read(put('sink-ops.csv', csv('at_ms,op,value', ops.sort((a, b) => a[0] - b[0])).replace(/,style,/g, ',style,s'))), e = [], d = new H.Conductor(LAMPS, 7), h = feed(NONE()), g = new Guard(4); let n = 0
    for (const q of Q) { let low = d.low; while (n < Z.length && Z[n].at_ms <= q.at_ms) { const { op, value } = Z[n++]; if (op === 'style') d.setStyle(STYLE(value.slice(1))); else if (op === 'look') d.manual(value); else if (op === 'next') d.next(); else if (op === 'low') d.setLow(low = !!value); else if (op === 'cue') d.setCue(value) }
      const o = d.step(h(q), q.at_ms + LEAD), out = g.shape(q.at_ms, o, { cap: .5, master: 1, blackout: false, strobe_allowed: false, strobe_held: false, low_stimulation: low }); g.sent(q.at_ms); if (q.at_ms % 100 === 0) e.push([q.at_ms, ...sunk(d, o), out.held ? 1 : 0]) }
    put('expected-sink-ops.csv', csv(SH + ',held', e)) }
  // 予告: 握って沈めている途中と、拍を通している途中から
  { const at = {}, c = new H.Conductor(LAMPS, 7), f = feed(NONE()), e = []; c.setStyle(STYLE('121')); for (const q of M) { c.step(f(q), q.at_ms + LEAD); if (c.sunk === 1 && c.pull < .5) at.sunk ??= q.at_ms; if (c.grip && c.pass) at.pass ??= q.at_ms }
    for (const [name, from] of Object.entries(at)) { const c = new H.Conductor(LAMPS, 7), f = feed(NONE()); let h; c.setStyle(STYLE('121')); for (const q of M) { if (q.at_ms > from) break; h = f(q); c.step(h, q.at_ms + LEAD) } c.foresee(); for (let i = 1; i <= 520; i++) { h = { ...h, at_ms: h.at_ms + 20 }; const o = c.step(h, h.at_ms + LEAD); if (i % 10 === 0) e.push([name, h.at_ms, ...sunk(c, o)]) } }
    put('expected-sink-ahead.csv', csv('from,' + SH, e)); if (!CHECK) console.log('主役の予告', JSON.stringify(at)) }
  // 主役の灯が違う部屋。リボンが無い、2本ある、リボンだけ
  { const e = []; for (const [name, lamps] of [['bulbs', [{ x: -.7 }, { x: 0 }, { x: .7 }]], ['ribbons', [{ x: -.4, strip: true }, { x: .5, strip: true }, { x: -.9 }]], ['ribbon', [{ x: 0, strip: true }]]]) for (const style of ['020', '030']) { const c = new H.Conductor(lamps, 7), f = feed(NONE()); c.setStyle(STYLE(style)); for (const q of M) { const o = c.step(f(q), q.at_ms + LEAD); if (q.at_ms % 200 === 0) e.push([name, style, q.at_ms, f4(c.pull), o.map(v => v.map(f4).join(' ')).join(' ')]) } }
    put('expected-sink-rooms.csv', csv('room,style,at_ms,duck,rgb', e)) }
  // 5d. 塗り替えだけ。試し画面と同じ20秒(expected-audition.csv と同じ形)と、灯の違う部屋(expected-rooms.csv と同じ形)
  const tone = read(fs.readFileSync(path.join(__dirname, 'audition-heard.csv'), 'utf8')).map(F32), run = (lamps, every) => { const c = new H.Conductor(lamps, 7), e = []; c.audition('wipe', .56, 'embers'); for (const q of tone) { const o = c.step({ at_ms: q.at_ms, low: q.low, mid: q.mid, high: q.high, loud: q.loud, signal: true, hits: ['low', 'mid', 'high'].map(b => q[b + '_ms'] === null ? { at_ms: -1e9, strength: 0 } : { at_ms: q[b + '_ms'], strength: q[b + '_hit'] }), grid: q }, q.at_ms); if (q.at_ms % every === 0) e.push([q.at_ms, o]) } return e }
  put('expected-wipe.csv', csv('look,at_ms,' + cols, run(LAMPS, 100).map(([at, o]) => ['wipe', at, ...o.flat().map(f4)])))
  const ROOMS = { bulbs: [{ x: -.7 }, { x: 0 }, { x: .7 }], ribbons: [{ x: -.4, strip: true }, { x: .5, strip: true }, { x: -.9 }, { x: .9 }], ribbon: [{ x: 0, strip: true }], many: [{ x: 0, strip: true }, ...[-.9, -.5, -.1, .3, .7].map(x => ({ x }))] }
  put('expected-wipe-rooms.csv', csv('room,at_ms,look,rgb', Object.entries(ROOMS).flatMap(([name, lamps]) => run(lamps, 200).map(([at, o]) => [name, at, 'wipe', o.map(v => v.map(f4).join(' ')).join(' ')])))) }
put('sections.csv', csv('from_ms,name', secs))
if (!CHECK) { const k = {}; e1.forEach(x => k[x[1]] = (k[x[1]] || 0) + 1); console.log('長さ', t / 1000, '秒 / 流れ', k, '/ 光り方', [...new Set(e1.map(x => x[2]))].join(' '), '/ 配色', new Set(e1.map(x => x[3])).size, '/ 止めた', e2.filter(x => x[1]).length, '/ ストロボ', e2.filter(x => x[2]).length) }
if (CHECK) console.log(bad ? `${bad}件 違います` : 'すべて同じです'); process.exit(bad ? 1 : 0)
