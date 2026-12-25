# huebeat 本番運用ロードマップ

監査対象は `032a4fa`、Windows、2026-12-25（JST）。対象は自宅での DJ セットと、1 台の Hue Bridge 上の 1 エリア。本番投入は P0 の模擬環境試験と、後日オーナーが実施する機材リハーサルを両方通して判断する。以下のファイル行番号は監査対象コミットを指す。

## 現状

- **構成。** Rust workspace（`Cargo.toml:1–15`）に共通型、CPAL 入力、FFT 解析、ジャンル分類、パレット、演出、Hue REST、Hue ストリーム、OSC、診断 CLI があり、Tauri v2 が React/TypeScript/Vite に IPC を公開する（`app/src-tauri/src/lib.rs:316–355`、`app/package.json:6–25`）。入力スレッド → 解析スレッド → conductor → 演出 tick → DTLS/プレビュー。既存の文書はルート README とテンプレート由来の `app/README.md:1–7`。監査基点に追跡済みの docs、CI、UI テストはない。
- **実装済み。** 既定の出力を対象にしたループバック、列挙した入力の選択、モノ化（`crates/audio-capture/src/lib.rs:39–153`）。FFT、帯域別フラックスとオンセット、手動しきい値、自己相関 BPM（`crates/analysis/src/lib.rs:167–373`）。ルール分類からジャンル別パレット、手動編集と TOML 保存（`app/src-tauri/src/engine.rs:387–412`、`app/src-tauri/src/lib.rs:121–213`、`crates/palette/src/lib.rs:111–159`）。認証・エリア列挙・DTLS 送信、4 仮想チャンネル、25 Hz 表示、位置別の帯域割当とチェイス、OSC 送信（`crates/hue-client/src/lib.rs:34–123,254–297`、`crates/hue-stream/src/lib.rs:43–135`、`app/src-tauri/src/engine.rs:189–226,421–473`、`crates/effects/src/lib.rs:139–205,261–299`、`crates/osc-io/src/lib.rs:61–94`）。この分類は実装の存在を示す。物理出力・音声デバイスの動作はリハーサルで確認する。
- **部分実装／未着手。** 仮想表示も現行の START では実入力が必要で、決定的再生や障害注入の導線がない（`engine.rs:189–198,258–292`、以下短縮した Tauri ファイル名は `app/src-tauri/src/` 配下）。BPM と帯域オンセットには拍位相・小節頭・信頼度に応じた同期の切替がない（`engine.rs:356–379`）。Link、MIDI 受信、シーンバンク、タップ、曲構造検出、ONNX、Art-Net は README の計画段階（`README.md` 末尾）。テストは合成入力 DSP、分類・色、パレット保存、演出、フレーム形式、ローカル OSC などのユニットテスト中心。
- **本番を阻む挙動。** CPAL の実行時エラーはログのみ。名前ベースの選択、音声キューの無通知ドロップ、解析メッセージ無制限、入力開始タイムアウト後のスレッド参集なし（`crates/audio-capture/src/lib.rs:39–131`、`engine.rs:258–327`）。DTLS はバックグラウンド接続なので START の streaming 値は接続完了を表さない。送信失敗はストリーム破棄のみ。STOP はタスク参集前に戻り、START/テストパターンは排他を原子的に確保しない。テストパターンの送信エラーは停止処理を飛ばす。元の照明状態の保存・復元や終了時の確実な解放がない（`engine.rs:421–511,515–554`、`lib.rs:252–355`、`app/src/App.tsx:546–565`）。REST は HTTP ステータスのみで成否を判定するため、成功ステータスに含まれる API エラーを取り扱う契約がない（`crates/hue-client/src/lib.rs:182–210`）。
- **操作と設定の不整合。** 自動ジャンル有効かどうかは START 時の値を固定し、ライブの手動パレット切替に追随しない。ホワイトフラッシュは UI のトグルで、暗転・フリーズと排他的な単一状態。既定はマスター相当の最大輝度 100%、ピークストロボが有効で、全演出共通の点滅制限がない（`engine.rs:339,387–412`、`lib.rs:216–243`、`app/src/App.tsx:617–625,933–942`、`crates/effects/src/lib.rs:87–101,248–371`）。設定破損で既定値に戻り、保存失敗は主にログに出る（`config.rs:80–99`、`lib.rs:23–35`）。既存設定から起動時にエリアを取りに行く経路がある（`app/src/App.tsx:375–394`）。
- **秘密情報の取り扱い。** 値の出力や既存ユーザー設定の読み取りは行っていない。鍵の保存場所は Tauri アプリ設定ディレクトリ `pw.hue2.app/config.toml` の bridge 項目（`config.rs:55–74,91–99`）。`get_config` はこれをフロントへ返し、診断 CLI は argv で受け取り PSK identity のフォールバック経路でアプリキーを表示する（`lib.rs:88–89`、`crates/diag/src/main.rs:77–87`）。REST クライアントは証明書検証を無効化している（`crates/hue-client/src/lib.rs:81–87`）。
- **履歴。** `eabd877` 初期実装 → `20e237b` DTLS 接続修正 → `1249317` 位置演出 → `566831e` 分類・しきい値修正 → `30962c0` 27 ジャンルとパレット編集 → `52c95fe` 保存頻度、ジャンル型、手動しきい値の修正 → `032a4fa` マージ。ローカルの別枝 `main` には `c60d26d` Windows ランチャー・入力と Hue 操作の調整、`d3439fd` 復帰メッセージ・保存エリア表示修正がある。後続は統合基点を決める際に差分を精査する。アプリ ID と `/hue2/*` は後方互換のため維持する（`README.md:65–73`）。

