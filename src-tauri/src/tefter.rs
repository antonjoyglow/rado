//! TefterInk: to-dos for today and the days after, kept in Rado and shown on the PocketBook. A day is the laptop's
//! local date, passed in as `today`.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Todo {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub note: String,
    /// `None` is Later.
    pub day: Option<NaiveDate>,
    /// The day it was ticked; a done item leaves the list the day after.
    #[serde(default)]
    pub done_on: Option<NaiveDate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum Bucket {
    Today,
    Tomorrow,
    Later,
}

impl Bucket {
    fn day(self, today: NaiveDate) -> Option<NaiveDate> {
        match self {
            Bucket::Today => Some(today),
            Bucket::Tomorrow => today.succ_opt(),
            Bucket::Later => None,
        }
    }

    /// An open item from before today is under Today: it carries over until it is done.
    fn of(day: Option<NaiveDate>, today: NaiveDate) -> Self {
        match day {
            Some(day) if day <= today => Bucket::Today,
            Some(day) if Some(day) == today.succ_opt() => Bucket::Tomorrow,
            _ => Bucket::Later,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, ts_rs::TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct TodoView {
    pub id: String,
    pub text: String,
    pub note: String,
    pub done: bool,
    /// The day an item under Today was planned for, when that was before today.
    pub carried_from: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Serialize, ts_rs::TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct TefterView {
    /// The laptop's date, which the days count from.
    pub date: NaiveDate,
    pub today: Vec<TodoView>,
    pub tomorrow: Vec<TodoView>,
    pub later: Vec<TodoView>,
    /// Why the to-dos couldn't be read: until a restart, the list is empty and changes are refused.
    pub problem: Option<String>,
}

/// The laptop's date.
pub fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

pub fn view(todos: &[Todo], today: NaiveDate) -> TefterView {
    let mut view = TefterView { date: today, today: Vec::new(), tomorrow: Vec::new(), later: Vec::new(), problem: None };
    for todo in todos.iter().filter(|t| shown(t, today)) {
        let item = TodoView {
            id: todo.id.clone(),
            text: todo.text.clone(),
            note: todo.note.clone(),
            done: todo.done_on.is_some(),
            carried_from: todo.day.filter(|&day| day < today),
        };
        match Bucket::of(todo.day, today) {
            Bucket::Today => view.today.push(item),
            Bucket::Tomorrow => view.tomorrow.push(item),
            Bucket::Later => view.later.push(item),
        }
    }
    view
}

/// Open items, and items ticked today.
fn shown(todo: &Todo, today: NaiveDate) -> bool {
    todo.done_on.is_none_or(|done| done >= today)
}

#[derive(Debug, Clone, PartialEq, Deserialize, ts_rs::TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Change {
    Add { text: String, note: String, bucket: Bucket },
    Edit { id: String, text: String, note: String },
    Move { id: String, bucket: Bucket },
    Done { id: String, done: bool },
    Delete { id: String },
}

pub const GONE: &str = "That to-do is gone";

/// Applies `change` and drops the items done before today, which no list shows any more.
pub fn apply(todos: &mut Vec<Todo>, change: Change, today: NaiveDate, new_id: impl FnOnce() -> String) -> Result<(), String> {
    let text_of = |text: &str| -> Result<String, String> {
        let text = text.trim();
        if text.is_empty() { Err("Write the to-do first".into()) } else { Ok(text.to_string()) }
    };
    match change {
        Change::Add { text, note, bucket } => {
            let text = text_of(&text)?;
            todos.push(Todo { id: new_id(), text, note: note.trim().to_string(), day: bucket.day(today), done_on: None });
        }
        Change::Edit { id, text, note } => {
            let text = text_of(&text)?;
            let todo = find(todos, &id)?;
            todo.text = text;
            todo.note = note.trim().to_string();
        }
        Change::Move { id, bucket } => find(todos, &id)?.day = bucket.day(today),
        Change::Done { id, done } => find(todos, &id)?.done_on = done.then_some(today),
        Change::Delete { id } => {
            let at = todos.iter().position(|t| t.id == id).ok_or(GONE)?;
            todos.remove(at);
        }
    }
    todos.retain(|t| shown(t, today));
    Ok(())
}

fn find<'a>(todos: &'a mut [Todo], id: &str) -> Result<&'a mut Todo, String> {
    todos.iter_mut().find(|t| t.id == id).ok_or_else(|| GONE.into())
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    fn todo(id: &str, day: Option<NaiveDate>, done_on: Option<NaiveDate>) -> Todo {
        Todo { id: id.into(), text: id.into(), note: String::new(), day, done_on }
    }

    fn ids(items: &[TodoView]) -> Vec<&str> {
        items.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn view_bucketsByDayAgainstToday() {
        let todos = [todo("a", Some(day(2)), None), todo("b", Some(day(3)), None), todo("c", None, None), todo("d", Some(day(9)), None)];
        let view = view(&todos, day(2));
        assert_eq!((ids(&view.today), ids(&view.tomorrow), ids(&view.later)), (vec!["a"], vec!["b"], vec!["c", "d"]));
    }

    #[test]
    fn view_anOpenItemFromAnEarlierDay_isUnderTodayWithItsDay() {
        let view = view(&[todo("a", Some(day(1)), None), todo("b", Some(day(2)), None)], day(2));
        assert_eq!(ids(&view.today), ["a", "b"]);
        assert_eq!((view.today[0].carried_from, view.today[1].carried_from), (Some(day(1)), None));
    }

    #[test]
    fn view_tomorrowsItem_isTodaysTheNextDay() {
        let todos = [todo("a", Some(day(3)), None)];
        assert_eq!(ids(&view(&todos, day(2)).tomorrow), ["a"]);
        assert_eq!(ids(&view(&todos, day(3)).today), ["a"]);
    }

    #[test]
    fn view_aDoneItem_staysTheDayItWasTicked_andIsGoneTheNextDay() {
        let todos = [todo("a", Some(day(1)), Some(day(2))), todo("later", None, Some(day(2)))];
        let today = view(&todos, day(2));
        assert_eq!((ids(&today.today), today.today[0].done, ids(&today.later)), (vec!["a"], true, vec!["later"]));
        let next_day = view(&todos, day(3));
        assert!(next_day.today.is_empty() && next_day.later.is_empty());
    }

    #[test]
    fn apply_add_trimsAndPlacesInTheBucket_andRefusesEmptyText() {
        let mut todos = Vec::new();
        let add = |text: &str, bucket| Change::Add { text: text.into(), note: " call first ".into(), bucket };
        apply(&mut todos, add(" Buy milk ", Bucket::Tomorrow), day(2), || "n1".into()).unwrap();
        assert_eq!(todos, [Todo { id: "n1".into(), text: "Buy milk".into(), note: "call first".into(), day: Some(day(3)), done_on: None }]);
        assert_eq!(apply(&mut todos, add("  ", Bucket::Today), day(2), || "n2".into()), Err("Write the to-do first".into()));
        assert_eq!(todos.len(), 1);
    }

    #[test]
    fn apply_moveEditDoneDelete_changeTheItem() {
        let mut todos = vec![todo("a", Some(day(1)), None)];
        let mut run = |change| apply(&mut todos, change, day(2), || unreachable!()).unwrap();
        run(Change::Move { id: "a".into(), bucket: Bucket::Later });
        run(Change::Edit { id: "a".into(), text: "Call Maria".into(), note: "".into() });
        run(Change::Done { id: "a".into(), done: true });
        assert_eq!(todos, [Todo { id: "a".into(), text: "Call Maria".into(), note: String::new(), day: None, done_on: Some(day(2)) }]);
        apply(&mut todos, Change::Done { id: "a".into(), done: false }, day(2), || unreachable!()).unwrap();
        assert_eq!(todos[0].done_on, None);
        apply(&mut todos, Change::Delete { id: "a".into() }, day(2), || unreachable!()).unwrap();
        assert!(todos.is_empty());
    }

    #[test]
    fn apply_anUnknownId_isGone() {
        let mut todos = vec![todo("a", None, None)];
        for change in [
            Change::Edit { id: "x".into(), text: "t".into(), note: "".into() },
            Change::Move { id: "x".into(), bucket: Bucket::Today },
            Change::Done { id: "x".into(), done: true },
            Change::Delete { id: "x".into() },
        ] {
            assert_eq!(apply(&mut todos, change, day(2), || unreachable!()), Err(GONE.into()));
        }
    }

    #[test]
    fn apply_dropsItemsDoneBeforeToday() {
        let mut todos = vec![todo("old", Some(day(1)), Some(day(1))), todo("open", Some(day(1)), None), todo("now", Some(day(2)), Some(day(2)))];
        apply(&mut todos, Change::Add { text: "new".into(), note: "".into(), bucket: Bucket::Today }, day(2), || "new".into()).unwrap();
        assert_eq!(todos.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["open", "now", "new"]);
    }
}
