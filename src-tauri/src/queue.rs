//! The review queue that Rado exports for its MCP server (`src/bin/rado-mcp.rs`). This file uses only serde,
//! serde_json, chrono and indexmap, so the server can include it without Tauri.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Utc};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

pub const QUEUE_FILE: &str = "queue.json";
pub const DRAFTS_FILE: &str = "agent-drafts.json";
/// Held while a draft is recorded, so two agents marking at once don't drop each other's mark.
pub const DRAFTS_LOCK_FILE: &str = "agent-drafts.lock";
/// Where each draft can be read, beside `DRAFTS_FILE` rather than in it, so an older `rado-mcp` still reads the marks.
pub const DRAFT_LINKS_FILE: &str = "agent-draft-links.json";
/// Replies to mentions, apart from `DRAFTS_FILE`, so a reply and a review on one PR don't replace each other.
pub const REPLY_DRAFTS_FILE: &str = "agent-reply-drafts.json";
/// The drafts file keeps the newest marks only, so it stays small.
pub const MAX_DRAFTS: usize = 500;
pub const MAX_DRAFT_URL: usize = 2048;
const SETTINGS_FILE: &str = "settings.json";
/// The queue file's schema. Bump it only for a change an older `rado-mcp` would misread: readers ignore fields they
/// don't know, so an added field needs no bump.
/// 2 (0.13.0): PRs with a `mention`, which a schema-1 reader would take for reviews.
pub const QUEUE_SCHEMA: u32 = 2;

/// Letters, digits and dashes only, so an id read from a hand-edited file can't point outside the data folder.
pub fn is_workspace_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Where the app saves its settings and `rado-mcp` finds the workspaces: in the data folder itself.
pub fn settings_path(root: &Path) -> PathBuf {
    root.join(SETTINGS_FILE)
}

/// Where a workspace keeps its queue, drafts, votes and hidden PRs.
pub fn workspace_dir(root: &Path, id: &str) -> PathBuf {
    root.join("workspaces").join(id)
}

