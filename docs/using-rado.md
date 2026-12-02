# Using Rado

What the counter, the list, ranking, workspaces, trackers and settings do, in detail.

## Counter

- `reviews`, Rado's bird, `mine`; the bird is white by default. *Reviews* are the review rows waiting on you; *mine* are the rows of your own PRs with a rejection, a waiting-for-author vote or an open thread, not all your open PRs.
- By default each number is coloured by count (*Heat*): blue at 0, then cyan, green, yellow and orange, up to red at 40 or more.
- `!` and the bird, with no mine number: the active workspace has no token, or a source is failing and the list is older than two refreshes (or that source never loaded). The tooltip starts with the active workspace's name and ends with when the list was last checked. The list's age is the oldest of its sources, so one failing source isn't hidden by another's fresh answer.
- Always on top. By default it sits at 55% opacity and fades to 8% when the cursor comes within 15% of its bounds. It starts at the bottom right of the primary screen, 12 px from the edges, and reopens where you left it, moved back on screen if it would stick out.
- **Settings → Counter** changes its look; each change saves as you pick it.
  - *Reviews number* and *Mine number*: **Heat**, a swatch, the colour picker or a typed hex colour. *Logo* (the bird and the `!`): the same without Heat. Settings saved by 0.9.0 keep their braces colour as the logo colour.
  - *Opacity at rest*: 20–100% (chips for 30, 55, 80 and 100%). *Opacity near the cursor*: 0–100% (chips for 0, 8, 25 and 50%).
  - *Size*: 75% to 200%; − / + step by 25%, or type a whole percent. It grows around its right edge.
  - **Reset to default**: heat numbers, white logo, 55% / 8% opacity, 100% size.
- **Tray icon:** left-click opens the list; right-click shows **Show reviews**, **Refresh now** and **Quit**.

## List

