//! What the device knows, and the view it draws from that: a notifier for what waits on me, not a copy of the list
//! window, and TefterInk's to-dos on a screen of their own. The clock comes in as local time, so every time on screen
//! is the device's; the to-dos' days are the laptop's.

use std::collections::HashSet;

use chrono::{DateTime, FixedOffset, NaiveDate};

use crate::api::{Acted, Action, Fetched, List, Row, Tab, Tefter, Tier, Todo};
use crate::config::Config;

/// Lines per page: ten one-line items and two banners fit the Era Color's 483 logical pixels.
pub const ITEMS_PER_PAGE: usize = 10;
/// The to-do screen has no counter block, so it fits more lines.
pub const LINES_PER_PAGE: usize = 13;
/// How long "Nothing new" answers a tap that had nothing to mark seen.
const NOTHING_NEW_FOR: chrono::TimeDelta = chrono::TimeDelta::seconds(3);
/// How long an action's outcome stays on screen.
const NOTICE_FOR: chrono::TimeDelta = chrono::TimeDelta::seconds(10);
/// The banner while Rado hasn't answered an action yet.
pub const SENDING: &str = "Sending to Rado…";
/// Tally dots that fit between the margins; the rest show as "+N".
pub const TALLY_DOTS: usize = 30;

/// Why the last list request got no list.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    Unreachable,
    /// Rado answered with an error, or with something the device can't read.
    Answer(String),
}

#[derive(Debug, Clone, PartialEq)]
enum Link {
    Connecting,
    Answering,
    Failing(Failure),
    /// Rado answered 401. Rado also does that while it can't read its own token, so a later list clears it.
    Rejected,
}

#[derive(Debug)]
pub struct Model {
    config: Result<Config, String>,
    link: Link,
    list: Option<List>,
    /// When Rado last answered: the list was current then.
    heard_at: Option<DateTime<FixedOffset>>,
    /// Waiting items I have seen, by key and tab: those on the first list or waiting when I last acknowledged, for as
    /// long as they keep waiting in that tab. One that comes back, or moves to Re-review between two polls, is new.
    seen: HashSet<(String, Tab)>,
    page: usize,
    /// Until when a tap with nothing new says so.
    nothing_new_until: Option<DateTime<FixedOffset>>,
    /// The row whose action sheet is open, as it was when tapped: the screen may lag the list.
    sheet: Option<Row>,
    /// The action Rado hasn't answered yet, and what it says once done. One at a time.
    pending: Option<(Action, &'static str)>,
    /// An action's outcome, and until when it shows.
    notice: Option<(String, DateTime<FixedOffset>)>,
    screen: Screen,
    tefter_page: usize,
}

/// The two screens the header's button switches between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Reviews,
    Tefter,
}

#[derive(Debug, Clone, PartialEq)]
pub enum View {
    /// The config file is missing or wrong, or Rado rejected its token.
    Setup { problem: String },
    /// No list yet.
    Waiting { text: String },
    List(Box<ListView>),
    Tefter(Box<TefterView>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TefterView {
    /// "Wed 2 Dec": the laptop's today.
    pub date: String,
    /// "2 of 5 done" for today, or empty when nothing is planned for today.
    pub progress: String,
    pub banners: Vec<String>,
    pub lines: Vec<Line>,
    /// Why there are no lines: nothing planned, or a Rado without to-dos.
    pub empty: &'static str,
    pub page: usize,
    pub pages: usize,
}

/// A day's heading, or one to-do under it.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Empty for a heading; what a tap sends Rado for a to-do.
    pub id: String,
    pub text: String,
    pub note: String,
    pub done: bool,
    /// "FROM MON" on an open item carried over from an earlier day.
    pub from: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListView {
    pub workspace: String,
    /// The counter's two numbers.
    pub reviews: u32,
    pub mine: u32,
    /// How the load feels, from the reviews waiting: "All clear!" to "Review avalanche!".
    pub mood: &'static str,
    pub heat: Heat,
    /// Urgent reviews, and new items, across all pages.
    pub urgent: usize,
    pub new: usize,
    /// One mark per waiting review, in Rado's order, up to `TALLY_DOTS`: the load and its urgency at a glance.
    pub tally: Vec<Tier>,
    /// Waiting reviews past the tally's dots.
    pub tally_more: usize,
    /// Under the chips: how to mark new items seen, or "Nothing new" right after a tap that had none; else empty.
    pub hint: &'static str,
    /// "updated 14:12", Rado's last refresh in the device's time.
    pub updated: String,
    /// An action's progress or outcome, the offline banner, then Rado's source error.
    pub banners: Vec<String>,
    pub items: Vec<ItemView>,
    /// The page shown, from 1, and how many there are.
    pub page: usize,
    pub pages: usize,
    pub sheet: Option<SheetView>,
}

/// The actions for a tapped item, with their labels, in the order they're drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetView {
    pub title: String,
    pub actions: Vec<(Action, &'static str)>,
}

/// The reviews waiting, in four steps, for the colour of the big number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heat {
    Clear,
    Calm,
    Warm,
    Hot,
}

/// One thing waiting on me: a review, then my own PRs.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemView {
    pub title: String,
    /// "<1h", "5h", "2d".
    pub age: String,
    pub tier: Tier,
    pub new: bool,
    pub re_review: bool,
    pub yours: bool,
    pub draft: bool,
}

impl Model {
    pub fn new(config: Result<Config, String>) -> Self {
        Model {
            config,
            link: Link::Connecting,
            list: None,
            heard_at: None,
            seen: HashSet::new(),
            page: 0,
            nothing_new_until: None,
            sheet: None,
            pending: None,
            notice: None,
            screen: Screen::Reviews,
            tefter_page: 0,
        }
    }