/// The PRs waiting on my review or my reply to a mention at the last successful poll; not hidden.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Queue {
    /// `QUEUE_SCHEMA` when written; files from before 0.11.0 have none and are schema 1.
    #[serde(default = "first_schema")]
    pub schema_version: u32,
    pub refreshed: DateTime<Utc>,
    /// The Azure DevOps organization; empty for a workspace with GitHub only.
    pub organization: String,
    pub poll_minutes: u32,
    /// Sources whose last poll failed or came back partial (`azureDevOps`, `gitHub`): some of their PRs may be missing
    /// from `branches`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_sources: Vec<String>,
    /// Best-ranked first. One branch is one change, even when it spans several repos.
    pub branches: Vec<Branch>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Branch {
    pub branch: String,
    pub prs: Vec<QueuedPr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedPr {
    /// `azureDevOps` or `gitHub`; files written before GitHub was queued have Azure DevOps PRs only.
    #[serde(default = "azure_dev_ops")]
    pub provider: String,
    /// Unique across providers: the Azure DevOps PR id, or GitHub's database id. `mark_drafted` takes this one.
    pub pr_id: i64,
    /// The number in the PR's URL: the PR id on Azure DevOps, the PR number on GitHub.
    #[serde(default)]
    pub number: i64,
    /// The Azure DevOps project, or the GitHub owner.
    pub project: String,
    pub repo: String,
    /// The Azure DevOps repository id, or `owner/repo` on GitHub.
    pub repo_id: String,
    /// Opened by a bot account, or labelled as agent work (`agent`, `ai`, `ai-generated`, `ai-assisted`).
    #[serde(default)]
    pub agent_authored: bool,
    pub url: String,
    pub title: String,
    pub author: String,
    pub target: String,
    /// `needsReview`, or `reReview` when there are new pushes since my vote. With a `mention`, also `mentioned` (a PR
    /// I'm not on), `approved`, `waitingOnAuthor` or `mine`.
    pub state: String,
    pub tier: String,
    pub score: i32,
    pub age_hours: i64,
    pub draft: bool,
    pub required: bool,
    pub source_commit: Option<String>,
    /// The source commit when I last voted; set for a re-review, so only the changes since then need a look.
    pub last_voted_commit: Option<String>,
    /// Someone mentioned me after my latest comment on the PR: a reply waits on me.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mention: Option<QueuedMention>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueuedMention {
    /// Their GitHub login, or Azure DevOps display name.
    pub by: String,
    pub at: DateTime<Utc>,
}

pub const AZURE_DEV_OPS: &str = "azureDevOps";
pub const GITHUB: &str = "gitHub";

fn azure_dev_ops() -> String {
    AZURE_DEV_OPS.into()
}

fn first_schema() -> u32 {
    1
}

/// The source commit at which the agent last drafted a review, keyed by PR id, oldest mark first. Still a plain JSON
/// object, so older `rado-mcp` copies read it.
pub type Drafts = IndexMap<i64, String>;

/// How old the queue may be before an agent must not trust it: three missed polls, and never less than 30 minutes.
pub fn stale_after_minutes(poll_minutes: u32) -> i64 {
    (3 * i64::from(poll_minutes)).max(30)
}

/// The agent's reply to a mention, by PR id, oldest mark first.
pub type ReplyDrafts = IndexMap<i64, ReplyDraft>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplyDraft {
    pub commit: String,
    /// When the mention it answers was made.
    pub mention: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl ReplyDraft {
    /// To the second: an agent may pass the time without the milliseconds Azure DevOps gives it.
    pub fn answers(&self, commit: &str, mention: DateTime<Utc>) -> bool {
        self.commit == commit && self.mention.timestamp() == mention.timestamp()
    }
}

/// What the agent has drafted: reviews by commit, and replies by commit and mention.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Marks {
    pub reviews: Drafts,
    pub replies: ReplyDrafts,
}

/// The queue without the PRs already drafted at their current source commit; a new push brings a PR back. A PR with a
/// mention needs a reply to that mention, whatever review was drafted, so a later mention brings it back too.
pub fn pending(queue: &Queue, marks: &Marks) -> Vec<Branch> {
    branches_where(queue, |p| !is_drafted(p, marks))
}

/// The queued PRs a draft leaves out of `pending`.
pub fn drafted(queue: &Queue, marks: &Marks) -> Vec<Branch> {
    branches_where(queue, |p| is_drafted(p, marks))
}

fn branches_where(queue: &Queue, keep: impl Fn(&QueuedPr) -> bool) -> Vec<Branch> {
    queue
        .branches
        .iter()
        .filter_map(|b| {
            let prs: Vec<QueuedPr> = b.prs.iter().filter(|p| keep(p)).cloned().collect();
            (!prs.is_empty()).then(|| Branch { branch: b.branch.clone(), prs })
        })
        .collect()
}

fn is_drafted(pr: &QueuedPr, marks: &Marks) -> bool {
    let Some(commit) = &pr.source_commit else { return false };
    match &pr.mention {
        Some(mention) => marks.replies.get(&pr.pr_id).is_some_and(|r| r.answers(commit, mention.at)),
        None => marks.reviews.get(&pr.pr_id) == Some(commit),
    }
}

/// Records a draft as the newest mark and forgets the oldest past `MAX_DRAFTS`. A PR that leaves the queue keeps its
/// draft, so it isn't drafted again when it comes back at the same commit.
pub fn record_draft<T>(drafts: &mut IndexMap<i64, T>, pr_id: i64, mark: T) {
    drafts.shift_remove(&pr_id);
    drafts.insert(pr_id, mark);
    let excess = drafts.len().saturating_sub(MAX_DRAFTS);
    drafts.drain(..excess);
}

/// Where the agent saved the draft it marked at `commit`, by PR id.
pub type DraftLinks = IndexMap<i64, DraftLink>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DraftLink {
    pub commit: String,
    pub url: String,
}

/// An http or https link: the list opens it in a browser, so nothing else may get there from a hand-edited file. A
/// browser chosen in settings gets it as its raw command line, so no whitespace or quote may split it into flags.
/// Printable ASCII only, with no `\` anywhere and no `@` in the host, so the host the list shows is the one the browser opens.
pub fn is_draft_url(url: &str) -> bool {
    let authority = url_authority(url);
    !authority.is_empty()
        && !authority.contains('@')
        && url.len() <= MAX_DRAFT_URL
        && url.bytes().all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\')
}

/// The part between `http(s)://` and the path, shown before a draft opens; empty when it isn't an http link.
pub fn url_authority(url: &str) -> &str {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or_default();
    rest.split(['/', '?', '#']).next().unwrap_or_default()
}

/// Keeps the links whose PR is still marked at the link's commit, which also bounds them by `MAX_DRAFTS`.
pub fn prune_links(links: &mut DraftLinks, drafts: &Drafts) {
    links.retain(|id, link| drafts.get(id) == Some(&link.commit));
}

/// The PRs drafted at the head `heads` gives them (commit, and the time of a mention waiting on me), with the draft's
/// link when it has a valid one: the reply to that mention, or else the review of that commit.
pub fn agent_drafts(heads: &HashMap<i64, (String, Option<DateTime<Utc>>)>, marks: &Marks, links: &DraftLinks) -> HashMap<i64, Option<String>> {
    heads
        .iter()
        .filter_map(|(id, (commit, mention))| {
            if let Some(reply) = mention.and_then(|at| marks.replies.get(id).filter(|r| r.answers(commit, at))) {
                return Some((*id, reply.url.clone().filter(|u| is_draft_url(u))));
            }
            let url = links.get(id).filter(|l| &l.commit == commit && is_draft_url(&l.url)).map(|l| l.url.clone());
            (marks.reviews.get(id) == Some(commit)).then_some((*id, url))
        })
        .collect()
}

/// The file's contents, or None when it is missing, unreadable or not valid.
pub fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    read_json_file(path).ok().flatten()
}

