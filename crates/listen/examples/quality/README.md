# 段階2の再測定

MODEL.md のビルドが成功した作業ディレクトリで実施する。初回は synth、real、clips のない場所で行う。中断再開時は .mel と .act を再利用するので、生成器やモデルを替えたら新しい作業場所にする。CARGO_TARGET_DIR と LISTEN_STAGE はリポジトリ外の絶対パス、LISTEN_MUSIC は許諾済みの評価音源フォルダー。PowerShell 5.1、FFmpeg、uv、CUDA 12.8 対応 GPU を使用。

```powershell
$q = Resolve-Path crates/listen/examples/quality
$env:CARGO_PROFILE_RELEASE_LTO = "false"
cargo build --locked --release -p listen --examples -j 6
$bin = Join-Path $env:CARGO_TARGET_DIR release/examples
Push-Location $env:LISTEN_STAGE
$env:TIGHT = '1'
& $bin/quality.exe synth
.venv/Scripts/python $q/clips.py $env:LISTEN_MUSIC
Add-Type -AssemblyName System.Speech
$voice = New-Object System.Speech.Synthesis.SpeechSynthesizer
$voice.SetOutputToWaveFile((Join-Path $env:LISTEN_STAGE speech.wav))
$voice.Speak(('今日は晴れています。明日の予定はまだ決めていません。静かな公園でのんびり散歩をした後、家に帰りました。' * 10))
$voice.Dispose()
ffmpeg -y -v error -i speech.wav -ar 48000 -ac 1 -f f32le clips/speech.f32
$clips = (Get-ChildItem clips/*.f32).FullName
& $bin/quality.exe real @clips
uv venv gpu --python 3.10
uv pip install --python gpu/Scripts/python.exe torch==2.8.0+cu128 --index https://download.pytorch.org/whl/cu128 --extra-index-url https://pypi.org/simple --index-strategy unsafe-best-match numpy==2.2.6 rotary-embedding-torch==0.8.6 einops==0.8.1
gpu/Scripts/python $q/activate.py synth 462
gpu/Scripts/python $q/activate.py real 17
& $bin/replay.exe synth
& $bin/replay.exe real $env:LISTEN_STAGE
.venv/Scripts/python $q/score.py
foreach ($mode in 'cpu','load','mem') { & $bin/measure.exe $env:LISTEN_STAGE $mode }
Pop-Location
```

- synth.rs は既存の1,746条件試験の生成器から音と正解を作る部分を抽出。42種類ごとに dev は1本、test は10本。初期値はそれぞれ 0x7a911720、0xc321f37b。結果を見て test の種や閾値を変えない。
- 製品の Rust 前処理から得たメルと立ち上がりを保存し、公式 final0 の float32 出力を16窓ずつまとめて計算する。窓は6秒、間隔は1秒。replay は製品の Tracker を通す。real の各先頭窓では CPU ONNX と全出力を比較する。GPU は評価専用。合成音の本体はメモリ内だけに保持する。
- 100msごとに直前の推定を採点する。evidence と同じ250msの推定遅延を仮定し、開始8.3秒以降かつ正解のある区間が対象。実曲は全窓の中央を重くして重ねた同じモデルの仮の正解。周期差6%未満かつ位相差70ms未満が一致。倍・半分は別計上。確信度0.75以上のときの誤りを全体3%、種類別10%と比較。使用60秒未満の種類は判定を保留する。拍なしの音は全長を数える。
- cpu はウォームアップ後の20回。load は実時間で主処理1本と連続推定9本、missed はスリープからの復帰遅れを含む20ms締切超過。mem は30秒のPCMを4時間分繰り返し、モデル出力のみ最初の実推定に差し替えて時刻を早送りする。ONNX Runtime で4時間連続推定する試験は含まない。
