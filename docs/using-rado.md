# Using Rado

What the counter, the list, ranking, workspaces, trackers and settings do, in detail.

## The basics

**The counter.** Left of the bird: reviews waiting on you. Right: your own PRs that need work. Click it to open the list; drag it anywhere.

**The list.** One tab per section; the top-ranked review is marked *Review next*. A row whose branch names a ticket gets a ticket chip (`ENG-42`), and each PR gets its own chip; a hollow chip is a PR on the same branch that you aren't asked to review (Azure DevOps only). Click a row to open every PR in it, or a chip to open one.

**Switching workspaces.** Click the workspace chip, or press **Ctrl+←** / **Ctrl+→** in the list.

**Another workspace.** Its own list, here a GitHub PR (`#88`) linked to a Linear ticket.

**Settings → Workspaces** (⚙ in the header). Sources, watched repos, tracker and team keys for each workspace.

**Settings → General.** Check every (polling interval), text size, list width and height, theme (shown: *Light*), browser, notifications and start with Windows.

**Settings → Counter.** A live preview, a colour for each number (heat by default) and for the logo, opacity at rest and near the cursor, and size. **Reset to default** brings back the default look.

**The tray icon.** Left-click opens the list. Right-click for **Show reviews**, **Refresh now** and **Quit**.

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

## List

- It opens against the screen edge on the counter's side (left or right), level with the counter and kept on screen, on the counter's screen. The counter is hidden while the list is open and comes back when it closes: ✕, **Esc**, or a click anywhere else.
- *List width* (20–100% of the screen, chips for 25%, 33%, Half and Full; never under 360 px) and *List height* (25–100%, chips for Half and Full) are in **Settings → General**. The default is 33% wide and half the screen high. Pixel sizes saved by 0.9.0 are dropped for these defaults.
- **New version:** Rado asks GitHub for its latest release at start and every 6 hours. When it is newer, the status line under the title reads *Rado x.y.z is available · Download*, and **Download** opens the release's installer in your default browser. Run it to update; Rado itself downloads and installs nothing. Offline or rate-limited checks stay silent.
- Tabs: *Review* (needs your review), *Re-review* (new pushes since your vote), *Mine* (your PRs), *Author* (waiting on author), *Approved* (by you or your team), *Quiet* (no activity for 3 weeks) and *Hidden* (Not mine or hidden). All seven always show, each with its count; empty ones are muted. Arrow keys, Home and End move between tabs.
- When every source has answered and every listed PR is your own, the empty *Review* tab says Rado lists PRs where you or your teams are reviewers, and, with a GitHub token, links to **Watched repos**.
- The list reopens on the tab you last chose. Before you choose one, it opens the first of *Review*, *Re-review* and *Mine* that had rows at start. Each tab keeps its scroll position.
- *Mine* is grouped by branch, newest first. You get a notification when one of your PRs starts needing you.
- **Review next:** the top-ranked review's details start with *Review next*, its card gets an accent tint with arcs in the corner, and its tab gets a dot. Rows you opened since Rado started move behind the others; once you've opened them all, it marks the one you opened longest ago.
- **Rows:** PRs with the same source branch in different repos form one row (*N PRs · branch*), titled and placed by their highest-ranked PR, with summed approvals and comments. GitHub and Azure DevOps PRs never share a row. PR chips read `repo !n` (Azure DevOps) or `repo #n` (GitHub).
- **Row details:** `✓ n` approved, `✗ n` rejected or waiting for author, `n comments` and `m open` (system threads such as votes and pushes don't count), *required*, *draft*, and `→ <target>` when it merges into `master`, `main`, `qa` or `release`. On the right: *opened* and *active* (the latest push, vote, comment, reviewer or status change; activity in the first five minutes counts as opening). An aggregate uses its earliest PR's opening and its latest activity. Hover the details for each PR's exact times.
- **Draft ready** follows a PR's chip when a review agent has marked it drafted at its current commit through the [MCP server](mcp.md). If the agent recorded a link, it is a button that opens the draft in your browser, and its hover text names the site; otherwise it is plain text. Rado reads the marks at each poll, so a new one shows after the next refresh, and a push since the draft removes it.
- Under the last row, *That's all N* and when Rado last checked.
- **Copy** and **Not mine** (or **Hide**, **Show**) take the times' place while you hover a row or move into it with the keyboard; on a touchscreen they stay beside the times.
- **Copy** copies the PR link; for an aggregate, one `repo: link` line per PR.
- **Not mine** (on a review) or **Hide** (on your own PR) drops the row from the count and notifications until it closes. On GitHub that's until it leaves Rado's GitHub results, for example once a teammate covers a team request. A hidden PR is forgotten once its own source answers in full without it; while that source fails, answers in part or has no token, it stays hidden. One hidden before 0.10.0 has no recorded source until it's listed again, and until then waits for every source with a token to answer in full. A token that Windows Credential Manager can't read shows as an error for that source, not as a missing token. **Show** on the *Hidden* tab brings one back. Hiding is local; Azure DevOps or GitHub still lists you as a reviewer.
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

- A ticket key in a branch name (`ABC-12`, as in `feature/ABC-12-login`) becomes a chip that opens the issue in the workspace's Jira site or Linear workspace. Rado only builds the link; no tracker token is needed. With no tracker set, there are no chips. Pasting a Jira or Linear link into the field works too.
- Without team keys, upper-case keys count anywhere in the branch. With Linear, lower-case keys also count in Linear's branch shape (`anton/eng-123-add-login`). `release-2026`, `renovate/node-20`, `UTF-8`, `ISO-8601`, `SHA-256` and `CVE-2024-…` never make chips, but with Linear `chore/node-18-upgrade` and `claude/sprint-3-onboarding` do (NODE-18, SPRINT-3).
- With **team keys** set, only those keys count, in any case, at the start of the branch or after `/`, `-` or `_`. `hoo-312-ranks` gives HOO-312 and `claude/hoo-342-343-panels` gives HOO-342; `sprint-3` gives nothing.

## Settings

⚙ in the list's header. *Workspaces* holds each workspace's sources and tracker, **Make active** and **Delete workspace…**. *General* holds what all workspaces share: **Check every** (polling), text size (80–150%, chips for 90, 100, 115 and 130%, − / + by 5%; larger text makes the tab strip scroll sideways), list width and height, theme, browser, notifications, start with Windows and [PocketBook](pocketbook.md) pairing. *Counter* holds the counter's colours, opacity and size (see [Counter](#counter)). Settings reopen on the tab you last chose, or on *Workspaces* when the active workspace has no token.

**Theme:** *System* (default; follows Windows' light or dark mode), *Dark*, *Light*, *High contrast* or *Custom* (a background, text and accent colour, picked or typed as hex such as `#1f2125`; it warns when text or accent reads below 4.5:1). *System*, *Dark* and *Light* use shades of the logo's green as the accent, and the same green marks approvals and OK states. The counter has its own colours, under *Counter*.