/// Why a file that exists couldn't be used; each message names the file.
#[derive(Debug)]
pub enum ReadError {
    /// Held by another program, most likely for a moment.
    Unreadable(String),
    /// Damaged, or not the expected shape.
    Invalid(String),
}

/// The file's contents, or None when it doesn't exist.
pub fn read_json_file<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, ReadError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(ReadError::Unreadable(format!("Cannot read {}: {e}", path.display()))),
    };
    serde_json::from_slice(without_bom(&bytes)).map(Some).map_err(|e| ReadError::Invalid(format!("{} is not valid: {e}", path.display())))
}

/// The bytes after a UTF-8 byte order mark, which Notepad can put at the start of a file edited by hand.
pub fn without_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

/// Writes to a temporary file and renames it over the target, so a reader never sees half a file. The temporary name
/// is unique to this write, so writers in other processes or threads don't collide on it. It is synced before the
/// rename, so after a power cut the file holds the old contents or the new, never an empty file.
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let temp = path.with_extension(format!("json.{}-{}.tmp", std::process::id(), WRITES.fetch_add(1, Ordering::Relaxed)));
    let write = || -> std::io::Result<()> {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()
    };
    write().and_then(|()| std::fs::rename(&temp, path)).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        format!("{}: {e}", path.display())
    })
}

#[cfg(test)]
#[allow(non_snake_case)]
pub(crate) mod tests {
    use super::*;

    pub fn pr(pr_id: i64, commit: &str) -> QueuedPr {
        QueuedPr {
            provider: AZURE_DEV_OPS.into(),
            pr_id,
            number: pr_id,
            project: "Contoso".into(),
            repo: "Api".into(),
            repo_id: "repo-id".into(),
            agent_authored: false,
            url: format!("https://dev.azure.com/org/Contoso/_git/Api/pullrequest/{pr_id}"),
            title: format!("PR {pr_id}"),
            author: "Author".into(),
            target: "dev".into(),
            state: "needsReview".into(),
            tier: "normal".into(),
            score: 50,
            age_hours: 8,
            draft: false,
            required: false,
            source_commit: Some(commit.into()),
            last_voted_commit: None,
            mention: None,
        }
    }

    pub fn queue(branches: Vec<Branch>) -> Queue {
        Queue { schema_version: QUEUE_SCHEMA, refreshed: "2026-11-10T09:00:00Z".parse().unwrap(), organization: "org".into(), poll_minutes: 3, missing_sources: vec![], branches }
    }

