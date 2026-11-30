//! Rado's MCP server, for scheduled review agents. It serves the review queue that the Rado app writes after each
//! poll (`queue.json`, in the active workspace's folder) over stdio, and records which PRs already have a draft
//! review. It never reads a token; the review itself goes through the Azure DevOps or GitHub MCP server.

#[allow(dead_code)]
#[path = "../queue.rs"]
mod queue;

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use queue::{
    DRAFT_LINKS_FILE, DRAFTS_FILE, DRAFTS_LOCK_FILE, DraftLink, DraftLinks, Drafts, MAX_DRAFT_URL, Marks, QUEUE_FILE, QUEUE_SCHEMA, Queue, REPLY_DRAFTS_FILE, ReadError, ReplyDraft,
    ReplyDrafts, settings_path,
};

/// The newest protocol version this server speaks, answered to a client asking for one it doesn't know.
const PROTOCOL: &str = "2025-11-25";
const PROTOCOLS: [&str; 4] = [PROTOCOL, "2025-06-18", "2025-03-26", "2024-11-05"];
const DRAFTS_LOCK_WAIT: Duration = Duration::from_secs(5);

fn main() {
    let dir = data_dir();
    log(&startup(&dir));
    let mut stdout = std::io::stdout().lock();
    for (index, line) in std::io::stdin().lock().split(b'\n').enumerate() {
        let Ok(line) = line else { break };
        // A writer such as PowerShell can start the stream with a byte order mark.
        let line = if index == 0 { queue::without_bom(&line) } else { &line };
        let reply = match std::str::from_utf8(line) {
            Ok(line) if line.trim().is_empty() => continue,
            Ok(line) => handle(&dir, Utc::now(), line),
            Err(_) => Some(error(Value::Null, -32700, "parse error: the line is not UTF-8")),
        };
        if let Some(response) = reply {
            if let Some(message) = error_message(&response) {
                log(message);
            }
            let _ = writeln!(stdout, "{response}");
            let _ = stdout.flush();
        }
    }
}

/// Stdout carries the protocol, so the log goes to stderr, which Claude Code keeps in its MCP logs.
fn log(line: &str) {
    let _ = writeln!(std::io::stderr(), "{}", log_line(line));
}

/// One entry per line, whatever a workspace name or path holds: control characters and Unicode line separators are
/// escaped.
fn log_line(line: &str) -> String {
    let mut entry = String::from("rado-mcp: ");
    for c in line.chars() {
        if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
            entry.extend(c.escape_default());
        } else {
            entry.push(c);
        }
    }
    entry
}

/// Logged at start, so a wrong data folder shows before the first tool call.
fn startup(root: &Path) -> String {
    let workspace = workspace(root, None).map_or_else(|e| e, |ws| format!("active workspace {} ({})", ws.name, ws.dir.display()));
    format!("{} started; data folder {}; {workspace}", env!("CARGO_PKG_VERSION"), root.display())
}

/// The error a reply carries, as a JSON-RPC error or as a failed tool call.
fn error_message(response: &Value) -> Option<&str> {
    let tool_error = response["result"]["isError"] == true;
    response["error"]["message"].as_str().or_else(|| tool_error.then(|| response["result"]["content"][0]["text"].as_str()).flatten())
}

fn data_dir() -> PathBuf {
    chosen_data_dir(std::env::var_os("RADO_DATA_DIR"), std::env::var_os("APPDATA"))
}

/// Rado's data folder, `%APPDATA%\dev.antonis.rado`; a non-empty `RADO_DATA_DIR` overrides it.
fn chosen_data_dir(rado_data_dir: Option<OsString>, appdata: Option<OsString>) -> PathBuf {
    rado_data_dir
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(appdata.unwrap_or_default()).join("dev.antonis.rado"))
}