    /// The screen now shown.
    pub fn switch_screen(&mut self) -> Screen {
        self.screen = match self.screen {
            Screen::Reviews => Screen::Tefter,
            Screen::Tefter => Screen::Reviews,
        };
        self.sheet = None;
        self.screen
    }

    /// A tap on the to-do `id`, as drawn, ticks it or unticks it in Rado: the network thread gets what to send. The line
    /// changes only once Rado has it and the list is fetched again. Nothing while another action is on its way.
    pub fn tick(&mut self, id: &str) -> Option<(Action, Option<String>)> {
        if self.pending.is_some() {
            return None;
        }
        let done = self.tefter().into_iter().flat_map(|t| [&t.today, &t.tomorrow, &t.later]).flatten().find(|t| t.id == id)?.done;
        let (action, text) = if done { (Action::Uncheck, "Back on the list") } else { (Action::Check, "Ticked off") };
        self.pending = Some((action, text));
        self.notice = None;
        Some((action, Some(id.to_string())))
    }

    /// A tap on the `index`th line of the page opens its action sheet, unless an action is still on its way.
    pub fn tap(&mut self, index: usize) {
        if self.pending.is_none() {
            self.sheet = self.waiting().get(self.page * ITEMS_PER_PAGE + index).map(|&row| row.clone());
        }
    }

    pub fn close_sheet(&mut self) {
        self.sheet = None;
    }

    /// Starts `action`, on the sheet's row unless it is `Refresh`, and gives the network thread what to send: the
    /// action and the row's key. Nothing while another action is on its way, or with no sheet open for a row action.
    pub fn choose(&mut self, action: Action) -> Option<(Action, Option<String>)> {
        if self.pending.is_some() {
            return None;
        }
        let (key, done) = match action {
            Action::Refresh => (None, "Rado is refreshing"),
            _ => {
                let row = self.sheet.take()?;
                let done = match action {
                    Action::Open => "Opened on laptop",
                    Action::Ticket => "Ticket opened on laptop",
                    Action::Draft => "Draft opened on laptop",
                    _ if row.holds_mine => "Hidden",
                    _ => "Marked not mine",
                };
                (Some(row.key), done)
            }
        };
        self.pending = Some((action, done));
        self.notice = None;
        Some((action, key))
    }

    /// Rado answered the action on its way, or couldn't be reached. True when the list should be fetched now: when
    /// the row was gone, which reloads instead of showing an error, and after any hide or tick, so the page shows what
    /// Rado has, since one that failed to save or whose answer was lost may still have happened.
    pub fn acted(&mut self, result: Result<Acted, Failure>, now: DateTime<FixedOffset>) -> bool {
        let Some((action, done)) = self.pending.take() else {
            return false;
        };
        let text = match result {
            Ok(Acted::Gone) => return true,
            Ok(Acted::Unauthorized) => {
                self.link = Link::Rejected;
                return false;
            }
            Ok(Acted::Done) => done.to_string(),
            Err(Failure::Answer(text)) => text,
            Err(Failure::Unreachable) => "Couldn't reach Rado".to_string(),
        };
        self.notice = Some((text, now + NOTICE_FOR));
        matches!(action, Action::Hide | Action::Check | Action::Uncheck)
    }

    pub fn fetched(&mut self, fetched: Fetched, now: DateTime<FixedOffset>) {
        match fetched {
            Fetched::Changed { list, .. } => {
                let first = self.list.is_none();
                self.list = Some(*list);
                let waiting = self.waiting_keys();
                if first {
                    self.seen = waiting;
                } else {
                    self.seen.retain(|seen| waiting.contains(seen));
                }
                self.page = self.page.min(self.pages() - 1);
                self.tefter_page = self.tefter_page.min(self.tefter_pages() - 1);
            }
            Fetched::NotModified => {}
            Fetched::Unauthorized => {
                self.link = Link::Rejected;
                return;
            }
        }
        self.link = Link::Answering;
        self.heard_at = Some(now);
    }

    /// A rejected token stays on screen until Rado answers again.
    pub fn failed(&mut self, failure: Failure) {
        if self.link != Link::Rejected {
            self.link = Link::Failing(failure);
        }
    }

    /// I looked: nothing waiting now is new any more.
    pub fn acknowledge(&mut self, now: DateTime<FixedOffset>) {
        let waiting = self.waiting_keys();
        self.nothing_new_until = waiting.is_subset(&self.seen).then(|| now + NOTHING_NEW_FOR);
        self.seen = waiting;
    }

    fn waiting_keys(&self) -> HashSet<(String, Tab)> {
        self.waiting().iter().map(|r| seen_key(r)).collect()
    }

    /// Turns a page of the screen shown forward or back, staying within the pages.
    pub fn turn_page(&mut self, forward: bool) {
        let pages = match self.screen {
            Screen::Reviews => self.pages(),
            Screen::Tefter => self.tefter_pages(),
        };
        let page = match self.screen {
            Screen::Reviews => &mut self.page,
            Screen::Tefter => &mut self.tefter_page,
        };
        *page = if forward { (*page + 1).min(pages - 1) } else { page.saturating_sub(1) };
    }