    #[test]
    fn queue_writtenBeforeGitHubWasQueued_readsAsAzureDevOps() {
        let old = r#"{"refreshed":"2026-11-10T09:00:00Z","organization":"org","pollMinutes":3,"branches":[{"branch":"a","prs":[
            {"prId":7,"project":"P","repo":"R","repoId":"rid","url":"u","title":"t","author":"a","target":"dev","state":"needsReview",
             "tier":"normal","score":50,"ageHours":1,"draft":false,"required":false,"sourceCommit":"c","lastVotedCommit":null}]}]}"#;
        let q: Queue = serde_json::from_str(old).unwrap();
        let pr = &q.branches[0].prs[0];
        assert_eq!((pr.provider.as_str(), pr.pr_id, pr.agent_authored, q.missing_sources.len()), (AZURE_DEV_OPS, 7, false, 0));
    }

    /// 0.10.0's `Queue`, as an older `rado-mcp` still reads it; `Branch` and `QueuedPr` are unchanged since then.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[allow(dead_code)]
    struct QueueBeforeSchema {
        refreshed: DateTime<Utc>,
        organization: String,
        poll_minutes: u32,
        #[serde(default)]
        missing_sources: Vec<String>,
        branches: Vec<Branch>,
    }

    #[test]
    fn queue_withASchema_staysReadableByOlderServers() {
        let q = queue(vec![branch("a", vec![pr(1, "c1")])]);
        let json = serde_json::to_string(&q).unwrap();

        assert!(json.contains(&format!(r#""schemaVersion":{QUEUE_SCHEMA}"#)), "{json}");
        let old: QueueBeforeSchema = serde_json::from_str(&json).unwrap();
        assert_eq!((old.refreshed, old.branches), (q.refreshed, q.branches));
    }

    fn branch(name: &str, prs: Vec<QueuedPr>) -> Branch {
        Branch { branch: name.into(), prs }
    }

    #[test]
    fn pending_draftedAtCurrentCommit_isLeftOut() {
        let q = queue(vec![branch("a", vec![pr(1, "c1"), pr(2, "c2")]), branch("b", vec![pr(3, "c3")])]);
        let drafts = reviews(&[(1, "c1"), (3, "c3")]);

        let pending = pending(&q, &drafts);

        assert_eq!(pending, vec![branch("a", vec![pr(2, "c2")])]);
    }

    #[test]
    fn drafted_isWhatPendingLeavesOut() {
        let q = queue(vec![branch("a", vec![pr(1, "c1"), pr(2, "c2")]), branch("b", vec![pr(3, "new")])]);
        let drafts = reviews(&[(1, "c1"), (3, "old")]);

        assert_eq!(drafted(&q, &drafts), vec![branch("a", vec![pr(1, "c1")])]);
    }

    #[test]
    fn pending_newPushSinceDraft_comesBack() {
        let q = queue(vec![branch("a", vec![pr(1, "c2")])]);
        assert_eq!(pending(&q, &reviews(&[(1, "c1")])), q.branches);
    }

    pub fn reviews(marks: &[(i64, &str)]) -> Marks {
        Marks { reviews: marks.iter().map(|(id, commit)| (*id, commit.to_string())).collect(), ..Marks::default() }
    }

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn mentioned(when: &str) -> QueuedPr {
        QueuedPr { mention: Some(QueuedMention { by: "ann".into(), at: at(when) }), ..pr(1, "c1") }
    }

    fn reply(commit: &str, when: &str, url: Option<&str>) -> ReplyDraft {
        ReplyDraft { commit: commit.into(), mention: at(when), url: url.map(Into::into) }
    }

    #[test]
    fn pending_mentionSinceTheReply_comesBackWithoutAPush_andAPushBringsItBack() {
        let q = |pr: QueuedPr| queue(vec![branch("a", vec![pr])]);
        let replied = Marks { replies: ReplyDrafts::from([(1, reply("c1", "2026-11-10T08:00:00Z", None))]), ..Marks::default() };

        assert!(pending(&q(mentioned("2026-11-10T08:00:00.250Z")), &replied).is_empty(), "the same second");
        assert_eq!(pending(&q(mentioned("2026-11-10T08:30:00Z")), &replied).len(), 1, "a later mention");
        assert_eq!(pending(&q(QueuedPr { source_commit: Some("c2".into()), ..mentioned("2026-11-10T08:00:00Z") }), &replied).len(), 1, "a push");
        assert_eq!(pending(&q(mentioned("2026-11-10T08:00:00Z")), &reviews(&[(1, "c1")])).len(), 1, "a review is no reply");
        assert_eq!(pending(&q(pr(1, "c1")), &replied).len(), 1, "a reply is no review");
    }

    #[test]
    fn pending_reviewDraftedBeforeAMention_isNotListedAgainOnceTheMentionIsAnswered() {
        let mut marks = reviews(&[(1, "c1")]);
        record_draft(&mut marks.replies, 1, reply("c1", "2026-11-10T08:00:00Z", None));

        assert!(pending(&queue(vec![branch("a", vec![mentioned("2026-11-10T08:00:00Z")])]), &marks).is_empty());
        assert!(pending(&queue(vec![branch("a", vec![pr(1, "c1")])]), &marks).is_empty());
    }

    #[test]
    fn agentDrafts_whileAMentionWaits_showTheReply_orElseTheReview() {
        let heads = |mention: Option<&str>| HashMap::from([(1, ("c1".to_string(), mention.map(at)))]);
        let links = DraftLinks::from([(1, link("c1", "https://d/review"))]);
        let mut marks = reviews(&[(1, "c1")]);

        let review = HashMap::from([(1, Some("https://d/review".to_string()))]);
        assert_eq!(agent_drafts(&heads(Some("2026-11-10T08:00:00Z")), &marks, &links), review, "no reply yet");

        record_draft(&mut marks.replies, 1, reply("c1", "2026-11-10T08:00:00Z", Some("https://d/reply")));
        assert_eq!(agent_drafts(&heads(Some("2026-11-10T08:00:00Z")), &marks, &links), HashMap::from([(1, Some("https://d/reply".to_string()))]));
        assert_eq!(agent_drafts(&heads(None), &marks, &links), review, "answered");

        marks.replies[&1].url = Some("file:///x".into());
        assert_eq!(agent_drafts(&heads(Some("2026-11-10T08:00:00Z")), &marks, &links), HashMap::from([(1, None)]));
    }

    #[test]
    fn recordDraft_pastTheCap_forgetsTheOldestMark() {
        let mut drafts: Drafts = (0..MAX_DRAFTS as i64).map(|id| (id, "c".to_string())).collect();
        record_draft(&mut drafts, 0, "new".to_string());

        record_draft(&mut drafts, 9999, "c9999".to_string());

        assert_eq!(drafts.len(), MAX_DRAFTS);
        assert!(!drafts.contains_key(&1), "1 is now the oldest mark");
        assert_eq!(drafts.get(&0).map(String::as_str), Some("new"), "marking again made 0 the newest, not the oldest");
        assert_eq!(drafts.last(), Some((&9999, &"c9999".to_string())));
    }

    #[test]
    fn drafts_roundTripInOrder_andStayReadableAsAPlainMap() {
        let drafts = Drafts::from([(42, "abc".to_string()), (7, "def".to_string())]);
        let json = serde_json::to_string(&drafts).unwrap();

        assert_eq!(json, r#"{"42":"abc","7":"def"}"#);
        assert_eq!(serde_json::from_str::<Drafts>(&json).unwrap(), drafts);
        let old = serde_json::from_str::<std::collections::HashMap<i64, String>>(&json).unwrap();
        assert_eq!(old, std::collections::HashMap::from([(42, "abc".to_string()), (7, "def".to_string())]));
    }

    fn link(commit: &str, url: &str) -> DraftLink {
        DraftLink { commit: commit.into(), url: url.into() }
    }

    #[test]
    fn isDraftUrl_takesHttpLinksOnly() {
        for good in ["https://github.com/o/r/pull/1#pullrequestreview-9", "http://localhost:8080/drafts/1"] {
            assert!(is_draft_url(good), "{good}");
        }
        let long = format!("https://x/{}", "a".repeat(MAX_DRAFT_URL));
        for bad in ["https://", "https:///path", "file:///C:/Windows/System32/calc.exe", "C:\\drafts\\1.md", "javascript:alert(1)", "https://x/a b", "https://x/\" --flag", "https://x/\n", "https://evil.example\\@github.com/x", "https://github.com@evil.example/", "https://g\u{0456}thub.com/", "https://x/\u{200B}", "HTTPS://x", &long] {
            assert!(!is_draft_url(bad), "{bad}");
        }
    }

    #[test]
    fn urlAuthority_isWhatComesBeforeThePath() {
        assert_eq!(url_authority("https://github.com/o/r/pull/1"), "github.com");
        assert_eq!(url_authority("http://localhost:8080?x"), "localhost:8080");
        assert_eq!(url_authority("file:///x"), "");
    }

    #[test]
    fn agentDrafts_onlyAtTheCurrentCommit_andALinkOnlyFromThatCommit() {
        let commits = (1..=4).map(|id| (id, (format!("c{id}"), None))).collect();
        let drafts = reviews(&[(1, "c1"), (2, "c2"), (3, "old"), (4, "c4")]);
        let links = DraftLinks::from([(1, link("c1", "https://d/1")), (2, link("old", "https://d/2")), (4, link("c4", "file:///x"))]);

        let found = agent_drafts(&commits, &drafts, &links);

        assert_eq!(found, HashMap::from([(1, Some("https://d/1".to_string())), (2, None), (4, None)]));
    }

    #[test]
    fn pruneLinks_dropsLinksWhoseMarkMovedOrWent() {
        let drafts = Drafts::from([(1, "c1".to_string()), (2, "new".to_string())]);
        let mut links = DraftLinks::from([(1, link("c1", "https://d/1")), (2, link("old", "https://d/2")), (3, link("c3", "https://d/3"))]);

        prune_links(&mut links, &drafts);

        assert_eq!(links, DraftLinks::from([(1, link("c1", "https://d/1"))]));
    }

    #[test]
    fn staleAfterMinutes_isThreePollsWithA30MinuteFloor() {
        assert_eq!(stale_after_minutes(3), 30);
        assert_eq!(stale_after_minutes(20), 60);
    }
}
