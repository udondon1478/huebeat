# rehearse

リポジトリのルートで次を実行します。

```sh
cargo run -j 6 --release -p listen --example extract -- model input.wav analysis
cargo run -j 6 --release -p rehearse --example conduct -- analysis/heard.csv analysis/grids.csv analysis/hits.csv preview beat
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

`read_heard` は契約の heard.csv、grids.csv、hits.csv を読み、最新の立ち上がりと格子を各行に対応づけます。`replay` にその列または listen が返す Heard の列、先出し時間、Policy、演出を計算するクロージャ、Run を渡します。クロージャは Heard と出力予定時刻を受け、step の灯と view の状態を Frame に入れて返します。おだやか出力では格子を渡しません。拍を使わない演出の選択は演出側の担当です。操作列や可変の Policy がある場合は各コマで `Run::push` を呼びます。

## 照合

```sh
node design/v2/contract/make_contract.js --check
node design/v2/prototype/guard.test.mjs
cargo test -p guard -p rehearse -- --include-ignored
```

最後のコマンドは Node.js がある環境で、10分の演出を全コマ再計算して Rust と照合します。

## 聞いた音から5構成を再生する

`listen::wav_csv` の2ファイルをそのまま使えます。次の例では操作なし、種7、先出し0ms、明るさと上限100%、20msごとに即送信成功として処理します。出力先の親フォルダーを先に用意してください。

```sh
cargo run -j 6 --release -p rehearse --example conduct -- heard.csv grids.csv hits.csv preview beat
cargo run -j 6 --release -p rehearse --example conduct -- heard.csv grids.csv hits.csv sound-preview sound
cargo run -j 6 --release -p rehearse --example conduct -- heard.csv grids.csv hits.csv calm-preview calm
```

4灯の帯が `preview.png`、数表が `preview-{1,2,4,8,b3}.tsv` です。b3 は電球だけ3灯です。最後に `minus6@1200020` などを足すと、その時刻の入力から復帰を測ります。音量変更自体は入力側で用意します。正解がない列の拍の誤り率は NA です。

## 演出の調整

`design/v2/prototype/conductor.js` 内の `T` が9種の振り付けの値、`LOOKS` が対象の流れと拍の要否、`PALETTES` が配色です。配色の順は Rust の PaletteId と同じに保ちます。値の変更後に次の1コマンドで Rust の定数、契約、試し画面用の写しをまとめて作り直します。式の変更は両言語で行います。

```sh
node design/v2/contract/make_contract.js
```

`--check` を付けると書き込まずに照合します。`--no-rust` を付けると Rust の定数だけは書きません。試作を先に直し、移植を後で行う間に使います。差分を確認し、変更理由と行数を記録してから `cargo test -j 6 -p conductor -p rehearse -p guard` を実行します。

実行時は `Conductor::new(&lamps, seed, noise_floor_db)` に測定値を dBFS で渡します。未測定なら None です。おだやか出力では操作の前に `set_low_stimulation(true)` を呼び、入力の grid を None にして、Guard の Policy.low_stimulation も有効にします。通常の拍の見失いではこの設定を変えません。試し画面は専用のインスタンスで実行します。

段階3の進行役は演奏ごとに異なる 1〜2147483646 の整数を `Conductor::new` の第2引数に渡します。試し画面の種は7に固定します。