    pub fn view(&self, now: DateTime<FixedOffset>) -> View {
        let config = match &self.config {
            Ok(config) => config,
            Err(problem) => return View::Setup { problem: problem.clone() },
        };
        if self.link == Link::Rejected {
            return View::Setup { problem: "Rado rejected the token in the config file.".into() };
        }
        let Some(list) = &self.list else {
            let at = format!("Rado at {}:{}", config.host, config.port);
            let text = match &self.link {
                Link::Failing(Failure::Unreachable) => format!("Can't reach {at}. Trying again."),
                Link::Failing(Failure::Answer(text)) => format!("{at} answered: {text}"),
                _ => format!("Connecting to {at}…"),
            };
            return View::Waiting { text };
        };
        if self.screen == Screen::Tefter {
            return View::Tefter(Box::new(self.tefter_view(list, now)));
        }
        let mut banners = self.banners(now);
        banners.extend(list.error.clone());
        let items = self.waiting();
        let reviews_waiting: Vec<Tier> = items.iter().filter(|r| r.tab != Tab::Mine).map(|r| r.tier).collect();
        let urgent = reviews_waiting.iter().filter(|&&t| t == Tier::Urgent).count();
        let new = items.iter().filter(|r| !self.seen.contains(&seen_key(r))).count();
        let reviews = list.counts.reviews;
        let (mood, heat) = match reviews {
            0 if items.is_empty() => ("All clear!", Heat::Clear),
            0 => ("No reviews waiting", Heat::Clear),
            1 => ("Just one. Quick win?", Heat::Calm),
            2..=3 => ("A few waiting", Heat::Calm),
            // Hot and the avalanche at 70% and 100% of the 40 PRs where the laptop's counter turns full red.
            4..=27 => ("Getting busy", Heat::Warm),
            28..=39 => ("Stacking up", Heat::Hot),
            _ => ("Review avalanche!", Heat::Hot),
        };
        View::List(Box::new(ListView {
            workspace: list.workspace.clone(),
            reviews: list.counts.reviews,
            mine: list.counts.mine,
            mood,
            heat,
            urgent,
            new,
            tally: reviews_waiting.iter().copied().take(TALLY_DOTS).collect(),
            tally_more: reviews_waiting.len().saturating_sub(TALLY_DOTS),
            hint: if new > 0 {
                "Tap here to mark them seen"
            // Bounded both ways: the device clock can jump back when Wi-Fi syncs it.
            } else if self.nothing_new_until.is_some_and(|until| now < until && until - now <= NOTHING_NEW_FOR) {
                "Nothing new"
            } else {
                ""
            },
            updated: list
                .last_refreshed
                .map_or("not updated yet".into(), |at| format!("updated {}", at.with_timezone(&now.timezone()).format("%H:%M"))),
            banners,
            items: items
                .iter()
                .skip(self.page * ITEMS_PER_PAGE)
                .take(ITEMS_PER_PAGE)
                .map(|row| ItemView {
                    title: row.title.clone(),
                    age: age(row.age_hours),
                    tier: row.tier,
                    new: !self.seen.contains(&seen_key(row)),
                    re_review: row.tab == Tab::ReReview,
                    yours: row.tab == Tab::Mine,
                    draft: row.draft.is_some(),
                })
                .collect(),
            page: self.page + 1,
            pages: self.pages(),
            sheet: self.sheet.as_ref().map(|row| {
                let mut actions = vec![(Action::Open, "Open on laptop")];
                if row.ticket.is_some() {
                    actions.push((Action::Ticket, "Ticket"));
                }
                if row.draft.as_ref().is_some_and(|d| d.linked) {
                    actions.push((Action::Draft, "Draft"));
                }
                actions.push((Action::Hide, if row.holds_mine { "Hide" } else { "Not mine" }));
                SheetView { title: row.title.clone(), actions }
            }),
        }))
    }

    /// An action's progress or outcome, else the offline banner. An action's banner takes the offline one's place for
    /// a while, so two banners still fit.
    fn banners(&self, now: DateTime<FixedOffset>) -> Vec<String> {
        let mut banners = Vec::new();
        if self.pending.is_some() {
            banners.push(SENDING.to_string());
        } else if let Some((text, until)) = &self.notice
            // Bounded both ways, as "Nothing new" is.
            && now < *until
            && *until - now <= NOTICE_FOR
        {
            banners.push(text.clone());
        } else if let (Link::Failing(failure), Some(heard_at)) = (&self.link, self.heard_at) {
            let from = heard_at.with_timezone(&now.timezone()).format("%H:%M");
            banners.push(match failure {
                Failure::Unreachable => format!("Offline, list from {from}"),
                Failure::Answer(text) => format!("{text} · list from {from}"),
            });
        }
        banners
    }

    fn tefter(&self) -> Option<&Tefter> {
        self.list.as_ref().and_then(|l| l.tefter.as_ref())
    }

    /// Each day with to-dos: its heading, then its to-dos in Rado's order.
    fn lines(&self) -> Vec<Line> {
        let Some(tefter) = self.tefter() else { return Vec::new() };
        let mut lines = Vec::new();
        for (day, todos) in [("Today", &tefter.today), ("Tomorrow", &tefter.tomorrow), ("Later", &tefter.later)] {
            if todos.is_empty() {
                continue;
            }
            lines.push(Line { id: String::new(), text: day.into(), note: String::new(), done: false, from: String::new() });
            lines.extend(todos.iter().map(|t| line(t, tefter.date)));
        }
        lines
    }

    fn tefter_pages(&self) -> usize {
        self.lines().len().div_ceil(LINES_PER_PAGE).max(1)
    }

    /// Rado's source error is about the reviews, so it stays off this screen; why the to-dos couldn't be read shows.
    fn tefter_view(&self, list: &List, now: DateTime<FixedOffset>) -> TefterView {
        let mut banners = self.banners(now);
        let (date, today, empty) = match &list.tefter {
            None => (String::new(), &[][..], "Update Rado on the laptop to see your to-dos here."),
            Some(t) => {
                banners.extend(t.problem.clone());
                (t.date.format("%a %-d %b").to_string(), &t.today[..], "Nothing planned. Add to-dos in Rado's Tefter tab on the laptop.")
            }
        };
        let done = today.iter().filter(|t| t.done).count();
        TefterView {
            date,
            progress: if today.is_empty() { String::new() } else { format!("{done} of {} done", today.len()) },
            banners,
            lines: self.lines().into_iter().skip(self.tefter_page * LINES_PER_PAGE).take(LINES_PER_PAGE).collect(),
            empty,
            page: self.tefter_page + 1,
            pages: self.tefter_pages(),
        }
    }

