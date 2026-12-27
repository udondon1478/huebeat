// 長時間の自動演出を数字で測る。 node evaluate.js [features.json ...]  引数なしなら合成の60分
const H = require('./conductor.js'), { Guard } = require('./guard.js'), fs = require('fs')
const LAY = { 1: [{ x: 0, strip: true }], 2: [{ x: -.5, strip: true }, { x: .6 }], 4: [{ x: 0, strip: true }, { x: -.8 }, { x: .2 }, { x: .8 }], 8: [{ x: 0, strip: true }, ...[-.9, -.6, -.3, .1, .4, .7, .95].map(x => ({ x }))], b3: [{ x: -.7 }, { x: 0 }, { x: .7 }] }
function* synth(min, seed, mode) { // 曲の並び: 6曲ごとに苦手な曲調。mode: ok | wrong(拍が違うのに高い確信) | lost(拍なし)
  let s = seed; const r = () => (s = s * 48271 % 2147483647) / 2147483647, dt = .02; let t = 0, beat = 0, hits = [0, 1, 2].map(() => ({ at_ms: -1e9, strength: 0 })), slot = -1
  while (t < min * 60) {
    const bpm = [124, 128, 174, 92, 132, 140][Math.floor(r() * 6)], lv = -12 - 6 * r(), hb = 3 * r(), seq = [['intro', 16], ['groove', 32], ['break', 16], ['build', 8], ['drop', 32], ['groove', 16], ['break', 24], ['build', 8], ['drop', 32], ['outro', 16]]
    for (const [k, bars] of seq) { const T = bars * 240 / bpm; for (let u = 0; u < T; u += dt) { t += dt; beat += dt * bpm / 60; const p = beat % 1, z = u / T, j = r() - .5
      const kick = p < .25 ? 0 : -14 * Math.min(1, (p - .25) * 4), low = { intro: -24, groove: lv - 1, break: -46, build: -44 + 6 * z, drop: lv + 1, outro: -22 }[k] + ({ break: 0, build: 0 }[k] ?? kick)
      const high = { intro: -34, groove: -28, break: -40, build: -38 + 20 * z, drop: -24, outro: -34 }[k] + hb + 2 * j, mid = { intro: -28, groove: -20, break: -26, build: -26 + 8 * z, drop: -17, outro: -28 }[k] + j
      const loud = 10 * Math.log10(10 ** (low / 10) + 10 ** (mid / 10) + 10 ** (high / 10)), c = mode === 'lost' ? .3 : k === 'break' ? .8 : .95
      // 立ち上がり: 低音は毎拍、中音は2拍目と4拍目、高音は半拍ごと。低音の無い所は高音だけ
      const now = Math.floor(beat * 2); if (now !== slot) { slot = now; const h = strength => ({ at_ms: t * 1000 - 20, strength }), on = now % 2 === 0, bass = k !== 'break' && k !== 'build'; hits = [on && bass ? h(.9) : hits[0], on && bass && now / 2 % 2 ? h(.7) : hits[1], h(.5)] }
      yield { t, low, mid, high, loud, signal: true, hits, truth: k, tb: beat, grid: { bpm, beat: mode === 'wrong' ? beat * 1.07 + .4 : beat, conf: c, bar: 0 } } } } } }
function measure(frames, lamps, seed = 7) {
  const c = new H.Conductor(lamps, seed), gd = new Guard(lamps.length), F = lamps.map(() => new H.Flash()).concat(new H.Flash()), m = { held: 0, flash: 0, dark: 0, n: 0, sec: {}, kinds: {}, hues: 0, ten: [], jumpNoDrop: 0 }; let prev, t0, trace = []
  for (const f of frames) { if (t0 === undefined) t0 = f.t; const h = f.at_ms === undefined ? H.heard(f) : f, sh = gd.shape(h.at_ms, c.step(h), { cap: 1, master: 1 }), o = sh.out; gd.sent(h.at_ms); m.held += sh.held; const V = o.map(x => Math.max(...x)); m.n++
    const mean = [0, 1, 2].map(j => o.reduce((a, x) => a + x[j], 0) / o.length); F.forEach((q, i) => { m.flash = Math.max(m.flash, q.push(f.t, i < o.length ? V[i] : Math.max(...mean))) })
    const avg = V.reduce((a, b) => a + b) / V.length; if (f.t - t0 > 30 && Math.max(...V) < .02 && f.signal) m.dark++
    const k = c.sec.kind; (m.kinds[k] ??= [0, 0]); m.kinds[k][0]++; m.kinds[k][1] += avg
    if (f.truth) { const q = (m.sec[f.truth] ??= {}); q[k] = (q[k] || 0) + 1 }
    if (m.n % 5 === 0) trace.push([+(f.t - t0).toFixed(2), k, { free: 0, sound: .5, grid: 1 }[c.clock.src], +c.sec.e.toFixed(2), o.map(x => x.map(v => +v.toFixed(4)))]); prev = V }
  m.min = m.n / 3000; const looks = c.log.filter(x => x[1] === 'look'), pals = c.log.filter(x => x[1] === 'palette'), dw = looks.slice(1).map((x, i) => x[0] - looks[i][0]).sort((a, b) => a - b)
  m.looksPerMin = looks.length / m.min; m.dwell = [dw[Math.floor(dw.length * .1)], dw[dw.length >> 1], dw[Math.floor(dw.length * .9)]].map(x => +(x || 0).toFixed(0)); m.lookKinds = new Set(looks.map(x => x[2])).size; m.palettes = pals.length; m.palKinds = new Set(pals.map(x => x[2])).size; m.log = c.log; m.trace = trace; return m }
function report(name, m) { console.log(`\n## ${name}  ${m.min.toFixed(1)}分`); console.log(`点滅の最大(1秒) ${m.flash} / 関所が止めた ${(100 * m.held / m.n).toFixed(2)}% / 真っ暗 ${(m.dark / 50).toFixed(1)}秒 / 振り付け ${m.lookKinds}種 ${m.looksPerMin.toFixed(1)}回/分 続く長さ(10・50・90%) ${m.dwell}秒 / 配色 ${m.palKinds}種 ${m.palettes}回`)
  console.log('時間の割合と平均の明るさ: ' + Object.entries(m.kinds).map(([k, [n, s]]) => `${k} ${(100 * n / m.n).toFixed(0)}% ${(100 * s / n).toFixed(0)}`).join(' | ')); for (const [k, q] of Object.entries(m.sec)) { const n = Object.values(q).reduce((a, b) => a + b); console.log('  正解 ' + k.padEnd(7) + Object.entries(q).sort((a, b) => b[1] - a[1]).slice(0, 4).map(([a, b]) => `${a} ${(100 * b / n).toFixed(0)}%`).join(', ')) } }
module.exports = { synth, measure, report, LAY }
if (require.main === module) { const files = process.argv.slice(2)
  if (!files.length) { report('合成 60分 4灯 拍OK', measure(synth(60, 11, 'ok'), LAY[4])); report('合成 60分 4灯 拍なし', measure(synth(60, 11, 'lost'), LAY[4])); report('合成 20分 4灯 間違った拍に高い確信', measure(synth(20, 11, 'wrong'), LAY[4])); for (const n of [1, 2, 8, 'b3']) report(`合成 20分 ${n}灯`, measure(synth(20, 5, 'ok'), LAY[n])) }
  for (const f of files) { const m = measure(JSON.parse(fs.readFileSync(f)), LAY[4]); report(f.split(/[\\/]/).pop(), m); fs.writeFileSync(f.replace(/\.json$/, '.trace.json'), JSON.stringify({ log: m.log, trace: m.trace })) } }
