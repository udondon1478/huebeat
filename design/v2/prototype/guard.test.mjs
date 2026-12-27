// node guard.test.mjs  関所を、別に書いた数え方で確かめる
import { createRequire } from 'module'; const { Guard, Desk, luma, redness } = createRequire(import.meta.url)('./guard.js')
let bad = 0, n = 0; const ok = (c, m) => { n++; if (!c) { bad++; console.log('失敗', m) } }
// 独立した数え方: 全部の折り返しを一括で拾い、任意の1000msに終わった組の最大を返す
function flashes(x, big) { let e = x[0][1], lo = e, hi = e, d = 0, half = 0, T = []; for (const [t, v] of x) { lo = Math.min(lo, v); hi = Math.max(hi, v); let s = 0; if (d !== 1 && big(lo, v)) s = 1; else if (d !== -1 && big(v, hi)) s = -1; if (s) { d = s; lo = hi = v; if (half) T.push(t); half = !half } } let m = 0; T.forEach((t, i) => { let k = i; while (k < T.length && T[k] - t < 1000) k++; m = Math.max(m, k - i) }); return m }
const rel = (a, b) => b - a > 1e-6 * b, lum = (a, b) => b - a >= .1 && a < .8, wig = (a, b) => b - a > .002 && (b - a) / b > .1
function run(want, pol, T = 6000, lamps = 4, step = 20) { const g = new Guard(lamps), out = []; for (let t = 0; t < T; t += step) { const r = g.shape(t, want(t), { cap: 1, master: 1, blackout: false, strobe_allowed: false, strobe_held: false, ...(pol ? pol(t) : {}) }); g.sent(t); out.push([t, r.out, r.held, r.strobe]) } return out }
function worst(o) { const N = o[0][1].length, S = [...Array(N).keys()].map(i => f => f[i]).concat(f => [0, 1, 2].map(j => f.reduce((a, c) => a + c[j], 0) / N)); let m = 0, w = 0; for (const s of S) { for (const v of [c => c[0], c => c[1], c => c[2], c => Math.max(...c)]) m = Math.max(m, flashes(o.map(([t, f]) => [t, v(s(f))]), rel)); m = Math.max(m, flashes(o.map(([t, f]) => [t, luma(s(f))]), lum)); w = Math.max(w, flashes(o.map(([t, f]) => [t, Math.max(...s(f))]), wig)) } return [m, w] }
const C = { 赤: [1, 0, 0], 緑: [0, 1, 0], 青: [0, 0, 1], 紫: [.6, 0, 1], 橙: [1, .4, 0], 白: [1, 1, 1] }, sq = (t, hz) => (t * hz / 1000) % 1 < .5
for (const [k, c] of Object.entries(C)) for (const cap of [.1, .3, .5, 1]) for (const hz of [3, 4, 8, 12.5, 25]) for (const depth of [0, .3, .7, .76]) { const [m, w] = worst(run(t => Array(4).fill(c.map(v => sq(t, hz) ? v : v * depth)), () => ({ cap }))); ok(m <= 3 && w <= 6, `${k} 上限${cap} ${hz}Hz 底${depth}: ${m}/${w}`) }
for (const hz of [2, 3, 4, 6]) { const o = run(t => [0, 1, 2, 3].map(i => sq(t + i * 250 / hz, hz) ? [0, 0, 1] : [0, 0, .05])); ok(worst(o)[0] <= 3, `位相ずらし ${hz}`)
  let ev = []; for (let i = 0; i < 4; i++) { let lo = 0, hi = 0, d = 0; for (const [t, f] of o) { const v = f[i][2]; if (d !== 1 && v - lo > .5 * v && v - lo > .004) { ev.push(t); d = 1; lo = hi = v } else if (d !== -1 && hi - v > .5 * hi) { d = -1; lo = hi = v } else { lo = Math.min(lo, v); hi = Math.max(hi, v) } } } ev.sort((a, b) => a - b); const u = []; for (const t of ev) if (!u.length || t - u.at(-1) > 60) u.push(t); let m = 0; u.forEach((t, i) => m = Math.max(m, u.slice(i).filter(x => x - t < 1000).length)); ok(m <= 3, `灯をまたぐ明 ${hz}Hz: ${m}`) }
