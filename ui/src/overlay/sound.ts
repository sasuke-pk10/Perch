import { needsAnswer } from '../inbox/inbox';
import type { ItemKind } from '../inbox/protocol';

let context: AudioContext | undefined;

function note(at: number, from: number, to: number, length: number, volume: number, type: OscillatorType) {
  const audio = context!;
  const tone = audio.createOscillator();
  const gain = audio.createGain();
  const start = audio.currentTime + at;
  tone.type = type;
  tone.frequency.setValueAtTime(from, start);
  tone.frequency.exponentialRampToValueAtTime(to, start + length);
  gain.gain.setValueAtTime(0.0001, start);
  gain.gain.exponentialRampToValueAtTime(Math.max(volume, 0.0002), start + 0.008);
  gain.gain.exponentialRampToValueAtTime(0.0001, start + length);
  tone.connect(gain).connect(audio.destination);
  tone.start(start);
  tone.stop(start + length + 0.02);
}

/** 返答待ちは語尾の上がる二声、完了は同じ声でド・ミ・ソと駆け上がって伸ばす三声、エラーは低い二打。volume は 0〜1。 */
export function chirp(kind: ItemKind, volume: number) {
  if (volume <= 0) return;
  context ??= new AudioContext();
  void context.resume();
  const level = volume * 0.7;
  if (needsAnswer(kind)) {
    note(0, 1750, 2350, 0.09, level * 0.8, 'sine');
    note(0.13, 2050, 2900, 0.13, level * 0.8, 'sine');
  } else if (kind === 'done') {
    note(0, 1850, 2093, 0.08, level * 0.7, 'sine');
    note(0.1, 2350, 2637, 0.08, level * 0.7, 'sine');
    hold(0.2, 2800, 3136, 0.38, level * 0.65);
  } else {
    note(0, 330, 230, 0.13, level, 'triangle');
    note(0.18, 330, 200, 0.2, level, 'triangle');
  }
}

/** 鳥らしいしゃくり上げで入り、決まった高さに落ち着いて消える声。 */
function hold(at: number, from: number, pitch: number, length: number, volume: number) {
  const audio = context!;
  const start = audio.currentTime + at;
  const tone = audio.createOscillator();
  const gain = audio.createGain();
  tone.frequency.setValueAtTime(from, start);
  tone.frequency.exponentialRampToValueAtTime(pitch, start + 0.05);
  gain.gain.setValueAtTime(0.0001, start);
  gain.gain.exponentialRampToValueAtTime(Math.max(volume, 0.0002), start + 0.012);
  gain.gain.exponentialRampToValueAtTime(0.0001, start + length);
  tone.connect(gain).connect(audio.destination);
  tone.start(start);
  tone.stop(start + length + 0.02);
}
