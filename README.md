<h1 align="center">
  <img src="docs/logo.svg" alt="" width="112" height="112"><br>
  Rado
</h1>

<p align="center">
  <b>Every pull request waiting on you, in one small counter.</b><br>
  Azure DevOps and GitHub, on Windows.
</p>

<p align="center">
  <a href="https://github.com/antonjoyglow/rado/releases/latest">Download</a> ·
  <a href="#install">Install</a> ·
  <a href="#documentation">Docs</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

<p align="center">
  <a href="https://github.com/antonjoyglow/rado/releases/latest"><img src="https://img.shields.io/github/v/release/antonjoyglow/rado?style=flat-square&color=1D9E75" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/antonjoyglow/rado?style=flat-square&color=1D9E75" alt="MIT licence"></a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/review-list.png">
    <img src="docs/screenshots/review-list-light.png" alt="Rado's review list: six reviews, the top one marked Review next" width="640">
  </picture>
</p>

Rado is a tray app that shows the pull requests waiting for your review across Azure DevOps and GitHub. A small counter on your desktop shows how many reviews you have and how many of your own PRs need work. Click it for a ranked list.

> [!NOTE]
> Rado only reads pull requests from Azure DevOps and GitHub. It never votes, approves or comments, and hiding a PR is local.

## What you get

- **A counter that stays out of the way.** Reviews waiting on you on the left of the bird, your own PRs that need work on the right. Always on top, drag it anywhere; it fades when the cursor comes near.
- **A ranked list.** The top review is marked *Review next*. Required reviewers, target branch, age and more set the order.
- **Both sources at once.** Azure DevOps and GitHub are polled together; your teams and any repos you watch count too.
- **Workspaces.** Keep your company's Azure DevOps and Jira apart from a side project's GitHub and Linear. Switch with <kbd>Ctrl</kbd>+<kbd>←</kbd> / <kbd>Ctrl</kbd>+<kbd>→</kbd>.
- **Ticket chips.** `ENG-42` in a branch name becomes a link to the Jira or Linear issue once `ENG` is one of the workspace's team keys. No tracker token needed.
- **Notifications** when a new review arrives or one of your PRs starts needing you.
- **Tab names and groups** in Edge and Chrome, with an optional extension: tabs named `repo:branch`, and the PRs of one branch grouped together.
- **[Claude review agents](docs/mcp.md).** `rado-mcp.exe` writes nothing to Azure DevOps or GitHub; it hands your queue to a scheduled agent whose prompt keeps it to drafting reviews.
- **A PocketBook view.** What waits on you, on an e-reader; tap an item to open it on the laptop or hide it.

## Install

1. **Download** `Rado_<version>_x64-setup.exe` from the [latest release](https://github.com/antonjoyglow/rado/releases/latest) and run it. It installs for your user only. The installer isn't code-signed, so SmartScreen may warn you: choose **More info → Run anyway**.
2. **Create a token** for each source you use. Azure DevOps: a PAT with **Code (Read)**. GitHub: a classic token with `repo` and `read:org`.
3. **Paste it in.** The counter shows `!` until a token is saved. Click it, and the list opens on **Settings → Workspaces**: paste the token, then enter your Azure DevOps **Organization** (`yourorg`, as in `dev.azure.com/yourorg`). Every field saves when you leave it, and tokens go to Windows Credential Manager.

Ticket links, more workspaces, teams and the Claude server are in [docs/setup.md](docs/setup.md).

## What you see

**The counter** sits on your desktop, always on top: reviews waiting on you left of the bird, your own PRs that need work on the right. Each number's colour follows its count, from blue at 0 to red at 40; `!` means there is no token yet, or a source keeps failing. Click it to open the list.

<p align="center"><img src="docs/screenshots/counter.png" width="640" alt="The counter in five states, from 0 and 0 to 42 and 9, each number coloured by its count (blue when low, green in the middle, red at 40 or more), and an exclamation mark beside the bird when there is no token"></p>

**The list.** One tab per section. A branch that names a ticket gets a ticket chip, and each PR its own chip. Click a row to open every PR in it, or a chip to open one.

<table>
  <tr>
    <th>Switching workspaces</th>
    <th>A GitHub workspace</th>
  </tr>
  <tr>
    <td valign="top"><img src="docs/screenshots/workspace-picker.png" width="400" alt="The workspace picker open under the header chip"></td>
    <td valign="top"><img src="docs/screenshots/second-workspace.png" width="400" alt="The list for a GitHub workspace, with a PR linked to a Linear ticket"></td>
  </tr>
  <tr>
    <th>Settings → Workspaces</th>
    <th>Settings → Counter</th>
  </tr>
  <tr>
    <td valign="top"><img src="docs/screenshots/settings-workspaces.png" width="400" alt="Settings, Workspaces tab"></td>
    <td valign="top"><img src="docs/screenshots/settings-counter.png" width="400" alt="Settings, Counter tab with a live preview"></td>
  </tr>
</table>

## Status

Rado is a one-maintainer project. Not verified yet: the SmartScreen prompt on a fresh download, a fine-grained GitHub token in place of a classic one, and a scheduled agent drafting a real PR.

## Documentation

| Page | Covers |
|---|---|
| [Setup](docs/setup.md) | Tokens and scopes, workspaces, trackers, the Claude server |
| [Using Rado](docs/using-rado.md) | The counter, the list, ranking, workspaces, trackers, settings |
| [Sources](docs/sources.md) | How Azure DevOps and GitHub are polled, retries and rate limits |
| [Browser extension](docs/browser-extension.md) | Tab names and tab groups in Edge and Chrome |
| [PocketBook](docs/pocketbook.md) | Pairing an e-reader |
| [MCP server](docs/mcp.md) | Claude review agents |
| [Storage](docs/storage.md) | Where tokens and data live |
| [Contributing](CONTRIBUTING.md) · [Releasing](docs/releasing.md) | Building, testing, shipping |

## License

MIT, see [LICENSE](LICENSE). The Nunito font in `src/fonts/` is under the SIL Open Font License (`src/fonts/OFL.txt`).
