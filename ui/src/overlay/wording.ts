import { needsAnswer, type Delivery } from '../inbox/inbox';
import type { Answer, Cli, Item, ItemKind, Session } from '../inbox/protocol';

export const cliName: Record<Cli, string> = {
  claude: 'Claude Code',
  antigravity: 'Antigravity',
  codex: 'Codex',
  kiro: 'Kiro',
};

export const kindLabel: Record<ItemKind, string> = {
  question: '質問',
  approval: '承認待ち',
  plan: '計画の確認',
  waiting: '入力待ち',
  done: '完了',
  error: 'エラー停止',
};

/** 何と答えたかを、選んだ選択肢や押したボタンの言葉で示す。 */
export function answerText(item: Item, answer: Answer): string {
  switch (answer.type) {
    case 'text':
      return answer.text;
    case 'key':
      return `[${answer.key}]`;
    case 'decision': {
      const [yes, no] = item.kind === 'plan' ? ['承認', '差し戻し'] : ['許可', '拒否'];
      return (answer.approve ? yes : no) + (answer.feedback ? `: ${answer.feedback}` : '');
    }
    case 'selections':
      return answer.selections
        .map(({ optionIndexes, text }, index) => {
          const options = item.kind === 'question' ? (item.questions[index]?.options ?? []) : [];
          const labels = optionIndexes.map((option) => options[option]?.label ?? '');
          return [...labels, ...(text ? [text] : [])].join('、');
        })
        .join(' / ');
  }
}

export function announcement(items: Item[], projectOf: (item: Item) => string): string {
  const [first] = items;
  if (!first) return '';
  if (items.length > 1) return `${items.length}件届きました`;
  return `${projectOf(first)}  ${kindLabel[first.kind]}`;
}

/** 同じ名前で動いているものがある時だけ添える、見分ける手がかり。 */
export function twinHint(session: Session, all: Session[]): string {
  const twins = all.filter(({ id, project }) => id !== session.id && project === session.project);
  if (twins.length === 0) return '';
  if (!twins.some(({ cwd }) => cwd === session.cwd)) return session.cwd;
  const alike = all.filter(({ project, cwd, cli }) => project === session.project && cwd === session.cwd && cli === session.cli);
  const number = alike.length > 1 ? ` ${alike.findIndex(({ id }) => id === session.id) + 1}` : '';
  return cliName[session.cli] + number;
}

export function elapsed(from: number, now: number): string {
  const minutes = Math.floor((now - from) / 60_000);
  if (minutes < 1) return 'いま';
  if (minutes < 60) return `${minutes}分前`;
  return `${Math.floor(minutes / 60)}時間${minutes % 60}分前`;
}

const plumage = ['#2492a6', '#6f9c34', '#4d78d6', '#d0708d', '#c19a1d', '#7c8794'];

/** PJ ごとの色。名前から決め、同時に動いている別の PJ と重なる時だけ次の色へずらす。 */
export function plumageFor(projects: string[]): Record<string, string> {
  const colors: Record<string, string> = {};
  const used = new Set<number>();
  for (const project of new Set(projects)) {
    let index = [...project].reduce((hash, char) => (hash * 31 + char.codePointAt(0)!) >>> 0, 0) % plumage.length;
    while (used.has(index) && used.size < plumage.length) index = (index + 1) % plumage.length;
    used.add(index);
    colors[project] = plumage[index]!;
  }
  return colors;
}

export function deliveryNote(state: Delivery['state'] | undefined, cli: Cli, kind: ItemKind): string | undefined {
  switch (state) {
    case 'unconfirmed':
      return `送りましたが、${cliName[cli]} が受け取ったか確認できていません。二重に送る前に端末を確かめてください。`;
    case 'draftInTerminal':
      return '端末に書きかけの入力があるため、送っていません。端末側を送信するか消してから、もう一度送ってください。';
    case 'notWritten':
      if (kind === 'waiting') return '端末の画面が変わったため、送っていません。いまの画面を確かめて、もう一度送ってください。';
      if (needsAnswer(kind)) return '端末の画面と照らし合わせられなかったため、送っていません。「ターミナルへ移動」から答えてください。';
      return `${cliName[cli]} が今は入力を受け取れないため、送っていません。1行にまとめて送り直すか、端末で入力してください。`;
  }
}
