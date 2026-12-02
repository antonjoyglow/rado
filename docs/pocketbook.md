# PocketBook

A PocketBook e-reader can show what waits on you in the active workspace, through the Rado app in `ink/`, and act on one: open it on the laptop, or hide it. It also shows your Tefter to-dos, and a tap ticks one off. Rado serves it over the home Wi-Fi. Building and installing the app, and what its page shows: [ink/README.md](../ink/README.md).

**Pairing** (Settings → General → *PocketBook*):
1. Click **Pair a device**. Rado makes a pairing token, keeps it in Credential Manager, and starts listening on port 7878 of the laptop's Wi-Fi address, shown as *Laptop address*. It never listens on the VPN or a wired adapter.
2. The first time, Windows Firewall asks whether Rado may accept connections: allow it on the network the PocketBook uses.
3. Click **Copy config** and save the text on the PocketBook, over USB, as `system/config/rado.cfg`. It holds the laptop's address, the port and the token, one `key=value` per line. The token is on the clipboard until you copy something else, and in clipboard history (Win+V) if that is on.

**Replace token** locks out the device paired before; copy the config to the device again. **Remove** deletes the token and stops Rado listening. Without a token Rado listens to nothing. When the laptop's Wi-Fi address changes, Rado moves to the new address within a minute; the config file then needs the new one.

**What the device gets**, always for the active workspace: the workspace name, the counter's two numbers, the last refresh, the source error, and each row's tab, tier, title, ticket key, age, whether it waits on you, whether it holds a PR of yours, and whether an agent drafted a review for it and that draft has a link. It never sends links, settings or tokens, and a file named in the source error goes without its folder. Row keys carry the branch name of an aggregate row, and on GitHub its owner. It also gets every to-do shown in the Tefter tab, with its text and note, and the laptop's date. Traffic is plain HTTP on the home network.

**What the device can do**, each through the same code as the list window: open a row's PRs in the browser chosen in settings with the tab-group tag, its ticket or its agent's draft; hide a row (*Not mine* or *Hide*); and refresh now, unless a poll started in the last 30 seconds; and tick or untick a to-do, by its id. The device sends only a row's key: Rado looks the row up in its current list, answers "That row is gone; refresh the list" when it isn't there, and takes every link from its own data. Anyone who has the token, including someone who reads it off the home Wi-Fi, can therefore also open those links on the laptop, hide rows, read your to-dos and tick them; **Replace token** locks them out.
