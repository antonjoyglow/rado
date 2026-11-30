use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::score::{CommentStats, Provider, ReviewItem, ReviewState};
use crate::workspace::Tracker;

/// One PR inside a row; `state` is `None` for a PR on the same branch that I am not asked to review.
#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    /// Unique across sources; what `open_pr` takes.
    pub id: i64,
    pub provider: Provider,
    pub number: i64,
    pub repo: String,
    pub title: String,
    pub url: String,
    pub state: Option<ReviewState>,
    pub created_at: DateTime<Utc>,
    /// `None` for a related PR (its threads aren't fetched) or when its threads failed to load.
    pub updated_at: Option<DateTime<Utc>>,
    /// Set by the session from `rado-mcp`'s marks.
    pub agent_draft: Option<AgentDraft>,
}

/// A review draft an agent marked through `rado-mcp` at the PR's head commit.
#[derive(Debug, Clone, PartialEq, Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentDraft {
    /// Where `open_draft` goes, shown before it opens; `None` when Rado has no link to the draft.
    pub host: Option<String>,
}

/// An active PR on the same source branch as one of mine, where I am not a reviewer.
#[derive(Debug, Clone)]
pub struct Related {
    pub provider: Provider,
    pub id: i64,
    pub repo: String,
    pub title: String,
    pub branch: String,
    pub url: String,
    pub created_at: DateTime<Utc>,
}

/// A list row: one PR, or every PR sharing a source branch. The flattened fields describe the row as a whole:
/// `createdAt` is when its earliest PR assigned to me (or mine) was opened, and `updatedAt` the latest activity
/// across those PRs, a later sibling's opening included.
#[derive(Debug, Clone, Serialize, ts_rs::TS)]
#[ts(rename = "ReviewItem")]
#[serde(rename_all = "camelCase")]
pub struct ReviewRow {
    pub key: String,
    #[serde(flatten)]
    pub summary: ReviewItem,
    pub members: Vec<Member>,
    /// Age of the row's most recently opened PR; "Your PRs" sorts on it, newest first.
    pub newest_age_hours: i64,
    /// The tracker's issue key in the branch name, such as `ABC-12` in `feature/ABC-12-login`; none without a tracker.
    pub ticket: Option<String>,
}

/// Standards whose names look like keys: `fix/UTF-8`, `ISO-8601`, `SHA-256`.
const NOT_KEYS: [&str; 3] = ["UTF", "ISO", "SHA"];

/// The first `KEY-123` in a branch, upper-cased. With team `keys`, only those count, in any case, at the start
/// or after `/`, `-` or `_`; `hoo-342-343-title` gives the first number, `HOO-342`, and Jira's `MY_PROJ-12`
/// counts whole. Without them: letters and
/// digits starting with a letter, a dash and digits, standing alone between non-alphanumeric characters. An
/// upper-case key counts anywhere. With `any_case`, a lower-case one counts too in Linear's default shape,
/// `anton/eng-123-title`: letters only, right after a `/`, and followed by more name. `release-2026` and
/// `renovate/node-20` stay plain branches; `chore/node-18-upgrade` reads as a key, which team keys rule out.
pub fn ticket_key(branch: &str, any_case: bool, keys: &[String]) -> Option<String> {
    if !keys.is_empty() {
        return team_key(branch, keys);
    }
    let bytes = branch.as_bytes();
    let alnum = |i: usize| bytes.get(i).is_some_and(|b| b.is_ascii_alphanumeric());
    (0..bytes.len()).find_map(|start| {
        if !bytes[start].is_ascii_alphabetic() || branch[..start].chars().next_back().is_some_and(char::is_alphanumeric) {
            return None;
        }
        let mut i = start;
        while alnum(i) {
            i += 1;
        }
        let prefix = &branch[start..i];
        if bytes.get(i) != Some(&b'-') || NOT_KEYS.iter().any(|k| k.eq_ignore_ascii_case(prefix)) {
            return None;
        }
        let digits = i + 1;
        let mut end = digits;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        // `CVE-2024-3094`: a second dash and digits make an id, not a key.
        if end == digits || letter_or_digit_at(branch, end) || (bytes.get(end) == Some(&b'-') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit)) {
            return None;
        }
        let upper = !prefix.bytes().any(|b| b.is_ascii_lowercase());
        let linear_shape = start > 0
            && bytes[start - 1] == b'/'
            && prefix.bytes().all(|b| b.is_ascii_alphabetic())
            && matches!(bytes.get(end), Some(b'-' | b'_'));
        (upper || (any_case && linear_shape)).then(|| branch[start..end].to_ascii_uppercase())
    })
}