    /// What the counter counts, reviews first and then my own PRs, each in Rado's order.
    fn waiting(&self) -> Vec<&Row> {
        let rows: Vec<&Row> = self.list.iter().flat_map(|l| &l.rows).filter(|r| r.waiting).collect();
        let (yours, reviews): (Vec<&Row>, Vec<&Row>) = rows.into_iter().partition(|r| r.tab == Tab::Mine);
        reviews.into_iter().chain(yours).collect()
    }

    fn pages(&self) -> usize {
        self.waiting().len().div_ceil(ITEMS_PER_PAGE).max(1)
    }
}

fn line(todo: &Todo, today: NaiveDate) -> Line {
    let from = match todo.carried_from {
        Some(day) if !todo.done && today - day < chrono::TimeDelta::days(7) => format!("FROM {}", day.format("%a")),
        Some(day) if !todo.done => format!("FROM {}", day.format("%-d %b")),
        _ => String::new(),
    };
    Line { id: todo.id.clone(), text: todo.text.clone(), note: todo.note.clone(), done: todo.done, from: from.to_uppercase() }
}

fn seen_key(row: &Row) -> (String, Tab) {
    (row.key.clone(), row.tab)
}

fn age(hours: i64) -> String {
    match hours {
        ..1 => "<1h".into(),
        1..24 => format!("{hours}h"),
        _ => format!("{}d", hours / 24),
    }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;
    use crate::api::{Counts, Draft};

    fn todo(id: &str, done: bool, carried_from: Option<NaiveDate>) -> Todo {
        Todo { id: id.into(), text: format!("To-do {id}"), note: String::new(), done, carried_from }
    }

    /// Today the 25th: `a` from the 23rd, done `b`, open `c`; `d` tomorrow; `e` later.
    fn tefter() -> Tefter {
        Tefter {
            date: NaiveDate::from_ymd_opt(2026, 11, 25).unwrap(),
            problem: None,
            today: vec![todo("a", false, NaiveDate::from_ymd_opt(2026, 11, 23)), todo("b", true, None), todo("c", false, None)],
            tomorrow: vec![todo("d", false, None)],
            later: vec![todo("e", false, None)],
        }
    }

    fn on_tefter(model: &mut Model) {
        model.switch_screen();
    }

    fn page(model: &Model, now: &str) -> TefterView {
        match model.view(at(now)) {
            View::Tefter(view) => *view,
            other => panic!("not the to-dos: {other:?}"),
        }
    }

    fn texts(view: &TefterView) -> Vec<&str> {
        view.lines.iter().map(|l| l.text.as_str()).collect()
    }

    fn at(hm: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(&format!("2026-11-25T{hm}:00+02:00")).unwrap()
    }

    fn config() -> Config {
        Config { host: "192.168.1.14".into(), port: 7878, token: "t".into() }
    }

    fn row(key: &str, tab: Tab, waiting: bool) -> Row {
        Row {
            key: key.into(),
            tab,
            tier: Tier::Normal,
            title: format!("Change {key}"),
            ticket: None,
            age_hours: 5,
            waiting,
            holds_mine: tab == Tab::Mine,
            draft: None,
        }
    }

    fn list_of(rows: Vec<Row>) -> Fetched {
        Fetched::Changed {
            list: Box::new(List {
                workspace: "Acme".into(),
                counts: Counts { reviews: 3, mine: 1 },
                last_refreshed: Some(at("14:10")),
                error: None,
                rows,
                tefter: Some(tefter()),
            }),
            etag: Some("\"1\"".into()),
        }
    }

    fn loaded(rows: Vec<Row>) -> Model {
        let mut model = Model::new(Ok(config()));
        model.fetched(list_of(rows), at("14:12"));
        model
    }

    fn shown(model: &Model, now: &str) -> ListView {
        match model.view(at(now)) {
            View::List(view) => *view,
            other => panic!("not a list: {other:?}"),
        }
    }

    fn titles(view: &ListView) -> Vec<&str> {
        view.items.iter().map(|i| i.title.as_str()).collect()
    }

    #[test]
    fn fixture_showsWhatWaitsOnMe_reviewsThenMine() {
        let fixture = include_str!("../../fixtures/list.json");
        let mut model = Model::new(Ok(config()));
        model.fetched(Fetched::Changed { list: serde_json::from_str(fixture).unwrap(), etag: None }, at("14:12"));
        let view = shown(&model, "14:12");
        assert_eq!((view.workspace.as_str(), view.reviews, view.mine), ("Acme", 3, 1));
        assert_eq!(view.updated, "updated 11:30", "Rado's 09:30 UTC in the device's +02:00");
        assert_eq!((view.urgent, view.new, view.mood, view.heat), (1, 0, "A few waiting", Heat::Calm));
        assert_eq!(view.tally, [Tier::Urgent, Tier::Normal, Tier::Normal], "the three waiting reviews, not mine");
        assert_eq!(titles(&view), ["Change 1", "Change 4", "Change 2", "Change 6"], "waiting rows; Hidden, Approved and an unwaiting Mine row left out");
        let first = &view.items[0];
        assert_eq!((first.age.as_str(), first.tier, first.draft, first.new), ("1d", Tier::Urgent, true, false));
        assert!(view.items[1].re_review);
        assert!(view.items[3].yours);
    }

    #[test]
    fn tefter_listsEachDaysHeadingThenItsToDos_withTodaysProgress() {
        let mut model = loaded(vec![]);
        on_tefter(&mut model);
        let view = page(&model, "14:12");
        assert_eq!((view.date.as_str(), view.progress.as_str()), ("Wed 25 Nov", "1 of 3 done"));
        assert_eq!(texts(&view), ["Today", "To-do a", "To-do b", "To-do c", "Tomorrow", "To-do d", "Later", "To-do e"]);
        assert_eq!((view.lines[0].id.as_str(), view.lines[1].from.as_str(), view.lines[2].done), ("", "FROM MON", true));
        assert_eq!((view.page, view.pages), (1, 1));
    }

    #[test]
    fn tefter_anItemCarriedForAWeek_namesItsDate() {
        let day = NaiveDate::from_ymd_opt(2026, 11, 25).unwrap();
        assert_eq!(line(&todo("a", false, NaiveDate::from_ymd_opt(2026, 11, 18)), day).from, "FROM 18 NOV");
        assert_eq!(line(&todo("a", true, NaiveDate::from_ymd_opt(2026, 11, 24)), day).from, "", "done: nothing to carry");
    }

    #[test]
    fn tefter_fromARadoWithoutToDos_saysToUpdateRado() {
        let mut model = Model::new(Ok(config()));
        let Fetched::Changed { mut list, etag } = list_of(vec![]) else { unreachable!() };
        list.tefter = None;
        model.fetched(Fetched::Changed { list, etag }, at("14:12"));
        on_tefter(&mut model);
        let view = page(&model, "14:12");
        assert_eq!((view.lines.len(), view.empty), (0, "Update Rado on the laptop to see your to-dos here."));
    }

    #[test]
    fn tefter_rowsOfToDos_turnPagesOfTheirOwn() {
        let mut model = loaded(vec![row("r", Tab::Other, true)]);
        let Fetched::Changed { mut list, etag } = list_of(vec![row("r", Tab::Other, true)]) else { unreachable!() };
        list.tefter.as_mut().unwrap().later = (0..20).map(|i| todo(&format!("l{i}"), false, None)).collect();
        model.fetched(Fetched::Changed { list, etag }, at("14:12"));
        on_tefter(&mut model);
        model.turn_page(true);
        let view = page(&model, "14:12");
        assert_eq!((view.page, view.pages, view.lines.len()), (2, 3, LINES_PER_PAGE), "27 lines: 4 today, 2 tomorrow, 21 later");
        model.switch_screen();
        assert_eq!(shown(&model, "14:12").page, 1, "the reviews keep their page");
    }

    #[test]
    fn tick_sendsCheckOrUncheckForTheToDoTapped_thenReloadsWhateverRadoSaid() {
        let mut model = loaded(vec![]);
        on_tefter(&mut model);
        assert_eq!(model.tick("a"), Some((Action::Check, Some("a".into()))));
        assert_eq!(page(&model, "14:12").banners, [SENDING]);
        assert_eq!(model.tick("b"), None, "one action at a time");
        assert!(model.acted(Ok(Acted::Done), at("14:12")));
        assert_eq!(page(&model, "14:12").banners, ["Ticked off"]);

        assert_eq!(model.tick("b"), Some((Action::Uncheck, Some("b".into()))));
        assert!(model.acted(Err(Failure::Unreachable), at("14:13")), "an answer lost on the way may hide a tick that happened");
        assert_eq!(page(&model, "14:13").banners, ["Couldn't reach Rado"]);
        assert_eq!(model.tick("gone"), None);
    }

    #[test]
    fn tefter_problemReadingTheToDos_isABanner() {
        let mut model = Model::new(Ok(config()));
        let Fetched::Changed { mut list, etag } = list_of(vec![]) else { unreachable!() };
        list.tefter.as_mut().unwrap().problem = Some("Rado couldn't read your to-dos".into());
        model.fetched(Fetched::Changed { list, etag }, at("14:12"));
        on_tefter(&mut model);
        assert_eq!(page(&model, "14:12").banners, ["Rado couldn't read your to-dos"]);
    }

    #[test]
    fn nothingWaiting_isAllClear() {
        let mut model = Model::new(Ok(config()));
        let Fetched::Changed { mut list, etag } = list_of(vec![row("m", Tab::Mine, false), row("o", Tab::Other, false)]) else {
            unreachable!()
        };
        list.counts = Counts { reviews: 0, mine: 0 };
        model.fetched(Fetched::Changed { list, etag }, at("14:12"));
        let view = shown(&model, "14:12");
        assert_eq!((view.mood, view.heat, view.items.len(), view.tally.len()), ("All clear!", Heat::Clear, 0, 0));
    }

    #[test]
    fn rowsThatArrive_areNew_untilAcknowledged() {
        let mut model = loaded(vec![row("a", Tab::Other, true)]);
        assert!(shown(&model, "14:12").items.iter().all(|i| !i.new), "the first list is not news");

        model.fetched(list_of(vec![row("b", Tab::Other, true), row("a", Tab::Other, true)]), at("14:13"));
        let view = shown(&model, "14:13");
        assert_eq!(view.items.iter().map(|i| i.new).collect::<Vec<_>>(), [true, false]);
        assert_eq!(view.new, 1);

        assert_eq!(view.hint, "Tap here to mark them seen");

        model.acknowledge(at("14:14"));
        let view = shown(&model, "14:14");
        assert!(view.items.iter().all(|i| !i.new));
        assert_eq!((view.new, view.hint), (0, ""));
    }

    #[test]
    fn aTapWithNothingNew_saysSoForAFewSeconds() {
        let mut model = loaded(vec![row("a", Tab::Other, true)]);
        model.acknowledge(DateTime::parse_from_rfc3339("2026-11-25T14:12:00+02:00").unwrap());
        let at_second = |s: u32| DateTime::parse_from_rfc3339(&format!("2026-11-25T14:12:0{s}+02:00")).unwrap();
        let hint = |model: &Model, s| match model.view(at_second(s)) {
            View::List(view) => view.hint,
            other => panic!("not a list: {other:?}"),
        };
        assert_eq!((hint(&model, 2), hint(&model, 3)), ("Nothing new", ""));
        let an_hour_earlier = DateTime::parse_from_rfc3339("2026-11-25T13:12:01+02:00").unwrap();
        assert!(matches!(model.view(an_hour_earlier), View::List(view) if view.hint.is_empty()), "the clock jumped back");
    }

    #[test]
    fn anItemThatStartsWaitingAgain_isNew() {
        let mut model = loaded(vec![row("approved", Tab::Other, false), row("r", Tab::Other, true)]);
        model.fetched(list_of(vec![row("approved", Tab::ReReview, true), row("r", Tab::Other, true)]), at("14:13"));
        assert_eq!(shown(&model, "14:13").items.iter().map(|i| i.new).collect::<Vec<_>>(), [true, false], "approved, then a re-review");

        model.acknowledge(at("14:13"));
        model.fetched(list_of(vec![row("approved", Tab::Other, false), row("r", Tab::Other, true)]), at("14:14"));
        model.fetched(list_of(vec![row("approved", Tab::ReReview, true), row("r", Tab::Other, true)]), at("14:15"));
        assert!(shown(&model, "14:15").items[0].new, "seen, gone, back");

        model.acknowledge(at("14:13"));
        model.fetched(list_of(vec![row("approved", Tab::Other, true), row("r", Tab::Other, true)]), at("14:16"));
        model.acknowledge(at("14:13"));
        model.fetched(list_of(vec![row("approved", Tab::ReReview, true), row("r", Tab::Other, true)]), at("14:17"));
        assert!(shown(&model, "14:17").items[0].new, "approved and pushed to between two polls: a re-review");
    }

    #[test]
    fn urgentNewAndTally_countEveryPage_andTheTallyStopsAtItsDots() {
        let urgent = |key: &str, tab| Row { tier: Tier::Urgent, ..row(key, tab, true) };
        let mut rows: Vec<Row> = (0..34).map(|i| row(&format!("r{i}"), Tab::Other, true)).collect();
        rows.push(urgent("u", Tab::Other));
        rows.push(urgent("mine", Tab::Mine));
        let mut model = loaded(rows.clone());
        rows.push(row("n", Tab::Other, true));
        model.fetched(list_of(rows), at("14:13"));
        let view = shown(&model, "14:13");
        assert_eq!((view.urgent, view.new), (1, 1), "urgent counts reviews, as the tally does; mine is not one");
        assert_eq!((view.tally.len(), view.tally_more), (TALLY_DOTS, 6), "36 waiting reviews");
        assert_eq!(view.items.len(), ITEMS_PER_PAGE);
    }

    #[test]
    fn moodAndHeat_followTheReviewsWaiting() {
        let mood = |reviews: u32, rows: Vec<Row>| {
            let mut model = Model::new(Ok(config()));
            let Fetched::Changed { mut list, etag } = list_of(rows) else { unreachable!() };
            list.counts.reviews = reviews;
            model.fetched(Fetched::Changed { list, etag }, at("14:12"));
            let view = shown(&model, "14:12");
            (view.mood, view.heat)
        };
        assert_eq!(mood(0, vec![row("m", Tab::Mine, true)]), ("No reviews waiting", Heat::Clear));
        assert_eq!(mood(1, vec![]), ("Just one. Quick win?", Heat::Calm));
        assert_eq!(mood(3, vec![]), ("A few waiting", Heat::Calm));
        assert_eq!(mood(4, vec![]), ("Getting busy", Heat::Warm));
        assert_eq!(mood(27, vec![]), ("Getting busy", Heat::Warm));
        assert_eq!(mood(28, vec![]), ("Stacking up", Heat::Hot));
        assert_eq!(mood(39, vec![]), ("Stacking up", Heat::Hot));
        assert_eq!(mood(40, vec![]), ("Review avalanche!", Heat::Hot));
    }

    #[test]
    fn pages_holdTenItems_andTurnWithinThem() {
        let mut model = loaded((0..23).map(|i| row(&format!("r{i}"), Tab::Other, true)).collect());
        let view = shown(&model, "14:12");
        assert_eq!((view.items.len(), view.page, view.pages), (10, 1, 3));
        model.turn_page(false);
        assert_eq!(shown(&model, "14:12").page, 1);
        for _ in 0..3 {
            model.turn_page(true);
        }
        let view = shown(&model, "14:12");
        assert_eq!((titles(&view), view.page), (vec!["Change r20", "Change r21", "Change r22"], 3));
    }

    #[test]
    fn pages_aShorterList_keepsThePageInRange() {
        let mut model = loaded((0..23).map(|i| row(&format!("r{i}"), Tab::Other, true)).collect());
        model.turn_page(true);
        model.turn_page(true);
        model.fetched(list_of((0..11).map(|i| row(&format!("r{i}"), Tab::Other, true)).collect()), at("14:13"));
        let view = shown(&model, "14:13");
        assert_eq!((titles(&view), view.page, view.pages), (vec!["Change r10"], 2, 2));
    }

    #[test]
    fn offline_keepsTheListUnderABannerWithTheLastAnswersTime_untilRadoAnswersAgain() {
        let mut model = loaded(vec![row("a", Tab::Other, true)]);
        model.fetched(Fetched::NotModified, at("14:20"));
        model.failed(Failure::Unreachable);
        let view = shown(&model, "14:31");
        assert_eq!(view.banners, ["Offline, list from 14:20"]);
        assert_eq!(titles(&view), ["Change a"]);

        model.failed(Failure::Answer("Rado answered 404".into()));
        assert_eq!(shown(&model, "14:31").banners, ["Rado answered 404 · list from 14:20"], "a bad answer is not offline");

        model.fetched(Fetched::NotModified, at("14:32"));
        assert!(shown(&model, "14:32").banners.is_empty());
    }

    #[test]
    fn offline_timeIsTheDevicesLocalTime() {
        let mut model = Model::new(Ok(config()));
        model.fetched(list_of(vec![]), DateTime::parse_from_rfc3339("2026-11-25T12:20:00Z").unwrap());
        model.failed(Failure::Unreachable);
        assert_eq!(shown(&model, "14:31").banners, ["Offline, list from 14:20"]);
    }

    #[test]
    fn sourceError_isABannerUnderTheOfflineOne() {
        let mut model = Model::new(Ok(config()));
        let Fetched::Changed { mut list, etag } = list_of(vec![]) else { unreachable!() };
        list.error = Some("Azure DevOps: 503; next try 14:15".into());
        list.last_refreshed = None;
        model.fetched(Fetched::Changed { list, etag }, at("14:12"));
        model.failed(Failure::Unreachable);
        let view = shown(&model, "14:13");
        assert_eq!(view.banners, ["Offline, list from 14:12", "Azure DevOps: 503; next try 14:15"]);
        assert_eq!(view.updated, "not updated yet");
    }

    #[test]
    fn beforeTheFirstList_saysWhatItIsDoing() {
        let mut model = Model::new(Ok(config()));
        assert_eq!(model.view(at("14:12")), View::Waiting { text: "Connecting to Rado at 192.168.1.14:7878…".into() });
        model.failed(Failure::Unreachable);
        assert_eq!(model.view(at("14:12")), View::Waiting { text: "Can't reach Rado at 192.168.1.14:7878. Trying again.".into() });
        model.failed(Failure::Answer("Rado answered 404".into()));
        assert_eq!(model.view(at("14:12")), View::Waiting { text: "Rado at 192.168.1.14:7878 answered: Rado answered 404".into() });
    }

    #[test]
    fn setup_forABadConfig() {
        let model = Model::new(Err("There is no rado.cfg.".into()));
        assert_eq!(model.view(at("14:12")), View::Setup { problem: "There is no rado.cfg.".into() });
    }

    #[test]
    fn rejectedToken_isSetup_untilRadoAnswersWithAList() {
        let mut model = loaded(vec![row("a", Tab::Other, true)]);
        model.fetched(Fetched::Unauthorized, at("14:13"));
        assert!(matches!(model.view(at("14:13")), View::Setup { problem } if problem.contains("rejected the token")));
        model.failed(Failure::Unreachable);
        model.failed(Failure::Answer("Rado answered 500".into()));
        assert!(matches!(model.view(at("14:13")), View::Setup { .. }), "rejected until Rado sends a list again");
        model.fetched(Fetched::NotModified, at("14:14"));
        assert_eq!(titles(&shown(&model, "14:14")), ["Change a"]);
    }

    fn sheet(model: &Model) -> Option<SheetView> {
        shown(model, "14:12").sheet
    }

    #[test]
    fn tap_opensTheItemsSheet_withTheActionsItsFactsAllow() {
        let full = Row { ticket: Some("ABC-12".into()), draft: Some(Draft { linked: true }), ..row("r", Tab::Other, true) };
        let unlinked = Row { draft: Some(Draft { linked: false }), ..row("u", Tab::ReReview, true) };
        let mut model = loaded(vec![full, unlinked, row("m", Tab::Mine, true)]);
        assert_eq!(sheet(&model), None);

        model.tap(0);
        let expected = vec![(Action::Open, "Open on laptop"), (Action::Ticket, "Ticket"), (Action::Draft, "Draft"), (Action::Hide, "Not mine")];
        assert_eq!(sheet(&model), Some(SheetView { title: "Change r".into(), actions: expected }));
        model.tap(1);
        assert_eq!(sheet(&model).unwrap().actions, [(Action::Open, "Open on laptop"), (Action::Hide, "Not mine")], "no ticket, no linked draft");
        model.tap(2);
        assert_eq!(sheet(&model).unwrap().actions, [(Action::Open, "Open on laptop"), (Action::Hide, "Hide")], "mine is hidden, not disowned");

        model.close_sheet();
        assert_eq!(sheet(&model), None);
        model.tap(3);
        assert_eq!(sheet(&model), None, "below the last line");
    }

    #[test]
    fn tap_onTheSecondPage_isForThatPagesItem() {
        let mut model = loaded((0..12).map(|i| row(&format!("r{i}"), Tab::Other, true)).collect());
        model.turn_page(true);
        model.tap(1);
        assert_eq!(sheet(&model).unwrap().title, "Change r11");
    }

    #[test]
    fn choose_sendsTheTappedRowsKey_evenIfTheListMovedSince() {
        let mut model = loaded(vec![row("a", Tab::Other, true), row("b", Tab::Other, true)]);
        model.tap(1);
        model.fetched(list_of(vec![row("new", Tab::Other, true), row("a", Tab::Other, true), row("b", Tab::Other, true)]), at("14:13"));
        assert_eq!(model.choose(Action::Open), Some((Action::Open, Some("b".into()))));
        assert_eq!(sheet(&model), None, "the sheet closes");
    }

    #[test]
    fn anAction_isPending_thenConfirmed_forAFewSeconds_andReloadsTheList() {
        let mut model = loaded(vec![row("a", Tab::Other, true)]);
        model.tap(0);
        assert_eq!(model.choose(Action::Hide), Some((Action::Hide, Some("a".into()))));
        assert_eq!(shown(&model, "14:12").banners, [SENDING]);

        model.tap(0);
        assert_eq!(sheet(&model), None, "one action at a time");
        assert_eq!(model.choose(Action::Refresh), None);

        assert!(model.acted(Ok(Acted::Done), at("14:12")), "the hidden item leaves once the list reloads");
        assert_eq!(shown(&model, "14:12").banners, ["Marked not mine"]);
        let at_seconds = |s: u32| DateTime::parse_from_rfc3339(&format!("2026-11-25T14:12:{s:02}+02:00")).unwrap();
        assert!(matches!(model.view(at_seconds(9)), View::List(view) if view.banners == ["Marked not mine"]), "still there at 9 s");
        assert!(matches!(model.view(at_seconds(10)), View::List(view) if view.banners.is_empty()), "gone after 10 s");
        assert!(matches!(model.view(at("14:11")), View::List(view) if view.banners.is_empty()), "the clock jumped back");

        model.choose(Action::Refresh);
        assert_eq!(shown(&model, "14:12").banners, [SENDING], "the next action replaces the last one's outcome");
    }

    #[test]
    fn onlyAHide_reloadsTheList_otherActionsChangeNothingItShows() {
        let mut model = loaded(vec![row("a", Tab::Other, true)]);
        for action in [Action::Open, Action::Ticket, Action::Draft] {
            model.tap(0);
            model.choose(action);
            assert!(!model.acted(Ok(Acted::Done), at("14:12")), "{action:?}");
        }
        model.choose(Action::Refresh);
        assert!(!model.acted(Ok(Acted::Done), at("14:12")), "the poll it asks for takes longer than a reload");
    }

    #[test]
    fn aHideThatFailedOrGotNoAnswer_stillReloads_sinceRadoMayHaveHiddenIt() {
        let mut model = loaded(vec![row("a", Tab::Other, true)]);
        for failure in [Failure::Answer("Changed, but not saved: Rado couldn't save the hidden list".into()), Failure::Unreachable] {
            model.tap(0);
            model.choose(Action::Hide);
            assert!(model.acted(Err(failure.clone()), at("14:12")), "{failure:?}");
        }
    }

    #[test]
    fn anOutcomeWithNothingPending_isIgnored() {
        let mut model = loaded(vec![row("a", Tab::Other, true)]);
        assert!(!model.acted(Ok(Acted::Gone), at("14:12")));
        assert!(shown(&model, "14:12").banners.is_empty());
    }

    #[test]
    fn anActionsOutcome_takesTheOfflineBannersPlace_forAWhile() {
        let mut model = Model::new(Ok(config()));
        let Fetched::Changed { mut list, etag } = list_of(vec![]) else { unreachable!() };
        list.error = Some("Azure DevOps: 503".into());
        model.fetched(Fetched::Changed { list, etag }, at("14:12"));
        model.failed(Failure::Unreachable);
        model.choose(Action::Refresh);
        model.acted(Err(Failure::Unreachable), at("14:13"));
        assert_eq!(shown(&model, "14:13").banners, ["Couldn't reach Rado", "Azure DevOps: 503"]);
        assert_eq!(shown(&model, "14:14").banners, ["Offline, list from 14:12", "Azure DevOps: 503"]);
    }

    #[test]
    fn eachAction_saysWhatItDid() {
        let mut model = loaded(vec![Row { ticket: Some("T-1".into()), draft: Some(Draft { linked: true }), ..row("a", Tab::Other, true) }, row("m", Tab::Mine, true)]);
        let mut done = |index, action| {
            model.tap(index);
            model.choose(action).unwrap();
            model.acted(Ok(Acted::Done), at("14:12"));
            shown(&model, "14:12").banners
        };
        assert_eq!(done(0, Action::Open), ["Opened on laptop"]);
        assert_eq!(done(0, Action::Ticket), ["Ticket opened on laptop"]);
        assert_eq!(done(0, Action::Draft), ["Draft opened on laptop"]);
        assert_eq!(done(1, Action::Hide), ["Hidden"]);
    }

    #[test]
    fn refresh_needsNoSheet() {
        let mut model = loaded(vec![row("a", Tab::Other, true)]);
        assert_eq!(model.choose(Action::Open), None, "a row action needs a tapped row");
        assert_eq!(model.choose(Action::Refresh), Some((Action::Refresh, None)));
        model.acted(Ok(Acted::Done), at("14:12"));
        assert_eq!(shown(&model, "14:12").banners, ["Rado is refreshing"]);
    }

    #[test]
    fn aFailedAction_showsRadosTextOrThatRadoWasUnreachable_withoutReloading() {
        let mut model = loaded(vec![row("a", Tab::Other, true)]);
        model.tap(0);
        model.choose(Action::Ticket);
        assert!(!model.acted(Err(Failure::Answer("Set this workspace's tracker in settings".into())), at("14:12")));
        assert_eq!(shown(&model, "14:12").banners, ["Set this workspace's tracker in settings"]);

        model.tap(0);
        model.choose(Action::Open);
        assert!(!model.acted(Err(Failure::Unreachable), at("14:12")));
        assert_eq!(shown(&model, "14:12").banners, ["Couldn't reach Rado"]);
    }

    #[test]
    fn aGoneRow_reloadsTheList_insteadOfShowingAnError() {
        let mut model = loaded(vec![row("a", Tab::Other, true)]);
        model.tap(0);
        model.choose(Action::Open);
        assert!(model.acted(Ok(Acted::Gone), at("14:12")));
        let view = shown(&model, "14:12");
        assert_eq!((view.banners.len(), view.sheet), (0, None));
        model.tap(0);
        assert!(sheet(&model).is_some(), "nothing pending any more");
    }

    #[test]
    fn anActionWithARejectedToken_isSetup() {
        let mut model = loaded(vec![row("a", Tab::Other, true)]);
        model.choose(Action::Refresh);
        assert!(!model.acted(Ok(Acted::Unauthorized), at("14:12")));
        assert!(matches!(model.view(at("14:12")), View::Setup { problem } if problem.contains("rejected the token")));
    }

    #[test]
    fn age_readsLikeTheListWindow() {
        let mut fresh = row("a", Tab::Other, true);
        fresh.age_hours = 0;
        fresh.draft = Some(Draft { linked: false });
        let mut old = row("b", Tab::Other, true);
        old.age_hours = 50;
        let view = shown(&loaded(vec![fresh, old]), "14:12");
        assert_eq!(view.items.iter().map(|i| i.age.as_str()).collect::<Vec<_>>(), ["<1h", "2d"]);
        assert!(view.items[0].draft);
    }
}
