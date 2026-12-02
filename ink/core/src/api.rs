//! Rado's e-ink API v1 as the device uses it: `GET /v1/list` and the actions, over plain HTTP/1.1, one request per
//! connection. The list's contract is `ink/fixtures/list.json`, which Rado's tests write from its own types.

use chrono::{DateTime, FixedOffset, NaiveDate};
use serde::Deserialize;

use crate::config::Config;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct List {
    pub workspace: String,
    pub counts: Counts,
    pub last_refreshed: Option<DateTime<FixedOffset>>,
    /// Rado's source error, such as a failing Azure DevOps source and its next try.
    pub error: Option<String>,
    /// In Rado's rank order.
    pub rows: Vec<Row>,
    /// None from a Rado older than TefterInk.
    #[serde(default)]
    pub tefter: Option<Tefter>,
}

/// TefterInk's to-dos by day, as Rado sorts them on the laptop's date.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Tefter {
    /// The laptop's date, which the days count from.
    pub date: NaiveDate,
    /// Why Rado couldn't read the to-dos.
    pub problem: Option<String>,
    pub today: Vec<Todo>,
    pub tomorrow: Vec<Todo>,
    pub later: Vec<Todo>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Todo {
    pub id: String,
    pub text: String,
    pub note: String,
    pub done: bool,
    /// The day an item under Today was planned for, when that was before today.
    pub carried_from: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Counts {
    pub reviews: u32,
    pub mine: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub key: String,
    pub tab: Tab,
    pub tier: Tier,
    pub title: String,
    /// The ticket key the branch names. This and `holds_mine` default for a Rado older than the actions.
    #[serde(default)]
    pub ticket: Option<String>,
    pub age_hours: i64,
    /// Counts toward the counter: waiting on me.
    pub waiting: bool,
    /// The row holds a PR of mine, so hiding it is "Hide" rather than "Not mine".
    #[serde(default)]
    pub holds_mine: bool,
    pub draft: Option<Draft>,
}

/// The tabs the device tells apart; every other tab, and any added later, is `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tab {
    ReReview,
    Mine,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tier {
    Low,
    Urgent,
    /// Also any tier a later Rado adds, so the list still reads.
    #[serde(other)]
    Normal,
}

/// A review agent's draft at the PR's current commit; `linked` when Rado can open it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Draft {
    #[serde(default)]
    pub linked: bool,
}

#[derive(Debug, PartialEq)]
pub enum Fetched {
    Changed { list: Box<List>, etag: Option<String> },
    NotModified,
    Unauthorized,
}

/// What the device can ask Rado to do. All but `Refresh` act on one row or to-do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Every PR of the row, in the browser chosen in Rado, with the tab-group tag.
    Open,
    Ticket,
    Draft,
    /// Not mine on a review, Hide on a row with a PR of mine: Rado hides the row either way.
    Hide,
    /// Rado polls now.
    Refresh,
    /// Ticks or unticks a to-do, by its id.
    Check,
    Uncheck,
}

/// How Rado answered an action; its own error text comes back as the error.
#[derive(Debug, Clone, PartialEq)]
pub enum Acted {
    Done,
    /// The row is no longer in Rado's list: the device reloads it.
    Gone,
    Unauthorized,
}

fn request(config: &Config, method: &str, path: &str) -> String {
    format!("{method} {path} HTTP/1.1\r\nHost: {}:{}\r\nAuthorization: Bearer {}\r\nConnection: close\r\n", config.host, config.port, config.token)
}

pub fn list_request(config: &Config, etag: Option<&str>) -> String {
    let mut request = request(config, "GET", "/v1/list");
    if let Some(etag) = etag {
        request.push_str(&format!("If-None-Match: {etag}\r\n"));
    }
    request.push_str("\r\n");
    request
}

/// The request for `action`, on the row or to-do `key` unless it is `Refresh`.
pub fn action_request(config: &Config, action: Action, key: Option<&str>) -> String {
    let path = match action {
        Action::Open => "/v1/open",
        Action::Ticket => "/v1/ticket",
        Action::Draft => "/v1/draft",
        Action::Hide => "/v1/hide",
        Action::Refresh => "/v1/refresh",
        Action::Check => "/v1/check",
        Action::Uncheck => "/v1/uncheck",
    };
    let body = key.map(|key| serde_json::json!({ "key": key }).to_string()).unwrap_or_default();
    format!("{}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", request(config, "POST", path), body.len())
}

