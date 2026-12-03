//! When the e-ink screen gets a full refresh, the flash that clears ghosting, instead of a partial update.

use crate::model::View;

/// Redraws of one page, the last of them ending in a full refresh.
const REDRAWS: u8 = 10;

#[derive(Debug, Default)]
pub struct Refresh {
    /// The screen and page last drawn.
    drawn: Option<(u8, usize)>,
    redraws: u8,
}

impl Refresh {
    /// Whether drawing `view` ends in a full refresh: on a new screen or page, and on every 10th redraw of the same one.
    pub fn full(&mut self, view: &View) -> bool {
        let place = match view {
            View::Setup { .. } => (0, 0),
            View::Waiting { .. } => (1, 0),
            View::List(list) => (2, list.page),
            View::Tefter(tefter) => (3, tefter.page),
        };
        self.redraws += 1;
        let full = self.drawn != Some(place) || self.redraws >= REDRAWS;
        self.drawn = Some(place);
        if full {
            self.redraws = 0;
        }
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
    fn full_everyTenthRedrawOfTheSamePage() {
        let mut refresh = Refresh::default();
        assert!(refresh.full(&waiting("first")));
        let at: Vec<u32> = (1..=20).filter(|i| refresh.full(&waiting(&i.to_string()))).collect();
        assert_eq!(at, vec![10, 20]);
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
        (0..9).for_each(|_| assert!(!refresh.full(&tefter(2, "2 of 2 done"))));
        assert!(refresh.full(&tefter(2, "2 of 2 done")));
    }
}
