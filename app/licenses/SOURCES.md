# WebView2 同梱表示の出所

webview2-com と webview2-com-sys 0.38.2 の [MIT 本文](https://github.com/wravery/webview2-rs/blob/b74dc5e2b394044bea5191052868ce7a106c202c/LICENSE) と、webview2-com-macros 0.8.1 の [MIT 本文](https://github.com/wravery/webview2-rs/blob/dffa41a8a46d3f5565eefbff2de57d38d399f158/LICENSE) は同じです。各 crate の .cargo_vcs_info.json が指すリビジョンから取得しました。

webview2-com-sys の CHANGELOG にある [Microsoft.Web.WebView2 1.0.3650.58](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3650.58) の [公式パッケージ](https://api.nuget.org/v3-flatcontainer/microsoft.web.webview2/1.0.3650.58/microsoft.web.webview2.1.0.3650.58.nupkg) から LICENSE.txt と NOTICE.txt を取得しました。build/native/x64/WebView2LoaderStatic.lib は crate の x64 版と同一です。バイナリはこのディレクトリに含めません。

|対象|SHA-256|
|---|---|
|webview2-rs-MIT.txt|0dcf41516e608bbcb6cdc5229feb7b86fe4a643b85e7df251133c93408fdac73|
|Microsoft.Web.WebView2.1.0.3650.58.nupkg|911a472128c82ac8baa0c486c23342cc9dd6e7dc50d754e676726642ca065c60|
|WebView2-SDK-LICENSE.txt|0af8f1b807512aae39c2ac1aa4d0cae65cabecb6fd554b8439a5162a0d6eca55|
|WebView2-SDK-NOTICE.txt|106423785c5b7eba0a8e61d1837f2132e9c828e20ad530f565d981c1df60dd90|
|WebView2LoaderStatic.lib|0659b741bde6348d4c4a6ec4ceb9af50e3d0048ed9cd3c8659bccbb61fde55ee|
