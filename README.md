# huebeat

DJ パフォーマンス向けのオーディオリアクティブ Philips Hue 照明ソフト。
LightBeat の後継として、Hue **Entertainment API(DTLS/UDP, 50Hz)** ベースでゼロから設計。

## 機能

- **マルチバンド・ビート検出** — 低音 / 中低音 / 中高音 / 高音の4帯域で独立にオンセット検出し、帯域ごとにパレットの色を発火(Sound2Light 方式)
- **リアルタイム BPM 検出** — オンセット包絡の自己相関 + ハーモニクス評価
- **ジャンル自動推定** — BPM × スペクトル特徴のルールベース分類で 27 ジャンル(House / Techno / Trance / Psytrance / Hardstyle / Eurobeat / DnB / Dubstep / Trap / Future Bass / Hip Hop / Reggaeton / Synthwave など)を判別し、カラーパレットを自動切替。Future Core / Jersey Club / Hyperflip / アニソンRemix / Net Pop といった日本のサブカルクラブシーン系ジャンルにも対応。将来 ONNX モデルに差替可能な設計
- **カラーパレット編集** — ジャンルごとの4色(帯域対応)を UI から自由に変更・即時反映。ワンクリックで既定色に復元可能
- **Hue Entertainment ストリーミング** — DTLS-PSK / 50Hz、サブ100msレイテンシ。REST v2(CLIP v2)でペアリング・エリア管理
- **OSC 送信** — `/hue2/bpm` `/hue2/beat` `/hue2/genre` `/hue2/palette` `/hue2/intensity`(アドレスは互換のため据え置き。[互換性メモ](#互換性メモ)参照)
- **ライブ用パニック** — Blackout / White Flash / Freeze
- **LightBeat 機能パリティ** — 輝度レンジ、フェード速度、ライト毎反応確率、低域のみ検出モード、Glow/Strobe、パレット編集、設定自動保存
- 仮想ライトプレビュー(ブリッジなしでも動作確認可能)

## 構成

```
crates/
  core-types     共有型 (Band, BeatEvent, Palette, LightFrame, ...)
  audio-capture  cpal: WASAPI ループバック / ライン入力
  analysis       FFT・4帯域スペクトラルフラックス・BPM 推定
  genre          ルールベースジャンル分類(trait で ONNX 差替可)
  palette        ジャンル→パレット対応 (TOML 永続化)
  hue-client     mDNS 探索・ペアリング・CLIP v2 REST
  hue-stream     Entertainment API (DTLS-PSK + HueStream v2)
  effects        エフェクトエンジン(帯域→色マッピング、パニック等)
  osc-io         OSC 送信 (rosc)
app/             Tauri v2 + React UI
```

## WindowsでCLI入力なしで起動

1. **Start-huebeat.cmd** をダブルクリックします。リリース実行ファイルが生成済みなら、開発サーバーやCLI入力は不要です。
2. 実行ファイルがない場合や更新するときだけ、ルートの **Build-huebeat.cmd** をダブルクリックします。ビルドにはRust・Visual Studio C++ビルドツール・Node.jsと、appの依存関係（npm ci）が必要で、時間がかかります。
3. コンソールを一切表示せず開くには、**target\release\app.exe** を直接開くか、右クリックしてショートカットを作成してください。ショートカットのリンク先はリポジトリ内の実行ファイルにします。更新時は再度ビルドします。

実行ファイル: `D:\Personal_Project\huebeat\target\release\app.exe`（Cargoワークスペースの出力先）。インストーラーは `target\release\bundle\nsis\huebeat_0.1.0_x64-setup.exe`。インストール後はスタートメニューのhuebeatから起動できます。通常起動には開発用Node.js/Rustは不要ですが、WindowsのWebView2ランタイムが必要です。

保存先の識別子は `pw.hue2.app` のままなので、開発版からリリース版でも既存のペアリング・設定・パレットを使用します。起動だけでは照明への送信を開始しません。「開始」や実照明テストは照明を変更します。開発版とリリース版は同時起動せず、先に停止・終了してください。

## 開発

要件: Rust (stable), Node.js 20+, gen2 Hue ブリッジ + エンタメエリア(実機連携時)

```sh
cd app
npm install
npm run tauri dev    # 開発起動
npm run release      # Windows NSISインストーラー付きリリース
npm run typecheck    # 型チェック
```

テスト:

```sh
cargo test --workspace --exclude app
```

ブリッジ疎通診断(/auth/v2・エリア・DTLS ハンドシェイク・レインボー送信を順に検証):

```sh
cargo run -p diag -- <bridge_ip> <app_key> <client_key> <entertainment_config_id>
```

## 使い方

1. 「開始」の前に **入力・接続** でオーディオ入力(既定=再生デバイスのループバック)を選択
2. Hue ブリッジを「検索」→「ペアリング」(本体のリンクボタンを押す)
3. エンタメエリアを選択(Hue 公式アプリで事前作成)→「テストパターン」で疎通確認
4. 「開始」— 音楽を再生すると BPM / ジャンル / パレットが追従
5. OSC 送信先を設定すると Resolume / TouchDesigner 等と連携可能

入力・エリア・OSCを変更する場合は先に停止します。動作中の輝度・フェード・反応確率などは即時反映・自動保存されます。Hue未接続でも仮想プレビューは利用でき、ヘッダーに送信状態が表示されます。音声が反応しない場合は入力一覧を再取得し、音楽の再生先を確認してください。接続が切れた場合は停止 → エリア更新 → 開始で再試行できます。

## 互換性メモ

`huebeat` へのリブランド後も、次の識別子は **意図的に旧名 `hue2` のまま**にしています。

- **アプリ識別子 `pw.hue2.app`**(`app/src-tauri/tauri.conf.json`) — これを変えると OS のアプリ設定ディレクトリが変わり、既存ユーザーの `config.toml`(ブリッジのペアリング情報を含む)と `palettes.toml` が参照されなくなります。
- **OSC アドレス `/hue2/...`** — 変更すると Resolume / TouchDesigner 側の既存マッピングが全て壊れます。

いずれも移行が必要になった場合は、設定ディレクトリのマイグレーションと OSC プレフィックスの設定項目化をセットで行う必要があります。
なお、ジャンル自動推定の「27 ジャンル」は音楽ジャンルの数で、パレット一覧には `Ambient` と `Auto / Unknown` を加えた 29 項目が並びます(`Genre::ALL`)。

## ロードマップ

- Ableton Link 同期(rusty_link)・ビートグリッド量子化エフェクト
- OSC / MIDI 受信、シーンバンク、タップテンポ
- ドロップ / ビルドアップ検出
- ONNX によるジャンル推定 v2、Art-Net 出力
