# rado-ink

Rado's "what waits on me" on a PocketBook Era Color (firmware 6.10). It shows the active workspace of the Rado on your laptop, and a tap on an item opens it on the laptop or hides it there. A second screen, Tefter (TefterInk), shows the to-dos from Rado's Tefter tab, and a tap ticks one off. Pairing on the laptop side is in [docs/pocketbook.md](../docs/pocketbook.md).

- `core/`: the host-testable part (config, the API, the page's model with its action flow, retry timing).
- `app/`: the InkView and Slint shell; with the `preview` feature, a desktop window instead.

## Build

`just build` cross-builds `target/rado-ink.app` (ARMv7, glibc 2.23) in about 7 minutes from clean. It needs zig 0.16 (`CARGO_ZIGBUILD_ZIG_PATH`, default `C:\dev\tools\zig-x86_64-windows-0.16.0\zig.exe`), `cargo install cargo-zigbuild just`, `rustup target add armv7-unknown-linux-gnueabi` and Node.

The built app links Slint under GPL-3.0, so it is GPL-3.0 as a whole; the crates' own source is MIT.

## Install

1. **Pair** as in [docs/pocketbook.md](../docs/pocketbook.md), and save the **Copy config** text as a file named `rado.cfg`.
2. **Copy two files** to the PocketBook over USB:
   - `target/rado-ink.app` to `applications/rado-ink.app`;
   - `rado.cfg` to `system/config/rado.cfg`.

   With the PocketBook mounted on this computer, `just copy E:` copies the app. When USB storage is blocked here, `node scripts/serve.mjs "<path to rado-ink.app>" "<path to rado.cfg>"` offers both files on the laptop's Wi-Fi address (port 8765, links printed) for another computer on the same Wi-Fi to download and copy; Windows Firewall asks the first time whether Node may accept connections. Stop it with Ctrl+C, then delete every copy of `rado.cfg` but the device's: it holds the token.
3. **Start** rado-ink from the Applications list. It turns Wi-Fi on at start if it is off, and turns the device's sleep and auto power-off off while it is open; on Exit, or a panic in its UI, it turns them back on. Dock it on a charger to keep it open all day. Not yet checked on the device (the checklist below): if it still locks, set the lock and power-off timers to Never.

**Updating:** replace `applications/rado-ink.app`; the config stays. After **Replace token**, or when the laptop's Wi-Fi address changes, copy a fresh `rado.cfg` and start rado-ink again: it reads the config only at start.

## How it works

The app asks Rado for `GET /v1/list` with the token every 30 s while Rado answers with a list, and every 2 s while the Tefter page shows, so a to-do changed on the laptop shows there within about 2 s; and after 5, 10, 20, 40 and then every 60 s while it doesn't (no answer, or an error). An unchanged list costs a 304. An action goes to Rado as soon as it is tapped, and the list is asked for again right after a hide or a tick, or an action that found its item gone. The page redraws only when what it shows changes, as a partial update without a flash. A new screen or page, and the redraw after every 10 partial updates of the same page, end in a full refresh, the flash that clears e-ink ghosting.

**Screens:**

| Screen | When | Shows |
|---|---|---|
| Pair with Rado | `rado.cfg` is missing or wrong, or Rado rejected its token | what is wrong, and the pairing steps |
| Waiting | no list yet | "Connecting to Rado at host:port…", "Can't reach … Trying again." or Rado's error |
| List | Rado answered | the notifier below |
| Tefter | **Tefter** in the list's header | the to-dos below; **Reviews** goes back |

**The list page**, top to bottom:

1. The workspace name, "updated HH:MM" (Rado's last refresh), **Refresh** (Rado polls now, unless it started a poll in the last 30 seconds), **Tefter** and **Exit**.
2. Banners: an action's progress ("Sending to Rado…") and then its outcome for 10 s, "Offline, list from HH:MM" once Rado stops answering, or "`<Rado's error>` · list from HH:MM" when it answers with an error (the last list stays either way), and Rado's source error.
3. The bubble: how many reviews wait on me, with a mood line. Green at 0 ("All clear!" when nothing waits at all), blue at 1–3, orange at 4–27, red from 28 ("Review avalanche!" from 40, where the laptop's counter turns full red). The bands are in `core/src/model.rs`.
4. Chips: *N urgent* (red), *N new* (teal), *N yours* (amber).
5. Tier dots, one per waiting review: red urgent, blue normal, grey low; past 30, "+N".
6. A hint: "Tap here to mark them seen" while something is new. **Tapping the bubble area marks everything seen**; with nothing new it says "Nothing new" for 3 s.
7. Waiting items, reviews first and then mine, ten per page: title, tags (URGENT, NEW, RE-REVIEW, YOURS, DRAFT) and age (`<1h`, `5h`, `3d`). Low-tier titles are grey; new and urgent ones bold.
8. With more than one page, ‹ and › at the bottom change page, as do the arrow and page keys (the device's page-turn keys are untested).

**Tapping an item** opens its actions, full screen with large buttons; each runs in Rado on the laptop:

| Action | When | Says when done |
|---|---|---|
| Open on laptop | always | Opened on laptop: every PR of the item, in the browser chosen in Rado, with the tab-group tag |
| Ticket | the branch names a ticket | Ticket opened on laptop |
| Draft | an agent's draft has a link | Draft opened on laptop |
| Not mine / Hide | Hide when the item holds a PR of mine | Marked not mine / Hidden; the item leaves the page as it leaves the counter |

**Cancel**, or a tap beside the buttons, closes them. One action runs at a time. A failure shows Rado's own text, or "Couldn't reach Rado". When the item is gone from Rado's list, the page reloads instead.

**The Tefter page**, top to bottom:

1. "Tefter · Wed 2 Dec" (the laptop's today), **Reviews** and **Exit**.
2. The same action and offline banners as the list page, and Rado's reason when it couldn't read the to-dos. Rado's source error stays on the list page.
3. Today's progress: "2 of 5 done".
4. Today, Tomorrow and Later, each day with to-dos as a heading and then its to-dos, 13 lines per page: a box (filled grey when done), the text, the note in grey, and FROM MON on an open one carried over from an earlier day (FROM 24 NOV after a week). With nothing planned, or a Rado older than TefterInk, it says so.
5. With more than one page, ‹ and ›; the list page keeps its own page.

**Tapping a to-do** ticks it, or unticks a done one, in Rado at once: "Sending to Rado…", then "Ticked off" or "Back on the list", and the list is fetched again, so the box changes only once Rado has it. Unreachable, it says "Couldn't reach Rado" and the to-do stays as it was. Adding, editing and moving to-dos happen in Rado's Tefter tab on the laptop.

**NEW:** everything on the first list after the app starts counts as seen. An item that starts waiting later, comes back, or moves to Re-review is NEW until the bubble is tapped. Seen marks live in memory only, so restarting the app marks everything seen.

## Develop

- `just preview` runs the page in a desktop window (it builds with MSVC through `../scripts/msvc.cmd`) against `mock-rado.mjs`, which serves `target/preview-list.json`, copied once from `fixtures/list.json`. Edit that copy while it runs to change the list; stop the mock for the offline banner.
- `cargo test -p ink-core` runs the model's tests; CI also runs clippy for the preview and device builds.
- The PocketBook SDK emulator setup (WSL, Docker, 8-bit grey only) is in the comments of #183. Its staged config sets `autopoweroff=0`, which hides whether the app keeps the device awake: remove that line to check it there.

## Device checklist

Run once on the device before a release that changes the app, starting from a clean checkout: `just build`, then Install above, with a Rado from the same branch on the laptop.

1. The list page shows the real list. A change on the laptop (hide a row, or a new review) shows within about 30 s, with NEW on a new item.
2. "updated HH:MM" matches the laptop's clock.
3. The page buttons and the page-turn keys turn pages, and each turn ends in one clean flash with no leftover band.
4. The heat bubble, chips, tier dots and tags read in colour, and the Urgent tag reads from its word alone.
5. On Tefter, a to-do ticked on the laptop shows within about 2 s, and a tap on the device ticks it in Rado.
6. Docked on USB charge with the app open for an hour: the device doesn't sleep, Wi-Fi stays up, and no ghosting builds up.
7. Exit returns to the Applications list, and the device sleeps again on its normal schedule.
8. `just build-panic`, copy that app and start it: about a minute later it closes by itself, and the device sleeps again on its normal schedule. Then `just build` and copy the normal app back, since both builds write `target/rado-ink.app`.
