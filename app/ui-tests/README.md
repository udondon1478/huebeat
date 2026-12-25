# huebeat UI試験

`app` で `npm run dev -- --host 127.0.0.1` を実行します。以下のURLは開発サーバーのルートからのパスです。

- `/ui-tests/?check` は演奏操作、`/ui-tests/?scenario=first&check` は初回準備の自動試験を実行します。開発者ツールで `window.huebeatResult` を確認します。
- `/ui-tests/?soak&tick` は毎秒25件のTelemetryを3分間送り、3秒ごとの入力から描画までの時間と、利用できるブラウザではJSヒープのサンプルを記録します。
- 専用のヘッドレスChromeで計測する場合は `node ui-tests/soak.mjs "<Chromeの実行ファイル>" http://127.0.0.1:1420` を実行します。`--retained` を末尾に付けるとGC後のヒープを記録します。
- 本番向けに最適化したUIの計測には `npx vite build --config ui-tests/vite.config.ts --outDir <試験専用の出力先>` と `npx vite preview --config ui-tests/vite.config.ts --outDir <試験専用の出力先> --host 127.0.0.1 --port 1469` を使います。計測コマンドに `http://127.0.0.1:1469 --retained --warm` を渡すと、30秒のウォームアップ後に計測します。
- 撮影用の `scenario` は `normal`、`queued`、`blackout`、`lost`、`recovering`、`silent`、`restore`、`first`、`configured`、`error` です。

試験ページはメモリ内の模擬IPCを使用します。出入りするデータを製品と同じスキーマで検証します。製品ビルドのエントリーポイントは試験ページを読み込みません。
