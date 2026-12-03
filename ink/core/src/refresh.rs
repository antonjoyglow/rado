//! When the e-ink screen gets a full refresh, the flash that clears ghosting, instead of a partial update.

use std::mem::Discriminant;

use crate::model::View;

/// Partial updates of one page before the next redraw of it is a full refresh.
const PARTIALS: u8 = 10;

#[derive(Debug, Default)]
pub struct Refresh {
    /// The screen and page last drawn.
    drawn: Option<(Discriminant<View>, usize)>,
    partials: u8,
}

impl Refresh {
    /// Whether drawing `view` ends in a full refresh: on a new screen or page, and after every 10 partial updates of
    /// the same one.
    pub fn full(&mut self, view: &View) -> bool {
        let page = match view {
            View::Setup { .. } | View::Waiting { .. } => 0,
            View::List(list) => list.page,
            View::Tefter(tefter) => tefter.page,
        };
        let place = (std::mem::discriminant(view), page);
        let full = self.drawn != Some(place) || self.partials >= PARTIALS;
        self.drawn = Some(place);
        self.partials = if full { 0 } else { self.partials + 1 };
        full
    }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;

    fn waiting(text: &str) -> View {
        View::Waiting { text: text.into() }
    }

    #[test]
    fn full_firstDrawAndScreenChange_areFull_redrawsOfTheSamePageArePartial() {
        let mut refresh = Refresh::default();
        assert!(refresh.full(&waiting("a")));
        assert!(!refresh.full(&waiting("b")));
        assert!(refresh.full(&View::Setup { problem: "p".into() }));
        assert!(!refresh.full(&View::Setup { problem: "q".into() }));
    }

    #[test]
    fn full_afterEveryTenPartialUpdates() {
        let mut refresh = Refresh::default();
        assert!(refresh.full(&waiting("first")));
        let at: Vec<u32> = (1..=22).filter(|i| refresh.full(&waiting(&i.to_string()))).collect();
        assert_eq!(at, vec![11, 22]);
    }

    #[test]
    fn full_pageChange_isFullAndStartsTheCountAgain() {
        let tefter = |page: usize, progress: &str| {
            View::Tefter(Box::new(crate::model::TefterView {
                date: "Wed 2 Dec".into(),
                progress: progress.into(),
                banners: vec![],
                lines: vec![],
                empty: "",
                page,
                pages: 2,
            }))
        };
        let mut refresh = Refresh::default();
        assert!(refresh.full(&tefter(1, "0 of 2 done")));
        (0..5).for_each(|_| assert!(!refresh.full(&tefter(1, "1 of 2 done"))));
        assert!(refresh.full(&tefter(2, "1 of 2 done")));
        (0..10).for_each(|_| assert!(!refresh.full(&tefter(2, "2 of 2 done"))));
        assert!(refresh.full(&tefter(2, "2 of 2 done")));
    }
}
