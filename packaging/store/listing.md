# Store に入力する内容

Partner Center の画面ごとに、そのまま写せる形で置く。

## 価格と提供

| 項目 | 値 |
| --- | --- |
| 表示範囲 | 一般公開（Public audience） |
| 価格 | 無料 |
| 市場 | 日本 |

## プロパティ

| 項目 | 値 |
| --- | --- |
| カテゴリ | 開発者ツール（下位分類は Utilities） |
| 個人情報を扱うか | はい（この PC の中だけで扱う。デスクトップアプリは方針の提示が必須） |
| プライバシーポリシー | https://github.com/sasuke-pk10/Perch/blob/main/packaging/store/privacy.md |
| Web サイト | https://github.com/sasuke-pk10/Perch |
| サポート | https://github.com/sasuke-pk10/Perch/issues |
| OneDrive への自動バックアップ | 許可しない（プライバシーポリシーの「この PC の中だけ」に合わせる） |

## 年齢区分

質問票には、暴力・性的な内容・賭け事・利用者どうしのやり取り・位置情報の共有・購入のいずれも「なし」と答える。

## 説明（日本語）

複数の AI コーディングエージェントを同時に動かしていると、質問で止まっていることや、終わったことに気づきにくくなります。Perchlet は、その知らせをタスクバーの端に溜めて、窓を切り替えずに答えられるようにします。

タスクバーの端に、動いているエージェントの数だけ鳥が止まります。質問や承認待ち、完了があると、短い鳴き声と表示で知らせます。知らせは流れて消えず、答えるまで残ります。

カーソルを乗せると一覧が開き、選択肢を押すか、文章を書いて返答できます。長い計画は大きく開いて読み、承認するか、直してほしい点を添えて差し戻せます。

いつもどおりのコマンドで起動するだけで使えます。

【必要なもの】
・Windows 11（x64）と WSL 2
・WSL で動く、次のいずれかのエージェント: Claude Code、Codex、Antigravity CLI、Kiro CLI
エージェントは含まれません。それぞれの利用契約が別に必要です。

【はじめに】
最初に開く設定画面で、使っている WSL の「入れる」を押し、端末を開き直してください。

【削除する前に】
設定画面の「取り除く」を押してから、Perchlet を削除してください。先に削除した場合は、WSL で ~/.local/share/perch/perch remove を実行すると元に戻ります。

Perchlet は個人が開発したアプリで、各エージェントの提供元とは関係ありません。

## 機能（1行ずつ入れる）

- 質問・承認待ち・完了を、答えるまでタスクバーの端に溜める
- 選択肢でも文章でも、その場で返答できる
- 長い計画を大きく開いて読み、承認や差し戻しができる
- エージェントを動かしている窓へ移動できる
- サブエージェントの完了では知らせず、メインの知らせだけに絞る
- 情報を開発者へ送らない

## 検索用の語

AI エージェント / ターミナル / WSL2 / 通知 / 開発 / タスクバー通知

## 画像

`dist/store/` に置く。CI の `store` から受け取る（1366×768 以上の PNG）。エージェントは代役で、画面は本物の Perchlet。

## 審査する人への説明（英語）

Partner Center の欄は、手順2のコマンドを含む文を保存できない（403）。欄にはコマンドを省いた文を入れ、手順2はこのページへ案内した。

> Perchlet is a companion for command-line AI coding agents that run inside WSL 2. It needs WSL 2 with a Linux distribution (for example `wsl --install Ubuntu`).
>
> To test without an agent account:
> 1. Start Perchlet. The settings window opens. Click 「入れる」 (Install) next to the distribution.
> 2. Open a new WSL terminal and run:
>    `mkdir -p ~/bin && curl -fsSL https://raw.githubusercontent.com/sasuke-pk10/Perch/main/crates/perch-agent/tests/fake-claude.py -o ~/bin/claude && chmod +x ~/bin/claude && export PATH=~/bin:$PATH && claude`
> 3. A bird appears at the right end of the taskbar. Type `ask` and press Enter in the terminal. Hover over the bird and choose an answer; it is delivered to the terminal. `plan` shows a plan to approve. Press Ctrl+C to quit.
> 4. To undo step 2, delete `~/bin/claude`. To undo step 1, click 「取り除く」 (Remove) in the settings window.
>
> The script in step 2 is a small stand-in for an agent, used by our own tests. It only draws text and calls Perchlet.
>
> runFullTrust: Perchlet is a desktop app. It starts `wsl.exe` to receive the state of the tools running in WSL and shows it next to the taskbar. It changes files in WSL only when the user clicks the install or remove button in the settings window.
