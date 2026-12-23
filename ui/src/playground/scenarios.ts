import type { Item, Session } from '../inbox/protocol';

type WithoutIds<T> = T extends unknown ? Omit<T, 'id' | 'sessionId' | 'createdAt'> : never;

export interface Scenario {
  label: string;
  sessionId: string;
  minutesAgo?: number;
  item: WithoutIds<Item>;
}

export const firstSessions: Session[] = [
  { id: 's1', cli: 'claude', project: 'perch', cwd: '~/dev/perch', activity: 'working' },
  { id: 's2', cli: 'claude', project: 'invoice-api', cwd: '~/work/invoice-api', activity: 'working' },
  { id: 's3', cli: 'antigravity', project: 'docs-site', cwd: '~/work/docs-site', activity: 'working' },
  { id: 's4', cli: 'codex', project: '帳票バッチ', cwd: '~/work/report-batch', activity: 'idle' },
];

const plan = `# 計画: 請求書 API のページ分割

一覧の取得が件数に比例して遅くなっているため、カーソル方式のページ分割へ切り替えます。

## 変わること

- \`GET /invoices\` は既定で 50 件ずつ返す
- 続きは \`next_cursor\` を渡して取得する
- 既存の \`page\` 指定は 1 リリースの間だけ残す

## 採用と棄却

| 案 | 判断 | 理由 |
| --- | --- | --- |
| カーソル方式 | 採用 | 途中で追加や削除があっても重複や抜けが出ない |
| オフセット方式 | 棄却 | 後ろのページほど遅い |
| 全件キャッシュ | 棄却 | 権限ごとに結果が変わり、破棄の条件が複雑になる |

## 進め方

1. 並び順を \`issued_at, id\` に固定し、複合インデックスを追加する
2. カーソルの生成と検証を \`src/pagination/\` に置く
3. 一覧 API を切り替え、旧指定の警告をログへ出す
4. 画面側の「もっと見る」を新しい形へ合わせる

\`\`\`sql
CREATE INDEX CONCURRENTLY idx_invoices_issued
  ON invoices (issued_at DESC, id DESC);
\`\`\`

## 確認が要る点

インデックスの追加は本番で数分かかる見込みです。書き込みは止まりませんが、負荷の低い時間帯に行う前提です。

## 完了の確認

- 1 万件のデータで、最後のページまで 1 回あたり 100ms 以内に返る
- 取得の途中で請求書を追加しても、重複と抜けがない
- 旧指定で呼ぶと、同じ結果と警告が得られる
`;

export const scenarios: Scenario[] = [
  {
    label: '質問（1つ選ぶ）',
    sessionId: 's1',
    item: {
      kind: 'question',
      summary: '設定ファイルの置き場所はどちらにしますか？',
      replyable: true,
      questions: [
        {
          header: '保存先',
          text: '設定ファイルの置き場所はどちらにしますか？',
          multiSelect: false,
          options: [
            { label: 'アプリ専用のフォルダー', description: 'アンインストールで一緒に消える' },
            { label: 'ホームフォルダー', description: 'ほかの PC へ持ち運びやすい' },
          ],
        },
      ],
    },
  },
  {
    label: '質問（複数）',
    sessionId: 's2',
    item: {
      kind: 'question',
      summary: '着手前に2点確認させてください',
      replyable: true,
      questions: [
        {
          header: '対象',
          text: 'どの環境へ反映しますか？（複数可）',
          multiSelect: true,
          options: [{ label: '開発' }, { label: 'ステージング' }, { label: '本番' }],
        },
        {
          header: '移行',
          text: '古い形式のデータはどう扱いますか？',
          multiSelect: false,
          options: [{ label: '読み込み時に変換' }, { label: '一括で移行' }],
        },
      ],
    },
  },
  {
    label: 'コマンドの承認',
    sessionId: 's1',
    minutesAgo: 2,
    item: {
      kind: 'approval',
      summary: '依存パッケージを追加しようとしています',
      replyable: true,
      tool: 'Bash',
      command: 'npm install --save-dev vitest@^4.1.11 @sveltejs/vite-plugin-svelte@^5 && npm test -- --reporter=verbose',
    },
  },
  {
    label: '長い計画',
    sessionId: 's2',
    minutesAgo: 7,
    item: {
      kind: 'plan',
      summary: '請求書 API のページ分割をカーソル方式へ切り替える計画です。4つの手順で進めます。',
      replyable: true,
      body: { type: 'markdown', text: plan },
    },
  },
  {
    label: '画面の写し（入力待ち）',
    sessionId: 's3',
    item: {
      kind: 'waiting',
      summary: '端末で入力を待っています',
      replyable: true,
      body: {
        type: 'screen',
        rows: [
          'Allow this command to run?',
          '',
          '  npm run build -- --clean',
          '',
          '> 1. Yes, once',
          '  2. Yes, always for this project',
          '  3. No, tell the agent what to change',
        ],
      },
    },
  },
  {
    label: '完了',
    sessionId: 's4',
    item: {
      kind: 'done',
      summary: '月次帳票の集計を並列化しました。42件のテストがすべて通っています。',
      replyable: true,
      body: {
        type: 'markdown',
        text: '月次帳票の集計を並列化しました。\n\n- 変更: `batch/aggregate.py`、`batch/worker.py`\n- テスト: 42件すべて成功\n\nワーカー数は既定で4です。`REPORT_WORKERS` で変えられます。',
      },
    },
  },
  {
    label: 'エラー停止',
    sessionId: 's3',
    item: {
      kind: 'error',
      summary: 'API の利用上限に達して停止しました。',
      replyable: true,
    },
  },
  {
    label: '端末でのみ回答可',
    sessionId: 's4',
    item: {
      kind: 'approval',
      summary: 'ワークスペース外への書き込みを求めています',
      replyable: false,
      tool: 'apply_patch',
      command: '~/.config/report-batch/settings.toml',
    },
  },
  {
    label: '説明つきの承認',
    sessionId: 's2',
    item: {
      kind: 'approval',
      summary: '使われていない生成物を消そうとしています',
      replyable: true,
      tool: 'Bash',
      command: 'rm -rf ./dist ./coverage',
      body: {
        type: 'markdown',
        text: '古い生成物が残っていると、比較の結果がずれます。\n\n- `dist/`: 前回のビルド結果\n- `coverage/`: 前回のテストの記録\n\nどちらも次の実行で作り直されます。',
      },
    },
  },
  {
    label: '説明つきの質問',
    sessionId: 's1',
    item: {
      kind: 'question',
      summary: 'どちらの案で進めますか？',
      replyable: true,
      body: {
        type: 'markdown',
        text: '## 調べた結果\n\n設定の読み込みは起動時の 1 回だけでした。\n\n- **案 A**: 変更を監視して自動で読み直す\n- **案 B**: 再起動を求める\n\n参考: [Svelte の文書](https://svelte.dev/docs)',
      },
      questions: [
        {
          header: '方式',
          text: 'どちらの案で進めますか？',
          multiSelect: false,
          options: [{ label: '案 A: 自動で読み直す' }, { label: '案 B: 再起動を求める' }],
        },
      ],
    },
  },
];
