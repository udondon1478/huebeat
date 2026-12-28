// 拍の推定を実時間で回す時の決まり。推定の間隔(crates/listen/src/model.rs)、結果の古さ(同)、音の途切れ(app の stage/sound.rs)の計算の正。外部依存なし。
// 1コマ=20ms。推定は6秒の窓を別のスレッドで計算するので、終わるまでの時間は PC の忙しさで変わる
;(function (root) {
const { G } = typeof module !== 'undefined' ? require('./grid.js') : root.HuebeatGrid
const L = {
  late: 800, ease: 600,                 // これより長くかかれば遅い、これより短ければ余裕がある(ms)。間は、どちらでもない
  enter: 3, back: 5, most: 40,          // 続けて何回遅ければ2秒おきにするか。続けて何回余裕があれば毎秒へ戻すか。戻す回数の上限
  again: 15000,                         // 毎秒へ戻してからこのコマ数(5分)以内にまた遅くなったら、次に戻すまでの回数を倍にする
  step: 50, wide: 100,                  // ふつうの間隔、遅いPCでの間隔
  margin: 25, fade: 85,                 // 次の結果が届くはずの時刻から、これだけ待って確信度を下げ始め、これだけかけて0にする
  floor: .001,                          // どの標本もこれより小さいコマは音が無い(crates/audio-capture の QUIET と同じ)
  bridge: 100,                          // これより短い途切れ(コマ)は、無音を足して同じ曲の続きとして扱う
}
// 推定の間隔。1回だけ、または短い間だけ重くなっても毎秒のまま。本当に遅いPCでは2秒おきに落ち着く
class Pace {
  constructor() { this.slow = false; this.run = 0; this.need = L.back; this.left = -Infinity }
  // 推定が1回終わるたびに呼ぶ。ms: かかった時間、end: その窓の終わり。返り値: 次の窓までの間隔
  done(ms, end) {
    if (!this.slow) { this.run = ms > L.late ? this.run + 1 : 0
      if (this.run >= L.enter) { this.need = end - this.left <= L.again ? Math.min(L.most, this.need * 2) : L.back; this.slow = true; this.run = 0 } }
    else { this.run = ms < L.ease ? this.run + 1 : 0
      if (this.run >= this.need) { this.slow = false; this.run = 0; this.left = end } }
    return this.slow ? L.wide : L.step }
}
// 結果の古さで確信度に掛ける値。age: 今のコマ-窓の終わり、step: 間隔、lag: その結果が届いた時の age。0なら格子は無し
function fresh(age, step, lag) { return Math.max(0, Math.min(1, (step + lag + L.margin + L.fade - age) / L.fade)) }
// 音の無いコマを数え、途切れの後で音が戻った所を覚える。推定へは最新の cut と hush を渡す
class Hush {
  constructor() { this.run = 0; this.cut = null; this.hush = 0; this.veil = -Infinity }
  // hop: 何コマ目か(はじめのコマが1)。peak: そのコマの標本の絶対値の最大
  step(hop, peak) { if (peak < L.floor) this.run++; else { if (this.run > G.brief) { this.cut = hop - 1; this.hush = this.run; if (this.run > G.blank) this.veil = this.cut } this.run = 0 } }
  // 長い途切れの後は、途切れより前の窓だけから出した格子を使わない。別の曲かもしれないため。end: その格子の窓の終わり
  hides(end) { return end <= this.veil } // veil: 長い途切れから音が戻った最後のコマ。続けて短い途切れが来ても忘れない
}
// 音の途切れ。取り込みの標本の位置だけで決める。短い途切れは、同じ長さの無音を足して聴き続ける。足している間に出る Heard は使わず、灯へは今までどおり無音と伝える
class Bridge {
  constructor() { this.next = null }
  // 音が来た。first: その標本の位置、frames: 長さ、same: レートとチャンネル数が前と同じか。返り値: 先に足す無音の標本数。null なら聴き手を作り直す
  block(first, frames, rate, same = true) { const n = same ? this.pad(first, rate) : null; this.next = first + frames; return n }
  // 無音。next: 無音がここまで続いた。返り値: 聴き手を残すか。長さだけを見て、無音はまだ足さない。音が遅れて届いただけのことがあり、足すと後から来た本物の音が前へ戻って見えるため
  silent(next, rate) { if (this.next !== null && (next - this.next) * 50 > L.bridge * rate) this.next = null; return this.next !== null }
  pad(to, rate) { const n = this.next === null ? -1 : to - this.next; return n >= 0 && n * 50 <= L.bridge * rate ? n : null }
}
root.HuebeatLive = { L, Pace, Hush, Bridge, fresh }
if (typeof module !== 'undefined') module.exports = root.HuebeatLive
})(typeof globalThis !== 'undefined' ? globalThis : this)
