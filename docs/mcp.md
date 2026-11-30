# MCP server

`rado-mcp.exe` is a stdio MCP server that hands your review queue to a scheduled Claude agent and records what it drafted.

```mermaid
flowchart LR
  rado["Rado polls Azure DevOps and GitHub"] -->|"writes after each poll"| queue["queue.json, one per workspace"]
  queue --> mcp["rado-mcp.exe"]
  mcp -->|"list_review_queue"| agent["Review agent"]
  agent -->|"reads the PR, saves a draft review"| provider["Azure DevOps or GitHub MCP server"]
  agent -->|"mark_drafted"| mcp
  mcp --> drafts["agent-drafts.json, agent-draft-links.json and agent-reply-drafts.json"]
  drafts -->|"drafted PRs left out until a push"| mcp
  drafts -->|"read at Rado's next poll"| row["Draft ready on the PR's row"]
```

Rado writes `queue.json` after each poll in which at least one source answered. The server reads it from the active workspace (looked up on every call, so it follows a switch), or from the one a tool's optional `workspace` argument names by id or by name (ignoring case). Every reply names the `workspace` and `workspaceId` it used, and so does every error once the workspace is found. To keep a scheduled agent on one workspace whichever is active, name its `workspaceId` in the agent's prompt (a `list_review_queue` reply shows it, and so does `settings.json`): unlike the name, it survives a rename. Rado polls only the active workspace, so another one's queue goes stale soon after you switch away from it. The server never reads your tokens, and refuses an argument a tool doesn't take rather than ignore it. The agent reads and drafts through the Azure DevOps or GitHub MCP server, and is meant only to draft, never post or vote; `rado-mcp` can't enforce that, so its prompt and allowed tools must.

