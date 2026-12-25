# kippa

[English](README.en.md)

Windows の通知領域から、自動スリープやディスプレイの自動消灯を一時的に抑制します。

## ダウンロード

Windows x64 用の ZIP をダウンロードして展開し、`kippa.exe` を起動します。[最新版](https://github.com/mujuko/kippa/releases/latest)

## ビルドと起動

Windows で Rust と MSVC ビルドツールを用意し、リポジトリのルートで実行します。

```powershell
cargo build --release --locked
.\target\release\kippa.exe
```

通知領域でモニターのアイコンをクリックします。アイコンが見当たらない場合は、隠れているインジケーターを開きます。

ビルド済みの Windows x64 版は、成功した GitHub Actions の実行結果から `kippa-windows-x64` をダウンロードし、展開して使えます。[Windows build](https://github.com/mujuko/kippa/actions/workflows/windows.yml)

## 使い方

1. **設定** で **自動スリープを防止** と **ディスプレイの自動消灯を防止** を選びます。画面を表示したまま PC を起動し続けるには、両方をオンにします。
2. **有効期間** で **30分間**、**1時間**、**2時間**、**無期限** のいずれかを選びます。
3. 抑制は **有効にする** / **無効にする** で切り替えます。有効中はアイコンが緑になり、ツールチップに選択した期間が表示されます。

初回起動では、両方の抑制が無期限で有効になります。以降は有効・無効、抑制項目、有効期間、表示言語を復元します。時間指定で有効にした場合は終了時刻も保存し、期限を過ぎていれば無効で起動します。有効中に期間を選び直すと、その時点から計り直します。

表示言語は、初回は Windows の表示言語に合わせて日本語または英語になります。**言語 / Language** から **日本語** と **English** を切り替えられます。

期間満了、**無効にする**、または **終了** で電源要求を解除します。設定で両方をオフにした場合も解除します。

スリープや休止状態から復帰した後、Windows がユーザー操作を検出すると、終了時刻に達していない有効な抑制を再開します。

### ログイン時に自動起動

**設定 → ログイン時に自動起動** をオンにすると、次回の Windows ログイン時に kippa が前回の設定で常駐します。初期状態はオフで、アプリの抑制状態とは別に切り替えられます。自動起動を設定した後で `kippa.exe` を移動した場合は、移動先から起動して自動起動をオンにし直してください。

## Windows の電源管理

kippa は通常のユーザー権限で動作し、Windows の電源管理 API `PowerSetRequest` を使います。手動スリープ、手動ロック、組織のロックポリシーは Windows が処理します。Modern Standby 対応 PC のバッテリー駆動時などは、Windows が電源要求を終了する場合があります。[Microsoft Learn](https://learn.microsoft.com/ja-jp/windows/win32/api/winbase/nf-winbase-powersetrequest)

発行中の電源要求は、管理者権限のターミナルで `powercfg /requests` を実行すると確認できます。

## ライセンス

[MIT ライセンス](LICENSE)