for (const hz of [2, 4, 8]) { const [m] = worst(run(t => Array(4).fill(sq(t, hz) ? [1, 0, 0] : [0, 0, 1]))); ok(m <= 3, `赤と青の往復 ${hz}: ${m}`) }
{ const [m, w] = worst(run(t => Array(4).fill([0, 0, sq(t, 10) ? 1 : .76]))); ok(m <= 3 && w <= 6, `青 100-76%: ${m}/${w}`) }
{ let s = 5; const r = () => (s = s * 48271 % 2147483647) / 2147483647; for (let k = 0; k < 60; k++) { const [m, w] = worst(run(() => [0, 1, 2, 3].map(() => [r(), r(), r()].map(v => r() < .3 ? 0 : v)), null, 4000, 4, k % 2 ? 20 : 17)); ok(m <= 3 && w <= 6, `でたらめ ${k}: ${m}/${w}`) } }
// 消灯はいつでも次のコマで0。その瞬間も3回以内
for (let b = 1000; b < 2000; b += 60) { const o = run(t => Array(4).fill(sq(t, 3) ? [0, 0, 1] : [0, 0, .1]), t => ({ blackout: t >= b && t < b + 700 })); ok(o.filter(([t]) => t >= b && t < b + 700).every(([, f]) => f.flat().every(v => v === 0)), '消灯が即時'); ok(worst(o)[0] <= 3, `消灯の出入り ${b}: ${worst(o)[0]}`) }
// ストロボ: 許可なしでは出ない。毎秒4回、5秒まで、10秒あける、終わりは滑らか
{ const base = () => Array(4).fill([.1, .1, .4]); ok(run(base, () => ({ strobe_held: true })).every(x => !x[3]), '許可なし')
  const o = run(base, t => ({ strobe_allowed: true, strobe_held: t >= 2000 && t < 9000 || t >= 10000 && t < 11000 || t >= 17100 && t < 18000, cap: .5 }), 21000), on = o.filter(x => x[3]).map(x => x[0]); ok(on[0] === 2000 && on.filter(t => t < 9000).at(-1) === 6980, `5秒で止まる ${on[0]}-${on.filter(t => t < 9000).at(-1)}`); ok(!on.some(t => t >= 7000 && t < 17000), '10秒あける'); ok(on.some(t => t >= 17100), '10秒後は使える'); ok(worst(o)[0] <= 4, `ストロボ ${worst(o)[0]}`)
  const after = o.filter(([t]) => t >= 7000 && t < 8100).map(([t, f]) => [t, Math.max(...f[0])]); ok(flashes(after, rel) === 0, '終わった後に光らない'); ok(Math.abs(after.at(-1)[1] - .2) < .01, `1秒で戻る ${after.at(-1)[1]}`) }
// 送れなかった光は数えない。遅れて送れた光は送れた時刻で数える
{ const g = new Guard(1); for (let t = 0; t < 1000; t += 20) g.shape(t, [[t % 40 ? 1 : 0, 0, 0]], { cap: 1, master: 1 }); ok(g.s.at === null, '未送信を数えない') }
{ const d = new Desk(); ok(d.black(1000) === true && d.black(1200) === true && d.black(1500) === false, '二度押し') }
{ const g = new Guard(8), f = Array(8).fill([.2, .3, .4]), t0 = performance.now(); for (let t = 0; t < 20000; t += 20) { g.shape(t, f, { cap: .5, master: 1 }); g.sent(t) } console.log(`8灯 1コマ ${((performance.now() - t0) / 1000).toFixed(3)} ms`) }
// Same xorshift64 sequences as the Rust regressions. The first stream used
// to reach four jumps at 1531 ms even though the output was being held.
function random(seed) {
  let x = BigInt(seed)
  return () => {
    x ^= BigInt.asUintN(64, x << 13n)
    x ^= x >> 7n
    x ^= BigInt.asUintN(64, x << 17n)
    return x
  }
}
for (const low of [false, true]) {
  const next = random(low ? 137 : 1), g = new Guard(low ? 8 : 4)
  let t = 0, peak = 0
  for (let i = 0; i < (low ? 12000 : 2000); i++) {
    const x = next(), code = Number(x % 5n)
    t += low ? Number(x % 43n) : 1 + Number((x >> 16n) % 43n)
    const f = Array.from({length:g.n}, (_, j) => low
      ? Array.from({length:3}, () => Number(next() % 10000n) / 9999)
      : [Number(j !== code),0,0])
    const q = g.shape(t, f, {cap:low?1:.3, master:1, blackout:low?i%61===0:code===0,
      low_stimulation:low, strobe_held:low, strobe_allowed:true})
    if (q.strobe) throw Error('unexpected strobe')
    if (low && i%151===0) t += 1000
    g.sent(t)
    peak = Math.max(peak, Guard.most(g.s.big), g.s.jumps.length, g.s.marks.length)
  }
  ok(peak <= (low ? 1 : 3), 'held jumps and low stimulation')
}
{ const d = new Desk(); ok(d.black(1000) && !d.black(2000) && d.black(2200), '解除直後も消灯') }
{
  const out = run(t => {
    const i = t/10
    return [[.02+.0004*Math.ceil(i/2), .00505+.0001*Math.floor(i/2), 0]]
  }, null, 10000, 1, 10)
  const red = out.map(([t,[[r,g]]]) => [t, Number(r > 0 && r >= .8*(r+g))])
  ok(flashes([[0,0],...red], (a,b)=>b-a>.5) <= 3, '飽和赤の階段')
}
for (const n of [4,8]) {
  const out = run(t => Array.from({length:n}, (_,i) =>
    [0,0,t%500<20 ? 0 : t%500<40+i*70 ? .01 : 1]), null, 10000, n, 10)
  // Independently inspect the last 200 ms of accepted output, including holds.
  const last = Array(n).fill(-Infinity), times = []
  let peak = 0
  out.forEach(([t,f],k) => {
    f.forEach(([, ,v],i) => {
      if (t-last[i] <= 200) return
      const low = Math.min(v,...out.slice(Math.max(0,k-20),k).map(([,x])=>x[i][2]))
      if (v-low > .004 && v-low > v*.5) {
        last[i] = t
        if (!times.length || t-times.at(-1)>60) times.push(t)
      }
    })
    peak = Math.max(peak,times.filter(x=>t-x<1000).length)
  })
  ok(peak<=3, `灯を少し上げてから順に跳ねる ${n}灯`)
}
console.log(`${n - bad}/${n} 成功`); process.exit(bad ? 1 : 0)