/// Splits a whole response into its status, ETag and body.
fn split(raw: &[u8]) -> Result<(u16, Option<String>, &[u8]), String> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("Rado's answer was cut off")?;
    let head = std::str::from_utf8(&raw[..split]).map_err(|_| "Rado's answer was not text")?;
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or("Rado's answer had no status")?;
    let etag = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("etag").then(|| value.trim().to_string())
    });
    Ok((status, etag, &raw[split + 4..]))
}

/// Rado's error text from an error answer.
fn error(status: u16, body: &[u8]) -> String {
    #[derive(Deserialize)]
    struct Error {
        error: String,
    }
    serde_json::from_slice::<Error>(body).map(|e| e.error).unwrap_or_else(|_| format!("Rado answered {status}"))
}

/// Reads a whole response to a list request. Rado's own error text comes back as the error.
pub fn parse_response(raw: &[u8]) -> Result<Fetched, String> {
    let (status, etag, body) = split(raw)?;
    match status {
        200 => {
            let list = serde_json::from_slice(body).map_err(|e| format!("Rado's list didn't read: {e}"))?;
            Ok(Fetched::Changed { list: Box::new(list), etag })
        }
        304 => Ok(Fetched::NotModified),
        401 => Ok(Fetched::Unauthorized),
        _ => Err(error(status, body)),
    }
}