/// One JSON-RPC message in, at most one out; notifications get no reply.
fn handle(root: &Path, now: DateTime<Utc>, line: &str) -> Option<Value> {
    let request: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return Some(error(Value::Null, -32700, &format!("parse error: {e}"))),
    };
    if request.is_array() {
        return Some(error(Value::Null, -32600, "batches are not supported; send one request per line"));
    }
    let Some(message) = request.as_object() else {
        return Some(error(Value::Null, -32600, "a request must be a JSON object"));
    };
    // A response from the client is answered with nothing, as a notification is.
    if message.contains_key("result") || message.contains_key("error") {
        return None;
    }
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        return Some(error(message.get("id").cloned().unwrap_or(Value::Null), -32600, "a request needs a method"));
    };
    let id = message.get("id").cloned()?;
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"].as_str().filter(|v| PROTOCOLS.contains(v)).unwrap_or(PROTOCOL),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "rado", "version": env!("CARGO_PKG_VERSION") },
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => match call(root, now, &params) {
            Ok(result) => result,
            Err(message) => return Some(error(id, -32602, &message)),
        },
        other => return Some(error(id, -32601, &format!("unknown method {other}"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn tools() -> Value {
    json!([
        {
            "name": "list_review_queue",
            "description": "The pull requests waiting on the user's review or reply, from Rado, best-ranked first, on Azure DevOps \
                and GitHub. PRs are grouped by source branch: one branch is one change, even across repos. Hidden PRs, the \
                user's own PRs unless mentioned, and PRs already drafted at their current source commit (list_drafted shows \
                those) are left out. A PR with mention (by, at) is one where someone mentioned the user after the user's \
                latest comment, whatever its state (mentioned: the user is not a reviewer): draft a reply to that comment for \
                the user to read and post, never post it, draft nothing else on that PR, and pass mention.at as mentionAt \
                to mark_drafted: once the user answers, a PR that still needs a review is listed again for it, unless its \
                review was drafted at that commit. Each PR has a provider: \
                for azureDevOps, project, repo, repoId and prId are what the Azure DevOps MCP tools take; for gitHub, project \
                is the owner, repo the repository name and number the PR number. sourceCommit is the head commit to review. \
                agentAuthored (GitHub only; always false on Azure DevOps) is true for a PR opened by a bot account or \
                labelled agent, ai, ai-generated or ai-assisted. A reReview PR with lastVotedCommit has new pushes since \
                the user's vote, so review only what changed since that commit; without it, review the whole PR. \
                missingSources names a provider whose last poll failed or came back partial: some of its PRs may be \
                absent, which doesn't mean they are done. Fails when Rado's data is stale; then review nothing. The reply \
                names the workspace and workspaceId it read: the one active in Rado, unless workspace picks another.",
            "inputSchema": {
                "type": "object",
                "properties": { "workspace": workspace_argument() },
                "additionalProperties": false,
            },
            "annotations": { "title": "List review queue", "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "mark_drafted",
            "description": "Records that a draft review, or a reply to a mention, now exists for this PR at this source \
                commit, so later runs skip it until someone pushes again, or mentions the user again on a PR listed with a \
                mention. Call it once per PR, after the draft is published, with the prId (not the GitHub PR number) and \
                sourceCommit from list_review_queue, and for a reply with mentionAt = the mention.at it listed. A review \
                and a reply on one PR are kept apart. A PR queued with a mention is refused without mentionAt: a review \
                isn't recorded while a mention waits. While missingSources is set, a PR that has since dropped \
                out of the queue is still accepted, unless the id is a queued PR's GitHub number at that commit. A queued PR at another \
                commit is refused: list again. Pass the workspaceId list_review_queue returned as workspace, so a switch \
                in Rado between the two calls can't send the mark elsewhere. Pass draftUrl so Draft ready on the PR's \
                row in Rado's list becomes a button that opens the draft; marking again without it removes the link. \
                Changes nothing on Azure DevOps or GitHub.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "prId": { "type": "integer", "description": "The prId from list_review_queue." },
                    "commit": { "type": "string", "description": "The sourceCommit the draft reviewed." },
                    "mentionAt": { "type": "string", "description": "For a reply: the mention.at list_review_queue showed for the PR." },
                    "draftUrl": {
                        "type": "string",
                        "description": "An http:// or https:// link where the user can read the draft: its summary, risks and \
                            suggested comments. At most 2048 characters; percent-encode spaces, quotes, backslashes and \
                            non-ASCII characters, and put no user name or @ before the host.",
                    },
                    "workspace": workspace_argument(),
                },
                "required": ["prId", "commit"],
                "additionalProperties": false,
            },
            "annotations": { "title": "Mark PR drafted", "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
        },
        {
            "name": "list_drafted",
            "description": "The queued PRs that list_review_queue leaves out because a draft review, or a reply to the \
                listed mention, was marked at their current sourceCommit, in the same shape and order. Use it to find the prId and commit to pass to \
                unmark_drafted, and for a PR with mention, its mention.at as mentionAt. A mark on a PR that is no longer queued, or is queued at another commit, isn't shown: \
                to undo it, pass the prId and commit you marked. Unlike list_review_queue it answers from an old queue too; refreshedMinutesAgo says \
                how old.",
            "inputSchema": {
                "type": "object",
                "properties": { "workspace": workspace_argument() },
                "additionalProperties": false,
            },
            "annotations": { "title": "List drafted PRs", "readOnlyHint": true, "openWorldHint": false },
        },
        {
            "name": "unmark_drafted",
            "description": "Undoes mark_drafted, so list_review_queue lists the PR again: call it when the draft was \
                deleted, never saved, or marked on the wrong PR. Pass the prId and commit list_drafted shows, for a reply \
                the mention.at it shows as mentionAt, and the workspaceId it returned as workspace. Without mentionAt it \
                undoes a review, with it a reply. Fails when the PR has no such mark at that commit. Changes nothing on \
                Azure DevOps or GitHub.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "prId": { "type": "integer", "description": "The prId from list_drafted." },
                    "commit": { "type": "string", "description": "The sourceCommit from list_drafted." },
                    "mentionAt": { "type": "string", "description": "For a reply: the mention.at list_drafted shows for the PR." },
                    "workspace": workspace_argument(),
                },
                "required": ["prId", "commit"],
                "additionalProperties": false,
            },
            "annotations": { "title": "Unmark PR drafted", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false },
        },
    ])
}

fn workspace_argument() -> Value {
    json!({
        "type": "string",
        "description": "The workspaceId (or name) your instructions name, or the workspaceId list_review_queue \
            returned; the one active in Rado when left out. Never guess one. The id stays the same when the user \
            renames the workspace.",
    })
}

/// The tool's result, which carries a failed call as `isError`; an unknown tool is a protocol error instead.
fn call(root: &Path, now: DateTime<Utc>, params: &Value) -> Result<Value, String> {
    let args = &params["arguments"];
    let name = params["name"].as_str().unwrap_or_default();
    let in_workspace = |tool: &dyn Fn(&Workspace) -> Result<Value, String>| {
        known_arguments(name, args)?;
        workspace(root, args.get("workspace")).and_then(|ws| named(&ws, tool(&ws)))
    };
    let outcome = match name {
        "list_review_queue" => in_workspace(&|ws| list(ws, now, queue::pending, true)),
        "mark_drafted" => in_workspace(&|ws| mark_drafted(ws, args)),
        "list_drafted" => in_workspace(&|ws| list(ws, now, queue::drafted, false)),
        "unmark_drafted" => in_workspace(&|ws| unmark_drafted(ws, args)),
        other => return Err(format!("Unknown tool: {other}")),
    };
    Ok(match outcome {
        Ok(value) => json!({ "content": [{ "type": "text", "text": value.to_string() }] }),
        Err(message) => json!({ "content": [{ "type": "text", "text": message }], "isError": true }),
    })
}

/// Refuses an argument the tool's schema doesn't list: ignoring a misnamed `workspaceId` would use the active
/// workspace instead of the one the agent meant.
fn known_arguments(tool: &str, args: &Value) -> Result<(), String> {
    let tools = tools();
    let schema = tools.as_array().and_then(|all| all.iter().find(|t| t["name"] == tool));
    let args = match args {
        Value::Null => return Ok(()),
        Value::Object(args) => args,
        other => return Err(format!("{tool}'s arguments must be an object, not {other}")),
    };
    let Some(properties) = schema.and_then(|t| t["inputSchema"]["properties"].as_object()) else {
        return Ok(());
    };
    match args.keys().find(|key| !properties.contains_key(*key)) {
        Some(key) => Err(format!("{tool} takes no argument {key:?}; it takes {}", properties.keys().cloned().collect::<Vec<_>>().join(", "))),
        None => Ok(()),
    }
}

/// Names the workspace in a tool's reply, an object, or in its error.
fn named(ws: &Workspace, outcome: Result<Value, String>) -> Result<Value, String> {
    outcome
        .map(|mut reply| {
            if let Some(fields) = reply.as_object_mut() {
                fields.insert("workspace".into(), json!(ws.name));
                fields.insert("workspaceId".into(), json!(ws.id));
            }
            reply
        })
        .map_err(|message| format!("Workspace {} (id {}): {message}", ws.name, ws.id))
}

/// The error with what to do about it: a file another program holds needs only a retry, a damaged one `repair`.
fn advise(error: ReadError, repair: &str) -> String {
    match error {
        ReadError::Unreadable(message) => format!("{message}. Try again."),
        ReadError::Invalid(message) => format!("{message}. {repair}"),
    }
}

#[derive(Clone)]
struct Workspace {
    id: String,
    name: String,
    dir: PathBuf,
    active: bool,
}

impl Workspace {
    /// What to do about a missing, damaged or old queue: `if_active`, since only the active workspace is polled.
    fn poll_advice(&self, if_active: &str) -> String {
        if self.active {
            if_active.into()
        } else {
            format!("Rado polls only the active workspace: tell the user to switch to {} in Rado, and review nothing until then.", self.name)
        }
    }
}

/// The workspace `requested` names, by id first, then by name ignoring case; the active one when it is absent. Read
/// on every call, so a switch in Rado is followed without restarting this server. Only ids the settings list are
/// used, so the argument never becomes a path.
fn workspace(root: &Path, requested: Option<&Value>) -> Result<Workspace, String> {
    const REPAIR: &str = "Tell the user to fix it, or put back a good copy, and restart Rado, or to change any setting in Rado if it was running before the file was damaged. A Rado started on the damaged file keeps a copy as settings.unreadable-*.json and saves no settings or tokens until it restarts on a good file.";
    let path = settings_path(root);
    let settings: Option<Value> = queue::read_json_file(&path).map_err(|e| advise(e, REPAIR))?;
    // Damaged as Rado judges it (`Store::load`): Rado then runs frozen and never sets the workspaces up.
    let damage = match &settings {
        None => None,
        Some(Value::Object(file)) => file
            .get("workspaces")
            .filter(|w| !w.as_array().is_some_and(|entries| entries.iter().any(Value::is_object)))
            .map(|_| "has no usable workspace under \"workspaces\""),
        Some(_) => Some("is not a JSON object"),
    };
    if let Some(damage) = damage {
        return Err(format!("{} {damage}. {REPAIR}", path.display()));
    }
    let settings = settings.unwrap_or_default();
    let active = settings["activeWorkspace"].as_str();
    let all: Vec<Workspace> = (settings["workspaces"].as_array().into_iter().flatten())
        .filter_map(|w| {
            let id = w["id"].as_str().filter(|id| queue::is_workspace_id(id))?;
            let name = w["name"].as_str().filter(|name| !name.trim().is_empty()).unwrap_or(id);
            Some(Workspace { id: id.into(), name: name.into(), dir: queue::workspace_dir(root, id), active: active == Some(id) })
        })
        .collect();
    let none = |what| format!("Rado has no {what} in {}. Start Rado once to set it up, or set RADO_DATA_DIR to Rado's data folder.", root.display());
    let requested = match requested {
        None | Some(Value::Null) => return all.into_iter().find(|w| w.active).ok_or_else(|| none("active workspace")),
        Some(Value::String(requested)) => requested.trim(),
        Some(other) => return Err(format!("workspace must be a workspace's name or id, not {other}")),
    };
    if all.is_empty() {
        return Err(none("workspaces"));
    }
    if let Some(ws) = all.iter().find(|w| w.id == requested) {
        return Ok(ws.clone());
    }
    let key = requested.to_lowercase();
    let named: Vec<&Workspace> = all.iter().filter(|w| w.name.trim().to_lowercase() == key).collect();
    let listed = |workspaces: &[&Workspace]| workspaces.iter().map(|w| format!("{} (id {})", w.name, w.id)).collect::<Vec<_>>().join(", ");
    match named[..] {
        [ws] => Ok(ws.clone()),
        [] => Err(format!(
            "Rado has no workspace {requested:?}; it has {}. Don't pick another: review nothing and tell the user.",
            listed(&all.iter().collect::<Vec<_>>())
        )),
        _ => Err(format!(
            "{} workspaces are named {requested:?}: {}. Don't pick one: review nothing and tell the user to name a workspaceId in your instructions.",
            named.len(),
            listed(&named)
        )),
    }
}

/// Checks the schema before the shape, so a newer file is reported as newer rather than as damaged. A schema that
/// isn't a non-negative integer is left to the shape check, which reports the file as damaged.
fn read_queue(ws: &Workspace) -> Result<Queue, String> {
    let path = ws.dir.join(QUEUE_FILE);
    let rewrite = |e| advise(e, &ws.poll_advice("Rado rewrites it after its next poll that reaches a source; start Rado if it isn't running."));
    let file: Value = queue::read_json_file(&path)
        .map_err(rewrite)?
        .ok_or_else(|| {
            let advice = ws.poll_advice("Start Rado, add a token to the workspace, and wait for one refresh.");
            format!("Rado has not written a review queue to {}. {advice}", ws.dir.display())
        })?;
    if let Some(schema) = file.get("schemaVersion").and_then(Value::as_u64).filter(|&v| v > u64::from(QUEUE_SCHEMA)) {
        return Err(format!(
            "{} has schema {schema}, but this rado-mcp {} ({}) reads up to {QUEUE_SCHEMA}. Restart this Claude session. If \
             it still refuses, that exe isn't the newer one: run the Rado installer from Explorer with no Claude session \
             open, or register the installed rado-mcp.exe (a source build: npm run mcp:build).",
            path.display(),
            env!("CARGO_PKG_VERSION"),
            std::env::current_exe().unwrap_or_default().display(),
        ));
    }
    serde_json::from_value(file).map_err(|e| rewrite(ReadError::Invalid(format!("{} is not valid: {e}", path.display()))))
}

/// An unreadable or invalid file is an error, not an empty one: listing would bring every drafted PR back, and
/// marking would replace all recorded drafts with one.
fn read_drafts(path: &Path) -> Result<Drafts, String> {
    queue::read_json_file(path)
        .map(Option::unwrap_or_default)
        .map_err(|e| advise(e, "Delete it to start over; the PRs drafted so far will then be listed again."))
}

/// As `read_drafts`, for the replies.
fn read_replies(path: &Path) -> Result<ReplyDrafts, String> {
    queue::read_json_file(path)
        .map(Option::unwrap_or_default)
        .map_err(|e| advise(e, "Delete it to start over; the mentions replied to so far will then be listed again."))
}

fn read_marks(dir: &Path) -> Result<Marks, String> {
    Ok(Marks { reviews: read_drafts(&dir.join(DRAFTS_FILE))?, replies: read_replies(&dir.join(REPLY_DRAFTS_FILE))? })
}

/// The queue's branches that `select` keeps, given the recorded drafts. Only a list to review from refuses an old
/// queue: undoing a mark doesn't depend on its age.
fn list(ws: &Workspace, now: DateTime<Utc>, select: fn(&Queue, &Marks) -> Vec<queue::Branch>, to_review: bool) -> Result<Value, String> {
    let queue = read_queue(ws)?;
    let age = (now - queue.refreshed).num_minutes();
    let limit = queue::stale_after_minutes(queue.poll_minutes);
    if to_review && age > limit {
        let advice = ws.poll_advice("Rado is not running or cannot reach Azure DevOps or GitHub; start Rado and run again.");
        return Err(format!("Rado's review queue is {age} minutes old (the limit is {limit}). Review nothing from it. {advice}"));
    }
    let marks = read_marks(&ws.dir)?;
    Ok(json!({
        "organization": queue.organization,
        "refreshedMinutesAgo": age,
        "missingSources": queue.missing_sources,
        "branches": select(&queue, &marks),
    }))
}

fn pr_and_commit(args: &Value) -> Result<(i64, &str), String> {
    let pr_id = args["prId"].as_i64().ok_or("prId (an integer) is required")?;
    let commit = args["commit"].as_str().filter(|c| !c.is_empty()).ok_or("commit (the PR's sourceCommit) is required")?;
    Ok((pr_id, commit))
}

/// The mention a reply answers, or None for a review.
fn mention_at(args: &Value) -> Result<Option<DateTime<Utc>>, String> {
    let wrong = |what: String| format!("mentionAt must be the mention.at time list_review_queue showed, not {what}");
    match args.get("mentionAt") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(at)) => at.parse().map(Some).map_err(|_| wrong(format!("{at:?}"))),
        Some(other) => Err(wrong(other.to_string())),
    }
}

