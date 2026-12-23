import type { AgentMessage, UiMessage } from '../inbox/protocol';

export interface LinkHandlers {
  message: (message: AgentMessage) => void;
  lost: () => void;
}

export interface Link {
  /** 接続すると最初に snapshot が届く。戻り値で購読をやめる。 */
  listen(handlers: LinkHandlers): () => void;
  send(message: UiMessage): void;
}
