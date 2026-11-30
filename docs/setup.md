# Setup

1. **Install.** Download `Rado_<version>_x64-setup.exe` from the [latest release](https://github.com/antonjoyglow/rado/releases/latest) and run it. It installs for your user only. The installer isn't code-signed, so Windows SmartScreen may warn you; choose **More info → Run anyway**.
2. **Create a token** for each source you use:
   - **Azure DevOps PAT:** **Code (Read)** is the only scope it needs.
   - **GitHub token:** a classic token with `repo` (to read private repos) and `read:org` (to see review requests to your teams). A fine-grained token with *Pull requests: Read* and *Metadata: Read* may work instead for a single org (some orgs must approve it first).
3. **Fill in your workspace.** The counter shows `!` beside Rado's bird until a token is saved. Click it (or the tray icon), and the list opens on **Settings → Workspaces**, where a workspace named *Default* is ready. Give it a name, then:
   - Azure DevOps: paste the PAT, then fill in **Organization** (`yourorg`, as in `dev.azure.com/yourorg`; pasting a `dev.azure.com` or `yourorg.visualstudio.com` link works too) and, if your teams get review requests, **My teams** (comma-separated).
   - GitHub: paste the token. Optionally, add **Watched repos** (`owner/name`) to count every open PR in them as a review.

   Every field saves when you leave it, tokens also on Enter. Tokens go to Windows Credential Manager; **Remove…** beside a saved one deletes it and turns that source off.
4. **Optional: link tickets.** Under **Tracker**, pick **Jira** and enter your site (`yourcompany.atlassian.net`), or **Linear** and enter your workspace (`yourteam`, as in `linear.app/yourteam`). Set **Team keys** (`ENG, OPS`): only those keys become ticket chips, and without them there are none.
5. **Optional: more workspaces.** **+ Add workspace** adds another; switch with the chip in the list's header or **Ctrl+←** / **Ctrl+→**. Only the active workspace is polled and notifies.
6. **Optional: the MCP server** for Claude review agents (Azure DevOps and GitHub PRs):

   ```
   claude mcp add --scope user rado -- "%LOCALAPPDATA%\Rado\rado-mcp.exe"
   ```

   That is for cmd; in PowerShell, write the path as `"$env:LOCALAPPDATA\Rado\rado-mcp.exe"`.

Not verified yet: the SmartScreen prompt on a fresh download, and a fine-grained GitHub token.