/// The links, or None when the file is damaged and no link is being written. A damaged file is never replaced, as
/// that would drop every link in it; but Rado's list ignores it, so it blocks only a mark that writes a link, rather
/// than have the agent draft a PR again because its mark was refused. A file held by another program is an error even
/// then: skipping it would leave an unmarked PR's old link for this mark to bring back.
fn read_links(path: &Path, writing_a_link: bool) -> Result<Option<DraftLinks>, String> {
    match queue::read_json_file(path) {
        Ok(links) => Ok(Some(links.unwrap_or_default())),
        Err(ReadError::Invalid(_)) if !writing_a_link => Ok(None),
        Err(e) => Err(advise(e, "Delete it to start over; Rado's list then shows the drafts marked so far without their links.")),
    }
}

/// Schemes are case-insensitive, but Rado's list opens only lower-case ones, so `HTTPS://` is stored as `https://`.
fn lower_case_scheme(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => format!("{}://{rest}", scheme.to_ascii_lowercase()),
        None => url.into(),
    }
}

fn mark_drafted(ws: &Workspace, args: &Value) -> Result<Value, String> {
    let (pr_id, commit) = pr_and_commit(args)?;
    let mention = mention_at(args)?;
    let url = match args.get("draftUrl") {
        None | Some(Value::Null) => None,
        Some(Value::String(url)) if queue::is_draft_url(&lower_case_scheme(url)) => Some(lower_case_scheme(url)),
        Some(_) => return Err(format!(
            "draftUrl must be an http:// or https:// link of at most {MAX_DRAFT_URL} characters, with no spaces, quotes, backslashes or non-ASCII characters, and no @ before the host"
        )),
    };
    let queue = read_queue(ws)?;
    let dir = &ws.dir;
    // Matching the commit too keeps a PR id from another workspace's organization from being marked here. While a
    // source is missing, a PR listed before it dropped out is accepted, since a draft hides a PR only at this id and
    // commit; a GitHub PR number passed as the id is still refused. A reply is recorded for the mention the agent
    // listed, not the one queued now: a newer mention, or none once the user answered, then lists the PR again.
    let prs = || queue.branches.iter().flat_map(|b| &b.prs);
    if let Some(queued) = prs().find(|p| p.pr_id == pr_id) {
        if queued.source_commit.as_deref() != Some(commit) {
            let current = queued.source_commit.as_deref().unwrap_or("no known commit");
            return Err(format!("PR {pr_id} is queued at {current}, not {commit}; list it again and review that commit"));
        }
        // Without naming the mention, so the agent can't mark one it never read.
        if queued.mention.is_some() && mention.is_none() {
            return Err(format!(
                "PR {pr_id} is queued with a mention, so a review isn't recorded for it now. For a reply, pass the mention.at you listed as mentionAt; otherwise list it again"
            ));
        }
    } else if queue.missing_sources.is_empty() {
        return Err(format!("PR {pr_id} is not in Rado's review queue; list it again"));
    } else if prs().any(|p| p.number == pr_id && p.source_commit.as_deref() == Some(commit)) {
        return Err(format!("{pr_id} is a PR number; pass the prId from list_review_queue"));
    }
    let _lock = lock_drafts(dir, DRAFTS_LOCK_WAIT)?;
    if let Some(at) = mention {
        let path = dir.join(REPLY_DRAFTS_FILE);
        let mut replies = read_replies(&path)?;
        queue::record_draft(&mut replies, pr_id, ReplyDraft { commit: commit.into(), mention: at, url: url.clone() });
        queue::write_json_atomic(&path, &replies)?;
        return Ok(json!({ "prId": pr_id, "commit": commit, "mentionAt": at, "draftUrl": url }));
    }
    let (path, links_path) = (dir.join(DRAFTS_FILE), dir.join(DRAFT_LINKS_FILE));
    let mut drafts = read_drafts(&path)?;
    let read = read_links(&links_path, url.is_some())?;
    queue::record_draft(&mut drafts, pr_id, commit.to_string());
    // Links first: Rado reads both files without the lock, and a link whose commit isn't marked yet shows nothing,
    // while a new mark read with the old link could open the wrong draft.
    if let Some(before) = read {
        let mut links = before.clone();
        match &url {
            Some(url) => links.insert(pr_id, DraftLink { commit: commit.into(), url: url.clone() }),
            None => links.shift_remove(&pr_id),
        };
        queue::prune_links(&mut links, &drafts);
        // Only when changed, so an agent that never passes draftUrl never creates the file.
        if links != before {
            queue::write_json_atomic(&links_path, &links)?;
        }
    }
    queue::write_json_atomic(&path, &drafts)?;
    Ok(json!({ "prId": pr_id, "commit": commit, "draftUrl": url }))
}

