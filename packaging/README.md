# Store へ出す手順（Mac）

Windows 用の exe だけは GitHub Actions が作る。MSIX の作成とアップロードは Mac で行う。

1. **登録して製品名を予約する（最初の1回）。** [storedeveloper.microsoft.com](https://storedeveloper.microsoft.com) から個人の開発者として登録する。ここから入れば無料で、本人確認の書類と顔写真が要る。続いて Partner Center で「Perch」を予約し、「製品 ID」の画面にある3つの値を `packaging/msix/identity.json` に写す。いま入っている値は、試すための仮のもの。

   | identity.json | Partner Center の表示 |
   | --- | --- |
   | `name` | Package/Identity/Name |
   | `publisher` | Package/Identity/Publisher |
   | `publisher_name` | Package/Properties/PublisherDisplayName |

2. **版を上げる。** `Cargo.toml` の `version`。Store は、前より大きい版だけを受け付ける。
3. **Push して CI の合格を待ち、exe を受け取って MSIX を作る。**

   ```sh
   gh run download <CI の番号> -R sasuke-pk10/Perch -n Perch-windows-x64 -D dist/windows
   python3 packaging/msix/build.py dist/windows dist/Perch.msix
   ```

4. **ハッシュを見比べる。** 表示された SHA-256 が、同じ CI の `msix` ジョブの表示と同じなら、Windows への導入を確かめたものと同じ中身。
5. **アップロードする。** Partner Center の申請画面の「パッケージ」に `dist/Perch.msix` を入れる。署名は Store が行う。
6. **ほかの欄を写す。** 説明、権限の理由、審査する人への説明などは [store/listing.md](store/listing.md)、プライバシーポリシーは [store/privacy.md](store/privacy.md) にある。画像は次で受け取る。

   ```sh
   gh run download <CI の番号> -R sasuke-pk10/Perch -n store -D dist/store
   ```

最初は「限定公開」で出す。一度一般公開で出すと、後から限定公開には変えられない。