## ビルド・テスト・起動

- Windows、Rust/Cargo 1.95.0、Node.js 24.11.1、npm 11.6.2。Node は既存の `C:\nvm4w\nodejs` を参照できる実行環境で検証した。
- `cargo test --workspace --exclude app --locked` 成功。32 件（analysis 8、core-types 2、effects 5、genre 10、hue-stream 2、osc-io 1、palette 4）、失敗 0。Tauri アプリはこの手順の対象外。`cargo check -p app --locked` 成功。
- README の `npm install` は package.json とロックファイルの隔離コピーで成功。73 パッケージ導入、ロックファイルの SHA-256 は同一。作業ツリーの `npm ci` でも JS が API 2.11.1 / opener 2.5.4 に揃い、`npm exec -- tsc --noEmit`、`npm run build`、Tauri の互換チェックに通った。別途、ロックファイルを無視する `npm install --no-package-lock` を再現性比較として実行したところ、同じ型検査・Vite ビルドは成功し、Tauri の互換チェックは不一致で停止（Rust/JS は tauri 2.11.5 / 2.13.0、opener 2.5.4 / 2.7.3）。固定依存の npm 監査は 7 件（中 3、高 3、重大 1）、`npm audit --omit=dev` は 0 件。
- 開発起動は `npm run tauri dev -- --no-watch --config <監査用JSON>` で成功。既存のペアリング設定から隔離する専用アプリ ID と、ループバック専用の Vite アドレスを使用。Vite の HTTP 200、Tauri の `app.exe` 起動、メインウィンドウのタイトルとハンドルを確認し、監査プロセスを停止した。エンジンの START は実行していない。下記 IPC 型も抽出して `tsc --noEmit --strict --skipLibCheck` を通過した。
- `npm ci` 後の `npm run tauri build` は成功。最適化済みの `target/release/app.exe` と x64 インストーラー 2 種（`huebeat_0.1.0_x64_en-US.msi`、`huebeat_0.1.0_x64-setup.exe`）を生成した。インストーラーは未実行。Tauri は `pw.hue2.app` 末尾の `.app` について macOS 向けの警告を出した。
- Hue 探索、認証、診断 CLI、灯具制御は実行対象外。物理照明の更新・色・復元・知覚遅延は未確認。

