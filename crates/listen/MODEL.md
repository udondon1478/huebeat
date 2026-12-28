# Beat This! final0

公式の学習済み重みから ONNX を作り直す。CPU、float32、opset 18、ONNX Runtime の intra/inter 各1スレッド。beat-this 1.1.0 も MIT だが別途 ONNX が必要で、評価に使った配布 ONNX には長さとバッチの問題がある。公式の重みからの変換なら元の出力と直接照合できる。別の Rust 実装の速度は比較していない。

公式 [CPJKU/beat_this](https://github.com/CPJKU/beat_this/tree/b95c8ab0c58c2d9fcfd40508ae8dffbc05ac4f5c) の README の License と LICENSE 本文を確認した。コードと公開重みは MIT。学習音源の著作権については公開配布前に再確認する。変換時だけ回転位置埋め込みを同値の式で計算し、フロントエンドのバッチ数を動的にする。最初の書き出しでバッチ数を2に固定すると1件の入力が半分になった。再変換後は30秒1件で120 BPMの全60拍を検出し、2件の6秒入力の公式出力との最大絶対差は0.000013未満。デスクトップ向け x64 CPU で6秒窓20回平均のCPU時間268ms。

|対象|版と入手元|SHA-256|
|---|---|---|
|final0.ckpt|[JKU final0](https://cloud.cp.jku.at/public.php/dav/files/7ik4RrBKTS273gp/final0.ckpt)|8c328b45f59d8dd3dff219253ff6a8d6482be57d0133a29140e2febbf8eb8331|
|final0.onnx|export.py の出力|76ff087eecc80cd42cbc15f5121f0172be00281552b27469ff9cf1cab92db10e|
|onnxruntime.dll|[PyPI onnxruntime 1.23.2](https://pypi.org/project/onnxruntime/1.23.2/) Windows x64、MIT|2bc04b05efbff97049132939640963772cc16225ba1c7f1388993487c8775492|

## インストーラーを作る前のビルド

Windows x64、Python 3.10.11。作業用の空ディレクトリをリポジトリ外に用意し、リポジトリのルートから以下を実行する。環境変数 LISTEN_STAGE はその作業ディレクトリ。Rust 依存の版とハッシュは Cargo.lock を使う。

```powershell
$src = Resolve-Path crates/listen
Push-Location $env:LISTEN_STAGE
uv venv --python 3.10
uv pip install torch==2.6.0 onnx==1.17.0 numpy==2.2.6 rotary-embedding-torch==0.8.6 einops==0.8.1 onnxruntime==1.23.2
.venv/Scripts/python $src/export.py
if ($LASTEXITCODE) { throw 'export failed' }
Pop-Location
$env:LISTEN_MODEL_DIR = Join-Path $env:LISTEN_STAGE listen-model
cargo test --locked --release -p listen -p audio-capture --lib -j 6 -- --include-ignored
```

成功した listen-model ディレクトリをライセンス2件・ThirdPartyNotices.txt ごとインストーラーに入れる。実行時は Final0::load にこの固定ディレクトリを渡す。モデルの取得と変換は初回起動にも通常の cargo build にも含めない。

## 接続

- Windows の20ms生成専用スレッドでは、開始時に let _audio = listen::AudioThread::register().ok() を実行し、終了まで保持する。MMCSS の Audio に登録し、Drop で解除する。UI スレッドや推定スレッドには登録しない。推定側は優先度を通常より下げる。登録できない環境では高負荷時の期限は未保証。
- Listener::new(rate, channels, first_ms, Neural::live(Final0::load(dir)?)?) に選択済みのチャンネルを渡す。push はインターリーブされたフレームを受け取り、20msごとの末尾時刻で Heard を返す。Silent の間は灯に無音だけを伝える。次の Block で標本位置と時計を確認し、2秒以内の欠落だけをゼロで埋める。補った部分の Heard は灯に送らない。2秒を超える中断、Lost、位置の逆行、時計のずれ、形式変更時には新しい Listener と BeatSource を作る。
- 0.3秒を超える無音の後は、直前の拍と再開後の音を比べる。2秒以上の音と十分な拍の手がかりがそろえば続きを判定し、別の曲なら途切れより前を忘れる。続きと見なしても、その後15秒は拍のずれが続けば判定を見直す。
- 実時間の推定は最大1件で、通常は1秒間隔。推定が3回続けて800msを超えると2秒間隔になり、5回続けて600ms未満になると1秒間隔に戻る。戻ってから音声の5分以内にまた2秒間隔になると、次の復帰に必要な連続回数を倍にする（最大40回）。5分を超えてからの再移行では5回に戻す。source().stats() の last_ms は推定だけの所要時間で、共有モデルの順番待ちと格子の計算を含まない。slow は現在2秒間隔かを表す。
- 結果を受け取ってから推定間隔に0.5秒を足した時間までは確信度を保ち、そこから1.7秒かけて直線的に0まで下げて格子を破棄する。2秒間隔に切り替わっても確信度に一律の割引はしない。0.4秒を超える無音の後に音が戻ったら、その途切れまでの音だけで計算した格子を隠す。
- wav と wav_csv は PCM / float WAV 用。Neural::offline は毎秒の計算を待つ。20ms未満の末尾は捨てる。CSV は contract の列順で、拍は毎正秒のスナップショット。拍が無ければ3欄を空にして確信度0。rehearse からはこの列またはコールバックを使用できる。
- audio_capture::monitor_all() の各 Probe::read() でチャンネル別にレベル、または OpenReason を取得する。準備の終了時に全 Probe を破棄する。
- 再現手順は examples/quality/README.md、種類別の測定は RESULTS.md。