- `list_review_queue(workspace?)`: reviews waiting on you on both providers, best-ranked first, grouped by branch (a long-lived branch such as `main` or `dev`, or `patch-1`, is one entry per PR). Each PR has `provider` (`azureDevOps` or `gitHub`), `project` (the GitHub owner), `repo`, `repoId` (`owner/repo` on GitHub), `number`, `prId` and `sourceCommit`, plus `lastVotedCommit` on a re-review. `agentAuthored` is true when a bot opened the PR or it carries an `agent`, `ai`, `ai-generated` or `ai-assisted` label (GitHub only for now). `missingSources` names a provider whose last poll failed or came back partial, so some of its PRs may be absent rather than done. A PR with `mention` (`by`, `at`) has a comment mentioning you that you haven't answered: the agent drafts a reply for you to read and post. Such a PR is queued in any state but quiet, `mentioned` (you aren't on it), `approved`, `waitingOnAuthor` or `mine` included. While a mention waits the agent drafts only the reply, and its mark counts only for that mention: once you answer it, a PR that still needs your review is queued again for the review, unless its review was drafted at that commit. It leaves out hidden and quiet PRs, your own PRs without a mention, and PRs already drafted at their current commit (with a mention, a reply to that mention: a later mention brings the PR back without a push). It refuses when the queue is older than three polls (at least 30 minutes), meaning Rado isn't running or can't reach either provider. Not mine, Hide and Show take effect at the next poll.
- `mark_drafted(prId, commit, mentionAt?, draftUrl?, workspace?)`: records the draft so later runs skip the PR until a new push, or a new mention on a PR queued with one. A review goes in `agent-drafts.json`; a reply, marked with `mentionAt` set to the `mention.at` the list showed, goes in `agent-reply-drafts.json`, so a review and a reply on one PR don't replace each other. The reply counts for the mention the agent listed: if someone mentions you again before the mark, or you answer first, the PR is listed again (for the newer mention, or for its review). A PR queued with a mention is refused without `mentionAt`, since a review isn't recorded while a mention waits. Pass the `prId` (not the GitHub PR number) and the PR's current `sourceCommit`, so a PR id from another workspace's organization isn't marked by mistake. Also pass the `workspaceId` the list returned, so a switch in Rado between the two calls doesn't matter. While `missingSources` is set, a PR that is no longer queued is still recorded, unless the id is a queued PR's GitHub number at that commit. Two agents marking at once wait for each other on `agent-drafts.lock`, so neither mark is lost; a mark or unmark gives up after 5 s with an error naming the lock file, so an agent that hung while holding it doesn't block the others. A draft is kept while its PR is out of the queue, so a PR that was hidden or quiet for a while isn't drafted again at the same commit; the file keeps the newest 500 marks. `draftUrl`, an http or https link where you can read the draft (its summary, risks and suggested comments; at most 2048 characters, with no spaces, quotes, backslashes or non-ASCII characters, and no `@` before the host), goes in `agent-draft-links.json` with the commit (a reply's in `agent-reply-drafts.json`), and makes *Draft ready* on the row a button that opens it, the reply's while its mention waits and otherwise the review's (see [List](using-rado.md#list)); marking again without it removes the link. Nothing changes on Azure DevOps or GitHub. A `rado-mcp` from 0.10.0 ignores `draftUrl`: if a `mark_drafted` reply has no `draftUrl` field, the Claude session still runs that server, and the row shows *Draft ready* without a link. Restart the session.
- `list_drafted(workspace?)`: the queued PRs that `list_review_queue` leaves out because they are drafted at their current commit, in the same shape. Unlike the list it answers from an old queue too, with `refreshedMinutesAgo`.
- `unmark_drafted(prId, commit, mentionAt?, workspace?)`: undoes `mark_drafted`, so the PR is listed again, for a draft that was deleted, never saved or marked on the wrong PR. Pass the `prId` and `commit` that `list_drafted` shows (or, for a PR no longer queued at that commit, the ones you marked), and for a reply its `mention.at` as `mentionAt`; it refuses when there is no mark at that id and commit, so a GitHub PR number passed as `prId` doesn't remove another PR's mark.

A missing `queue.json` or active workspace, a file that can't be read now (another program holds it: try again) and a damaged file (`queue.json`, `settings.json`, `agent-drafts.json`, `agent-reply-drafts.json` or `agent-draft-links.json`) each get their own error, naming the file or folder and what to do. A damaged `agent-drafts.json` or `agent-reply-drafts.json` is never replaced: every tool that reads it refuses until it is fixed or deleted, and the list shows none of its drafts. A damaged `agent-draft-links.json` is kept too: `mark_drafted` refuses a review's `draftUrl` until it is fixed or deleted, other marks and unmarks still work, and the list shows *Draft ready* without the reviews' links. `queue.json` carries a `schemaVersion`; a server older than the file refuses it and names its own exe. Restart the Claude session to start the server installed with the newer Rado. If it still refuses, the exe it names isn't the newer one: run the installer from Explorer with no Claude session open, or register the installed `rado-mcp.exe` (a source build needs `npm run mcp:build`). Servers from before 0.11.0 ignore the field. The server logs its version, data folder and active workspace at start, and one line per failed call, to stderr; Claude Code keeps it in its `mcp-logs-rado` logs as `Server stderr` entries, the start line included. The server reads `%APPDATA%\dev.antonis.rado`; `RADO_DATA_DIR` points it elsewhere.

Register the installed server with the command in [Setup](setup.md), or a source build with `npm run mcp:build` and `claude mcp add --scope user rado -- "<repo>\src-tauri\target\release\rado-mcp.exe"`. A Claude session holding the server locks the exe; close it before you rebuild.

### Example: an hourly GitHub review agent

The agent below drafts each queued GitHub PR as a pending review on your account, whose comments only you see until you submit it. Not verified end to end: no scheduled run has drafted a real PR yet. The tool replies are real `rado-mcp` output for a sample queue.

1. Register Rado's server ([Setup](setup.md)) and GitHub's (command from GitHub's [Claude install guide](https://github.com/github/github-mcp-server/blob/main/docs/installation-guides/install-claude.md)), with your own token that can write pull request reviews on those repos:

   ```
   claude mcp add --scope user --transport http github https://api.githubcopilot.com/mcp -H "Authorization: Bearer YOUR_GITHUB_PAT"
   ```

2. Save the prompt as `%USERPROFILE%\rado-review.md`, with your own `workspaceId`:

   ```
   Draft reviews for the PRs Rado queues for me, in Rado workspace 1879a2c4e5f60b3d.
   1. Call list_review_queue with workspace 1879a2c4e5f60b3d. If it fails, stop and report the error.
   2. For each PR with provider gitHub, at most 3 per run: read it with pull_request_read (owner = project,
      repo, pullNumber = number; methods get, get_diff and get_commits). For a reReview PR with
      lastVotedCommit, name the commits pushed after it in the summary.
   3. Create a pending review with pull_request_review_write (method create, commitID = sourceCommit,
      no event). If that fails (you may already have a pending review there), skip the PR without
      marking it and report it. Add line comments with add_comment_to_pending_review (subjectType LINE),
      and the summary and risks as one comment with subjectType FILE on the most-changed file, since
      pull_request_review_write drops body unless event is set. Never submit the review, approve,
      request changes or comment anywhere else.
      For a PR with mention, review nothing: find the comment mention.by wrote at mention.at (methods
      get_comments and get_reviews) and add only a suggested reply to it, as the one FILE comment,
      starting "Reply to @<mention.by>:".
   4. Call mark_drafted with the PR's prId, commit = sourceCommit, workspace 1879a2c4e5f60b3d,
      draftUrl = the PR's url followed by /files, and for a PR with mention, mentionAt = mention.at.
   ```

3. Save `%USERPROFILE%\rado-review.cmd`. It runs the prompt with `claude -p`, which reads it from stdin, and lets only the tools the agent needs run without asking. `pull_request_review_write` can still submit a review; only the prompt stops it.

   ```
   @echo off
   cd /d "%USERPROFILE%"
   claude -p --allowedTools mcp__rado,mcp__github__pull_request_read,mcp__github__pull_request_review_write,mcp__github__add_comment_to_pending_review < rado-review.md >> rado-review.log 2>&1
   ```

4. Run it every hour with Task Scheduler (from cmd):

   ```
   schtasks /create /tn "Rado review agent" /sc hourly /tr "\"%USERPROFILE%\rado-review.cmd\""
   ```

   It runs while you are logged on, in a console window. GitHub allows one pending review per PR for you, so a PR whose earlier draft you haven't submitted or deleted is skipped and reported each run until you do. Don't use the Claude desktop app's scheduled tasks for this: a program the app starts writes to its private copy of `%APPDATA%`, so Rado never sees the marks.

A run's `list_review_queue` reply:

```json
{
  "branches": [
    {
      "branch": "feature/ENG-42-login-rate-limit",
      "prs": [
        {
          "ageHours": 26,
          "agentAuthored": false,
          "author": "dana",
          "draft": false,
          "lastVotedCommit": null,
          "number": 88,
          "prId": 2154873390,
          "project": "acme",
          "provider": "gitHub",
          "repo": "webapp",
          "repoId": "acme/webapp",
          "required": false,
          "score": 71,
          "sourceCommit": "9c1f2e4b7a3d58e0b6f1c2d3a4e5f60718293a4b",
          "state": "needsReview",
          "target": "main",
          "tier": "normal",
          "title": "Add login rate limiting",
          "url": "https://github.com/acme/webapp/pull/88"
        }
      ]
    }
  ],
  "missingSources": [],
  "organization": "",
  "refreshedMinutesAgo": 2,
  "workspace": "Work",
  "workspaceId": "1879a2c4e5f60b3d"
}
```

Its `mark_drafted` reply, after which the next `list_review_queue` has no branches and `list_drafted` lists PR #88:

```json
{
  "commit": "9c1f2e4b7a3d58e0b6f1c2d3a4e5f60718293a4b",
  "draftUrl": "https://github.com/acme/webapp/pull/88/files",
  "prId": 2154873390,
  "workspace": "Work",
  "workspaceId": "1879a2c4e5f60b3d"
}
```

After Rado's next poll, PR #88's row shows **Draft ready**, a button that opens the PR's Files changed tab, where your pending comments show.