## 公式資料と設計判断

- **Hue の役割分担。** Signify は継続的な高速更新に REST v1/v2 を使わず Entertainment v2 へ移行するよう明記。CLIP はエリア・割当・現在状態の取得、ストリーム開始停止、停止後の低頻度復元に使う。v1 のローカル登録と、v2 の HTTPS リソース操作を区別する。 [Hue API v2 公式告知](https://developers.meethue.com/new-hue-api/) · [Hue Get Started](https://developers.meethue.com/develop/get-started-2/)
- **レート・DTLS・色。** 現行コードは UDP 2100 上の DTLS-PSK（TLS_PSK_WITH_AES_128_GCM_SHA256）と HueStream v2、20 ms tick、8 bit sRGB から各成分を 16 bit big-endian へ展開する RGB モードを採用する（`crates/hue-stream/src/lib.rs:27–126`、`engine.rs:421–446`）。公式の詳細仕様本文は取得できず、推奨・最大送信レート、keepalive、DTLS バージョン／暗号スイートと PSK identity の機種別要件、RGB と xy＋輝度のパケット精度・伝達特性は未確認。50 Hz は実装値として隔離し、公式仕様照合と対象ファームで確認して本番値を確定する。内部 RGB は単一の明示した色表現で保持し、Hue アダプターで変換する。CLIP 復元は snapshot の xy/色温度/輝度等を元の表現で保持する。 [Hue Entertainment API 詳細](https://developers.meethue.com/develop/hue-entertainment/philips-hue-entertainment-api/) · [CLIP v2 リファレンス](https://developers.meethue.com/develop/hue-api-v2/)
- **灯具とチャンネル。** Signify が Bridge/Bridge Pro を使う同期製品で最大 10 灯と公表。これは Bridge 全体の登録可能数と別で、API の最大チャンネル数、グラデーション機器の分割数、同時稼働エリア上限は未確認。P0 は 1 エリア・10 灯以下を運用既定とし、エリアの有効なチャンネル ID と位置を使用。灯具とチャンネルを別の識別子として扱う。 [Signify 製品発表](https://www.signify.com/en-us/our-company/news/press-releases/2026/20260903-philips-hue-expands-on-smart-lighting-with-ai-immersive-entertainment-and-design) · [Hue Bridge 登録数 FAQ](https://www.philips-hue.com/en-us/explore-hue/faq/controls/how-many-hue-bridges-do-i-need)
- **音声。** WASAPI ループバックは再生エンドポイントの共有モードが対象。別出力や DJ 用の外部ミキサーには、オーディオ IF のライン入力を用意する。ASIO 専用経路や macOS のシステム音声は P2 とし、実機構成に応じて再評価する。 [Microsoft Loopback Recording](https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording)
- **MIDI。** Note/CC を操作に、Timing Clock（四分音符あたり 24 tick）を任意のテンポ入力に使える。Clock 単体から曲の小節頭は確定しない。操作の学習は P1、Clock は P2。選定した Rust ライブラリのライセンス・依存配布条件は未確認で、採用前に確認する。 [MIDI Association](https://midi.org/summary-of-midi-1-0-messages)
- **Link と DJ ソフト。** Link はテンポと位相を共有し quantum で整列する。曲のトラック ID や意味上の小節頭は手動で合わせる。rekordbox、Serato DJ Pro、Traktor は公式手順に Link がある。Serato の対応機材・設定、rekordbox と Traktor の対象版はオーナー構成で確認する。クロスプラットフォーム用 Link のライブラリは GPL-2.0-or-later で、プロプライエタリ用途は Ableton への問い合わせが必要。現行 workspace は MIT を宣言しており、配布方針確定前は Link の導入を保留し、入力ポートの契約だけ用意する。直接のデッキ情報取得用の公開 SDK と許諾は各製品とも未確認。 [Link 開発者資料](https://ableton.github.io/link/) · [Ableton Link ライセンス](https://github.com/ableton/link/blob/master/LICENSE.md) · [rekordbox](https://rekordbox.com/en/support/faq/operation-hints-6/) · [Serato](https://support.serato.com/hc/en-us/articles/228009728-Using-Link) · [Traktor](https://docs.native-instruments.com/online-guides/traktor-pro-manual/en/advanced-operation-of-traktor.html)
- **PRO DJ LINK。** AlphaTheta の公式 Bridge は認定製品向け。TCNet の仕様自体は公開されているが、データ種別に追加ライセンスが必要で、huebeat の利用可否は未確認。本番初版は音声入力で成立させ、機材所有と許諾が判明した段階で P2 を評価する。 [AlphaTheta 認定プログラム](https://www.pioneerdj.com/en/landing/alphatheta-certified/) · [Bridge マニュアル](https://www.pioneerdj.com/-/media/pioneerdj/downloads/pro-dj-link-bridge/pro-dj-link-bridge_manual_v12_en.pdf/#page=14) · [TC Supply](https://www.tc-supply.com/tcnet)
- **点滅。** W3C の画面向け指標を参考に、物理灯具の安全認証とは切り離して、P0 はストロボ無効、可視フレームの急な明暗・赤の往復を全灯横断で任意の 1 秒に最大 2 回とする保守的な運用値を採用。同期していない複数灯の交互点滅も合算し、急変を平滑化する。暗転と出力停止は優先し、解除には明示操作と緩い復帰を要求する。P1 の長押しも同じ制限に従う。 [W3C Three Flashes](https://www.w3.org/WAI/WCAG22/Understanding/three-flashes-or-below-threshold.html)

## 課題と機能

規模は S＝局所変更、M＝複数機能にまたがる変更、L＝状態管理・外部機材または横断検証を含む変更。P0 は初回本番の条件、P1 は本番運用後に追加、P2 は機材・権利・価値に応じて再評価する。

根拠の略記は `analysis`、`effects`、`capture`、`hue-client` が各クレートの `src/lib.rs`（`capture` は `audio-capture`）、`diag` が `crates/diag/src/main.rs`、`App.tsx` が `app/src/App.tsx` を指す。

- **P0-A1［L］入力選択・レベル・再取得。** 再生と IF/マイクの信号を事前確認し、切断時に誤入力で続ける事故を防ぐ。安定 ID、既定デバイス変更、RMS/peak/clipping、無音、ドロップ数、同一機器再取得と再アームを実装。根拠は capture:39–131、engine:258–327。
- **P0-A2［M］拍・小節頭の手動基準と遅延補正。** BPM 倍半、タップ、位相ナッジ、小節頭の手動指定、4/4、信頼度低下時の保持でセット中のズレを復旧する。解析型に存在する帯域エネルギーはオンセットと別の値として新しい IPC に引き継ぐ。根拠は `crates/core-types/src/lib.rs:66–118`、analysis:180–190,306–370、engine:356–379。
- **P0-B1［L］Hue セットアップ・排他・再接続。** 手動 IP / 明示探索、物理ボタン認証、エリア選択、位置、別アプリが占有中のエラー、接続状態と有界リトライで誤照射と本番中断を防ぐ。根拠は hue-client:34–123,254–297、engine:199–226,427–470。
- **P0-B2［L］停止・状態復元・鍵管理。** 通常停止、窓閉じ、開始途中の失敗、診断中断、二重開始を統一。保存した参加灯具の状態を停止後に復元し、失敗を報告。OS 資格情報ストアへ移し、検証済み Bridge 証明書を使用、診断の鍵表示を廃止。根拠は engine:466–554、lib:88–89,252–309、config:55–99、diag:77–87、hue-client:81–87。
- **P0-C1［M］共通出力制限と緊急操作。** ラッチ式暗転、解除可能なフリーズ、マスター明度、即時停止、無信号時の安全状態。プレビュー・テストパターンも同一制限を通す。根拠は effects:248–371、engine:515–554。
- **P0-C2［L］決定的シミュレーター・計測・運用ログ。** 合成入力と仮想灯具だけで起動し、故障と遅延を再現する。キュー長、欠落、ジッター、復元失敗を追えるようにする。根拠は README のサブ100ms・仮想プレビューの記載、engine:189–198,258–327,445–463。
- **P0-D1［M］本番操作導線・設定保存・ビルド再現性。** 暗所で判別できる状態、ウィンドウ内ショートカット、再アーム確認、誤操作防止、接続状態と保存失敗の表示。旧設定とパレットを移行し、起動時はオフライン。配布に使う固定依存と手順を揃える。根拠は App.tsx:375–456,546–565,617–625,933–942、config:80–99 と前節の検証結果。
- **P1-A3［M］ビルドアップ／ドロップ／ブレイク候補。** 音量と帯域の基準線、オンセット密度、時系列ヒステリシスで展開を通知し手動キューも残す。自動発火は明示有効化かつ高信頼度のみ。根拠は analysis:190–369、engine:373–414。
- **P1-C3［L］シーン・キュー・灯具役割・自動／手動。** 床・背景・アクセント等と色・強度を再現可能なシーンへ保存。即時／次拍／次小節発火、手動保持と明示的な自動復帰。単発ストロボは解除取りこぼしに備え TTL 付きの長押し操作とする。根拠は effects:139–205,248–371、lib:216–243。
- **P1-D2［M］キーボードと MIDI の割当／再接続。** 手をミキサーから離さずに暗転・キュー・明度を操作。既定マップ、学習、競合の通知、Note Off・フォーカス喪失・切断の解放。根拠は App.tsx:617–625,933–942 にあるクリック操作と MIDI 仕様。
- **P2［各 M〜L］Link、MIDI Clock、PRO DJ LINK、製品別 SDK、macOS/ASIO、複数エリア、ONNX、Art-Net、OSC 受信。** 外部テンポ・ステージ設備や分類精度には価値があるが、Windows の音声追従、手動位相、既存 OSC 送信で家庭内初版を成立させる。外部ライセンス・実機の条件は前節参照。

## 目標構成と UI 契約

Rust 側のセッション監督が唯一の状態所有者となる。音声入力 → 特徴量／拍クロック → 演出 → 出力制限 → 模擬出力または Hue、という順で処理する。CLIP と DTLS のライフサイクルは Hue アダプターの責務。設定と可観測性はセッションとは別に保持する。Tauri は DTO の変換とイベント中継、React は入力と状態の表示を担当する。クロック、入力、出力の内部ポートを差し替え、仮想時刻でテストする。

以下を IPC v1 の契約とし、Rust は serde の snake_case、TypeScript もワイヤ形式と同じキーを使う。共有 fixture はセッション開始、障害、暗転、停止を含める。値の範囲外／非有限値は `invalid_argument`。レベルと信頼度は 0〜1、時刻はセッションの単調時計からの整数 ms。コマンド側のタップ時刻は Rust の受付時刻を使う。

```ts
type Target = { kind: 'sim' } | { kind: 'hue'; bridge_id: string; area_id: string }
type Input = { kind: 'synthetic'; fixture: string } |
  { kind: 'loopback' | 'line'; device_id: string | null }
type Grid = { source: 'audio' | 'manual' | 'external'; bpm: number | null;
  confidence: number; next_beat_ms: number | null; beat_in_bar: number | null }
type Channel = { id: number; position: [number, number, number]; role: string | null }
type Device = { id: string; label: string; kind: 'loopback' | 'line'; is_default: boolean }
type Bridge = { id: string | null; label: string; ip: string; paired: boolean }
type Area = { id: string; label: string; channels: Channel[];
  availability: 'available' | 'busy' | 'unknown' }
type SessionState = 'idle' | 'starting' | 'running' | 'degraded' | 'stopping' | 'faulted'
type Snapshot = { version: 1; session_id: string | null; seq: number;
  t_ms: number; state: SessionState; target: Target | null;
  input_state: 'off' | 'signal' | 'silent' | 'lost';
  output_state: 'off' | 'connecting' | 'ready' | 'lost' | 'restore_pending';
  armed: boolean; blackout: boolean; freeze: boolean; master: number;
  grid: Grid | null; channels: Channel[]; settings_rev: number; error: Fault | null;
  mode: 'auto' | 'manual'; genre_id: string; palette: Palette }
type Palette = { name: string; colors: [number, number, number][] }
type Fault = { code: 'invalid_argument' | 'busy' | 'stale_revision' |
  'input_lost' | 'bridge_unavailable' | 'area_busy' | 'authentication' |
  'stream_failed' | 'restore_pending' | 'save_failed' | 'unsupported';
  retryable: boolean; message: string }
type LiveAction = { kind: 'blackout' | 'freeze'; enabled: boolean } |
  { kind: 'master'; value: number } | { kind: 'tap' | 'mark_downbeat' | 'rearm' } |
  { kind: 'tempo_override'; bpm: number | null } |
  { kind: 'nudge' | 'latency_offset'; delta_ms: number } |
  { kind: 'mode'; value: 'auto' | 'manual' } |
  { kind: 'cue'; cue_id: string; when: 'now' | 'beat' | 'bar' } |
  { kind: 'strobe_hold'; active: boolean }
type Telemetry = { seq: number; session_id: string; t_ms: number;
  rms: number; peak: number; clipping: boolean; energy: [number, number, number, number];
  audio_drops: number; frame_drops: number; scheduler_late_ms: number;
  band_flux: [number, number, number, number]; band_threshold: [number, number, number, number];
  frame: { channel: number; rgb: [number, number, number] }[];
  section: 'unknown' | 'build' | 'drop' | 'break'; section_confidence: number }
```

- **コマンド。** `v1_snapshot() → Snapshot`、`v1_start({input,target}) → Snapshot`、`v1_stop() → Snapshot`、`v1_live({session_id,action}) → Snapshot`。開始は排他確保後に `starting` を返し、確定結果をイベントで通知。停止は復元完了または期限付きの復元未完了が確定して戻る。繰り返し停止は冪等。旧セッション ID への操作は拒否する。暗転をフリーズより優先し、明度上限と点滅制限は操作の下流で強制する。再アームは入力・出力が準備済みのときのみ許可。
- **セットアップ／永続化。** `v1_list_inputs() → Device[]`、明示操作のみの `v1_discover_bridges() → Bridge[]`・`v1_pair_bridge({ip}) → Bridge`・`v1_list_areas({bridge_id}) → Area[]`。ペアリングの物理ボタン待ちは `authentication` の再試行可能な結果とする。テストパターンは `v1_test_pattern({target,duration_ms}) → Snapshot` とし、同じ排他・復元・STOP を使う。`v1_get_settings() → {rev, settings}` と `v1_update_settings({expected_rev,patch}) → {rev, settings}` は公開設定のみを扱い、更新競合は `stale_revision`。patch は指定した設定セクション単位の置換。公開設定は入出力参照、解析設定、色・役割・キュー・操作割当、遅延補正と明度上限を含む。入出力変更は次回 START から適用。保存完了後に revision を増やす。
- **イベント。** `huebeat:v1:state` は Snapshot 全体を状態変更時に送る。`huebeat:v1:telemetry` は最新値のみ最大 25 Hz、UI は描画遅延で制御処理を止めない。初回は購読後に Snapshot を取得し、セッション ID と seq で古いイベントを捨てる。細粒度の帯域オンセットは内部と既存 OSC に残す。障害の機械可読コードは state に載せ、秘密情報をログ・IPC・テレメトリから除く。
- **内部ポート。** `AudioSource` は単調時刻・サンプル位置・サンプルレートを付けた PCM と入力状態を供給。`BeatClock` は `Grid` と追従／保持の状態を供給。`LightSink` はエリア取得・準備・最新フレーム送出・停止復元を提供し、SimSink と HueSink が実装。`FrameGovernor` を通ったフレームを両 sink とプレビューへ渡す。キューを有界とし、遅い送信が解析や緊急操作をブロックしないようにする。
- **数値と停止順。** 明度は 0〜1、RGB は各 0〜255 の sRGB 整数とする。補正の正値は後ろにずらし、範囲は暫定で ±250 ms。タップと手動 BPM の暫定入力範囲は 40〜240 BPM。小節位置は来る拍が未確定なら null、設定済みの小節頭を 0 とする。拍の低信頼時は最後の安定テンポを最大 2 小節保持してから未同期に移り、次小節キューは手動で発火するまで保留。STOP は新規フレームを遮断し、接続中は可能なら暗転フレームを送り、送信終了と CLIP stop の後に復元する。ハングを避けるため各 I/O に期限を置き、模擬環境で暗転受理から出力側での適用 p95 ≤ 50 ms を初期目標にする。

## 実装の分割

4 本を並行着手する。最初に C が IPC と内部ポートの Rust 定義、D が同じ契約の TS 型とモックを用意する。他チームはこの契約を使い、仕様の差分を先に揃える。各チームは所有範囲に絞ってコミットし、C が統合時に Cargo workspace／Rust アプリ依存と Tauri 書き出しをまとめる。D が package-lock、C が Cargo.lock を担当する。

### A — 入力・拍クロック（P0-A1、P0-A2、P1-A3）

- **所有ファイル。** `crates/audio-capture/**`、`crates/analysis/**`。最初は既存 Analyzer を包み、C が app から接続する。
- **合意と依存。** C に設定 DTO、タイムスタンプ、入力状態と拍更新を提供。B/D を待たず合成サンプルと fake capture を使う。
- **受け入れと検証。** 44.1/48 kHz のキック・ハット、無音、クリップ、120/128/174 BPM、倍半、テンポ変化、欠落とチャンク境界をテスト。定常 120/128/174 BPM は安定後 ±2 BPM を目標とし、拍位相を合成時刻と比較。4 タップで手動 BPM を確定し、小節頭と位相ナッジが合成テストで再現できる。切断を注入すると 1 秒以内に lost、同一機器が戻ってもオーナーの再アームを待つ。P1 はラベル付き合成の展開と通常ループの誤発火を fixture 化し、低信頼度は unknown へ戻す。実機では共有モードの再生と IF の独立入力でメーターを確認する。

### B — Hue 出力と終了復元（P0-B1、P0-B2）

- **所有ファイル。** `crates/hue-client/**`、`crates/hue-stream/**`、`crates/diag/**`。資格情報ストアの抽象と Hue アダプターをここに置き、既存設定の読み出しと移行制御は C と接続する。
- **合意と依存。** C の LightSink と cancel を使う。ブリッジの仕様照合と REST fixture を先行し、テストは fake transport と loopback のみ。
- **受け入れと検証。** 有効／無効エリア、占有、資格情報不正、HTTP 成功時の API エラー、開始の応答欠落、DTLS 失敗、再接続、STOP の二重実行、復元部分失敗を mock で網羅。状態取得 → start → stream → close → stop → 保存値復元の順を確認。開始応答喪失では所有者を確認し、別アプリのストリームを停止しない。送信エラーのリトライは有界、再接続後は暗い待機。復元に失敗した灯具だけを記録し、確認後の再試行を提供。強制終了・停電ではプロセス内復元が不可能なので、復元 journal を次回起動時に検出し、オーナーが同じ Bridge/エリアを確認した後に再試行。配布前にメーカー資料で TLS 信頼方式・色・更新レートを照合する。

### C — セッション、演出、安全、模擬実行（P0-C1、P0-C2、P1-C3）

- **所有ファイル。** `crates/core-types/**`、`crates/effects/**`、`crates/palette/**`、`crates/genre/**`、`crates/osc-io/**`、`app/src-tauri/src/**`、Tauri/Cargo 設定。設定移行・保存、IPC v1、仮想クロック、入力の置換、統合試験を所有。
- **合意と依存。** 最初に A/B/D へ契約と fixture を提供。SimSink と synthetic input で先行し、A/B 完了後に結線。D の操作を同じ権限・安全制限で処理する。
- **受け入れと検証。** 起動直後は offline。排他・停止・窓閉じ・連続 START/STOP と音声切断、終了中の start を模擬試験。表示・テストパターン・実出力予定フレームで、暗転、フリーズ、急変予算、マスター上限、長押し解放を確認。Sim で 4 時間の再生・障害挿入を行い、キューとメモリが恒常的に増加せず、STOP 後にワーカーが残らないことを確認。入力ブロック到着 → 解析 → tick → sink 受領の p50/p95/p99 を記録し、合成入力の p95 ≤ 100 ms を初期目標にする。物理遅延は後日、音と灯具を同じ録画または計測器で観測し、p95 目標を再評価する。P1 は次拍・次小節のキュー確定、シーン再現、手動中の自動変更抑止と復帰を仮想時刻で検証する。

### D — UI 接続、操作割当、開発再現性（P0-D1、P1-D2）

- **所有ファイル。** `app/src/**`（TS 型、IPC アダプター、モック、操作ルーティングを主担当）、`app/package.json`、`app/package-lock.json`、`app/vite.config.ts`。別担当の UI 再設計とコンポーネントの接続点を合意し、直接の重複編集を避ける。MIDI の OS 入力は D が新規 `crates/control-input/**` に置き、C が workspace とセッションに登録する。
- **合意と依存。** C の公開契約でモックを書き、合成・障害・復元未完了の各 Snapshot を独立に検証。C と Tauri/npm のバージョン互換を揃える。
- **受け入れと検証。** 初回の Sim 起動、入力レベル、失敗と復帰、暗転優先、保存エラー、ペアリング状態を UI モックと Tauri 疎通で確認。フォーム編集中のショートカット、長押しの key repeat、blur 時の解放、二重クリック、再アーム確認を検証。P1 は MIDI の Note On/Off・CC、切断、マップ重複を fake device で確認。入力ポートがなければ UI はキーボードで完結する。クリーン環境で npm ci、型検査、Vite/Tauri ビルドと隔離設定での起動を再現する。npm の重大・高リスク項目は C と共同で影響を調べ、互換セットへの更新と再監査を実施する。

## オーナーに確認する点と暫定既定値

- **PC／音声経路。** OS、DJ ソフトと版、出力先、ASIO/DVS の使用、ミキサー／IF の入出力。既定は Windows 11、WASAPI 共有モードの既定再生デバイス。外部ミキサーは IF ライン入力、無断でマイクに切り替えない。
- **Hue 構成。** Bridge 型番・ファーム、灯具型番と台数、エリアの位置・向き・ネットワーク、他の Hue Sync 利用。既定は Bridge v2 で 1 エリア・10 灯以下、有線 Bridge、プレビュー先行、実灯は明示選択。
- **運用時の明るさと復元。** 同席者、部屋、許容する照明効果、停止後の状態。既定は最大明度 30%、ストロボ無効、開始時の状態へ戻す。切断・復元未完了時の停止手段として Hue 公式アプリや手元の物理スイッチを後日のリハーサルで確認する。
- **操作と同期。** MIDI 機材・既存 OSC マッピング・拍子・どの拍を小節頭とするか。既定は 4/4、手動小節頭、音声優先、フォーカス中のキーボード、MIDI オフ、OSC は既存設定と `/hue2/*` を維持。遅延補正は 0 ms から測定し、先行補正は予測できる拍やキューにだけ適用する。
- **配布方針。** 私用か配布するか、Link/PRO DJ LINK 等の契約方針。既定は家庭内利用、外部 SDK を含めずに実装を進める。