/// Reads a whole response to an action.
pub fn parse_action_response(raw: &[u8]) -> Result<Acted, String> {
    let (status, _, body) = split(raw)?;
    match status {
        204 => Ok(Acted::Done),
        410 => Ok(Acted::Gone),
        401 => Ok(Acted::Unauthorized),
        _ => Err(error(status, body)),
    }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../fixtures/list.json");

    fn response(head: &str, body: &str) -> Vec<u8> {
        format!("{head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes()
    }

    #[test]
    fn fixture_tabsTheDeviceDoesntTellApart_areOther() {
        let list: List = serde_json::from_str(FIXTURE).unwrap();
        let tab = |key: &str| list.rows.iter().find(|r| r.key == key).unwrap().tab;
        assert_eq!((tab("pr:9"), tab("pr:1"), tab("pr:8"), tab("pr:4")), (Tab::Other, Tab::Other, Tab::Other, Tab::ReReview));
    }

    #[test]
    fn fixture_givesWhatTheActionsNeed() {
        let list: List = serde_json::from_str(FIXTURE).unwrap();
        let row = |key: &str| list.rows.iter().find(|r| r.key == key).unwrap();
        assert_eq!((row("pr:1").ticket.as_deref(), row("pr:1").holds_mine, &row("pr:1").draft), (Some("ABC-12"), false, &Some(Draft { linked: true })));
        let shared = row("branch:GitHub:feature/shared");
        assert_eq!((shared.holds_mine, &shared.draft), (true, &Some(Draft { linked: false })));
    }

    #[test]
    fn aListFromARadoWithoutActions_stillReads() {
        let row: Row = serde_json::from_str(r#"{"key":"pr:1","tab":"needsReview","tier":"normal","title":"T","ageHours":1,"waiting":true,"draft":{}}"#).unwrap();
        assert_eq!((row.ticket, row.holds_mine, row.draft), (None, false, Some(Draft { linked: false })));
    }

    #[test]
    fn actionRequest_postsTheRowsKeyAsJson() {
        let config = Config { host: "192.168.1.14".into(), port: 7878, token: "t0k".into() };
        let body = r#"{"key":"branch:GitHub:feat/\"q\""}"#;
        assert_eq!(
            action_request(&config, Action::Hide, Some("branch:GitHub:feat/\"q\"")),
            format!(
                "POST /v1/hide HTTP/1.1\r\nHost: 192.168.1.14:7878\r\nAuthorization: Bearer t0k\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
        );
        assert!(action_request(&config, Action::Refresh, None).starts_with("POST /v1/refresh HTTP/1.1\r\n"));
        assert!(action_request(&config, Action::Refresh, None).ends_with("Content-Length: 0\r\n\r\n"));
        let paths: Vec<String> = [Action::Open, Action::Ticket, Action::Draft, Action::Check, Action::Uncheck]
            .map(|a| action_request(&config, a, Some("pr:1")).split(' ').nth(1).unwrap().to_string())
            .into();
        assert_eq!(paths, ["/v1/open", "/v1/ticket", "/v1/draft", "/v1/check", "/v1/uncheck"]);
    }

    #[test]
    fn parseActionResponse_doneGoneRejectedOrRadosText() {
        assert_eq!(parse_action_response(&response("HTTP/1.1 204 No Content", "")), Ok(Acted::Done));
        let gone = response("HTTP/1.1 410 Gone", r#"{"error":"That row is gone; refresh the list"}"#);
        assert_eq!(parse_action_response(&gone), Ok(Acted::Gone));
        assert_eq!(parse_action_response(&response("HTTP/1.1 401 Unauthorized", r#"{"error":"unauthorized"}"#)), Ok(Acted::Unauthorized));
        let failed = response("HTTP/1.1 409 Conflict", r#"{"error":"That row's branch names no ticket"}"#);
        assert_eq!(parse_action_response(&failed), Err("That row's branch names no ticket".into()));
        assert_eq!(parse_action_response(&response("HTTP/1.1 404 Not Found", "")), Err("Rado answered 404".into()), "a Rado without actions");
    }

    #[test]
    fn fixture_givesTheToDosByDay() {
        let list: List = serde_json::from_str(FIXTURE).unwrap();
        let tefter = list.tefter.expect("to-dos in the fixture");
        let carried = tefter.today.iter().find(|t| t.carried_from.is_some()).expect("a carried to-do in the fixture");
        assert!(!carried.done);
        assert!(tefter.today.iter().any(|t| t.done) && !tefter.tomorrow.is_empty() && !tefter.later.is_empty());
    }

    #[test]
    fn aListFromARadoWithoutTefter_hasNoToDos() {
        let list: List = serde_json::from_str(r#"{"workspace":"W","counts":{"reviews":0,"mine":0},"lastRefreshed":null,"error":null,"rows":[]}"#).unwrap();
        assert_eq!(list.tefter, None);
    }

    #[test]
    fn aTierALaterRadoAdds_readsAsNormal() {
        assert_eq!(serde_json::from_str::<Tier>(r#""critical""#).unwrap(), Tier::Normal);
    }

    #[test]
    fn listRequest_sendsTokenAndEtag() {
        let config = Config { host: "192.168.1.14".into(), port: 7878, token: "t0k".into() };
        assert_eq!(
            list_request(&config, Some("\"abc\"")),
            "GET /v1/list HTTP/1.1\r\nHost: 192.168.1.14:7878\r\nAuthorization: Bearer t0k\r\nConnection: close\r\nIf-None-Match: \"abc\"\r\n\r\n"
        );
        assert!(!list_request(&config, None).contains("If-None-Match"));
    }

    #[test]
    fn parseResponse_200_givesListAndEtag() {
        let raw = response("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\netag: \"e1\"", FIXTURE);
        let Ok(Fetched::Changed { list, etag }) = parse_response(&raw) else { panic!() };
        assert_eq!(list.workspace, "Acme");
        assert_eq!(etag.as_deref(), Some("\"e1\""));
    }

    #[test]
    fn parseResponse_304And401() {
        assert_eq!(parse_response(&response("HTTP/1.1 304 Not Modified\r\nETag: \"e1\"", "")), Ok(Fetched::NotModified));
        assert_eq!(
            parse_response(&response("HTTP/1.1 401 Unauthorized", r#"{"error":"unauthorized"}"#)),
            Ok(Fetched::Unauthorized)
        );
    }

    #[test]
    fn parseResponse_failures_giveRadosTextOrWhatWentWrong() {
        assert_eq!(
            parse_response(&response("HTTP/1.1 500 Internal Server Error", r#"{"error":"Session is busy"}"#)),
            Err("Session is busy".into())
        );
        assert_eq!(parse_response(&response("HTTP/1.1 404 Not Found", "")), Err("Rado answered 404".into()));
        assert_eq!(parse_response(b"HTTP/1.1 200 OK\r\n"), Err("Rado's answer was cut off".into()));
        assert!(parse_response(&response("HTTP/1.1 200 OK", "{}")).unwrap_err().starts_with("Rado's list didn't read"));
    }
}
