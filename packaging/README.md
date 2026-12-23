# Store へ出す手順（Mac）

製品名は「Perchlet」。`perch` コマンド、`Perch.exe`、リポジトリの名前は、内部のものとして変えない。

Windows 用の exe だけは GitHub Actions が作る。MSIX の作成とアップロードは Mac で行う。

1. **登録して製品名を予約する（最初の1回）。** [storedeveloper.microsoft.com](https://storedeveloper.microsoft.com) から個人の開発者として登録する。ここから入れば無料で、本人確認の書類と顔写真が要る。続いて Partner Center で「Perchlet」を予約し、「製品 ID」の画面にある3つの値を `packaging/msix/identity.json` に写す（2026-12-24 に済み）。

   | identity.json | Partner Center の表示 |
   | --- | --- |
   | `name` | Package/Identity/Name |
   | `publisher` | Package/Identity/Publisher |
   | `publisher_name` | Package/Properties/PublisherDisplayName |

2. **版を上げる。** `Cargo.toml` の `version`。Store は、前より大きい版だけを受け付ける。公式資料には先頭を 0 にできないとあるが、実際には 0.x も通る（LiltSpace が 0.3.0 で公開中）。
3. **Push して CI の合格を待ち、exe を受け取って MSIX を作る。**

   ```sh
   gh run download <CI の番号> -R sasuke-pk10/Perch -n Perch-windows-x64 -D dist/windows
   python3 packaging/msix/build.py dist/windows dist
   ```

   `dist/Perchlet-v<版>-store-x64.msix` ができる。前の版は消さずに残す。

4. **ハッシュを見比べる。** 表示された SHA-256 が、同じ CI の `msix` ジョブの表示と同じなら、Windows への導入を確かめたものと同じ中身。
5. **アップロードする。** Partner Center の申請画面の「パッケージ」に `dist/Perchlet-v<版>-store-x64.msix` を入れる。署名は Store が行う。
6. **ほかの欄を写す。** 説明、権限の理由、審査する人への説明などは [store/listing.md](store/listing.md)、プライバシーポリシーは [store/privacy.md](store/privacy.md) にある。画像は次で受け取る。

   ```sh
   gh run download <CI の番号> -R sasuke-pk10/Perch -n store -D dist/store
   ```

最初から一般公開で出す（2026-12-24 に決定）。後から限定公開には変えられない。
