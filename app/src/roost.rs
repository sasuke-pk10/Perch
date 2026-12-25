//! どのモニターのタスクバーにとまるかを決める。

use std::time::{Duration, Instant};

use perch_platform::desktop::{Anchor, Rect};

/// 作業する画面が変わってから移るまでの間。見に行く間隔の分だけ延びて、0.5秒ほどになる。
const SETTLE: Duration = Duration::from_millis(400);

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// ここにいる。タスクバーがどこにもない間は None。
    Stay(Option<Anchor>),
    /// 飛び立って、ここへ移る。
    Fly(Anchor),
}

#[derive(Default)]
pub struct Roost {
    at: Option<Rect>,
    /// 移りたいモニターと、そう決まった時刻。
    next: Option<(Rect, Instant)>,
}

impl Roost {
    /// `anchors` はメインのモニターから並べる。`working` は作業しているモニターで、分からなければ None。
    /// `busy` の間は、使っている一覧ごと動いてしまわないよう移らない。
    pub fn step(
        &mut self,
        anchors: &[Anchor],
        working: Option<Rect>,
        busy: bool,
        now: Instant,
    ) -> Step {
        let on = |monitor: Rect| anchors.iter().find(|anchor| anchor.monitor == monitor);
        let Some(goal) = working
            .or(self.at)
            .and_then(on)
            .filter(|anchor| !anchor.covered)
            .or_else(|| anchors.iter().find(|anchor| !anchor.covered))
            .or(anchors.first())
            .copied()
        else {
            return Step::Stay(None);
        };
        let Some(here) = self.at.and_then(on).copied() else {
            *self = Self {
                at: Some(goal.monitor),
                next: None,
            };
            return Step::Stay(Some(goal));
        };
        if here.monitor == goal.monitor {
            self.next = None;
            return Step::Stay(Some(here));
        }
        let since = match self.next {
            Some((monitor, since)) if monitor == goal.monitor => since,
            _ => now,
        };
        self.next = Some((goal.monitor, since));
        if busy || now.duration_since(since) < SETTLE {
            return Step::Stay(Some(here));
        }
        *self = Self {
            at: Some(goal.monitor),
            next: None,
        };
        Step::Fly(goal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(index: i32) -> Rect {
        Rect {
            left: index * 1000,
            top: 0,
            right: (index + 1) * 1000,
            bottom: 800,
        }
    }

    fn anchor(index: i32) -> Anchor {
        let monitor = screen(index);
        Anchor {
            monitor,
            taskbar: Rect {
                top: 752,
                ..monitor
            },
            right: monitor.right - 200,
            room: Some(300),
            dark: false,
            covered: false,
        }
    }

    fn covered(index: i32) -> Anchor {
        Anchor {
            covered: true,
            ..anchor(index)
        }
    }

    /// 何度見に行っても落ち着いた後の、いる場所。
    fn settled(
        roost: &mut Roost,
        anchors: &[Anchor],
        working: Option<Rect>,
        start: Instant,
    ) -> Option<Anchor> {
        roost.step(anchors, working, false, start);
        roost.step(anchors, working, false, start + SETTLE);
        match roost.step(anchors, working, false, start + SETTLE * 2) {
            Step::Stay(anchor) => anchor,
            Step::Fly(_) => panic!("落ち着かない"),
        }
    }

    #[test]
    fn 作業する画面が変わり_しばらく続いたら移る() {
        let (mut roost, start) = (Roost::default(), Instant::now());
        let both = [anchor(0), anchor(1)];
        let at = |millis| start + Duration::from_millis(millis);
        let here = Step::Stay(Some(anchor(0)));
        assert_eq!(roost.step(&both, None, false, at(0)), here);
        assert_eq!(roost.step(&both, Some(screen(1)), false, at(100)), here);
        // 通り過ぎただけなら、数え直す。
        assert_eq!(roost.step(&both, Some(screen(0)), false, at(300)), here);
        assert_eq!(roost.step(&both, Some(screen(1)), false, at(400)), here);
        assert_eq!(roost.step(&both, Some(screen(1)), false, at(700)), here);
        assert_eq!(
            roost.step(&both, Some(screen(1)), false, at(800)),
            Step::Fly(anchor(1))
        );
        // デスクトップや Perch 自身が前にある間は、そのままいる。
        assert_eq!(
            roost.step(&both, None, false, at(5000)),
            Step::Stay(Some(anchor(1)))
        );
    }

    #[test]
    fn 使っている間は移らず_使い終えたら移る() {
        let (mut roost, start) = (Roost::default(), Instant::now());
        let both = [anchor(0), anchor(1)];
        roost.step(&both, None, false, start);
        for seconds in 1..5 {
            assert_eq!(
                roost.step(
                    &both,
                    Some(screen(1)),
                    true,
                    start + Duration::from_secs(seconds)
                ),
                Step::Stay(Some(anchor(0)))
            );
        }
        assert_eq!(
            roost.step(
                &both,
                Some(screen(1)),
                false,
                start + Duration::from_secs(5)
            ),
            Step::Fly(anchor(1))
        );
    }

    #[test]
    fn 全画面の画面を避け_避ける先がなければその画面で隠れる() {
        let start = Instant::now();
        let place = |anchors: &[Anchor], working| {
            settled(&mut Roost::default(), anchors, working, start).map(|anchor| anchor.monitor)
        };
        assert_eq!(
            place(&[anchor(0), covered(1), anchor(2)], Some(screen(1))),
            Some(screen(0))
        );
        assert_eq!(
            place(&[covered(0), covered(1), anchor(2)], Some(screen(1))),
            Some(screen(2))
        );
        assert_eq!(
            settled(&mut Roost::default(), &[covered(0)], Some(screen(0)), start),
            Some(covered(0))
        );
    }

    #[test]
    fn タスクバーのない画面ではメインにいて_外された画面からはすぐ戻る() {
        let (mut roost, start) = (Roost::default(), Instant::now());
        let both = [anchor(0), anchor(1)];
        assert_eq!(
            settled(&mut roost, &both, Some(screen(7)), start),
            Some(anchor(0))
        );
        assert_eq!(
            settled(&mut roost, &both, Some(screen(1)), start),
            Some(anchor(1))
        );
        assert_eq!(
            roost.step(&both[..1], Some(screen(1)), true, start),
            Step::Stay(Some(anchor(0)))
        );
        // Explorer の再起動中は、どこにもない。
        assert_eq!(
            roost.step(&[], Some(screen(1)), false, start),
            Step::Stay(None)
        );
    }
}