/// Matching the commit as well as the id keeps a GitHub PR number passed as the id from unmarking another PR, and the
/// error never names the marked commit, so retrying with it can't get around that.
fn unmark_drafted(ws: &Workspace, args: &Value) -> Result<Value, String> {
    let (pr_id, commit) = pr_and_commit(args)?;
    let mention = mention_at(args)?;
    let path = ws.dir.join(if mention.is_some() { REPLY_DRAFTS_FILE } else { DRAFTS_FILE });
    let unmarked = || match mention {
        Some(at) => format!("PR {pr_id} has no reply mark at {commit} for the mention at {at}; pass the prId, commit and mention.at list_drafted shows"),
        None => format!("PR {pr_id} has no draft mark at {commit}; pass the prId and commit list_drafted shows"),
    };
    if !path.exists() {
        return Err(unmarked());
    }
    let _lock = lock_drafts(&ws.dir, DRAFTS_LOCK_WAIT)?;
    match mention {
        Some(at) => {
            let mut replies = read_replies(&path)?;
            if !replies.get(&pr_id).is_some_and(|r| r.answers(commit, at)) {
                return Err(unmarked());
            }
            replies.shift_remove(&pr_id);
            queue::write_json_atomic(&path, &replies)?;
            Ok(json!({ "prId": pr_id, "commit": commit, "mentionAt": at }))
        }
        None => {
            let mut drafts = read_drafts(&path)?;
            if drafts.get(&pr_id).map(String::as_str) != Some(commit) {
                return Err(unmarked());
            }
            // The link stays until the next mark prunes it; without its mark Rado never shows it.
            drafts.shift_remove(&pr_id);
            queue::write_json_atomic(&path, &drafts)?;
            Ok(json!({ "prId": pr_id, "commit": commit }))
        }
    }
}

