/** 質問の番号ごとの書きかけ。質問以外の項目は 0 番だけを使う。 */
export interface Draft {
  texts: Record<number, string>;
  /** 選んだ選択肢の番号。 */
  chosen: Record<number, number[]>;
}

export const emptyDraft: Draft = { texts: {}, chosen: {} };

export const isStarted = (draft: Draft) =>
  Object.values(draft.texts).some((text) => text.trim() !== '') ||
  Object.values(draft.chosen).some((indexes) => indexes.length > 0);