fn team_key(branch: &str, keys: &[String]) -> Option<String> {
    let bytes = branch.as_bytes();
    let alnum = |i: usize| bytes.get(i).is_some_and(|b| b.is_ascii_alphanumeric());
    (0..bytes.len()).find_map(|start| {
        if start > 0 && !matches!(bytes[start - 1], b'/' | b'-' | b'_') {
            return None;
        }
        let mut i = start;
        while alnum(i) || bytes.get(i) == Some(&b'_') {
            i += 1;
        }
        let prefix = &branch[start..i];
        if i == start || bytes.get(i) != Some(&b'-') || !keys.iter().any(|k| k.eq_ignore_ascii_case(prefix)) {
            return None;
        }
        let digits = i + 1;
        let mut end = digits;
        while bytes.get(end).is_some_and(u8::is_ascii_digit) {
            end += 1;
        }
        (end > digits && !letter_or_digit_at(branch, end)).then(|| branch[start..end].to_ascii_uppercase())
    })
}

/// Whether the character starting at byte `at` is a letter or digit in any script, so `ABC-12ä` holds no key.
/// `at` must be a char boundary.
fn letter_or_digit_at(branch: &str, at: usize) -> bool {
    branch[at..].chars().next().is_some_and(char::is_alphanumeric)
}

