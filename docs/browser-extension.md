# Browser extension and tab groups

**Open links in** (settings): *System default*, *Edge* or *Chrome*, for every link Rado opens: PRs, *Review next* and tickets. If the chosen browser can't start, the link opens in the default one and the status line says why.

Every PR link Rado opens ends in `#rado=<branch>` (plus `&group` from an aggregate). The extension in `browser-extension/`, for Edge and Chrome, uses that tag to:
- name the tab `repo:branch` (`WebApp:ABC-4827`), and keep that name while you stay on the PR;
- put an aggregate's tabs into one tab group named after the branch, joining an open group of that name.

Without it, links open as ordinary tabs. The installer puts the extension in a `browser-extension` folder inside Rado's install folder. With *Edge* or *Chrome* chosen, Settings → General shows under **Open links in** whether that browser has it loaded, switched off, or loaded from a folder that no longer exists (an old repo checkout, or the removed `edge-extension` folder). Rado reads this from the `Preferences` and `Secure Preferences` of the browser's last-used profile, the one links open in; with *System default* it shows nothing.

To install, click **Set up**: it copies `edge://extensions` (or `chrome://extensions`), opens a new tab in that browser and shows the folder in Explorer. Browsers don't open their own pages from another app, so paste the address into the tab and press Enter. Switch on **Developer mode**, click **Load unpacked** and pick the folder; the status turns to *loaded* within a few seconds. It asks for `tabs` and `tabGroups` and runs on `dev.azure.com` and `github.com` only. After a Rado update, click **Reload** on its card; the card's version then matches Rado's.
