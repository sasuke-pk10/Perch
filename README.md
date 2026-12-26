<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/logo-dark.png">
    <img src="docs/images/logo-light.png" width="560" alt="Perchlet。AI エージェントの質問と承認に、タスクバーの端で答える。">
  </picture>
</h1>

Perchlet は、WSL で動かしている AI コーディングエージェントの質問・承認待ち・完了を、Windows のタスクバーの端に溜めておくアプリです。窓を切り替えずに、その場で答えられます。Claude Code、Codex、Antigravity CLI、Kiro CLI に対応しています。

<p align="center">
  <img src="docs/images/demo.gif" width="720" alt="タスクバーの右端に鳥が3羽とまる。質問が届くと「web-shop 質問」と伸びて知らせ、開いた一覧で選択肢を押して答える。鳥を下へ払うと引っ込み、完了の知らせで顔を出す。">
</p>

> [!NOTE]
> 開発中のため、まだ配布していません。公開の方法と時期は検討しています。

## できること

### 止まっているエージェントに気づく

エージェントを起動すると鳥が飛んで来て、タスクバーの端にとまります。質問や承認待ち、完了があると、鳴き声と表示で知らせます。知らせは流れて消えず、答えるか片付けるまで残ります。エージェントが1つも動いていない間は、何も表示しません。

サブエージェントの完了では知らせません。サブエージェントが承認を待っている時だけ、印を付けて知らせます。

### その場で答える

<img src="docs/images/question.png" width="560" alt="一覧で web-shop の質問を開き、選択肢と自由記述の欄が出ている">

カーソルを乗せると一覧が開きます。選択肢を押すか、文章を書いて送ると、動いている端末へ届きます。端末で続きをしたい時は「ターミナルへ移動」で窓を前に出せます。

### 長い計画を読んで決める

<img src="docs/images/plan.png" width="820" alt="計画を大きく開き、承認と差し戻しのボタンが出ている">

計画や長い文章は大きく開いて読めます。そのまま承認するか、直してほしい点を書いて差し戻せます。

### 作業の邪魔をしない

<img src="docs/images/roost.png" width="640" alt="タスクバーに空きがある時は時計の左に、空きがない時はタスクバーの上に鳥がとまっている">

- アプリのアイコンを隠しません。タスクバーに空きがなければ、鳥はタスクバーの上の縁にとまります。
- モニターが複数ある時は、作業しているモニターだけに出ます（Windows の設定で、すべてのモニターにタスクバーを出している時）。いつもメインのモニターに出すこともできます。
- 全画面の間は隠れます。その間に届いた知らせは、終わった時に残っていれば知らせます。空いているモニターがあれば、そちらで知らせます。
- 鳥をつまんで下へ払うと引っ込み、頭だけがのぞきます。知らせが届くと3秒ほど飛び出して、また引っ込みます。引っ込んでいる間、溜まっている件数は見えません。頭を押すと戻ります。

設定で、鳥を小さな丸に変えたり、音を消したりできます。

<sub>質問と計画の画面は、Windows で動かした Perchlet です。動画と、鳥がとまる場所の図は、同じ画面の部品をタスクバーを模したページで動かして撮りました。どちらも、エージェントには代役を使っています。</sub>

## 使い方

Windows 11（x64）と WSL 2 が必要です。エージェントは含まれないので、それぞれの利用契約が別に要ります。

1. Perchlet を起動すると、設定画面が開きます。使っている WSL の「入れる」を押します。
2. WSL の端末を開き直します。
3. いつものコマンド（`claude`、`codex`、`agy`、`kiro-cli`）でエージェントを起動します。

設定は、通知領域のアイコンから開けます。見当たらない時は「∧」の中にあります。Perchlet をもう一度起動しても開きます。

### エージェントごとの準備

| エージェント | 手順3のほかに必要なこと |
| --- | --- |
| Claude Code | なし |
| Codex | 起動時に出る Hook の確認画面で `perch hook` を認めると、完了も届きます（0.163 以降） |
| Antigravity CLI | 設定画面の「質問と完了も知らせる」で登録します |
| Kiro CLI | 3.4.0 以降。設定画面の「質問と完了も知らせる」で登録します |

登録する前に、設定ファイルのどこへ何を書き足すかを画面で確かめられます。

### Perchlet を通さずに起動する

```sh
PERCH_OFF=1 claude
```

### 削除する

**先に設定画面の「取り除く」を押してから**、Windows の設定で Perchlet を削除してください。WSL に入れたものと、シェルの設定に足した行が元に戻ります。

先に削除してしまった時は、WSL で次を実行します。

```sh
~/.local/share/perch/perch remove
```

## 情報の扱い

利用者の情報を、開発者や第三者へ送りません。利用状況の計測も広告もありません。詳しくは[プライバシーポリシー](packaging/store/privacy.md)にあります。

## 仕組み

```text
[WSL]      端末 ⇄ perch wrap ⇄ claude / codex / agy / kiro-cli
                     ↑ perch hook（知らせるだけで、判断は返さない）
                     │
                perch bridge
                     │ wsl.exe の標準入出力
[Windows]  Perchlet（タスクバーの端、一覧、計画の画面）
```

`perch wrap` が端末とエージェントの間に入り、画面と入力を中継します。返答は、端末で打った時と同じようにエージェントへ届きます。ネットワークのポートは開きません。準備に失敗した時は、エージェントをそのまま起動します。

コマンドの名前は、開発中の名前の `perch` のままです。設計の詳細は [docs/plan.md](docs/plan.md) にあります。

## 開発

Rust と Node.js 22 を使います。画面は、Windows がなくてもブラウザーで動かせます。

```sh
cd ui
npm ci
npm run dev
```

| 場所 | 中身 |
| --- | --- |
| `ui/` | 画面（Svelte + TypeScript） |
| `app/` | Windows アプリの本体（Tauri v2） |
| `crates/perch-agent/` | WSL 側で動く `perch` コマンド |
| `crates/perch-platform/` | WSL との接続と、Windows 固有の処理 |
| `crates/perch-proto/` | 両者の間の通信の型 |
| `packaging/` | MSIX の梱包と、[Microsoft Store へ出す時の手順](packaging/README.md) |

変更を送る前に、次を通します。Windows 用のビルドと試験は [GitHub Actions](.github/workflows/ci.yml) が行います。

```sh
(cd ui && npm ci && npm run check && npm test && npm run build)
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

---

Perchlet は個人が開発したアプリで、各エージェントの提供元とは関係ありません。
