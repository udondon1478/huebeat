# huebeat 本番運用ロードマップ

実装基点と以下のコード行番号はローカル main の `d3439fd`。この計画を含む作業ブランチから段階0を始める。監査日は 2026-12-25（JST）。対象は自宅での DJ セットと、1 台の Hue Bridge 上の 1 エリア。本番投入は P0 の模擬環境試験と、後日オーナーが実施する機材リハーサルを両方通して判断する。`engine.rs`、`lib.rs`、`config.rs` の短縮参照は `app/src-tauri/src/`。レビュー回答中の `<crate>/src/` は `crates/<crate>/src/`。

## 現状

- **構成。** Rust workspace（`Cargo.toml:1–15`）に共通型、CPAL 入力、FFT 解析、ジャンル分類、パレット、演出、Hue REST、Hue ストリーム、OSC、診断 CLI があり、Tauri v2 が React/TypeScript/Vite に IPC を公開する（`app/src-tauri/src/lib.rs:316–355`、`app/package.json:6–25`）。入力スレッド → 解析スレッド → conductor → 演出 tick → DTLS/プレビュー。既存の文書はルート README とWindows 起動手順を含む `app/README.md`。監査基点に追跡済みの docs、CI、UI テストはない。
- **実装済み。** 既定の出力を対象にしたループバック、列挙した入力の選択、モノ化（`crates/audio-capture/src/lib.rs:39–153`）。FFT、帯域別フラックスとオンセット、手動しきい値、自己相関 BPM（`crates/analysis/src/lib.rs:167–373`）。ルール分類からジャンル別パレット、手動編集と TOML 保存（`app/src-tauri/src/engine.rs:387–412`、`app/src-tauri/src/lib.rs:121–213`、`crates/palette/src/lib.rs:111–159`）。認証・エリア列挙・DTLS 送信、4 仮想チャンネル、25 Hz 表示、位置別の帯域割当とチェイス、OSC 送信（`crates/hue-client/src/lib.rs:34–123,254–297`、`crates/hue-stream/src/lib.rs:43–135`、`app/src-tauri/src/engine.rs:189–226,421–473`、`crates/effects/src/lib.rs:139–205,261–299`、`crates/osc-io/src/lib.rs:61–94`）。この分類は実装の存在を示す。物理出力・音声デバイスの動作はリハーサルで確認する。
- **部分実装／未着手。** 仮想表示も現行の START では実入力が必要で、決定的再生や障害注入の導線がない（`engine.rs:189–198,258–292`、以下短縮した Tauri ファイル名は `app/src-tauri/src/` 配下）。BPM と帯域オンセットには拍位相・小節頭・信頼度に応じた同期の切替がない（`engine.rs:356–379`）。Link、MIDI 受信、シーンバンク、タップ、曲構造検出、ONNX、Art-Net は README の計画段階（`README.md` 末尾）。テストは合成入力 DSP、分類・色、パレット保存、演出、フレーム形式、ローカル OSC などのユニットテスト中心。
- **本番を阻む挙動。** CPAL の実行時エラーはログのみ。名前ベースの選択、音声キューの無通知ドロップ、解析メッセージ無制限、入力開始タイムアウト後のスレッド参集なし（`crates/audio-capture/src/lib.rs:39–131`、`engine.rs:258–327`）。DTLS はバックグラウンド接続なので START の streaming 値は接続完了を表さない。送信失敗はストリーム破棄のみ。STOP はタスク参集前に戻り、START/テストパターンは排他を原子的に確保しない。テストパターンの送信エラーは停止処理を飛ばす。元の照明状態の保存・復元や終了時の確実な解放がない（`engine.rs:421–511,515–554`、`lib.rs:252–355`、`app/src/App.tsx:598–631`）。REST は HTTP ステータスのみで成否を判定するため、成功ステータスに含まれる API エラーを取り扱う契約がない（`crates/hue-client/src/lib.rs:182–210`）。
- **操作と設定の不整合。** 自動ジャンル有効かどうかは START 時の値を固定し、ライブの手動パレット切替に追随しない。ホワイトフラッシュは UI のトグルで、暗転・フリーズと排他的な単一状態。既定はマスター相当の最大輝度 100%、ピークストロボが有効で、全演出共通の点滅制限がない（`engine.rs:339,387–412`、`lib.rs:216–243`、`app/src/App.tsx:690–701,1031–1039`、`crates/effects/src/lib.rs:87–101,248–371`）。設定破損で既定値に戻り、保存失敗は主にログに出る（`config.rs:80–99`、`lib.rs:23–35`）。既存設定から起動時にエリアを取りに行く経路がある（`app/src/App.tsx:379–395`）。
- **秘密情報の取り扱い。** 値の出力や既存ユーザー設定の読み取りは行っていない。鍵の保存場所は Tauri アプリ設定ディレクトリ `pw.hue2.app/config.toml` の bridge 項目（`config.rs:55–74,91–99`）。`get_config` はこれをフロントへ返し、診断 CLI は argv で受け取り PSK identity のフォールバック経路でアプリキーを表示する（`lib.rs:88–89`、`crates/diag/src/main.rs:77–87`）。REST クライアントは証明書検証を無効化している（`crates/hue-client/src/lib.rs:81–87`）。
- **履歴。** `eabd877` 初期実装 → `20e237b` DTLS 接続修正 → `1249317` 位置演出 → `566831e` 分類・しきい値修正 → `30962c0` 27 ジャンルとパレット編集 → `52c95fe` 保存頻度、ジャンル型、手動しきい値の修正 → `032a4fa` マージ。直系子孫のローカル `main` には `c60d26d` Windows ランチャー・入力と Hue 操作の調整、`d3439fd` 復帰メッセージ・保存エリア表示修正がある。main と独立レビュー `b8ce4ca` は取り込み済み。アプリ ID と `/hue2/*` は後方互換のため維持する（`README.md の互換性メモ`）。

## ビルド・テスト・起動

