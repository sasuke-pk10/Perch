/** 鳥の居場所。タスクバーの中か、その上の縁。 */
export type Seat = 'bar' | 'edge';

/** `room` は、帯の右端から隣のアイコンまでの幅。読めなければ null。 */
export function seatFor(room: number | null, width: number): Seat {
  return room !== null && width <= room ? 'bar' : 'edge';
}