/// Waits up to `wait` for other `rado-mcp` processes to finish recording, then gives up, so an agent that hung while
/// recording can't block every mark. The lock goes when the file is dropped or its process ends, so a crashed agent
/// can't leave it held.
fn lock_drafts(dir: &Path, wait: Duration) -> Result<File, String> {
    let path = dir.join(DRAFTS_LOCK_FILE);
    let file = File::options().create(true).truncate(false).write(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let deadline = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::Error(e)) => return Err(format!("{}: {e}", path.display())),
            Err(TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(format!(
                        "{} has been held for {} s by another agent recording a draft. Try again; if this keeps happening, end the hung session's rado-mcp.",
                        path.display(),
                        wait.as_secs_f32()
                    ));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;
    use queue::tests::{pr, queue as make_queue};
    use queue::{Branch, QueuedPr, write_json_atomic};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("rado-mcp-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn at(minutes_after_refresh: i64) -> DateTime<Utc> {
        make_queue(vec![]).refreshed + chrono::Duration::minutes(minutes_after_refresh)
    }

    /// Writes the settings file as Rado does: `workspaces` as (id, name), and the active one's id.
    fn settings(root: &Path, active: &str, workspaces: &[(&str, &str)]) {
        let workspaces: Vec<Value> = workspaces.iter().map(|(id, name)| json!({ "id": id, "name": name })).collect();
        write_json_atomic(&settings_path(root), &json!({ "activeWorkspace": active, "workspaces": workspaces })).unwrap();
    }

    /// A data folder whose active workspace `w1`, named Work, has a queue.
    fn with_queue(name: &str) -> TempDir {
        let dir = TempDir::new(name);
        let workspace = queue::workspace_dir(&dir.0, "w1");
        std::fs::create_dir_all(&workspace).unwrap();
        settings(&dir.0, "w1", &[("w1", "Work")]);
        let q = make_queue(vec![Branch { branch: "ABC-1".into(), prs: vec![pr(1, "c1"), pr(2, "c2")] }]);
        write_json_atomic(&workspace.join(QUEUE_FILE), &q).unwrap();
        dir
    }

    fn send(dir: &Path, now: DateTime<Utc>, request: Value) -> Value {
        handle(dir, now, &request.to_string()).expect("a reply")
    }

    fn call_tool(dir: &Path, now: DateTime<Utc>, name: &str, arguments: Value) -> Value {
        send(dir, now, json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": name, "arguments": arguments } }))["result"].clone()
    }

    fn text(result: &Value) -> Value {
        serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn initialize_echoesProtocolAndOffersTools() {
        let dir = TempDir::new("init");
        let reply = send(&dir.0, at(0), json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } }));
        assert_eq!(reply["id"], 1);
        assert_eq!(reply["result"]["protocolVersion"], "2025-03-26");
        assert!(reply["result"]["capabilities"]["tools"].is_object());
    }

    #[test]
    fn initialize_unknownProtocol_answersTheNewestItSpeaks() {
        let dir = TempDir::new("init-unknown");
        let reply = send(&dir.0, at(0), json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "1.0.0" } }));
        assert_eq!(reply["result"]["protocolVersion"], PROTOCOL);
    }

    #[test]
    fn unknownTool_isAProtocolError() {
        let dir = TempDir::new("unknown-tool");
        let reply = send(&dir.0, at(0), json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "drop_queue" } }));
        assert_eq!(reply["error"]["code"], -32602);
        assert_eq!(reply["error"]["message"], "Unknown tool: drop_queue");
    }

    #[test]
    fn startup_namesTheDataFolderAndWhatIsWrongWithIt() {
        let dir = with_queue("startup");
        assert!(startup(&dir.0).ends_with(&format!("active workspace Work ({})", queue::workspace_dir(&dir.0, "w1").display())));

        let empty = TempDir::new("startup-empty");
        let line = startup(&empty.0);
        assert!(line.contains(&format!("data folder {}", empty.0.display())) && line.contains("RADO_DATA_DIR"), "{line}");
    }

    #[test]
    fn notification_getsNoReply() {
        let dir = TempDir::new("notify");
        assert_eq!(handle(&dir.0, at(0), r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#), None);
    }

    #[test]
    fn notAnObject_orNoMethod_isInvalidRequest_andAClientResponseGetsNoReply() {
        let dir = TempDir::new("invalid");
        for line in ["5", r#""x""#, "null", "true", r#"{"foo":"boo"}"#, r#"{"jsonrpc":"2.0","method":1,"params":"bar"}"#] {
            let reply = handle(&dir.0, at(0), line).unwrap_or_else(|| panic!("no reply to {line}"));
            assert_eq!((reply["id"].clone(), reply["error"]["code"].clone()), (Value::Null, json!(-32600)), "{line}");
        }
        let reply = send(&dir.0, at(0), json!({ "jsonrpc": "2.0", "id": 1 }));
        assert_eq!((reply["id"].clone(), reply["error"]["code"].clone()), (json!(1), json!(-32600)));
        assert_eq!(handle(&dir.0, at(0), r#"{"jsonrpc":"2.0","id":1,"result":{}}"#), None);
    }

    #[test]
    fn dataDir_anEmptyRadoDataDir_isNotAFolder() {
        let appdata = Some(OsString::from(r"C:\Users\x\AppData\Roaming"));
        let rado = PathBuf::from(r"C:\Users\x\AppData\Roaming").join("dev.antonis.rado");
        assert_eq!(chosen_data_dir(Some(OsString::new()), appdata.clone()), rado);
        assert_eq!(chosen_data_dir(None, appdata.clone()), rado);
        assert_eq!(chosen_data_dir(Some(OsString::from(r"D:\data")), appdata), PathBuf::from(r"D:\data"));
    }

    #[test]
    fn unknownMethod_isMethodNotFound() {
        let dir = TempDir::new("unknown");
        let reply = send(&dir.0, at(0), json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/list" }));
        assert_eq!(reply["error"]["code"], -32601);
    }

    #[test]
    fn toolsList_namesEveryTool_andEachTakesAWorkspace() {
        let dir = TempDir::new("list");
        let reply = send(&dir.0, at(0), json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }));
        let tools = reply["result"]["tools"].as_array().unwrap();
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["list_review_queue", "mark_drafted", "list_drafted", "unmark_drafted"]);
        assert!(tools.iter().all(|t| t["inputSchema"]["properties"]["workspace"].is_object()));
    }

    #[test]
    fn listDrafted_thenUnmark_bringsThePrBackToTheQueue() {
        let dir = with_queue("unmark");
        let path = queue::workspace_dir(&dir.0, "w1").join(DRAFTS_FILE);
        write_json_atomic(&path, &Drafts::from([(9, "c9".to_string())])).unwrap();
        assert_eq!(call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1" })).get("isError"), None);

        let drafted = text(&call_tool(&dir.0, at(1), "list_drafted", json!({})));
        assert_eq!(drafted["branches"], json!([{ "branch": "ABC-1", "prs": [pr(1, "c1")] }]));
        assert_eq!((&drafted["workspaceId"], &drafted["refreshedMinutesAgo"]), (&json!("w1"), &json!(1)));

        let unmarked = text(&call_tool(&dir.0, at(1), "unmark_drafted", json!({ "prId": 1, "commit": "c1", "workspace": "w1" })));

        assert_eq!((&unmarked["prId"], &unmarked["commit"], &unmarked["workspaceId"]), (&json!(1), &json!("c1"), &json!("w1")));
        assert_eq!(text(&call_tool(&dir.0, at(1), "list_drafted", json!({})))["branches"], json!([]));
        assert_eq!(text(&call_tool(&dir.0, at(1), "list_review_queue", json!({})))["branches"][0]["prs"].as_array().unwrap().len(), 2);
        assert_eq!(queue::read_json::<Drafts>(&path).unwrap(), Drafts::from([(9, "c9".to_string())]));
    }

    #[test]
    fn unmarkDrafted_noMarkAtThatIdAndCommit_isAnErrorAndKeepsTheMarks() {
        let dir = with_queue("unmark-wrong");
        let path = queue::workspace_dir(&dir.0, "w1").join(DRAFTS_FILE);
        let marks = Drafts::from([(1, "c1".to_string())]);
        write_json_atomic(&path, &marks).unwrap();

        let other_commit = error_text(&call_tool(&dir.0, at(1), "unmark_drafted", json!({ "prId": 1, "commit": "c0" })));
        let unmarked = error_text(&call_tool(&dir.0, at(1), "unmark_drafted", json!({ "prId": 2, "commit": "c2" })));

        assert_eq!(other_commit, "Workspace Work (id w1): PR 1 has no draft mark at c0; pass the prId and commit list_drafted shows");
        assert!(!other_commit.contains("c1"), "the error must not hand over the marked commit");
        assert!(unmarked.contains("PR 2 has no draft mark at c2"), "{unmarked}");
        assert_eq!(queue::read_json::<Drafts>(&path).unwrap(), marks);
    }

    #[test]
    fn unmarkDrafted_workspaceNeverPolled_saysThereIsNoMark() {
        let (root, _, _) = two_workspaces("unmark-new");
        settings(&root.0, "a1", &[("a1", "Alpha"), ("b2", "Beta"), ("c3", "Gamma")]);

        let text = error_text(&call_tool(&root.0, at(1), "unmark_drafted", json!({ "prId": 1, "commit": "c", "workspace": "c3" })));

        assert!(text.ends_with("PR 1 has no draft mark at c; pass the prId and commit list_drafted shows"), "{text}");
    }

    fn links_at(dir: &TempDir) -> PathBuf {
        queue::workspace_dir(&dir.0, "w1").join(DRAFT_LINKS_FILE)
    }

    #[test]
    fn markDrafted_withoutADraftUrl_writesNoLinksFile() {
        let dir = with_queue("no-links");
        let marked = text(&call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1" })));

        assert_eq!(marked["draftUrl"], Value::Null);
        assert!(!links_at(&dir).exists());
    }

    #[test]
    fn markDrafted_draftUrl_isRecordedBesideAPlainDraftsFile_andMarkingAgainWithoutItRemovesIt() {
        let dir = with_queue("links");
        let url = "https://github.com/o/r/pull/1#pullrequestreview-9";

        let marked = text(&call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1", "draftUrl": url })));
        assert_eq!(marked["draftUrl"], url);
        assert_eq!(queue::read_json::<DraftLinks>(&links_at(&dir)).unwrap(), DraftLinks::from([(1, DraftLink { commit: "c1".into(), url: url.into() })]));
        let drafts = std::fs::read_to_string(queue::workspace_dir(&dir.0, "w1").join(DRAFTS_FILE)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&drafts).unwrap(), json!({ "1": "c1" }), "an older rado-mcp still reads the marks");

        call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1" }));

        assert_eq!(queue::read_json::<DraftLinks>(&links_at(&dir)).unwrap(), DraftLinks::new());
    }

    #[test]
    fn markDrafted_draftUrlWithAnUpperCaseScheme_isRecordedLowerCase() {
        let dir = with_queue("upper-url");
        for (id, sent, kept) in [(1, "HTTPS://github.com/o/R/pull/1", "https://github.com/o/R/pull/1"), (2, "Http://Localhost:8080/x", "http://Localhost:8080/x")] {
            let marked = text(&call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": id, "commit": format!("c{id}"), "draftUrl": sent })));
            assert_eq!(marked["draftUrl"], kept);
            assert_eq!(queue::read_json::<DraftLinks>(&links_at(&dir)).unwrap()[&id].url, kept);
        }
    }

    #[test]
    fn markDrafted_draftUrlNotAnHttpLink_isAnErrorAndRecordsNothing() {
        let dir = with_queue("bad-url");
        for url in [json!("file:///C:/drafts/1.md"), json!("FILE:///C:/drafts/1.md"), json!(7)] {
            let error = error_text(&call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1", "draftUrl": url })));
            assert!(error.contains("draftUrl must be an http:// or https:// link of at most 2048 characters"), "{error}");
        }
        assert!(!queue::workspace_dir(&dir.0, "w1").join(DRAFTS_FILE).exists());
        assert!(!links_at(&dir).exists());
    }

    #[test]
    fn markDrafted_invalidLinksFile_isAnError_andNeitherFileIsWritten() {
        let dir = with_queue("bad-links");
        std::fs::write(links_at(&dir), "[").unwrap();

        let error = error_text(&call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1", "draftUrl": "https://d/1" })));

        assert!(error.contains("is not valid") && error.contains("Delete it"), "{error}");
        assert!(!queue::workspace_dir(&dir.0, "w1").join(DRAFTS_FILE).exists());
        assert_eq!(std::fs::read_to_string(links_at(&dir)).unwrap(), "[");
    }

    #[test]
    fn invalidLinksFile_markWithoutALinkIsRecorded_andTheFileIsKept() {
        let dir = with_queue("bad-links-no-url");
        std::fs::write(links_at(&dir), "[").unwrap();

        assert_eq!(call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1" })).get("isError"), None);

        let drafts = queue::workspace_dir(&dir.0, "w1").join(DRAFTS_FILE);
        assert_eq!(queue::read_json::<Drafts>(&drafts).unwrap(), Drafts::from([(1, "c1".to_string())]));
        assert_eq!(std::fs::read_to_string(links_at(&dir)).unwrap(), "[");
    }

    #[test]
    fn unmarkThenMarkAgainWithoutADraftUrl_dropsTheOldLink() {
        let dir = with_queue("unmark-remark");
        call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1", "draftUrl": "https://d/1" }));
        call_tool(&dir.0, at(1), "unmark_drafted", json!({ "prId": 1, "commit": "c1" }));

        call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1" }));

        assert_eq!(queue::read_json::<DraftLinks>(&links_at(&dir)).unwrap(), DraftLinks::new());
    }

    #[test]
    fn listDrafted_staleQueue_isStillListed() {
        let dir = with_queue("drafted-stale");
        assert_eq!(text(&call_tool(&dir.0, at(31), "list_drafted", json!({})))["refreshedMinutesAgo"], 31);
    }

    #[test]
    fn listReviewQueue_freshQueue_returnsBranches() {
        let dir = with_queue("fresh");
        let result = call_tool(&dir.0, at(5), "list_review_queue", json!({}));
        assert_eq!(result.get("isError"), None);
        let body = text(&result);
        assert_eq!(body["refreshedMinutesAgo"], 5);
        assert_eq!(body["branches"][0]["prs"][1]["prId"], 2);
        assert_eq!(body["branches"][0]["prs"][1]["sourceCommit"], "c2");
        assert_eq!(body["branches"][0]["prs"][1]["provider"], "azureDevOps");
        assert_eq!(body["missingSources"], json!([]));
        assert_eq!((&body["workspace"], &body["workspaceId"]), (&json!("Work"), &json!("w1")));
    }

    #[test]
    fn listReviewQueue_staleQueue_refuses() {
        let dir = with_queue("stale");
        let result = call_tool(&dir.0, at(31), "list_review_queue", json!({}));
        assert_eq!(result["isError"], true);
        assert!(result["content"][0]["text"].as_str().unwrap().contains("31 minutes old"));
    }

    #[test]
    fn listReviewQueue_noQueueFile_saysToStartRado() {
        let dir = with_queue("missing");
        std::fs::remove_file(queue::workspace_dir(&dir.0, "w1").join(QUEUE_FILE)).unwrap();
        let result = call_tool(&dir.0, at(0), "list_review_queue", json!({}));
        assert_eq!(result["isError"], true);
        assert!(result["content"][0]["text"].as_str().unwrap().contains("has not written a review queue"));
    }

    #[test]
    fn listReviewQueue_invalidQueue_saysSoRatherThanMissing() {
        let dir = with_queue("invalid");
        std::fs::write(queue::workspace_dir(&dir.0, "w1").join(QUEUE_FILE), "{").unwrap();
        let text = call_tool(&dir.0, at(0), "list_review_queue", json!({}))["content"][0]["text"].as_str().unwrap().to_string();
        assert!(text.contains("is not valid") && text.contains("next poll"), "{text}");
    }

    #[test]
    fn listReviewQueue_queueFromBeforeTheSchema_isRead() {
        let dir = with_queue("unversioned");
        let path = queue::workspace_dir(&dir.0, "w1").join(QUEUE_FILE);
        let mut file: Value = queue::read_json(&path).unwrap();
        file.as_object_mut().unwrap().remove("schemaVersion");
        std::fs::write(&path, file.to_string()).unwrap();

        assert_eq!(text(&call_tool(&dir.0, at(1), "list_review_queue", json!({})))["branches"][0]["prs"][0]["prId"], 1);
    }

    #[test]
    fn listReviewQueue_newerSchema_isRefusedAsNewerEvenWhenItsShapeChanged() {
        let dir = with_queue("newer");
        let path = queue::workspace_dir(&dir.0, "w1").join(QUEUE_FILE);
        std::fs::write(&path, json!({ "schemaVersion": QUEUE_SCHEMA + 1, "queue": [] }).to_string()).unwrap();

        for (tool, arguments) in [("list_review_queue", json!({})), ("mark_drafted", json!({ "prId": 1, "commit": "c1" }))] {
            let result = call_tool(&dir.0, at(1), tool, arguments);
            assert!(result["content"][0]["text"].as_str().unwrap().contains(&format!("has schema {}", QUEUE_SCHEMA + 1)), "{tool}: {result}");
        }
    }

    #[test]
    fn listReviewQueue_schemaThatIsntANonNegativeInteger_isDamagedRatherThanNewer() {
        let dir = with_queue("bad-schema");
        let path = queue::workspace_dir(&dir.0, "w1").join(QUEUE_FILE);
        let mut file: Value = queue::read_json(&path).unwrap();
        for schema in [json!(-1), json!("abc"), json!(1.0), json!("2"), Value::Null] {
            file["schemaVersion"] = schema;
            std::fs::write(&path, file.to_string()).unwrap();

            for (tool, arguments) in [("list_review_queue", json!({})), ("mark_drafted", json!({ "prId": 1, "commit": "c1" }))] {
                let result = call_tool(&dir.0, at(1), tool, arguments);
                let text = result["content"][0]["text"].as_str().unwrap();
                assert!(text.contains("is not valid") && text.contains("next poll") && !text.contains("has schema"), "{tool}, {}: {text}", file["schemaVersion"]);
            }
        }
    }

    #[test]
    fn logLine_keepsAnEntryOnOneLine() {
        assert_eq!(log_line("Workspace Work\r\nHome\u{85}\u{2028}x: C:\\data"), r"rado-mcp: Workspace Work\r\nHome\u{85}\u{2028}x: C:\data");
    }

    #[test]
    fn invalidDraftsFile_isAnErrorForBothTools_andIsKept() {
        let dir = with_queue("bad-drafts");
        let path = queue::workspace_dir(&dir.0, "w1").join(DRAFTS_FILE);
        std::fs::write(&path, "{\"1\":").unwrap();

        let listed = call_tool(&dir.0, at(1), "list_review_queue", json!({}));
        let marked = call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 2, "commit": "c2" }));

        for result in [&listed, &marked] {
            assert_eq!(result["isError"], true, "{result}");
            assert!(result["content"][0]["text"].as_str().unwrap().contains("is not valid"), "{result}");
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"1\":");
    }

    #[test]
    fn markDrafted_thenList_leavesThePrOut() {
        let dir = with_queue("mark");
        let marked = call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1" }));
        assert_eq!(marked.get("isError"), None);

        let body = text(&call_tool(&dir.0, at(2), "list_review_queue", json!({})));

        let ids: Vec<i64> = body["branches"][0]["prs"].as_array().unwrap().iter().map(|p| p["prId"].as_i64().unwrap()).collect();
        assert_eq!(ids, [2]);
    }

    /// Queues PR 1 at c1 in workspace w1, with a mention made `minutes` after the refresh.
    fn queue_mentioned(dir: &TempDir, minutes: Option<i64>) {
        let mention = minutes.map(|m| queue::QueuedMention { by: "ann".into(), at: at(m) });
        let q = make_queue(vec![Branch { branch: "ABC-1".into(), prs: vec![QueuedPr { mention, ..pr(1, "c1") }] }]);
        write_json_atomic(&queue::workspace_dir(&dir.0, "w1").join(QUEUE_FILE), &q).unwrap();
    }

    fn listed(dir: &TempDir, tool: &str) -> usize {
        text(&call_tool(&dir.0, at(1), tool, json!({})))["branches"].as_array().unwrap().len()
    }

    fn replies_at(dir: &TempDir) -> ReplyDrafts {
        queue::read_json(&queue::workspace_dir(&dir.0, "w1").join(REPLY_DRAFTS_FILE)).unwrap_or_default()
    }

    #[test]
    fn markDrafted_replyToAMentionThatANewerOneReplaced_leavesThePrListedForTheNewerOne() {
        let dir = with_queue("mention-newer");
        queue_mentioned(&dir, Some(-10));
        let listed_at = text(&call_tool(&dir.0, at(1), "list_review_queue", json!({})))["branches"][0]["prs"][0]["mention"]["at"].clone();
        queue_mentioned(&dir, Some(-5));

        let marked = call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1", "mentionAt": listed_at }));

        assert_eq!(marked.get("isError"), None, "{marked}");
        assert_eq!(listed(&dir, "list_review_queue"), 1, "the newer mention still waits on a reply");
        queue_mentioned(&dir, Some(-10));
        assert_eq!(listed(&dir, "list_review_queue"), 0);
    }

    #[test]
    fn markDrafted_replyAfterTheUserAnswered_isNoReview() {
        let dir = with_queue("mention-answered");
        queue_mentioned(&dir, None);

        let marked = call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1", "mentionAt": at(-10) }));

        assert_eq!(marked.get("isError"), None, "{marked}");
        assert_eq!(listed(&dir, "list_review_queue"), 1, "still listed for its review");
        assert!(!queue::workspace_dir(&dir.0, "w1").join(DRAFTS_FILE).exists());
    }

    #[test]
    fn markDrafted_mentionedPrWithoutMentionAt_isRefusedWithoutNamingTheMention() {
        let dir = with_queue("mention-no-at");
        queue_mentioned(&dir, Some(-10));

        let error = error_text(&call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1" })));

        assert!(error.contains("pass the mention.at you listed as mentionAt"), "{error}");
        assert!(!error.contains(&at(-10).to_rfc3339()[..16]), "{error}");
        assert!(!queue::workspace_dir(&dir.0, "w1").join(DRAFTS_FILE).exists() && replies_at(&dir).is_empty());
    }

    #[test]
    fn markDrafted_reviewThenReply_keepsBoth_soTheAnsweredPrIsntReviewedAgain() {
        let dir = with_queue("mention-both");
        queue_mentioned(&dir, None);
        call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1", "draftUrl": "https://d/review" }));
        queue_mentioned(&dir, Some(-10));
        assert_eq!(listed(&dir, "list_review_queue"), 1, "the mention needs a reply");

        let marked = call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1", "mentionAt": "2026-11-10T08:50:00.400Z" }));

        assert_eq!(text(&marked)["mentionAt"], "2026-11-10T08:50:00.400Z");
        assert_eq!((listed(&dir, "list_review_queue"), listed(&dir, "list_drafted")), (0, 1));
        let folder = queue::workspace_dir(&dir.0, "w1");
        assert_eq!(queue::read_json::<Value>(&folder.join(DRAFTS_FILE)).unwrap(), json!({ "1": "c1" }));
        assert_eq!(queue::read_json::<DraftLinks>(&links_at(&dir)).unwrap()[&1].url, "https://d/review");
        queue_mentioned(&dir, None);
        assert_eq!(listed(&dir, "list_review_queue"), 0, "answered, and reviewed at c1");

        queue_mentioned(&dir, Some(-10));
        for wrong in [json!({ "prId": 1, "commit": "c1", "mentionAt": at(-5) }), json!({ "prId": 1, "commit": "c0", "mentionAt": at(-10) })] {
            assert!(error_text(&call_tool(&dir.0, at(1), "unmark_drafted", wrong)).contains("has no reply mark"));
        }
        let unmarked = call_tool(&dir.0, at(1), "unmark_drafted", json!({ "prId": 1, "commit": "c1", "mentionAt": at(-10) }));
        assert_eq!(unmarked.get("isError"), None, "{unmarked}");
        assert_eq!(listed(&dir, "list_review_queue"), 1);
        assert!(replies_at(&dir).is_empty());
        assert_eq!(queue::read_json::<Value>(&folder.join(DRAFTS_FILE)).unwrap(), json!({ "1": "c1" }), "the review stays marked");
    }

    #[test]
    fn markDrafted_whileASourceIsMissing_replyToAPrThatDroppedOut_isRecordedAsAReply() {
        let dir = with_queue("mention-dropped");
        let q = Queue { missing_sources: vec![queue::GITHUB.into()], ..make_queue(vec![]) };
        write_json_atomic(&queue::workspace_dir(&dir.0, "w1").join(QUEUE_FILE), &q).unwrap();

        assert_eq!(call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 5, "commit": "c5", "mentionAt": at(-10) })).get("isError"), None);

        assert_eq!(replies_at(&dir), ReplyDrafts::from([(5, ReplyDraft { commit: "c5".into(), mention: at(-10), url: None })]));
        assert!(!queue::workspace_dir(&dir.0, "w1").join(DRAFTS_FILE).exists());
    }

    #[test]
    fn markDrafted_mentionAtNotATime_isAnError() {
        let dir = with_queue("mention-bad-at");
        for bad in [json!("yesterday"), json!(5)] {
            let error = error_text(&call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1", "mentionAt": bad })));
            assert!(error.contains("mentionAt must be the mention.at time"), "{error}");
        }
    }

    #[test]
    fn markDrafted_agentsMarkingAtOnce_allMarksAreKept() {
        const AGENTS: i64 = 8;
        const MARKS_EACH: i64 = 8;
        let dir = TempDir::new("parallel");
        let workspace = queue::workspace_dir(&dir.0, "w1");
        std::fs::create_dir_all(&workspace).unwrap();
        settings(&dir.0, "w1", &[("w1", "Work")]);
        let prs = (1..=AGENTS * MARKS_EACH).map(|id| pr(id, &format!("c{id}"))).collect();
        write_json_atomic(&workspace.join(QUEUE_FILE), &make_queue(vec![Branch { branch: "x".into(), prs }])).unwrap();
        let start = std::sync::Barrier::new(AGENTS as usize);

        std::thread::scope(|s| {
            for agent in 0..AGENTS {
                let (root, start) = (&dir.0, &start);
                s.spawn(move || {
                    start.wait();
                    for id in (1..=MARKS_EACH).map(|n| agent * MARKS_EACH + n) {
                        let result = call_tool(root, at(1), "mark_drafted", json!({ "prId": id, "commit": format!("c{id}") }));
                        assert_eq!(result.get("isError"), None, "{result}");
                    }
                });
            }
        });

        let drafts: Drafts = queue::read_json(&workspace.join(DRAFTS_FILE)).unwrap();
        assert_eq!(drafts.len() as i64, AGENTS * MARKS_EACH);
    }

    /// Windows only: elsewhere a file lock doesn't stop a read.
    #[cfg(windows)]
    #[test]
    fn markDrafted_draftsFileLockedByAnotherProgram_isAnErrorAndKeepsTheDrafts() {
        let dir = with_queue("locked");
        let path = queue::workspace_dir(&dir.0, "w1").join(DRAFTS_FILE);
        write_json_atomic(&path, &Drafts::from([(9, "c9".to_string())])).unwrap();
        let held = File::options().read(true).write(true).open(&path).unwrap();
        held.lock().unwrap();

        let result = call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1" }));
        drop(held);

        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("Workspace Work (id w1): Cannot read") && text.ends_with("Try again."), "{result}");
        assert_eq!(queue::read_json::<Drafts>(&path).unwrap(), Drafts::from([(9, "c9".to_string())]));
    }

    #[test]
    fn lockDrafts_heldByAHungAgent_givesUpNamingTheLockFile() {
        let dir = TempDir::new("hung");
        let path = dir.0.join(DRAFTS_LOCK_FILE);
        let held = File::options().create(true).truncate(false).write(true).open(&path).unwrap();
        held.lock().unwrap();

        let error = lock_drafts(&dir.0, Duration::from_millis(100)).unwrap_err();
        drop(held);

        assert!(error.starts_with(&format!("{} has been held for 0.1 s by another agent", path.display())), "{error}");
        assert!(lock_drafts(&dir.0, Duration::from_millis(100)).is_ok());
    }

    #[test]
    fn markDrafted_prThatLeftTheQueueAndCameBack_isStillSkipped() {
        let dir = with_queue("came-back");
        let path = queue::workspace_dir(&dir.0, "w1").join(QUEUE_FILE);
        let full: Queue = queue::read_json(&path).unwrap();
        assert_eq!(call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1" })).get("isError"), None);
        write_json_atomic(&path, &make_queue(vec![Branch { branch: "ABC-1".into(), prs: vec![pr(2, "c2")] }])).unwrap();
        assert_eq!(call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 2, "commit": "c2" })).get("isError"), None);

        write_json_atomic(&path, &full).unwrap();

        assert_eq!(text(&call_tool(&dir.0, at(2), "list_review_queue", json!({})))["branches"], json!([]));
    }

    #[test]
    fn markDrafted_prThatDroppedOutWithItsSource_isStillRecorded() {
        let dir = with_queue("dropped");
        let path = queue::workspace_dir(&dir.0, "w1");
        let q = Queue { missing_sources: vec![queue::AZURE_DEV_OPS.into()], ..make_queue(vec![]) };
        write_json_atomic(&path.join(QUEUE_FILE), &q).unwrap();

        assert_eq!(call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 5, "commit": "c5" })).get("isError"), None);

        assert_eq!(queue::read_json::<Drafts>(&path.join(DRAFTS_FILE)).unwrap(), Drafts::from([(5, "c5".to_string())]));
    }

    #[test]
    fn markDrafted_whileASourceIsMissing_aPrNumberAsTheId_isAnError_butASiblingAtTheSameCommitIsRecorded() {
        let dir = with_queue("wrong-id");
        let path = queue::workspace_dir(&dir.0, "w1");
        let mut q: Queue = queue::read_json(&path.join(QUEUE_FILE)).unwrap();
        q.missing_sources = vec![queue::GITHUB.into()];
        q.branches[0].prs[0].number = 12;
        write_json_atomic(&path.join(QUEUE_FILE), &q).unwrap();

        let number = call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 12, "commit": "c1" }));
        assert_eq!(number["isError"], true);
        assert!(!path.join(DRAFTS_FILE).exists());

        let sibling = call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 5, "commit": "c1" }));
        assert_eq!(sibling.get("isError"), None);
        let same_number_other_commit = call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 12, "commit": "c9" }));
        assert_eq!(same_number_other_commit.get("isError"), None);
        let drafts: Drafts = queue::read_json(&path.join(DRAFTS_FILE)).unwrap();
        assert_eq!(drafts, Drafts::from([(5, "c1".to_string()), (12, "c9".to_string())]));
    }

    #[test]
    fn markDrafted_whileASourceIsMissing_queuedPrAtAnotherCommit_isAnError() {
        let dir = with_queue("stale-commit");
        let path = queue::workspace_dir(&dir.0, "w1");
        let mut q: Queue = queue::read_json(&path.join(QUEUE_FILE)).unwrap();
        q.missing_sources = vec![queue::GITHUB.into()];
        write_json_atomic(&path.join(QUEUE_FILE), &q).unwrap();

        let result = call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "old" }));

        assert_eq!(result["isError"], true);
        assert!(result["content"][0]["text"].as_str().unwrap().contains("queued at c1"));
    }

    #[test]
    fn markDrafted_prNotInQueue_isAnError() {
        let dir = with_queue("notqueued");
        let result = call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 99, "commit": "c" }));
        assert_eq!(result["isError"], true);
    }

    #[test]
    fn markDrafted_sameIdAtAnotherCommit_isAnError() {
        let dir = with_queue("othercommit");
        let result = call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c2" }));
        assert_eq!(result["isError"], true);
        assert!(!queue::workspace_dir(&dir.0, "w1").join(DRAFTS_FILE).exists());
    }

    /// Workspaces `a1` (Alpha) and `b2` (Beta), each queueing one PR at commit `c`: PR 1 and PR 2.
    fn two_workspaces(name: &str) -> (TempDir, PathBuf, PathBuf) {
        let root = TempDir::new(name);
        let (a, b) = (queue::workspace_dir(&root.0, "a1"), queue::workspace_dir(&root.0, "b2"));
        for (dir, id) in [(&a, 1), (&b, 2)] {
            std::fs::create_dir_all(dir).unwrap();
            write_json_atomic(&dir.join(QUEUE_FILE), &make_queue(vec![Branch { branch: "x".into(), prs: vec![pr(id, "c")] }])).unwrap();
        }
        (root, a, b)
    }

    fn error_text(result: &Value) -> String {
        assert_eq!(result["isError"], true, "{result}");
        result["content"][0]["text"].as_str().unwrap().to_string()
    }

    #[test]
    fn activeWorkspace_listsAndMarksInItsOwnFolder() {
        let (root, a, b) = two_workspaces("workspaces");
        let activate = |id: &str| settings(&root.0, id, &[("a1", "Alpha"), ("b2", "Beta")]);

        activate("b2");
        assert_eq!(text(&call_tool(&root.0, at(1), "list_review_queue", json!({})))["branches"][0]["prs"][0]["prId"], 2);
        assert_eq!(call_tool(&root.0, at(1), "mark_drafted", json!({ "prId": 2, "commit": "c" })).get("isError"), None);
        assert!(b.join(DRAFTS_FILE).exists() && !a.join(DRAFTS_FILE).exists());

        activate("a1");
        assert_eq!(text(&call_tool(&root.0, at(1), "list_review_queue", json!({})))["branches"][0]["prs"][0]["prId"], 1);
    }

    #[test]
    fn workspaceArgument_byIdOrName_usesThatOneWhileAnotherIsActive() {
        let (root, a, b) = two_workspaces("pick");
        settings(&root.0, "a1", &[("a1", "Alpha"), ("b2", "Beta")]);

        for requested in ["b2", " b2 ", "Beta", " beta "] {
            let body = text(&call_tool(&root.0, at(1), "list_review_queue", json!({ "workspace": requested })));
            assert_eq!((&body["workspace"], &body["workspaceId"]), (&json!("Beta"), &json!("b2")), "{requested}");
            assert_eq!(body["branches"][0]["prs"][0]["prId"], 2);
        }
        let marked = text(&call_tool(&root.0, at(1), "mark_drafted", json!({ "prId": 2, "commit": "c", "workspace": "b2" })));

        assert_eq!(marked["workspaceId"], "b2");
        assert!(b.join(DRAFTS_FILE).exists() && !a.join(DRAFTS_FILE).exists());
    }

    #[test]
    fn workspaceArgument_unknown_isAnErrorListingTheWorkspaces() {
        let (root, _, _) = two_workspaces("unknown-ws");
        settings(&root.0, "a1", &[("a1", "Alpha"), ("b2", "Beta"), ("../..", "Escape")]);

        for requested in ["Gamma", "", "../..", "Escape"] {
            let text = error_text(&call_tool(&root.0, at(1), "list_review_queue", json!({ "workspace": requested })));
            assert_eq!(
                text,
                format!("Rado has no workspace {requested:?}; it has Alpha (id a1), Beta (id b2). Don't pick another: review nothing and tell the user.")
            );
        }
    }

    #[test]
    fn workspaceArgument_nameTwoWorkspacesShare_asksForTheId() {
        let (root, a, b) = two_workspaces("shared-name");
        settings(&root.0, "a1", &[("a1", "Work"), ("b2", "work")]);

        let text = error_text(&call_tool(&root.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c", "workspace": "Work" })));

        assert_eq!(
            text,
            r#"2 workspaces are named "Work": Work (id a1), work (id b2). Don't pick one: review nothing and tell the user to name a workspaceId in your instructions."#
        );
        assert!(!a.join(DRAFTS_FILE).exists() && !b.join(DRAFTS_FILE).exists());
    }

    #[test]
    fn unknownArgument_isAnErrorNotTheActiveWorkspace() {
        let (root, a, _) = two_workspaces("unknown-arg");
        let q = Queue { missing_sources: vec![queue::GITHUB.into()], ..make_queue(vec![]) };
        write_json_atomic(&a.join(QUEUE_FILE), &q).unwrap();
        settings(&root.0, "a1", &[("a1", "Alpha"), ("b2", "Beta")]);

        let listed = error_text(&call_tool(&root.0, at(1), "list_review_queue", json!({ "workspaceId": "b2" })));
        let marked = error_text(&call_tool(&root.0, at(1), "mark_drafted", json!({ "prId": 2, "commit": "c", "workspaceId": "b2" })));

        assert_eq!(listed, r#"list_review_queue takes no argument "workspaceId"; it takes workspace"#);
        assert_eq!(marked, r#"mark_drafted takes no argument "workspaceId"; it takes commit, draftUrl, mentionAt, prId, workspace"#);
        assert!(!a.join(DRAFTS_FILE).exists());

        let not_an_object = send(&root.0, at(1), json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": "list_review_queue", "arguments": "b2" } }));
        assert_eq!(error_text(&not_an_object["result"]), r#"list_review_queue's arguments must be an object, not "b2""#);
    }

    #[test]
    fn workspaceArgument_notAString_isAnErrorNotTheActiveWorkspace() {
        let dir = with_queue("not-a-string");
        let text = error_text(&call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1, "commit": "c1", "workspace": 1 })));
        assert_eq!(text, "workspace must be a workspace's name or id, not 1");
        assert!(!queue::workspace_dir(&dir.0, "w1").join(DRAFTS_FILE).exists());
    }

    #[test]
    fn workspaceArgument_inactiveWorkspacesOldOrMissingQueue_saysToSwitchToIt() {
        let (root, _, b) = two_workspaces("inactive");
        settings(&root.0, "a1", &[("a1", "Alpha"), ("b2", "Beta")]);
        let switch = "Rado polls only the active workspace: tell the user to switch to Beta in Rado, and review nothing until then.";

        let stale = error_text(&call_tool(&root.0, at(31), "list_review_queue", json!({ "workspace": "Beta" })));
        assert!(stale.starts_with("Workspace Beta (id b2): Rado's review queue is 31 minutes old") && stale.ends_with(switch), "{stale}");

        std::fs::write(b.join(QUEUE_FILE), "{").unwrap();
        let damaged = error_text(&call_tool(&root.0, at(1), "list_review_queue", json!({ "workspace": "Beta" })));
        assert!(damaged.contains("is not valid") && damaged.ends_with(switch), "{damaged}");

        std::fs::remove_file(b.join(QUEUE_FILE)).unwrap();
        let missing = error_text(&call_tool(&root.0, at(1), "list_review_queue", json!({ "workspace": "Beta" })));
        assert!(missing.contains("has not written a review queue") && missing.ends_with(switch), "{missing}");
    }

    #[test]
    fn activeWorkspace_missingOrUnsafe_isAnError() {
        let cases = [None, Some(json!({ "activeWorkspace": "../.." })), Some(json!({ "activeWorkspace": "../..", "workspaces": [{ "id": "../..", "name": "x" }] }))];
        for file in cases {
            let dir = TempDir::new("unsafe");
            write_json_atomic(&dir.0.join(QUEUE_FILE), &make_queue(vec![])).unwrap();
            if let Some(file) = &file {
                write_json_atomic(&settings_path(&dir.0), file).unwrap();
            }
            let result = call_tool(&dir.0, at(1), "list_review_queue", json!({}));
            assert!(error_text(&result).contains("no active workspace"), "{file:?}");
        }
    }

    #[test]
    fn activeWorkspace_invalidSettings_saysSoAndHowToRepairIt() {
        let dir = TempDir::new("bad-settings");
        std::fs::write(settings_path(&dir.0), "{").unwrap();
        let text = call_tool(&dir.0, at(1), "list_review_queue", json!({}))["content"][0]["text"].as_str().unwrap().to_string();
        assert!(text.contains("settings.json is not valid") && text.contains("and restart Rado"), "{text}");
    }

    #[test]
    fn activeWorkspace_settingsRadoCantUse_saysHowToRepairIt_notToStartRado() {
        for file in [json!({ "workspaces": [7] }), json!({ "workspaces": null, "activeWorkspace": "w1" }), json!([]), Value::Null] {
            let dir = TempDir::new("unusable-settings");
            write_json_atomic(&settings_path(&dir.0), &file).unwrap();
            let text = error_text(&call_tool(&dir.0, at(1), "list_review_queue", json!({ "workspace": "w1" })));
            assert!(text.contains("settings.json") && text.contains("and restart Rado") && !text.contains("Start Rado once"), "{file}: {text}");
        }
    }

    #[test]
    fn activeWorkspace_settingsWithAByteOrderMark_isRead() {
        let dir = with_queue("bom-settings");
        let path = settings_path(&dir.0);
        let file = std::fs::read(&path).unwrap();
        std::fs::write(&path, [b"\xEF\xBB\xBF".as_slice(), &file].concat()).unwrap();
        assert_eq!(call_tool(&dir.0, at(1), "list_review_queue", json!({})).get("isError"), None);
    }

    #[test]
    fn batch_isRefusedWithOneError() {
        let dir = TempDir::new("batch");
        let reply = send(&dir.0, at(0), json!([{ "jsonrpc": "2.0", "id": 1, "method": "ping" }]));
        assert_eq!(reply["error"]["code"], -32600);
    }

    #[test]
    fn markDrafted_missingCommit_isAnError() {
        let dir = with_queue("nocommit");
        let result = call_tool(&dir.0, at(1), "mark_drafted", json!({ "prId": 1 }));
        assert_eq!(result["isError"], true);
    }
}
