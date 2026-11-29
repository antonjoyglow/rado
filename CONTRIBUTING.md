# Contributing

Rado is a Tauri app: Rust in `src-tauri/`, TypeScript in `src/`. Pull requests target the open `release/x.y.z` branch and use conventional titles (`feat(scope): …`, `fix: …`); [docs/releasing.md](docs/releasing.md) has the whole flow, and [docs/issue-session.md](docs/issue-session.md) covers Claude sessions that work one issue each.

## Commands

```
npm install
npm test             # TypeScript and browser extension unit tests
npm run test:rust    # Rust unit tests
npm run check        # tsc, unit tests, Rust tests and clippy, as CI runs them
npm run check:node   # tsc and unit tests only
npm run e2e          # UI in Chromium with Tauri's IPC mocked (first: npx playwright install chromium)
npm run e2e:webview2 # smoke test of the real app in WebView2; starts it with e2e\webview2\start-app.cmd and stops it after
npm run shots        # list screenshots (themes x widths) to shots/; re-shoots docs/screenshots/review-list.png and review-list-light.png
npm run app:dev      # run with hot reload
npm run app:build    # release exe + NSIS installer under src-tauri/target/release/bundle/nsis
npm run app:update   # build, then update the installed Rado in place and restart it
```

The installer updates an existing install in place: it skips Tauri's "uninstall before installing" page and the folder page, keeps your shortcuts and settings, and closes a running Rado first. This comes from `src-tauri/windows/installer.nsi`, Tauri CLI 2.12.4's template with Rado's changes (search it for `Rado:`). After upgrading `@tauri-apps/cli`, re-extract the template and reapply them.

The installer and uninstaller also stop every `rado-mcp.exe` running from the install folder (one that won't stop is renamed to `rado-mcp.exe.old` and deleted next time). Claude sessions using it lose the `rado` tools until they restart; new sessions start the new one.

`app:update` runs the installer with `/P /UPDATE /R`: it keeps the existing install, closes a running Rado and starts it again. It builds under `src-tauri/target/app`, so Claude sessions holding `target/release/rado-mcp.exe` don't block it. It starts the installer through WMI (`scripts/run-outside.ps1`), because an installer started from a Claude desktop session installs into the Claude app's private copy of `%LOCALAPPDATA%` instead of the real one. Windows now refuses that WMI start from a Claude session (`Win32_Process.Create` error 2); `app:update` then prints the installer's path and exits with 1. So from a Claude session, never install: hand the owner a `.cmd` naming the exact installer to double-click from Explorer. To update by hand, run the setup exe with the same flags.

`scripts\install-release.cmd <version>` installs a published release: it downloads `Rado_<version>_x64-setup.exe` from that version's GitHub release, runs it with `/P /UPDATE /R` and prints the installed version. Without a version it asks for one, and Enter takes the latest release. Double-click it from Explorer or run it from a terminal outside the Claude app.

The `app:*` and `test:rust` scripts go through `scripts/msvc.cmd`, which loads the VS Build Tools environment. Without it, Rust can pick a Visual Studio install that has no C++ libraries.
