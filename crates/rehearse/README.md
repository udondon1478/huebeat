# rehearse

リポジトリのルートで次を実行します。

```sh
cargo run -p rehearse --release -- design/v2/contract/expected-conductor.csv preview
```

出力は `preview.png` と `preview.tsv` です。表は標準出力にも出ます。入力名を `-` にすると標準入力から読みます。1行は最長3分、横1画素が100msです。上の細い帯が曲の状態、下が入力順の各灯で、色は線形RGBをsRGBに変換したものです。

## 灯の入力

ヘッダ付きの単純なCSVで、引用符や値内のカンマは使えません。列順は自由です。

- 必須列は `at_ms,kind,look,palette,r0,g0,b0`。灯が増えるごとに `r1,g1,b1` のように連番で足します。時刻は20msか100msの等間隔、色は制限前の線形RGBです。CLIは上限と明るさを100%にし、各行で即送信に成功したものとして guard に通します。100msの見本から抜けた4コマは復元できません。制限の検証には20msを使います。
- `signal` は音あり1、なし0。全灯の最大成分が0の時間が `black_with_signal_s`、0.02未満の時間が `dark_with_signal_s`、後者から冒頭30秒を除いた試作の指標が `dark_after_30s_s` です。
- `event` は条件が変わった最初の行だけに記します。`minus6,minus12,thin` は quiet または break に落ちてから groove、drive、peak に復帰するまでを変化点から測ります。落ちなければ0です。`noise70,noise60,noise50,hum70,hum60,hum50` は idle になるまでの秒数です。同じ条件を繰り返した場合は最大値を表示します。次のイベントか入力終了までに戻らない場合や未測定の項目は NA です。
- `beat_wrong` は正解と照合済みで拍を使った行だけに記します。正解または倍・半分なら0、誤りなら1、未使用や正解不明は空欄です。`genre,track` を付けると曲調別の誤り率と曲数も出ます。曲名は使わず検証用の通し番号を入れます。調整に使っていない音を各曲調10本以上用意する必要があります。

明るさは各灯の最大成分の平均です。山場と流れの比は peak と groove の平均の比、明るさの帯は10秒ごとの平均が同じ中心値の±15%に収まる最長時間です。光り方の長さは完了した区間の中央値で、偶数なら中央2個の大きい方です。点滅数は送信済みの直前1秒の最大です。各灯と平均は各成分、最大成分、輝度、飽和赤の最大、灯をまたぐ値は上がり始めと200msの急上昇を別々に出します。

## Rust から接続する場合

`read_heard` は契約の heard.csv と grids.csv を読み、最新の格子を各行に対応づけます。`replay` にその列または listen が返す Heard の列、先出し時間、Policy、演出を計算するクロージャ、Run を渡します。クロージャは Heard と出力予定時刻を受け、step の灯と view の状態を Frame に入れて返します。おだやか出力では格子を渡しません。拍を使わない演出の選択は演出側の担当です。操作列や可変の Policy がある場合は各コマで `Run::push` を呼びます。

## 照合

```sh
node design/v2/contract/make_contract.js --check
node design/v2/prototype/guard.test.mjs
cargo test -p guard -p rehearse -- --include-ignored
```

最後のコマンドは Node.js がある環境で、10分の演出を全コマ再計算して Rust と照合します。