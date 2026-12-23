# Store へ出す手順（Mac）

Windows 用の exe だけは GitHub Actions が作る。MSIX の作成とアップロードは Mac で行う。

1. **製品名を予約する（最初の1回）。** Partner Center で「Perch」を予約し、「製品 ID」の画面にある3つの値を `packaging/msix/identity.json` に写す。いま入っている値は、試すための仮のもの。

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
6. **権限の理由を書く。** `runFullTrust` は制限付きの機能なので、申請画面（Submission options）で理由を求められる。説明の例:

   > デスクトップアプリとして動き、`wsl.exe` を起動して WSL 上の開発ツールの状態を受け取り、タスクバーの横に表示するために使います。WSL への導入は、利用者が設定画面で操作した時だけ行います。

7. **製品の説明に書く。** 「Perch を削除する前に、設定画面の『取り除く』を押してください。削除した後は、WSL で `~/.local/share/perch/perch remove` を実行すると元に戻ります。」

最初は「限定公開」で出す。一度一般公開で出すと、後から限定公開には変えられない。
