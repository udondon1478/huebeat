# 段階1の引き継ぎ

5本とも `udondon1478/huebeat-vj` の段階0実装コミット `dd74850ccd92dc0266f49154bb37c3c0e27b7612` から分岐する。受け入れ条件は [ROADMAP.md の段階1](ROADMAP.md#段階1--5本並行) を参照。

## 所有と模擬入力

- **A 入力と拍** — `crates/audio-capture/**`、`crates/analysis/**`。共有の `AudioSource`、`AudioRead`、`BeatClock` と、`core_types::sim::{ClickSource, ManualClock}` から始める。試験で端末消失と無信号を別々に注入する。
- **B Hue** — `crates/hue-client/**`、`crates/hue-stream/**`、`crates/diag/**`。共有 `LightSink`、`Operation`、`Delivery` と `hue_client::credentials::MemoryCredentials` を使う。CLIP/DTLS の応答はこの担当内のループバックモックで作る。
- **C1 セッション** — `app/src-tauri/src/**` の実装、`crates/osc-io/**`。共有 DTO と検証スキーマは統合担当。既存の `Session`、`SimSink`、`SimGovernor`、合成クリックと手動時計で状態遷移を試す。既存 OSC は `/hue2/*` を維持する。
- **C2 演出** — `crates/effects/**`、`crates/palette/**`、`crates/genre/**`。共有の線形 f32 `LightFrame`、`FrameGovernor`、`Grid` と `ClickGrid`、`ManualClock` を使う。強制暗転も governor の履歴に入れる。
- **D 画面** — `app/src/**` の製品画面、`app/vite.config.ts`、UI テスト。共有の `app/src/ipc/**` と `app/ipc-fixtures/v1/**` は統合担当。共通例をモックに使い、レイアウト決定前は状態表示と共通部品を進める。

## 共有契約

- 統合担当が `crates/core-types/**`、両言語の契約・生成スクリプト・fixture、Cargo/npm マニフェストとロック、Tauri の権限設定を所有する。共有変更は統合担当が取り込み、5本に同じコミットを配る。実装登録・配線の最終統合は段階2。
- IPC は `{ args: ... }`、`{ ok, value | error }`、snake_case、明示 null。整数 ms はプロセス起動時からの単調時計。各イベントストリームの seq は独立。購読後にスナップショットを取得し、古い seq と異なるセッション等を捨てる。模擬の未実装コマンドは構造と範囲を検証して `unsupported` を返す。
- START は排他確保後に `starting` を返し、STOP は旧タスクの終了を待つ。暗転はアプリ全体のラッチ。旧 ID による暗転は受け付け、解除では現在 ID を照合する。SimSink は `simulated` を返す。Hue の `sent_unconfirmed` は送信受付を表す。
- 型を変えるときは `app/src/ipc/types.ts` を更新し、Node で `app/scripts/generate-ipc.mjs` と `app/scripts/generate-rust-ipc.mjs` を順に実行して Rust DTO を rustfmt する。fixture は `cargo test -p app --locked` と `npm run test:ipc` で検証する。

## 段階0の起動と依存

- 既定は合成クリック＋SimSink。監査起動は `app` から `npm run tauri dev -- --no-watch --config <監査用JSON>`。監査 JSON で別の identifier とループバックの devUrl／Vite を指定する。旧 IPC と旧画面は `--legacy` の明示起動経路にあり、段階0の監査では使用しない。
- Windows の資格情報、グローバル暗転キー、スリープ抑止、原子的置換に必要なネイティブ API は既存ロックの Microsoft `windows 0.61.3` を直接参照する。資格情報候補の keyring とショートカット候補の Tauri プラグインも調査し、Windows 対象の段階1では直接バインディングに揃えた。JS 権限の追加は不要。 [windows-rs（MIT または Apache-2.0）](https://github.com/microsoft/windows-rs) · [keyring](https://crates.io/crates/keyring) · [Tauri Global Shortcut](https://crates.io/crates/tauri-plugin-global-shortcut)
- B の証明書ピン照合に、既存 reqwest と互換の `rustls 0.23.38` と `sha2 0.10.9` を直接参照する。ループバック TLS fixture には既存ロックの `rcgen 0.13.2` と `tokio-rustls 0.26.4` を開発依存にした。rustls は Apache-2.0、ISC、MIT のいずれか。ほか3件は MIT または Apache-2.0。各上流とロック済み配布物のライセンスを確認した。 [rustls](https://github.com/rustls/rustls) · [RustCrypto](https://github.com/RustCrypto/hashes) · [rcgen](https://github.com/rustls/rcgen) · [tokio-rustls](https://github.com/rustls/tokio-rustls)
- A の CPAL 0.18.1 は既存ロックを使用。MIDI は `control-input` のポートまで。D の契約試験は既存 TypeScript と Node.js で実行し、npm の依存バージョンは追加していない。