- It opens against the screen edge on the counter's side (left or right), level with the counter and kept on screen, on the counter's screen. The counter is hidden while the list is open and comes back when it closes: ✕, **Esc**, or a click anywhere else.
- *List width* (20–100% of the screen, chips for 25%, 33%, Half and Full; never under 360 px) and *List height* (25–100%, chips for Half and Full) are in **Settings → General**. The default is 33% wide and half the screen high. Pixel sizes saved by 0.9.0 are dropped for these defaults.
- **New version:** Rado asks GitHub for its latest release at start and every 6 hours. When it is newer, the status line under the title reads *Rado x.y.z is available · Download*, and **Download** opens the release's installer in your default browser. Run it to update; Rado itself downloads and installs nothing. Offline or rate-limited checks stay silent.
- Tabs: *Review* (needs your review), *Re-review* (new pushes since your vote), *Mentions* (someone mentioned you and you haven't answered since), *Mine* (your PRs), *Author* (waiting on author), *Approved* (by you or your team), *Quiet* (no activity for 3 weeks) and *Hidden* (Not mine or hidden), then *Tefter*, your to-dos. All nine always show, each with its count; empty ones are muted. Arrow keys, Home and End move between tabs.
- **Tefter** (TefterInk): to-dos for Today, Tomorrow and Later, one list for every workspace, also shown on a paired PocketBook. Type a to-do (Win+H dictates into the field), then Enter adds it to Today, or **Tomorrow** or **Later** adds it there. Each to-do has an optional one-line note, a box to tick it done, buttons to move it to another day, and ✕ to delete it; edit its text or note in place. Its count is what is still open today. A to-do left open moves under Today the next day, marked "from Mon" (or its date after a week); a done one stays greyed for the rest of the day it was ticked, then goes. Days are the laptop's. The list is `tefter.json` in Rado's data folder.
- When every source has answered and every listed PR is your own, the empty *Review* tab says Rado lists PRs where you or your teams are reviewers, and, with a GitHub token, links to **Watched repos**.
- The list reopens on the tab you last chose. Before you choose one, it opens the first of *Review*, *Re-review* and *Mine* that had rows at start. Each tab keeps its scroll position.
- *Mine* is grouped by branch, newest first. You get a notification when one of your PRs starts needing you.
- **Review next:** the top-ranked review's details start with *Review next*, its card gets an accent tint with arcs in the corner, and its tab gets a dot. Rows you opened since Rado started move behind the others; once you've opened them all, it marks the one you opened longest ago.
- **Rows:** PRs with the same source branch in different repos form one row (*N PRs · branch*), titled and placed by their highest-ranked PR, with summed approvals and comments. On GitHub only one owner's repos share a row. GitHub and Azure DevOps PRs never share a row, and neither do PRs from a long-lived branch (`main`, `master`, `dev`, `develop`, `qa`, `test`, `uat`, `staging`, `prod`, `release` and similar) or GitHub's `patch-1`, `patch-2`, …, which unrelated PRs share. PR chips read `repo !n` (Azure DevOps) or `repo #n` (GitHub). A hollow chip is a PR on the same branch that you aren't asked to review (Azure DevOps only).
- **Row details:** `✓ n` approved, `✗ n` rejected or waiting for author, `n comments` and `m open` (system threads such as votes and pushes don't count), *required*, *draft*, and `→ <target>` when it merges into `master`, `main`, `qa` or `release`. On the right: *opened* and *active* (the latest push, vote, comment, reviewer or status change; activity in the first five minutes counts as opening). An aggregate uses its earliest PR's opening and its latest activity. Hover the details for each PR's exact times.
- **Draft ready** follows a PR's chip when a review agent has marked it drafted at its current commit through the [MCP server](mcp.md). If the agent recorded a link, it is a button that opens the draft in your browser, and its hover text names the site; otherwise it is plain text. Rado reads the marks at each poll, so a new one shows after the next refresh, and a push since the draft removes it. While a mention of you waits, it shows the agent's reply to that mention once there is one, and the review until then.
- Under the last row, *That's all N* and when Rado last checked.
- **Copy** and **Not mine** (or **Hide**, **Show**) take the times' place while you hover a row or move into it with the keyboard; on a touchscreen they stay beside the times.
- **Copy** copies the PR link; for an aggregate, one `repo: link` line per PR.
- **Not mine** (on a review) or **Hide** (on your own PR) drops the row from the count and notifications until it closes. On GitHub that's until it leaves Rado's GitHub results, for example once a teammate covers a team request. A hidden PR is forgotten once its own source answers in full without it; while that source fails, answers in part or has no token, it stays hidden. One hidden before 0.10.0 has no recorded source until it's listed again, and until then waits for every source with a token to answer in full. A token that Windows Credential Manager can't read shows as an error for that source, not as a missing token. **Show** on the *Hidden* tab brings one back. Hiding is local; Azure DevOps or GitHub still lists you as a reviewer.
- **Mentions:** a PR where someone else mentioned you in a comment (on GitHub also in a review; bots don't count), and you haven't commented, reviewed or, on Azure DevOps, voted or pushed since. The row stays in its own tab too, shows `@ <who>` in its details, counts toward *reviews* (or *mine*, on your own PR), notifies you unless the row already waited on you, and goes to the [MCP queue](mcp.md) so an agent can draft a reply. It leaves *Mentions* at the first poll after you answer; a mention left unanswered for 21 days is let go. On GitHub this includes PRs you aren't on (state *mentioned*: it shows only in *Mentions*); on Azure DevOps only the PRs Rado already lists, since Azure DevOps can't search for mentions.
- **Quiet:** a review with no activity for 21 days leaves the count, notifications and the MCP queue, and moves to *Quiet*. Any activity brings it back, with a notification. Your own PRs never go quiet; a PR whose threads failed to load stays where it was.
- **Esc** closes the workspace picker, then leaves settings, then hides the list.

## Ranking

One score per PR. Needs review: 50; re-review: 45. Required: +25. Target `master`, `main`, `qa` or `release`: +15. Age: +1 per 4 hours, up to 30. Team-only assignment: −10. Draft: −40. 85 or more is urgent (red dot), 40 or more normal (orange); the rest are grey.

## Workspaces

- A workspace is a named set of sources (an Azure DevOps organization with its PAT and teams, a GitHub token, or both) and a tracker.
- The order doesn't wrap: Ctrl+→ on the last workspace does nothing. The keys don't switch while you type in a field.
- A switch drops any poll still running for the old workspace and refreshes the new one at once. Each workspace keeps its own list, votes, hidden PRs and notification baseline, so switching back shows its last list and only reviews that are new since its last poll notify. A workspace's first poll since Rado started records its reviews without notifying.
- Changing a workspace's Azure DevOps organization (ignoring case) forgets your votes and its Azure DevOps hidden PRs once the new organization answers, since PR ids repeat across organizations. Correcting a mistyped name before then keeps them, since a name that doesn't exist never answers.
- Deleting a workspace (after a confirm) removes its tokens and data. The last workspace can't be deleted.
- Upgrading from before 0.8.0 turns your settings into one workspace named after your organization (or *GitHub* with only a GitHub token, else *Default*). The old file is kept as `settings.pre-workspaces.json` (as `settings.pre-workspaces-<hash>.json` when that name is taken), and the PAT and token move to the workspace's own keyring entries; the old entries are deleted once the new ones read back.

## Trackers

- A ticket key in a branch name (`ABC-12`, as in `feature/ABC-12-login`) becomes a chip that opens the issue in the workspace's Jira site or Linear workspace. Rado only builds the link; no tracker token is needed. Chips need a tracker and its **team keys**; without either, there are none, since nothing in `fix/HTTP-2-push` tells it from `ABC-12`. Pasting a Jira or Linear link into the field works too.
- Only the team keys count, in any case, at the start of the branch or after `/`, `-` or `_`. `hoo-312-ranks` gives HOO-312 and `claude/hoo-342-343-panels` gives HOO-342; `sprint-3` gives nothing. A project keyed `ISO`, `UTF` or `SHA` works like any other.

## Settings

<img src="screenshots/settings-general.png" width="560" alt="Settings, General tab in the light theme">

⚙ in the list's header. *Workspaces* holds each workspace's sources and tracker, **Make active** and **Delete workspace…**. *General* holds what all workspaces share: **Check every** (polling), text size (80–150%, chips for 90, 100, 115 and 130%, − / + by 5%; larger text makes the tab strip scroll sideways), list width and height, theme, browser, notifications, start with Windows and [PocketBook](pocketbook.md) pairing. *Counter* holds the counter's colours, opacity and size (see [Counter](#counter)). Settings reopen on the tab you last chose, or on *Workspaces* when the active workspace has no token.

**Theme:** *System* (default; follows Windows' light or dark mode), *Dark*, *Light*, *High contrast* or *Custom* (a background, text and accent colour, picked or typed as hex such as `#1f2125`; it warns when text or accent reads below 4.5:1). *System*, *Dark* and *Light* use shades of the logo's green as the accent, and the same green marks approvals and OK states. The counter has its own colours, under *Counter*.
