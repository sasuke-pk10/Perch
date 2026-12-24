import type { AgentMessage, Answer, UiMessage } from '../inbox/protocol';

export interface LinkHandlers {
  message: (message: AgentMessage) => void;
  lost: () => void;
  /** どこかのモニターの帯で答えた。答えた帯自身にも届くことがある。 */
  replied?: (reply: { replyId: string; itemId: string; answer: Answer }) => void;
  /** 続けてつなげない相手の名前と理由。つながると空になる。 */
  unreachable?: (reasons: Record<string, string>) => void;
}

export interface Link {
  /** 接続すると最初に snapshot が届く。戻り値で購読をやめる。 */
  listen(handlers: LinkHandlers): () => void;
  /** 移動先の窓が見つからなかった時だけ false。 */
  send(message: UiMessage): Promise<boolean>;
}