/// Source branches that unrelated PRs share: long-lived branches (`dev`→`qa` syncs in two repos are two changes) and
/// GitHub's web-editor default, `patch-1`, `patch-2`, ….
pub fn shared_name(branch: &str) -> bool {
    const LONG_LIVED: [&str; 15] = [
        "main", "master", "trunk", "dev", "develop", "development", "qa", "test", "testing", "uat", "stage", "staging", "prod", "production", "release",
    ];
    LONG_LIVED.iter().any(|name| name.eq_ignore_ascii_case(branch))
        || branch.strip_prefix("patch-").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Groups my ranked PRs by source branch, adds the related PRs on those branches, and orders rows by score.
/// Rows carry ticket keys only when the workspace has a tracker.
pub fn group(items: &[ReviewItem], related: &[Related], urls: &HashMap<i64, String>, tracker: &Tracker) -> Vec<ReviewRow> {
    let mut groups: Vec<(Provider, &str, Vec<&ReviewItem>)> = Vec::new();
    for item in items {
        let joinable = !shared_name(&item.branch);
        match groups.iter_mut().find(|(provider, branch, _)| joinable && *provider == item.provider && *branch == item.branch) {
            Some((_, _, members)) => members.push(item),
            None => groups.push((item.provider, &item.branch, vec![item])),
        }
    }

    let mut rows: Vec<ReviewRow> = groups
        .into_iter()
        .map(|(provider, branch, mut mine)| {
            // The lead names the row: its state picks the tab, its score places the row. A PR waiting on me leads, so a
            // row that counts as waiting also shows as the work waiting, not as the approved PR beside it; a review leads
            // a PR that waits only for a reply to a mention, which the Mentions tab shows anyway.
            let stale = |i: &ReviewItem| i.state == ReviewState::Stale;
            mine.sort_by(|a, b| {
                a.hidden
                    .cmp(&b.hidden)
                    .then(stale(a).cmp(&stale(b)))
                    .then(b.waits_on_work().cmp(&a.waits_on_work()))
                    .then(b.actionable.cmp(&a.actionable))
                    .then(b.score.cmp(&a.score))
            });
            let others: Vec<&Related> = related.iter().filter(|r| r.provider == provider && r.branch == branch).collect();
            let lead = mine[0];
            let comments = mine.iter().filter_map(|m| m.comments).reduce(|a, b| CommentStats {
                total: a.total + b.total,
                open_threads: a.open_threads + b.open_threads,
            });
            let created_at = mine.iter().map(|m| m.created_at).min().unwrap_or(lead.created_at);
            // The row names a release target when any of my PRs on the branch merges into one, not only the lead.
            let release = mine.iter().find(|m| m.release_target);
            let summary = ReviewItem {
                target: release.map_or_else(|| lead.target.clone(), |m| m.target.clone()),
                release_target: release.is_some(),
                hidden: mine.iter().all(|m| m.hidden),
                required: mine.iter().any(|m| m.required),
                via_group: mine.iter().all(|m| m.via_group),
                draft: mine.iter().all(|m| m.draft),
                age_hours: mine.iter().map(|m| m.age_hours).max().unwrap_or_default(),
                created_at,
                // A sibling opened after the earliest PR is activity on the row too.
                updated_at: mine
                    .iter()
                    .map(|m| m.updated_at.unwrap_or(m.created_at))
                    .max()
                    .and_then(|at| crate::score::activity_after(at, created_at)),
                approvals: mine.iter().map(|m| m.approvals).sum(),
                objections: mine.iter().map(|m| m.objections).sum(),
                comments,
                mention: mine.iter().filter(|m| !m.hidden).filter_map(|m| m.mention.clone()).max_by_key(|m| m.at),
                actionable: mine.iter().any(|m| m.actionable && !m.hidden),
                ..lead.clone()
            };
            let members = mine
                .iter()
                .map(|m| Member {
                    id: m.id,
                    provider: m.provider,
                    number: m.number,
                    repo: m.repo.clone(),
                    title: m.title.clone(),
                    url: urls.get(&m.id).cloned().unwrap_or_default(),
                    state: Some(m.state),
                    created_at: m.created_at,
                    updated_at: m.updated_at,
                    agent_draft: None,
                })
                .chain(others.iter().map(|r| Member {
                    id: r.id,
                    provider: r.provider,
                    number: r.id,
                    repo: r.repo.clone(),
                    title: r.title.clone(),
                    url: r.url.clone(),
                    state: None,
                    created_at: r.created_at,
                    updated_at: None,
                    agent_draft: None,
                }))
                .collect::<Vec<_>>();
            let key = if members.len() > 1 { format!("branch:{provider:?}:{branch}") } else { format!("pr:{}", lead.id) };
            let newest_age_hours = mine.iter().map(|m| m.age_hours).min().unwrap_or_default();
            let ticket = match tracker {
                Tracker::None => None,
                Tracker::Jira { keys, .. } => ticket_key(branch, false, keys),
                Tracker::Linear { keys, .. } => ticket_key(branch, true, keys),
            };
            ReviewRow { key, summary, members, newest_age_hours, ticket }
        })
        .collect();
    rows.sort_by(|a, b| b.summary.score.cmp(&a.summary.score).then(b.summary.age_hours.cmp(&a.summary.age_hours)));
    rows
}

/// The counter's two numbers, counted in rows: rows waiting on my review, and rows of mine that need work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, ts_rs::TS)]
pub struct Counts {
    pub reviews: u32,
    pub mine: u32,
}

/// A hidden row is never actionable, so the rows counted are the ones that are.
pub fn counts(rows: &[ReviewRow]) -> Counts {
    let mut counts = Counts::default();
    for row in rows.iter().filter(|r| r.summary.actionable) {
        match row.summary.state {
            ReviewState::Mine => counts.mine += 1,
            _ => counts.reviews += 1,
        }
    }
    counts
}

/// Text for sharing: a lone PR is its link; an aggregate is one `repo: link` line per PR.
pub fn share_text(members: &[Member]) -> String {
    match members {
        [only] => only.url.clone(),
        _ => members.iter().map(|m| format!("{}: {}", m.repo, m.url)).collect::<Vec<_>>().join("\n"),
    }
}

/// Links to open for a row, each tagged `#rado=<branch>` for the Rado browser extension (browser-extension/),
/// which titles the tab `repo:branch`. An aggregate adds `&group`, so its tabs share a tab group.
pub fn open_urls(row: &ReviewRow) -> Vec<String> {
    let group = if row.members.len() > 1 { "&group" } else { "" };
    let tag = format!("#rado={}{group}", crate::ado::urlencode(&row.summary.branch));
    row.members.iter().map(|m| format!("{}{tag}", m.url)).collect()
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;
    use crate::score::Tier;

    fn item(id: i64, repo: &str, branch: &str, score: i32) -> ReviewItem {
        ReviewItem {
            id,
            provider: Provider::Ado,
            number: id,
            title: format!("PR {id}"),
            repo: repo.into(),
            branch: branch.into(),
            author: "A".into(),
            target: "dev".into(),
            release_target: false,
            age_hours: id,
            created_at: at(-id),
            updated_at: None,
            required: false,
            via_group: false,
            draft: false,
            state: ReviewState::NeedsReview,
            score,
            tier: Tier::Normal,
            hidden: false,
            approvals: 1,
            objections: 0,
            comments: None,
            mention: None,
            actionable: true,
        }
    }

    fn counted(items: &[ReviewItem]) -> Counts {
        counts(&group(items, &[], &HashMap::new(), &Tracker::None))
    }

    /// One PR on its own branch, in `state`, waiting on me when `actionable`.
    fn alone(id: i64, state: ReviewState, actionable: bool, hidden: bool) -> ReviewItem {
        ReviewItem { state, actionable, hidden, ..item(id, "Api", &format!("b{id}"), 50) }
    }

    #[test]
    fn counts_noRows_isZeroZero() {
        assert_eq!(counted(&[]), Counts::default());
    }

    #[test]
    fn counts_approvedOrWaitingOnAuthor_isNotCounted() {
        let rows = [alone(1, ReviewState::Approved, false, false), alone(2, ReviewState::WaitingOnAuthor, false, false)];
        assert_eq!(counted(&rows), Counts::default());
    }

    #[test]
    fn counts_reviewsToDo_countAsReviews_andMyPrsNeedingWorkAsMine() {
        let rows = [
            alone(1, ReviewState::NeedsReview, true, false),
            alone(2, ReviewState::ReReview, true, false),
            alone(3, ReviewState::Mine, true, false),
            alone(4, ReviewState::Mine, false, false),
        ];
        assert_eq!(counted(&rows), Counts { reviews: 2, mine: 1 });
    }

    #[test]
    fn counts_hiddenRows_areNotCounted() {
        let rows = [alone(1, ReviewState::NeedsReview, true, true), alone(2, ReviewState::Mine, true, true)];
        assert_eq!(counted(&rows), Counts::default());
    }

    #[test]
    fn group_prWaitingOnMe_leadsItsRow_overAHigherScoredApprovedOne() {
        let approved = ReviewItem { state: ReviewState::Approved, actionable: false, ..item(1, "Api", "feature/x", 70) };
        let draft_review = ReviewItem { draft: true, ..item(2, "Web", "feature/x", 10) };
        let rows = group(&[approved, draft_review], &[], &HashMap::new(), &Tracker::None);
        let row = &rows[0];
        assert_eq!((row.summary.id, row.summary.state, row.summary.score), (2, ReviewState::NeedsReview, 10), "the row is the review to do");
        assert_eq!(row.members.iter().map(|m| m.id).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(counts(&rows), Counts { reviews: 1, mine: 0 });
    }

    #[test]
    fn group_reviewOnTheBranchOfMyPrThatNeedsNothing_leadsAndCountsAsAReview() {
        let my_pr = ReviewItem { state: ReviewState::Mine, actionable: false, ..item(1, "Api", "feature/x", 90) };
        let rows = group(&[my_pr, item(2, "Web", "feature/x", 50)], &[], &HashMap::new(), &Tracker::None);
        assert_eq!(rows[0].summary.state, ReviewState::NeedsReview);
        assert_eq!(counts(&rows), Counts { reviews: 1, mine: 0 });
    }

    #[test]
    fn group_twoPrsWaitingOnMe_theHigherScoreLeads() {
        let my_pr_needing_work = ReviewItem { state: ReviewState::Mine, objections: 1, ..item(1, "Api", "feature/x", 90) };
        let rows = group(&[item(2, "Web", "feature/x", 50), my_pr_needing_work], &[], &HashMap::new(), &Tracker::None);
        assert_eq!(rows[0].summary.state, ReviewState::Mine);
        assert_eq!(counts(&rows), Counts { reviews: 0, mine: 1 });
    }

    #[test]
    fn group_rowWhosePrWaitingOnMeIsHidden_isNotActionable() {
        let hidden_review = ReviewItem { hidden: true, ..item(1, "Api", "feature/x", 60) };
        let approved = ReviewItem { state: ReviewState::Approved, actionable: false, ..item(2, "Web", "feature/x", 10) };
        let rows = group(&[hidden_review.clone(), approved], &[], &HashMap::new(), &Tracker::None);
        assert!(!rows[0].summary.hidden && !rows[0].summary.actionable);
        assert_eq!((rows[0].summary.id, rows[0].summary.state), (2, ReviewState::Approved), "a hidden PR never leads a visible row");
        assert_eq!(counts(&rows), Counts::default());

        let all_hidden = group(&[hidden_review], &[], &HashMap::new(), &Tracker::None);
        assert!(all_hidden[0].summary.hidden && !all_hidden[0].summary.actionable, "the list's next review relies on this");
    }

    #[test]
    fn group_reviewLeadsAnApprovedPrWaitingOnlyForAReply() {
        let mention = Some(crate::score::Mention { by: "ann".into(), at: at(-1) });
        let asked = ReviewItem { state: ReviewState::Approved, mention, ..item(1, "Api", "feature/x", 40) };
        let rows = group(&[asked, ReviewItem { draft: true, ..item(2, "Web", "feature/x", 10) }], &[], &HashMap::new(), &Tracker::None);
        assert_eq!((rows[0].summary.id, rows[0].summary.state), (2, ReviewState::NeedsReview));
        assert!(rows[0].summary.mention.is_some(), "the row still shows in Mentions");
    }

    #[test]
    fn group_rowMention_isTheLatestOfItsVisiblePrs() {
        let mention = |by: &str, hour: i64| Some(crate::score::Mention { by: by.into(), at: at(hour) });
        let older = ReviewItem { mention: mention("ann", -3), ..item(1, "Api", "feature/x", 60) };
        let newer_hidden = ReviewItem { mention: mention("bob", -1), hidden: true, ..item(2, "Web", "feature/x", 50) };
        let rows = group(&[older, newer_hidden.clone()], &[], &HashMap::new(), &Tracker::None);
        assert_eq!(rows[0].summary.mention.as_ref().map(|m| m.by.as_str()), Some("ann"));
        assert_eq!(group(&[newer_hidden], &[], &HashMap::new(), &Tracker::None)[0].summary.mention, None);
    }

    #[test]
    fn counts_aBranchRowWithTwoReviews_countsOnce() {
        let rows = [item(1, "Api", "feature/x", 60), item(2, "Web", "feature/x", 50)];
        assert_eq!(counted(&rows), Counts { reviews: 1, mine: 0 });
    }

    /// A time `hours` from a fixed noon; negative is earlier.
    fn at(hours: i64) -> DateTime<Utc> {
        "2026-11-04T12:00:00Z".parse::<DateTime<Utc>>().unwrap() + chrono::Duration::hours(hours)
    }

    #[test]
    fn group_aggregate_takesEarliestCreatedAndLatestKnownUpdate() {
        let mut a = item(1, "Api", "feature/x", 60);
        a.updated_at = Some(at(-1));
        let mut b = item(5, "Core", "feature/x", 50);
        b.updated_at = Some(at(-3));
        let c = item(3, "WebApp", "feature/x", 40);
        let rows = group(&[a, b, c], &[], &urls(&[1, 3, 5]), &Tracker::None);
        assert_eq!((rows[0].summary.created_at, rows[0].summary.updated_at), (at(-5), Some(at(-1))));
        assert_eq!(rows[0].members.iter().map(|m| m.updated_at).collect::<Vec<_>>(), [Some(at(-1)), Some(at(-3)), None]);
    }

    #[test]
    fn group_quietSiblingOpenedLater_isTheRowsLatestActivity() {
        let mut old = item(120, "Api", "feature/x", 60);
        old.updated_at = Some(at(-96));
        let fresh = item(1, "Core", "feature/x", 50);
        let rows = group(&[old, fresh], &[], &urls(&[1, 120]), &Tracker::None);
        assert_eq!((rows[0].summary.created_at, rows[0].summary.updated_at), (at(-120), Some(at(-1))));
    }

    #[test]
    fn group_noThreadsLoaded_hasNoUpdate() {
        let rows = group(&[item(1, "Api", "feature/x", 60)], &[], &urls(&[1]), &Tracker::None);
        assert_eq!(rows[0].summary.updated_at, None);
    }

    fn urls(ids: &[i64]) -> HashMap<i64, String> {
        ids.iter().map(|id| (*id, format!("https://x/{id}"))).collect()
    }

    #[test]
    fn group_sameBranchAcrossRepos_isOneRowWithAllMembers() {
        let items = [item(1, "Api", "feature/x", 60), item(2, "Core", "feature/x", 70), item(3, "WebApp", "feature/y", 50)];
        let rows = group(&items, &[], &urls(&[1, 2, 3]), &Tracker::None);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].key, "branch:Ado:feature/x");
        assert_eq!(rows[0].summary.id, 2, "the highest-scored PR leads the row");
        assert_eq!(rows[0].summary.approvals, 2);
        assert_eq!((rows[0].summary.age_hours, rows[0].newest_age_hours), (2, 1), "oldest and newest PR ages");
        assert_eq!(rows[0].members.iter().map(|m| m.id).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(rows[1].key, "pr:3");
    }

    #[test]
    fn group_sharedBranchNameAcrossRepos_isOneRowPerPr() {
        let items = [
            item(1, "Api", "main", 60),
            item(2, "Core", "main", 55),
            item(3, "Api", "dev", 50),
            item(4, "Core", "Develop", 45),
            item(5, "Web", "Develop", 40),
            item(6, "Api", "patch-1", 35),
            item(7, "Core", "patch-1", 30),
            item(8, "Api", "patch-12", 25),
            item(9, "Core", "patch-12", 20),
        ];
        let rows = group(&items, &[], &urls(&[1, 2, 3, 4, 5, 6, 7, 8, 9]), &Tracker::None);
        assert_eq!(rows.iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["pr:1", "pr:2", "pr:3", "pr:4", "pr:5", "pr:6", "pr:7", "pr:8", "pr:9"]);
        assert_eq!(open_urls(&rows[0]), ["https://x/1#rado=main"], "a lone PR's tab joins no tab group");
    }

    #[test]
    fn group_branchMerelyContainingASharedName_stillGroupsAcrossRepos() {
        for branch in ["feature/main-menu", "dev-tools", "patch-1-fix", "patch-", "users/me/dev"] {
            let rows = group(&[item(1, "Api", branch, 60), item(2, "Core", branch, 50)], &[], &urls(&[1, 2]), &Tracker::None);
            assert_eq!(rows.len(), 1, "{branch}");
        }
    }

    #[test]
    fn group_siblingIntoReleaseBranch_namesThatTargetOnTheRow() {
        let mut sibling = item(2, "Core", "feature/x", 50);
        (sibling.target, sibling.release_target) = ("qa".into(), true);
        let rows = group(&[item(1, "Api", "feature/x", 60), sibling], &[], &urls(&[1, 2]), &Tracker::None);
        assert_eq!(rows[0].summary.id, 1, "the lead merges into dev");
        assert_eq!((rows[0].summary.target.as_str(), rows[0].summary.release_target), ("qa", true));
        let plain = group(&[item(1, "Api", "feature/x", 60), item(2, "Core", "feature/x", 50)], &[], &urls(&[1, 2]), &Tracker::None);
        assert_eq!((plain[0].summary.target.as_str(), plain[0].summary.release_target), ("dev", false));
    }

    #[test]
    fn group_relatedPrOnMyBranch_joinsAsUnreviewedMember() {
        let related = [
            Related { provider: Provider::Ado, id: 9, repo: "WebApp".into(), title: "ui".into(), branch: "feature/x".into(), url: "https://x/9".into(), created_at: at(-9) },
            Related { provider: Provider::Ado, id: 8, repo: "WebApp".into(), title: "other".into(), branch: "feature/z".into(), url: "https://x/8".into(), created_at: at(-8) },
        ];
        let rows = group(&[item(1, "Api", "feature/x", 60)], &related, &urls(&[1]), &Tracker::None);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].members.len(), 2);
        assert!(rows[0].members[1].state.is_none());
    }

    #[test]
    fn group_partlyHidden_isVisibleAndLedByAVisiblePr() {
        let mut hidden = item(2, "Core", "feature/x", 90);
        hidden.hidden = true;
        let rows = group(&[hidden, item(1, "Api", "feature/x", 60)], &[], &urls(&[1, 2]), &Tracker::None);
        assert!(!rows[0].summary.hidden);
        assert_eq!(rows[0].summary.id, 1);
    }

    #[test]
    fn group_commentsSumOnlyKnownCounts() {
        let mut a = item(1, "Api", "feature/x", 60);
        a.comments = Some(CommentStats { total: 3, open_threads: 1 });
        let mut b = item(2, "Core", "feature/x", 50);
        b.comments = Some(CommentStats { total: 2, open_threads: 2 });
        let c = item(3, "WebApp", "feature/x", 40);
        let rows = group(&[a, b, c], &[], &urls(&[1, 2, 3]), &Tracker::None);
        assert_eq!(rows[0].summary.comments, Some(CommentStats { total: 5, open_threads: 3 }));
    }

    #[test]
    fn openUrls_aggregate_tagsEveryLinkWithTheEncodedBranch() {
        let items = [item(1, "Api", "feature/x y", 60), item(2, "Core", "feature/x y", 50)];
        let rows = group(&items, &[], &urls(&[1, 2]), &Tracker::None);
        assert_eq!(open_urls(&rows[0]), ["https://x/1#rado=feature%2Fx%20y&group", "https://x/2#rado=feature%2Fx%20y&group"]);
    }

    #[test]
    fn openUrls_singlePr_isTaggedWithoutGroup() {
        let rows = group(&[item(1, "Api", "feature/x", 60)], &[], &urls(&[1]), &Tracker::None);
        assert_eq!(open_urls(&rows[0]), ["https://x/1#rado=feature%2Fx"]);
    }

    #[test]
    fn group_staleAndFreshOnOneBranch_isLedByTheFreshPr() {
        let mut stale = item(2, "Core", "feature/x", 90);
        stale.state = ReviewState::Stale;
        stale.actionable = false;
        let rows = group(&[stale, item(1, "Api", "feature/x", 60)], &[], &urls(&[1, 2]), &Tracker::None);
        assert_eq!((rows[0].summary.id, rows[0].summary.state, rows[0].summary.actionable), (1, ReviewState::NeedsReview, true));
    }

    #[test]
    fn group_sameBranchOnGitHubAndAzureDevOps_isTwoRows() {
        let mut github = item(500, "rado", "feature/x", 70);
        (github.provider, github.number) = (Provider::GitHub, 4);
        let related = [Related { provider: Provider::Ado, id: 9, repo: "WebApp".into(), title: "ui".into(), branch: "feature/x".into(), url: "https://x/9".into(), created_at: at(-9) }];
        let rows = group(&[github, item(1, "Api", "feature/x", 60)], &related, &urls(&[1, 500]), &Tracker::None);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].key.as_str(), rows[0].members.len(), rows[0].members[0].number), ("pr:500", 1, 4));
        assert_eq!((rows[1].key.as_str(), rows[1].members.len()), ("branch:Ado:feature/x", 2), "Azure DevOps related PRs join only the Azure DevOps row");
    }

    fn on(provider: Provider, branch: &str) -> ReviewItem {
        ReviewItem { provider, ..item(1, "Api", branch, 60) }
    }

    fn jira() -> Tracker {
        Tracker::Jira { site: "acme.atlassian.net".into(), keys: Vec::new() }
    }

    fn linear() -> Tracker {
        Tracker::Linear { workspace: "acme".into(), keys: Vec::new() }
    }

    #[test]
    fn group_branchWithIssueKey_carriesTheTicketOnBothProviders() {
        for provider in [Provider::Ado, Provider::GitHub] {
            let rows = group(&[on(provider, "feature/ABC-12-login")], &[], &urls(&[1]), &jira());
            assert_eq!(rows[0].ticket.as_deref(), Some("ABC-12"), "{provider:?}");
        }
        let rows = group(&[on(Provider::GitHub, "anton/eng-123-add-login")], &[], &urls(&[1]), &linear());
        assert_eq!(rows[0].ticket.as_deref(), Some("ENG-123"));
    }

    #[test]
    fn group_noTracker_hasNoTicketOnEitherProvider() {
        for provider in [Provider::Ado, Provider::GitHub] {
            assert_eq!(group(&[on(provider, "feature/ABC-12-login")], &[], &urls(&[1]), &Tracker::None)[0].ticket, None, "{provider:?}");
        }
    }

    #[test]
    fn group_githubBranchWithStandardName_hasNoTicket() {
        for tracker in [jira(), linear()] {
            for branch in ["fix/UTF-8", "fix/utf-8-decoding", "feature/ISO-8601-dates", "chore/SHA-256"] {
                assert_eq!(group(&[on(Provider::GitHub, branch)], &[], &urls(&[1]), &tracker)[0].ticket, None, "{branch} with {tracker:?}");
            }
        }
    }

    #[test]
    fn ticketKey_upperCase_findsTheKeyInCommonBranchShapes() {
        for (branch, key) in [
            ("ABC-12", Some("ABC-12")),
            ("feature/ABC-12", Some("ABC-12")),
            ("epic/ABC-4640", Some("ABC-4640")),
            ("bugfix/ABC-7_null-check", Some("ABC-7")),
            ("users/me/X2Y-99-fix", Some("X2Y-99")),
            ("feature/login-ABC-12", Some("ABC-12")),
            ("fix/UTF-8", None),
            ("feature/ISO-8601", None),
            ("SHA-256-pin", None),
            ("security/CVE-2024-3094", None),
            ("feature/CVE-42-patch", Some("CVE-42")),
            ("feature/abc-12-login", None),
            ("feature/NOTE-", None),
            ("release-2026", None),
            ("feature/MYABC-12x", None),
            ("featureABC-12", None),
            ("feature/HÖO-12", None),
            ("ÄBC-12", None),
            ("feature/über-ABC-12", Some("ABC-12")),
            ("feature/ABC-12ä", None),
            ("main", None),
        ] {
            assert_eq!(ticket_key(branch, false, &[]).as_deref(), key, "{branch}");
        }
    }

    #[test]
    fn ticketKey_anyCase_takesLinearBranchesAndUpperCasesTheKey() {
        for (branch, key) in [
            ("anton/eng-123-add-login", Some("ENG-123")),
            ("anton/Eng-12_title", Some("ENG-12")),
            ("feature/ABC-12", Some("ABC-12")),
            ("anton/eng-123", None),
            ("eng-7-fix", None),
            ("phase-2-rollout", None),
            ("release/v2-1-hotfix", None),
            ("release-2026", None),
            ("renovate/node-20", None),
            ("dependabot/npm_and_yarn/vite-5.4.2", None),
            ("upgrade-node-20-lts", None),
            ("fix/utf-8-decoding", None),
            ("docs/iso-8601-dates", None),
            ("ci/sha-256-pin", None),
            ("anton/add-eng-12-x", None),
        ] {
            assert_eq!(ticket_key(branch, true, &[]).as_deref(), key, "{branch}");
        }
    }

    /// Real branch names from a GitHub repo whose Linear team key is `HOO`: (branch, with keys `HOO`, with no keys).
    const HOO_BRANCHES: [(&str, Option<&str>, Option<&str>); 22] = [
        ("claude/hoo-342-343-355-player-card-panels", Some("HOO-342"), None),
        ("antoncharalampidis/hoo-243-246-contracts-table", Some("HOO-243"), None),
        ("codex/hoo-190-211-219-222-corrections", Some("HOO-190"), None),
        ("codex/hoo-130-132-133-evidence", Some("HOO-130"), None),
        ("hoo-312-overall-tournament-ranks", Some("HOO-312"), None),
        ("hoo-315-shot-assist-quality", Some("HOO-315"), None),
        ("antonchar/dependabot-120-d7f992", None, Some("DEPENDABOT-120")),
        ("codex/luna-6-high-default", None, Some("LUNA-6")),
        ("claude/sprint-3-player-deepdive", None, Some("SPRINT-3")),
        ("codex/sprint-2-tactical-direction", None, Some("SPRINT-2")),
        ("arch/wave-7-tickerq-migration", None, Some("WAVE-7")),
        ("arch/wave-3-user-slices", None, Some("WAVE-3")),
        ("codex/sprint-1-linear-stories", None, Some("SPRINT-1")),
        ("jtsompos/hoo-404-fit-pooling", Some("HOO-404"), Some("HOO-404")),
        ("codex/hoo-427-player-characteristics-v1", Some("HOO-427"), Some("HOO-427")),
        ("antonchar/hoo-436-completion-and-progress-f6da32", Some("HOO-436"), Some("HOO-436")),
        ("admin/hoo-344-season-development-chart-separate-domestic-vs-european", Some("HOO-344"), Some("HOO-344")),
        ("research/hoo-387-synergy-eda", Some("HOO-387"), Some("HOO-387")),
        ("dependabot/npm_and_yarn/hoopwise-ui/pnpm-d06417c1ec", None, None),
        ("claude/pnpm-deps-2026-10-30", None, None),
        ("antonchar/primeng-22-1-4", None, None),
        ("antonchar/timescale-4gb-settings", None, None),
    ];

    #[test]
    fn ticketKey_linearRepoBranches_teamKeysMatchOnlyHooAndNoKeysKeepTheOldHeuristic() {
        let keys = ["HOO".to_string()];
        for (branch, with_keys, without) in HOO_BRANCHES {
            assert_eq!(ticket_key(branch, true, &keys).as_deref(), with_keys, "{branch} with HOO");
            assert_eq!(ticket_key(branch, true, &[]).as_deref(), without, "{branch} without keys");
        }
    }

    #[test]
    fn ticketKey_teamKeys_matchAnyCaseAtABoundaryOnly() {
        let keys = ["HOO".to_string(), "ABC".to_string(), "MY_PROJ".to_string()];
        for (branch, key) in [
            ("feature/ABC-12-login", Some("ABC-12")),
            ("feature/MY_PROJ-12", Some("MY_PROJ-12")),
            ("feature/proj-12", None),
            ("bugfix/HOO-7_null-check", Some("HOO-7")),
            ("feature/über-hoo-5", Some("HOO-5")),
            ("feature/ühoo-5", None),
            ("feature/hoo-12ü", None),
            ("feature/login-abc-12", Some("ABC-12")),
            ("feature/x_Hoo-7", Some("HOO-7")),
            ("chore/node-18-upgrade", None),
            ("feature/xhoo-12", None),
            ("feature/hoo.12", None),
            ("feature/hoo-", None),
            ("feature/hoo-12x", None),
            ("feature/hoo-v2", None),
            ("feature/ENG-12", None),
        ] {
            assert_eq!(ticket_key(branch, false, &keys).as_deref(), key, "{branch}");
        }
    }

    #[test]
    fn group_trackerWithTeamKeys_usesThem() {
        let tracker = Tracker::Linear { workspace: "acme".into(), keys: vec!["HOO".into()] };
        let ticket = |branch: &str| group(&[on(Provider::GitHub, branch)], &[], &urls(&[1]), &tracker)[0].ticket.clone();
        assert_eq!(ticket("hoo-312-overall-tournament-ranks").as_deref(), Some("HOO-312"));
        assert_eq!(ticket("claude/sprint-3-player-deepdive"), None);
    }

    #[test]
    fn shareText_singlePr_isTheBareLink() {
        let rows = group(&[item(1, "Api", "feature/x", 60)], &[], &urls(&[1]), &Tracker::None);
        assert_eq!(share_text(&rows[0].members), "https://x/1");
    }

    #[test]
    fn shareText_aggregate_isRepoPrefixedLines() {
        let items = [item(1, "Api", "feature/x", 60), item(2, "Core", "feature/x", 50)];
        let rows = group(&items, &[], &urls(&[1, 2]), &Tracker::None);
        assert_eq!(share_text(&rows[0].members), "Api: https://x/1\nCore: https://x/2");
    }
}