以下の実行記録は前回の 032a4fa。d3439fd との差分は Windows ランチャー、README、app/package.json、App.tsx/CSS。Rust、ロックファイル、Tauri 設定に差分なし。d3439fd の npm release は NSIS のみを指定する。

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
- **MIDI。** Note/CC を操作に、Timing Clock（四分音符あたり 24 tick）を任意のテンポ入力に使える。Clock 単体から曲の小節頭は確定しない。操作の学習は P1、Clock は P2。midir は MIT。固定バージョンの依存配布条件は採用時に確認する。 [midir](https://crates.io/crates/midir) [MIDI Association](https://midi.org/summary-of-midi-1-0-messages)
- **Link と DJ ソフト。** Link はテンポと位相を共有し quantum で整列する。曲のトラック ID や意味上の小節頭は手動で合わせる。rekordbox、Serato DJ Pro、Traktor は公式手順に Link がある。Serato の対応機材・設定、rekordbox と Traktor の対象版はオーナー構成で確認する。クロスプラットフォーム用 Link のライブラリは GPL-2.0-or-later で、プロプライエタリ用途は Ableton への問い合わせが必要。私用を妨げる条件として扱わない。対応機材と私用方針が確認できれば P1 に繰り上げ、任意 Cargo feature として既定の配布物から外す。直接のデッキ情報取得用の公開 SDK と許諾は各製品とも未確認。 [Link 開発者資料](https://ableton.github.io/link/) · [Ableton Link ライセンス](https://github.com/ableton/link/blob/master/LICENSE.md) · [rekordbox](https://rekordbox.com/en/support/faq/operation-hints-6/) · [Serato](https://support.serato.com/hc/en-us/articles/228009728-Using-Link) · [Traktor](https://docs.native-instruments.com/online-guides/traktor-pro-manual/en/advanced-operation-of-traktor.html)
- **PRO DJ LINK。** AlphaTheta の公式 Bridge は認定製品向け。TCNet の仕様自体は公開されているが、データ種別に追加ライセンスが必要で、huebeat の利用可否は未確認。本番初版は音声入力で成立させ、機材所有と許諾が判明した段階で P2 を評価する。 [AlphaTheta 認定プログラム](https://www.pioneerdj.com/en/landing/alphatheta-certified/) · [Bridge マニュアル](https://www.pioneerdj.com/-/media/pioneerdj/downloads/pro-dj-link-bridge/pro-dj-link-bridge_manual_v12_en.pdf/#page=14) · [TC Supply](https://www.tc-supply.com/tcnet)

## P0 / P1

規模は S＝局所、M＝複数機能、L＝外部機器または状態管理を含む。P0 は初回本番、P1 はその後。対象は 1 Bridge・1 エリア。

- **P0-A1［L］入力選択・事前メーター・切断復帰。** 既定 WASAPI、IF/マイク、RMS/peak dBFS、クリップ、ドロップ、静音と切断を区別する。選択した入力以外を勝手に開かない。根拠は `crates/audio-capture/src/lib.rs:39–169`、`engine.rs:258–327,374`。
- **P0-A2［L］拍・小節・手動補正・遅延補正。** タップ、倍半、ナッジ、小節頭、4/4、32小節保持。ブレイク中のキューを維持する。根拠は `crates/analysis/src/lib.rs:180–190,306–370`、`engine.rs:356–379`。
- **P0-B1［L］Hue 準備・状態監視・同一対象への復帰。** 明示探索、手動 IP、ペアリング、既存 Bridge/エリア再利用、占有検出、位置と名前、送信表示、1灯照合。部屋の割当間違いを事前に発見でき、1灯モードは既存テストセッションの対象指定で済むため P0。根拠は `crates/hue-client/src/lib.rs:34–123,254–297`、`engine.rs:202–225,427–470,515–554` と両 UI 案。
- **P0-B2［L］安全な停止・状態復元・認証情報。** 開始中キャンセル、排他、復元 journal・再試行、証明書の照合、鍵移行。根拠は `engine.rs:466–554`、`lib.rs:88–89,252–314`、`config.rs:55–99`、`crates/diag/src/main.rs:25–38,77–87`。
- **P0-C1［L］出力制限・緊急操作。** アプリ全体の暗転、停止、フリーズ、明度、期限付き白、低刺激。別アプリにフォーカス中の暗転キーはオプトイン。根拠は `crates/effects/src/lib.rs:87–101,248–384`、`app/src/App.tsx:690–701,1031–1039`。
- **P0-C2［M］模擬運転・ログ・基本計測。** 機材なしで操作し、障害と遅れを再現する。根拠は `engine.rs:189–198,258–327,445–463`。長時間・分位点・npm 監査は段階2。
- **P0-C3［L］8シーン・色の独立選択・キュー。** 現在と次、即時／次拍／次小節、取消、クロスフェード。両 UI の主要操作。根拠は `crates/effects/src/lib.rs:261–309` と両 UI 案。
- **P0-D1［M］演奏／準備の操作・配置保存。** 起動時オフライン、公開設定、失敗表示、位置上書き、キーバインド。位置上書きは B の譜面・両案の準備に必要で、Bridge を書き換えずローカルに保存するため P0。根拠は `app/src/App.tsx:379–474,496–537,598–631` と両 UI 案。
- **P1-D2［M］MIDI 割当・学習・切断時解放。** Note/CC で片手操作。根拠は `app/src/App.tsx:1031–1039` と B 案。
- **P1-C4［M］シーン編集・灯具役割・パッド割当。** 選曲前に独自の見せ方を保存。根拠は組み込みシーンと P0 の位置契約。
- **P1-C5［M］許可制のストロボ保持。** 既定無効で短いアクセントに限定。根拠は現行ピークストロボと B 案。白の保持と安全ポリシーは P0。
- **P1-A3［M］ビルドアップ・ドロップ・ブレイク候補と演出連携。** 低信頼時は候補を出さず、演出への結線はオプトイン。根拠は `crates/analysis/src/lib.rs:190–369`、`engine.rs:373–414`。
- **P1 条件付き。** Link（対応 DJ ソフト・私用または配布条件を確認後）、多チャンネル入力の選択 UI（機材が必要と判明した場合）。入力契約と Rust 側の選択は P0。その他の P2 は MIDI Clock、PRO DJ LINK、製品別 SDK、macOS/ASIO、複数エリア、ONNX、Art-Net、OSC 受信。

## 実装判断

- **音声と同期。** CPAL 0.18.1 の `DeviceTrait::id()` と `HostTrait::device_by_id()` に移行。旧名は一致候補が1件の時だけ移す。既定変更は端末イベントまたは再列挙で検出。データ途絶は silent、端末消失・無効化・確定エラーは lost。ループバック無通信時は単調時計とサンプル位置に合わせ欠落分だけゼロを補って減衰させる。端末消失が確認できれば1秒以内に lost。別端末への切替は明示操作。チャンネルは0始まり、null は先頭2本（モノなら1本）、指定ペア以外は混ぜない。32小節は設定可能、長い無音は既定8秒で free。手動 BPM は明示解除まで固定。4/4の小節頭は手動指定または有効な外部位相を要し、不明時は null。正の遅延補正は遅らせ、負値は予測可能な拍・キューだけに使う。 [CPAL 0.18.1](https://docs.rs/cpal/0.18.1/cpal/traits/index.html) · [Microsoft WASAPI](https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording)
- **監視・回復。** Hue 送信中は CLIP 状態を2.5秒間隔で読み、inactive・所有者変更 または連続2回の失敗で lost。送信エラーは即時の障害シグナル。30秒は lost 検出から計測。同じセッション、入力端末、Bridge ID、エリア ID、対象所有権を確認でき、全障害が解消され、暗転中でなければ自動再アームして1秒以上でフェードイン。暗転中は黒の待機を保ち、自動で有効化しない。期限超過、変更、別アプリ占有、不明な所有権、スリープ復帰は明示再アーム。所有権が確認できない配信を止めない。REST の errors と HTTP の両方を判定。UDP send 成功は灯具が点灯した証拠に使わない。 [status の非公式参照](https://github.com/openhue/openhue-api/blob/main/src/entertainment_configuration/schemas/EntertainmentConfigurationGet.yaml)
- **認証・復元。** ペアリング時に証明書指紋を確認し、同じ接続に物理ボタン認証を結び付ける。以後は既存 TLS ライブラリで一致を必須にし、変化時は旧鍵を送らず再確認。旧設定も指紋取得・オーナー承認 → 資格情報ストアへ書込みと読戻し → 鍵を除いた設定の原子的置換。失敗時は元設定を保ち、鍵付きバックアップは作らない。壊れた設定は上書きを禁止して元の場所に保全し、鍵を複製せず明示修復時に退避する。旧版へ戻す場合は再ペアリングを明記。診断 CLI から鍵の argv・応答ヘッダー・PSK identity の出力を除く。灯具の開始前状態を journal に置き、停止完了後、開始前に実際に参加した灯具だけを戻す。既定8 REST 更新/秒、停止から約5秒の予算（実機と公式資料で確定）、未完は対象灯具のみ再試行。 [keyring](https://crates.io/crates/keyring) · [CLIP 制限の写し](https://unpkg.com/node-red-contrib-knx-ultimate@4.0.24/tutorial/HUEApiV2/developers.meethue.com/develop/hue-api-v2/core-concepts/index.html)
- **色と安全。** 線形 RGB f32 で混色、明度、安全判定を行う。IPC 表示だけ8 bit sRGB、Hue エンコードは仕様に照らして直接16 bit。標準は任意の1秒で灯具別とエリア平均のそれぞれ一般・赤の往復を別カウントし各3回以下。チェイスでエリア平均が往復しなければ全灯合算しない。相対輝度変化0.10以上・暗側0.80未満の逆方向遷移を対にする。赤は W3C の定義を個別に適用し、灯具群は灯具ごとの線形値を等重みで集計。180 BPM 超などで超過が予測されれば先に拍を間引き、最後は FrameGovernor が各履歴を用いて制約を保証する。許可したストロボの保持中だけ最大4回/秒、1回最大5秒、他の効果からの往復も同じ履歴に含める。解除後も直近1秒の履歴を使い標準の予算が戻るまで変化を抑える。設定値は安全ポリシー1か所に集約し、変更は停止中のみ。既定明度上限30%。WCAG は画面向けであり物理照明の安全保証は未確認。 [W3C flash thresholds](https://www.w3.org/TR/WCAG22/#dfn-general-flash-and-red-flash-thresholds) · [Epilepsy Society](https://epilepsysociety.org.uk/node/3618)
- **優先順。** シーン → フリーズ（最後に採用した演出ベースを保持）→ 期限付き白または許可ストロボ（相互排他、後から開始した方）→ master × 明度上限 → FrameGovernor → 暗転／出力未許可なら黒。暗転の強制黒も履歴に記録する。暗転、STOP、失焦、通信断で保持を取り消す。暗転中のシーン・色・明度の選択は保持してよい。ラッチは START、STOP、回復、テスト切替で解除しない。 [Tauri Global Shortcut](https://v2.tauri.app/plugin/global-shortcut/)

### 組み込みシーン

全シーン共通の既定クロスフェードは250 ms、周期は1拍、選択色はシーン色。Breathe は4拍。既定の輝度範囲・減衰時間・チェイス時間は表の順で、最後に明度マスターと出力上限を適用する。ミニ譜面は4/4合成入力から演出側が生成した1小節の16ステップを使い、画面で現在曲の予測と表示しない。

| ID | 名前 | 演出・対象 | 既定パレット | 輝度範囲・減衰 ms・チェイス ms |
|---|---|---|---|---|
| quiet | しずか | Breathe、全灯を低い振幅でゆっくり | ambient | 0.16〜0.42 / 1400 / 0 |
| floor_kick | 床でキック | Pulse、低い2灯をキックで発光 | house | 0.05〜1 / 330 / 0 |
| left_to_right | 左から右 | Chase、周期1拍。実際の左右位置に沿って隣の灯具へ発光を渡す | techno | 0.05〜1 / 300 / 1拍の58〜88% |
| by_height | 高さで分担 | Split、低域を床、高域を上部へ | reggaeton | 0.08〜0.95 / 260 / 80 |
| sparse | まばら | Pulse、全灯から seed 付きの0.38の確率で反応 | drum_and_bass | 0.03〜0.9 / 420 / 0 |
| together | いっせい | Pulse、全灯を拍で同時に | trance | 0.04〜1 / 240 / 0 |
| afterglow | 余韻 | Wash、周期2拍。低域に応じて長く減衰し、左右の逆向きに発光を渡す | rnb | 0.12〜0.8 / 1100 / 2拍の58〜88% |
| all_in | 全開 | Build、帯域の強さに応じて出力範囲を広げる | hardstyle | 0.35〜1 / 380 / 60 |

「左から右」と「余韻」は、灯具が2〜3個のとき小節ごとに折り返す。この2シーンの `Scene.chase_ms` は `null` とし、移動時間を `period_beats` の58〜88%から求める。

シーン色、ジャンル追従、固定パレットを独立選択し、シーン変更で色設定を失わない。固定6枠の初期値は house、techno、reggaeton、drum_and_bass、trance、hardstyle。A 案の「次を出す」は予約があれば即時適用、なければ現在の次のパッドを即時適用。B 案は既定で次小節、同じ予約を再度押すと即時、現在パッドは取消。位相不明の予約は時刻を null のまま待機し、明示即時も利用できる。新規予約は前の予約を置換。適用失敗は現在を維持して障害を出す。

## IPC v1

Rust が状態を所有し、Tauri はワイヤ DTO に変換する。React は表示とコマンド発行を担当。以下を段階0で Rust の serde と TypeScript に等価実装する。時刻はすべてアプリの単調時計からの整数 ms、開始ごとにリセットしない。tap は Rust 受付時刻。0〜1 の値、有限数、ID の所属と範囲を Rust で検証する。JSON に NaN/Infinity は載せない。null の dBFS は無信号、null の位相は未確定。遅延補正は ±250 ms、手動 BPM は40〜240。

```ts
type Id = string
type RGB = [number, number, number]
type Position = [number, number, number]
type Four = [number, number, number, number]
type Band = 'low' | 'low_mid' | 'high_mid' | 'high'
type ChannelPair = [number, number]
type Input = { kind: 'synthetic'; fixture: Id } |
  { kind: 'loopback' | 'line'; device_id: Id | null; channels: ChannelPair | null }
type Device = { id: Id; label: string; kind: 'loopback' | 'line';
  is_default: boolean; channels: { index: number; label: string }[] }
type Target = { kind: 'sim' } | { kind: 'hue'; bridge_id: Id; area_id: Id }
type Discovery = { ip: string; label: string; id: Id | null }
type Bridge = { id: Id; ip: string; label: string }
type BridgeHealth = 'unchecked' | 'checking' | 'reachable' | 'unreachable' | 'trust_changed'
type BridgeStatus = { bridge: Bridge; health: BridgeHealth; checked_at_ms: number | null }
type Trust = { probe_id: Id; ip: string; fingerprint_sha256: string; expires_at_ms: number }
type LampRef = { bridge_id: Id; area_id: Id; lamp_id: Id }
type Lamp = { id: Id; name: string; channels: number[]; archetype: string | null;
  bridge_position: Position | null; position: Position | null; role: Id | null }
type Area = { id: Id; name: string; availability: 'available' | 'busy' | 'unknown'; lamps: Lamp[] }
type Delivery = 'not_sent' | 'simulated' | 'sent_unconfirmed' | 'unknown'
type LampFrame = { lamp_id: Id; channels: { channel_id: number; rgb: RGB }[];
  delivery: Delivery; last_sent_at_ms: number | null }
type Grid = { source: 'audio' | 'manual' | 'external';
  sync: 'locked' | 'holding' | 'free'; bpm: number | null; confidence: number;
  next_beat_ms: number | null; next_bar_ms: number | null; beat_in_bar: number | null;
  phase: number | null; beats_per_bar: 4 }
type Palette = { id: Id; name: string; colors: [RGB, RGB, RGB, RGB] }
type ColorChoice = { kind: 'scene' | 'genre' } | { kind: 'fixed'; palette_id: Id }
type Effect = 'wash' | 'breathe' | 'pulse' | 'chase' | 'split' | 'build'
type Group = { kind: 'all' } | { kind: 'lowest'; count: number } | { kind: 'role'; role_id: Id }
type Scene = { id: Id; name: string; effect: Effect; palette_id: Id; strength: number;
  period_beats: number; group: Group; crossfade_ms: number; builtin: boolean;
  brightness_min: number; brightness_max: number; fade_ms: number; chase_ms: number | null;
  probability: number; bands: Band[] }
type CueWhen = 'now' | 'beat' | 'bar'
type Cue = { id: Id; scene_id: Id; when: CueWhen; due_ms: number | null }
type ScenePreview = { scene_id: Id; steps: { step: number; lamps: LampFrame[] }[] }
type HoldKind = 'white' | 'strobe'
type Hold = { kind: HoldKind; hold_id: Id; expires_at_ms: number }
type HoldAction = { kind: 'hold'; effect: HoldKind; hold_id: Id;
  phase: 'start' | 'refresh' | 'end' }
type LiveAction = { kind: 'freeze'; enabled: boolean } |
  { kind: 'master'; value: number } | { kind: 'tap' | 'mark_downbeat' | 'rearm' } |
  { kind: 'tempo_override'; bpm: number | null } | { kind: 'tempo_scale'; ratio: 0.5 | 2 } |
  { kind: 'nudge'; delta_ms: number } | { kind: 'latency_offset'; offset_ms: number } |
  { kind: 'color'; choice: ColorChoice } | { kind: 'palette_override'; genre_id: Id | null } |
  { kind: 'cue'; scene_id: Id; when: CueWhen } | { kind: 'cancel_cue' | 'fire_next' } | HoldAction
type ShortcutAction = 'blackout' | 'stop' | 'fire_next' | 'cancel_cue' | 'freeze' |
  'tap' | 'mark_downbeat' | 'master' | 'white' | 'strobe' |
  { kind: 'scene_pad' | 'color_pad'; slot: number }
type KeyboardBinding = { action: ShortcutAction; chord: string; scope: 'window' | 'global' }
type MidiDevice = { id: Id; name: string; available: boolean }
type MidiTrigger = { kind: 'note' | 'cc'; channel: number; number: number }
type MidiBinding = { id: Id; device_id: Id; action: ShortcutAction; trigger: MidiTrigger }
type MidiLearn = { id: Id; device_id: Id; action: ShortcutAction; expires_at_ms: number }
type AnalyzerSettings = { sensitivity: Four; min_interval_ms: Four; low_only: boolean;
  threshold_mode: 'auto' | 'manual'; manual_threshold: Four; silence_dbfs: number;
  silence_free_ms: number; hold_bars: number; latency_offset_ms: number }
type OutputSettings = { brightness_limit: number; low_stimulation: boolean;
  general_flashes_per_second: number; red_flashes_per_second: number;
  allow_strobe: boolean; strobe_flashes_per_second: number; strobe_max_hold_ms: number;
  white_max_hold_ms: number; reconnect_window_ms: number; recovery_fade_ms: number }
type LayoutSettings = { lamps: { ref: LampRef; position_override: Position | null; role: Id | null }[] }
type ShowSettings = { initial_scene_id: Id; scene_pad_ids: Id[]; color_pad_ids: Id[];
  initial_color: ColorChoice; scenes: Scene[]; palettes: Palette[]; auto_sections: boolean }
type PublicSettings = { schema_version: 1; input: Input; target: Target;
  analyzer: AnalyzerSettings; output: OutputSettings; layout: LayoutSettings;
  show: ShowSettings; keyboard: KeyboardBinding[]; midi: MidiBinding[];
  osc: { target: string | null }; ui: { reduce_motion: boolean } }
type SettingsPatch = Partial<Omit<PublicSettings, 'schema_version'>>
type SettingsState = { revision: number; saved_revision: number; dirty: boolean; settings: PublicSettings }
type Fault = { code: 'invalid_argument' | 'busy' | 'stale_session' | 'stale_revision' |
  'input_lost' | 'bridge_unavailable' | 'area_missing' | 'area_busy' | 'authentication' |
  'trust_required' | 'trust_changed' | 'stream_failed' | 'restore_pending' | 'save_failed' |
  'settings_corrupt' | 'shortcut_conflict' | 'scene_failed' | 'preview_failed' | 'unsupported' |
  'transport'; source: 'input' | 'hue' | 'session' | 'settings' | 'scene' | 'control';
  retryable: boolean; message: string; lamp_ids: Id[] }
type Result<T> = { ok: true; value: T } | { ok: false; error: Fault }
type Restore = { id: Id; target: Extract<Target, { kind: 'hue' }>;
  pending: { lamp_id: Id; name: string; fault: Fault | null }[] }
type SessionState = 'idle' | 'starting' | 'running' | 'degraded' | 'stopping' | 'faulted'
type OutputState = 'off' | 'connecting' | 'ready' | 'lost' | 'restore_pending'
type AudioState = 'off' | 'opening' | 'signal' | 'silent' | 'lost'
type TestPattern = { kind: 'rainbow' } | { kind: 'identify'; lamp_id: Id }
type SessionMode = { kind: 'show' } | { kind: 'test'; pattern: TestPattern }
type Snapshot = { version: 1; seq: number; t_ms: number; session_id: Id | null;
  state: SessionState; mode: SessionMode | null; target: Target | null;
  input_state: AudioState; output_state: OutputState; armed: boolean; blackout: boolean;
  freeze: boolean; hold: Hold | null; master: number; grid: Grid; faults: Fault[];
  area: Area | null; settings_revision: number; restore: Restore | null;
  active_scene_id: Id | null; pending_cue: Cue | null; transition_until_ms: number | null;
  color: ColorChoice; genre_id: Id | null; palette_id: Id | null }
type Meter = { input_state: AudioState; rms_dbfs: number | null; peak_dbfs: number | null;
  clipping: boolean; energy: Four; audio_drops: number }
type Telemetry = { version: 1; seq: number; t_ms: number; session_id: Id | null;
  monitor_id: Id | null; meter: Meter; grid: Grid; lamps: LampFrame[];
  frame_drops: number; pacing_skips: number; scheduler_late_ms: number; limited: boolean;
  section: 'unknown' | 'build' | 'drop' | 'break'; section_confidence: number }
type AnalysisDetail = { version: 1; seq: number; t_ms: number;
  session_id: Id | null; monitor_id: Id | null;
  spectrum: number[]; band_flux: Four; band_threshold: Four; band_flux_max: Four;
  band_flux_mean: Four; band_flux_std: Four; genre_scores: { id: Id; score: number }[] }
type Monitor = { id: Id; input: Input }
type SetupStage = 'discovering' | 'waiting_for_button' | 'checking' | 'loading_areas' | 'idle'
type SetupEvent = { version: 1; seq: number; operation_id: Id; stage: SetupStage; fault: Fault | null }
type MidiLearnEvent = { version: 1; seq: number; learn_id: Id;
  state: 'waiting' | 'learned' | 'cancelled' | 'expired'; trigger: MidiTrigger | null }
type Command<A, T> = { args: A; result: Result<T> }
type None = Record<string, never>
type Commands = {
  v1_snapshot: Command<None, Snapshot>
  v1_start: Command<{ input: Input; target: Target }, Snapshot>
  v1_stop: Command<None, Snapshot>
  v1_blackout: Command<{ enabled: boolean; session_id: Id | null }, Snapshot>
  v1_live: Command<{ session_id: Id; action: LiveAction }, Snapshot>
  v1_list_inputs: Command<None, Device[]>
  v1_monitor_input: Command<{ input: Input | null }, Monitor | null>
  v1_subscribe_analysis_detail: Command<{ enabled: boolean }, null>
  v1_discover_bridges: Command<{ operation_id: Id }, Discovery[]>
  v1_probe_bridge: Command<{ operation_id: Id; ip: string }, Trust>
  v1_pair_bridge: Command<{ operation_id: Id; probe_id: Id; accepted_sha256: string; replace_bridge_id?: Id }, Bridge>
  v1_confirm_bridge_trust: Command<{ operation_id: Id; bridge_id: Id; probe_id: Id;
    accepted_sha256: string }, Bridge>
  v1_list_saved_bridges: Command<None, BridgeStatus[]>
  v1_check_bridge: Command<{ operation_id: Id; bridge_id: Id }, BridgeStatus>
  v1_forget_bridge: Command<{ bridge_id: Id }, null>
  v1_list_areas: Command<{ operation_id: Id; bridge_id: Id }, Area[]>
  v1_test_pattern: Command<{ target: Target; pattern: TestPattern; duration_ms: number }, Snapshot>
  v1_restore: Command<{ restore_id: Id; action: 'retry' | 'dismiss' }, Snapshot>
  v1_get_settings: Command<None, SettingsState>
  v1_update_settings: Command<{ expected_rev: number; patch: SettingsPatch; persist: boolean }, SettingsState>
  v1_repair_files: Command<{ kind: 'settings' | 'bridges' | 'restore'; confirmed: boolean }, boolean>
  v1_list_scenes: Command<None, Scene[]>
  v1_list_palettes: Command<None, Palette[]>
  v1_scene_previews: Command<{ scene_ids: Id[]; color: ColorChoice }, ScenePreview[]>
  v1_list_midi_inputs: Command<None, MidiDevice[]>
  v1_midi_learn: Command<{ device_id: Id; action: ShortcutAction }, MidiLearn>
  v1_midi_cancel_learn: Command<{ learn_id: Id }, null>
}
type Events = {
  'huebeat:v1:state': Snapshot
  'huebeat:v1:telemetry': Telemetry
  'huebeat:v1:analysis_detail': AnalysisDetail
  'huebeat:v1:setup': SetupEvent
  'huebeat:v1:midi_learn': MidiLearnEvent
}
```

- IPC の引数は全コマンドで `{ args: ... }`、空は `{ args: {} }`。通常の拒否は Result。Tauri transport の例外は UI アダプターで `transport` に写す。P1 の MIDI 呼出は P0 では `unsupported`。MIDI learn は検出だけ行い、設定更新で割当を保存。チャンネルは0〜15、番号は0〜127。OS グローバルは blackout に限り、既定オフ。実際の登録失敗は `shortcut_conflict`。
- Snapshot、Telemetry、Detail、Setup、MIDI は別々の単調 seq。購読後に Snapshot を取得し、同一ストリームで古い seq と異なる session/monitor/operation を捨てる。state は確定変更時、Telemetry は最新のみ最大25 Hz、Detail は購読時のみ最大15 Hz（窓を閉じれば解除）。Setup は明示探索・ペアリング・確認・エリア取得の開始と終了、物理ボタン待ち、失敗を通知。保存済み一覧は OS の保存情報とキャッシュだけ返す。
- 設定 patch はセクション単位の置換。revision は適用成功の度に進み、persist=false はメモリのみ。persist=true は現在の未保存変更を含めて原子的に保存し saved_revision を合わせる。空 patch で保存可。失敗時は最後のメモリ状態と revision を維持し Result にエラーを返す。入力／対象／安全ポリシーの変更は動作中 busy。位置は x=左から右、y=手前から奥、z=床から天井の正規化座標で各成分 −1〜1。位置上書きは対象の Bridge/area/lamp で照合し、null で Bridge の位置へ戻す。メイン起動時は Bridge 操作を発行しない。
- monitor は停機中のみ1件。null で解放し、START は停止してから取得する。テストは同じ排他と復元を使い、identify は選んだ1灯の所属全チャンネルのみに bounded frame を送り、同エリアの他灯はテスト用の黒。既定は3秒、最大5秒。暗転中・未準備中はテストで発光しない。送信表示の sent_unconfirmed はアダプターがフレームを受理した記録。切断中の灯具は unknown とし、直前色を現物として描かない。
- 開始とテストは排他確保後に starting を返す。停止は復元完了または予算切れまで待つ。復元 retry は指定 ID を確認して pending の対象だけを再試行。dismiss はユーザーが未復元を了承した時だけ記録を閉じ、灯具へ送信しない。忘却はセッション・復元との競合時 busy。途中の失敗が複数なら faults をコード・発生元別に保持し、解決した分だけ消す。
- hold は UI／MIDI が250 msごとに更新し、750 ms 途絶で Rust が解除。初回開始からの絶対期限は更新で伸びない（白も既定5秒、ストロボ最大5秒）。期限切れ ID は再利用不可。離した通知を取れたら直ちに end。ウィンドウ失焦や MIDI 切断は end を発行し、TTL が最終保証。全操作は UI／グローバルキー／MIDI で同じ reducer に入る。

### 状態遷移

| 現在・事象 | 次の状態 | armed／出力 |
|---|---|---|
| 起動 | idle、復元 journal があれば faulted | false。ネットワーク操作なし |
| idle → START／テスト | starting。単一セッション ID を割当 | false。模擬入力と実入力を混用しない |
| starting → 入出力準備完了 | running。暗転中はラッチ維持 | 暗転なしなら true でフェード、暗転中は false／黒 |
| starting → エリアなし／占有等で失敗 | cleanup 後 faulted。Hue 選択から sim へ自動変更しない | false。復元残件は journal と fault |
| starting → STOP／窓閉じ | stopping → idle または faulted | 即 false。遅れて完了した旧開始処理は無効化 |
| running → 無信号 | running、input silent | armed 維持、緩やかに減衰。再アーム不要 |
| running → 入力 lost／Hue lost／スリープ | degraded | false、保持解除、書けるときは黒。Hue 断は物理状態不明 |
| degraded → 条件内で全障害解消 | running | 暗転なしなら true、1秒以上で回復 |
| degraded → 期限外／対象変更／占有／暗転中に復帰 | degraded、準備済みなら output ready | false、黒。必要条件が揃ってから rearm |
| degraded → 明示 rearm（現在 ID、有効な入力と出力、暗転なし） | running | true、緩やかに回復 |
| 任意 → blackout=true | セッション状態維持、アプリ全体ラッチを設定 | running の armed は保持、強制黒。無効な ID でも受理 |
| blackout=false | 現在 ID 一致時のみ、idle は session_id=null で明示解除 | running かつ armed ならフェード復帰。回復待ちなら false のまま |
| 任意 → STOP | セッションがあれば stopping、なければ冪等 | false、保持解除。セッション ID は不要 |
| stopping → stop と復元完了 | idle | false。旧タスク参集後に新 START を許可 |
| stopping → 復元未完 | faulted／restore_pending | false、新 START とテストを禁止 |
| faulted → retry 成功／dismiss | idle | false。暗転は維持 |
| faulted／復元なし → 設定・機器の修正後 START | starting | false、通常の初期化を実行 |

## 実装の順序

### 段階0 — 安全修正、契約、模擬一周（1人）

作業元はこの計画を含み、`d3439fd` と `b8ce4ca` を両方祖先に持つブランチ。段階0が検証済みの単一コミット列として統合されるまで、段階1の5本を分岐させない。A/B の選択待ちは画面配置だけに影響する。B の機能要求を契約として確保し、どちらのレイアウトもここでは作らない。

1. **最初の独立コミットはピークストロボ無効化のみ。** 所有は `crates/effects/src/lib.rs` と必要最小限の既存設定・旧設定画面（`app/src-tauri/src/config.rs`、`app/src/App.tsx`）。`strobe_on_peaks` の既定を false にし、旧 TOML／旧 IPC の true や `EffectMode::Strobe` があっても自動反転分岐に到達できないよう発光側で遮断する。既存スキーマは読める状態で残し、効かないトグルは撤去する。既定と旧 true の両方を合成ピークと20 ms tickで検証し、白黒反転なし・通常のパルス維持を確認する。この計画改訂では製品コードを変更していない。
2. **契約と fixture。** `app/src-tauri/src/ipc/{mod.rs,types.rs}`、`app/src/ipc/{types.ts,client.ts}` と `app/ipc-fixtures/v1/`。上記コマンドの Rust Result envelope、serde snake_case、TS の型、安全な null と列挙、イベント購読を固定する。fixture はコマンド引数／成功／拒否、idle、正常、暗転、断線、復元未完、灯具送信未確認、予約を含む。Rust は JSON 各 fixture の decode→encode を比較し、TS は strict と実行時境界検証で同じ JSON を読む。旧 IPC と互換の起動経路は切替の段階まで保持。ただし監査用の新規起動は sim が既定で、自動 Hue 呼出は取り除く。
3. **共有ポートと裁断。** `crates/core-types/src/` に線形 RGB f32 の `LightFrame`、AudioBlock、Grid、統合ポートを置く。旧8 bit 型が必要な既存経路は互換変換で隔離する。AudioSource は open/read/close、音声時刻・サンプル位置と silent/lost 通知。BeatClock は feed/control/snapshot、Grid と拍・小節境界を返す。LightSink は prepare/submit/health/stop_restore、対象・期限・キャンセルと delivery を受け渡す。FrameGovernor は apply/reset、単調時刻・安全ポリシー・フレームを受け、制限フラグと線形フレームを返す。sim と Hue の両方で共通。共有型・ワイヤ契約に変更が必要なら各担当は統合担当へ差分を提出し、全担当が同じコミットを取り込む。
4. **土台と依存。** `app/src-tauri/src/{session,ipc,settings,adapters}/`、`crates/control-input/{Cargo.toml,src/lib.rs}`、Cargo workspace、Tauri capabilities、`app/package.json`、両ロックファイルを所有。OS ショートカット・資格情報候補を確認し、必要な依存だけ固定。P1 の MIDI クレートは空のポートまで用意。以後の workspace、IPC 契約、両ロックファイルの更新は統合担当のみ。B と D が新規依存を要する際はマニフェストとロックを別々に編集せず、同担当へバージョン差分を寄せる。
5. **模擬一周。** 合成クリック、簡単な仮演出、手動時計、SimSink、Tauri IPC、最小の開発用画面を同じ経路で結線。START → 色と拍表示 → 暗転 → STOP と、START 中の STOP、旧 ID の暗転は許可して旧 ID の解除は拒否、Hue 不在時に外部通信0件を確認。Sim はローカルだけで動作し、実入力なしでも可。実灯の配線は段階2。

段階0の受け入れは上記の模擬一周、契約 fixture の双方向検証、`cargo test --workspace --locked`、`cargo check -p app --locked`、`npm ci`、`tsc --noEmit --strict`、Vite ビルド。Windows の起動確認は本番設定と別のアプリ ID／ループバックで行う。段階1の基点 SHA と所有表を引き継ぐ。

段階0実装の補足は [STAGE1.md](STAGE1.md) を参照。模擬の入力は 120 BPM の `synthetic: click`。新しい起動経路を既定とし、旧 IPC と旧画面は `--legacy` で明示的に選ぶ。旧画面のエリア取得は手動更新で行う。段階0の Hue 対象は `bridge_unavailable` で拒否し、探索等は `unsupported` を返す。模擬へ自動で切り替えない。仮の governor は明度上限と強制黒を適用し、往復履歴の制限は段階1 C2 で実装する。

IPC v1 の `beat_in_bar` は小節内の1〜4を返す。ワイヤ DTO と共通の構造・範囲検証スキーマは TypeScript の契約から生成し、対象・セッションの照合は Rust の実装で行う。

### 段階1 — 5本並行

| 担当 | 排他的な所有範囲・依存 | 受け入れと検証 |
|---|---|---|
| A 入力と拍 | `crates/audio-capture/**`、`crates/analysis/**`。段階0の AudioSource／BeatClock のみ | fake capture で端末消失、既定変更、無信号後の再生、選択外チャンネルの排除、時刻・切断通知を試す。44.1/48 kHz、120/128/174 BPM で定常誤差±0.3 BPM、拍位相 p95 ≤30 ms。32小節保持後の誤差を記録。手動固定・解除・小節頭・補正を確認 |
| B Hue | `crates/hue-client/**`、`crates/hue-stream/**`、`crates/diag/**`。段階0の LightSink、資格情報 stub | fake CLIP／DTLS でエリアなし・占有、HTTP成功内エラー、送信成功でも CLIP 断、所有者変更、開始応答消失、ピン変更、鍵移行の各失敗、グラデーションの複数チャンネル、1灯 identify、復元部分失敗。鍵の外部露出なし。転送はローカル mock のみ |
| C1 セッション | `app/src-tauri/src/**` の実装（共有IPC DTOは統合担当）、`crates/osc-io/**`。段階0の各ポートの fake を使い A/B/C2 を待たない | START 中 STOP、古い stop の新セッションへの遅着、復元再試行と dismiss、設定の破損・原子保存、暗転跨ぎ、30秒境界の自動復帰、スリープ復帰。Windows では配信中のスリープ抑止を持ち停止時に解放。既存 OSC `/hue2/*` の受信 fixture を保つ |
| C2 演出 | `crates/effects/**`、`crates/palette/**`、`crates/genre/**`。段階0のポートと f32 フレーム | 8場面と独立した色、即時／拍／小節／取消、フリーズ後の明度と暗転、白 TTL、保護履歴を仮想時計で試験。120/128/174 BPM の四つ打ちで全キックを識別でき、高速帯では拍間引き。灯具別と平均の赤／一般、交互チェイス、連打、低輝度の連続階調、暗転優先を assert |
| D UI | `app/src/**` の製品画面（共有IPC DTOは統合担当）、`app/vite.config.ts`、UI テスト。段階0 fixture と採用案に依存。未決時はモック状態と共通部品を先行 | P0-D1 全操作、両案のデータ、入力詳細、位置編集・識別、配信未確認、複数障害、暗転、失焦、保存失敗と再試行、旧ポーリング廃止を確認。既存の連打防止と保存エラー表示を維持。1440×900／834×1112、キーボード、200%ズーム、動き低減を mock で確認 |

### 段階2 — 結線と本番前の確認

統合担当と C1 が接続点 `app/src-tauri/src/adapters/`、IPC 登録、集約設定、ロックファイル、README とランチャーの手順を所有する。段階1を C2 → A → B → D の順に統合し、各点で mock の START/STOP と暗転を再検証する。README の固定絶対パスを相対・公式手順に直し、`pw.hue2.app` と `/hue2/*` は維持。

- **模擬の合格。** 既定出力0、キュー有界、ビルド・型・単体／統合テスト。障害注入で多重開始、STOP、30秒復帰、別対象での再アーム、状態復元、失焦、鍵/設定移行を端から端まで検証。仮想4時間相当のシナリオ試験。実時間30分を統合判定に使い、実時間4時間は初回本番前に1回。経過時間、キュー深さ、欠落、RSS、終了後のタスク数を記録する。
- **計測。** 暗転は Rust 受付から模擬 Sink が黒を受け取るまで p95 ≤50 ms。合成入力到着から模擬 Sink 到着は p95 ≤100 ms を初期目標に p50/p95/p99 を記録。物理遅延は別途音と灯具を同時観測する。npm の重大・高リスク項目を調査して更新・再監査。固定依存で Windows 起動と NSIS を再現する。
- **オーナーの合格。** 公式 Hue 仕様を取得できたらレート、色、TLS、位置座標・チャネル対応・復元挙動を確認し、実機灯具を選んで入力、1灯照合、安全モード、ストリーム断、停止復元、物理停止手段をリハーサル。ここまでの作業者は実機へ接続・探索・認証しない。

### 段階3 — P1

1. **D と C1、MIDI。** D は `crates/control-input/**` と演奏・準備画面、C1 は Tauri の操作アダプター。段階2の同じ reducer を使い、fake MIDI の Note/CC、学習の期限・競合、断線時に保持解放を確認。Link の条件が判明したら次に A が任意 feature の外部クロックを実装し、舞台上の回復は既存 BeatClock で検証する。
2. **C2 と D、シーン編集と役割。** C2 は `crates/effects/**` と `crates/palette/**`、D は編集 UI。保存と再起動後の8パッド割当、役割ごとのフレーム、削除済みシーンの予約取消を fixture と mock で確認。
3. **C2 と C1、許可ストロボ。** C2 は governor と発光、C1 は保持アクション、D は設定表示。設定の明示同意、4回/秒・5秒、750 ms 消失、異常時の解除、標準予算への復帰を仮想時計で検証する。
4. **A と C2、展開検出。** A は `crates/analysis/**`、C2 は演出の連動。ラベル付き合成トラックで build/drop/break、誤発火、信頼度低下と手動の優先を確認。多チャンネル UI は必要機材の情報が揃い次第 D が実装する。

## 独立レビューへの回答

- **R1 採用。** 128 BPM は毎秒約2.13回。旧2回合算を変更し、既定の `strobe_on_peaks: true` と20 ms反転を最初に遮断（`effects/src/lib.rs:100,266–269,357,379–384`）。B案の固定340 ms間隔は**採用しない**。174 BPMの保持余裕が約5 msしかなく、ジッターで正常な拍を落とす。往復窓のカウントを使う。
- **R2 採用。** 帯域パルスとチェイス中心（`effects/src/lib.rs:261–309`）に8シーン・独立色を追加。4時間、詳細計測、npm監査は段階2。
- **R3 採用。** 保存中のドラッグと手動閾値の再計算を確認（`app/src/App.tsx:257,496,594`）。上記 IPC の設定、購読、復元、Bridge、拍、色、MIDI、状態に反映。
- **R4 採用。** 共有型とアプリ依存の重なりを確認（`Cargo.toml:1–15`、`app/src-tauri/Cargo.toml`）。段階0を全員の分岐元にし、C1/C2 を分け、UI所有を一本化。
- **R5 採用。** Git で main の直系と7ファイル差分を確認し取り込み済み。旧 status poll（`app/src/App.tsx:454`）と NSIS release（`app/package.json:6–13`）を明記。
- **R6 採用。** CPAL の WASAPI process_input と DeviceTrait、現行ログのみと強度の更新依存を確認（`audio-capture/src/lib.rs:131`、`engine.rs:374`）。silent と lost を分離。
- **R7 採用。** 現行出力はBPM推定で拍位相なし（`engine.rs:356–379`）。32小節保持、定常誤差・位相基準、手動固定を定義。
- **R8 採用。** UDP send のみの現行（`engine.rs:453–458`）に有界 CLIP 監視と同一対象回復を追加。A案の一律手動による復帰は**採用しない**。オーナー指定の30秒条件を優先する。公式 status と REST 上限の厳密な値は未確認。
- **R9 採用。** 既存暗転は running/busy に依存（`app/src/App.tsx:1031`）。全体ラッチ、停止、グローバルは暗転のみ、解除の ID 検証を定義。
- **R10 採用。** TLS 検証無効化、設定への鍵保存、CLI ヘッダー表示を確認（`hue-client/src/lib.rs:81–87`、`config.rs:55–74,91–99`、`diag/src/main.rs:25–38,77–87`）。指紋確認と鍵移行を段階1 B の条件にする。CA と証明書形式は未確認。
- **R11 採用。** `Color::scaled` の切り捨てと8→16 bit 展開を確認（`core-types/src/lib.rs:220–227`、`hue-stream/src/lib.rs:57–61`）。線形 f32 を先に固定。
- **R12 採用。** 現在は全入力チャンネルを平均する（`audio-capture/src/lib.rs:141–144`）。契約と選択実装をP0、機材別 UI を条件付き P1。
- **R13 採用。** エリアの失敗が UI に届かない、開始中 STOP が登録前、旧停止が遅着、破損設定上書きの経路を確認（`engine.rs:202–225,466–471`、`lib.rs:252–273`、`config.rs:80–96`）。スリープ抑止・復帰も統合試験へ。破損設定の即時コピーは**採用しない**。秘密を含むか判定不能なファイルを複製せず保全する。
- **R14 採用。** 仮想と実時間を分割し、暗転計測区間を固定。現行起動の保存済みエリア取得（`app/src/App.tsx:379–395`）があるため隔離。
- **R15 採用。** Link の同期機能・GPL条件を区別し、条件付き P1 と任意 feature を明記。私用の導入までライセンスを理由に保留する判断は取り消す。 [Ableton Link ライセンス](https://github.com/Ableton/link/blob/master/LICENSE.md) · [rusty_link](https://crates.io/crates/rusty_link)

## オーナー待ちと暫定値

- UI A／B の選択待ち。契約・模擬土台・5担当の非レイアウト作業は着手可。入力は Windows 共有モードの既定出力、対象は sim。実機は明示選択した1 Bridge・1 エリア・10灯以下。
- DJ ソフトと版、ASIO/IF/ミキサーの型番、チャンネル経路、MIDI、既存 OSC、Link と配布方針。既定は先頭2入力、4/4、手動小節頭、遅延0 ms、MIDI／グローバルキー無効。
- Bridge ファーム、灯具と部屋、点滅の許容値、物理停止手段、開発者ポータルの公式仕様。既定は標準3回、ストロボ無効、最大明度30%、終了時に開始前状態へ復元、同一対象の回復は30秒。色変換、実効更新速度、CLI/DTLS 互換、REST status と復元速度は実機・公式資料で最終確認する。
