# Game Compatibility Matrix

Verified split-screen setups tested on **SplitGames v3** (CachyOS, KDE Plasma 6.8 Wayland).

## Verified Games

| Game | Runtime | Layout | Networking | Screenshot | Notes |
| --- | --- | --- | --- | --- | --- |
| Call of Duty: Black Ops II (MP / ZM) | Proton / Wine (Plutonium) | 2P horizontal | `netns: false` *(r5202+)* or `netns: true` | `docs/screenshots/bo2.jpg` | Plutonium builds before **r5202** (2026-01-05) generated a random LAN GUID, causing intermittent `"You are already connected to the server."` errors when sharing host networking; **r5202+** derives the LAN GUID from the username hash. `split-handler` supports pure Rust UTF-16LE/BE and UTF-8 INI/text patching (`"encoding": "utf-16le-bom"` or auto-detect), so a standalone Python `bo2_res_hook.py` pre-hook is no longer required. Avoid referencing `10.200.1.1` in hooks when `netns: false`. |
| Dead Island 2 | Proton / Wine (`steam_appid: 934700`) | 2P horizontal | `netns: true` + EOS virtual LAN (`split-lan-relay`) | `docs/screenshots/di2.jpg` | Uses `NemirtingasEpicEmu.json` (`EOSEmu.User.{UserName,EpicId,ProductUserId}`). Keep `EpicId` and `ProductUserId` unique per slot (`split-upgrade <slug>` syncs player names and keeps IDs distinct). `split-lan-relay` rewrites `a=candidate:` SDP entries to `127.0.0.1<slot>`. |
| Minecraft | Native Linux | 2P horizontal | Host network / local | `docs/screenshots/mc.jpg` | Launches natively with per-profile `linux_home` isolation; no Wine/Proton prefix needed. |

## Automatic Pre-Flight Diagnostics (`split-run` doctor)

Starting in P1 (`v3.1.0`), `split-run` emits non-blocking `[WARN] [doctor]` advisories before launch if it detects:

- Game config, handler JSON, or hook scripts referencing `10.200.1.1` while `netns: false`.
- Plutonium `info.json` with `revision < 5202` while `netns: false`.
- Duplicate **SteamID**, **EOS `EpicId`**, or **EOS `ProductUserId`** across active player profiles.

## Reporting Compatibility

Open a **Game Compatibility Report** using the repository issue template (`.github/ISSUE_TEMPLATE/game_compatibility.yml`).

- Never attach copyrighted game files, save profiles, personal usernames, home paths, or repack/site names.
- To share a sanitized config bundle, use `split-recipe` (or GUI **Export Portable Recipe ZIP...**), which strips hooks and enforces HTTPS-only URLs by default.
