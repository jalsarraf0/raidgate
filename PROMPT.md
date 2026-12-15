# Prompt for the next RaidGate pass

The board is 1.2. `GET /api/v1/runs/latest` returns the newest upload, oldest fight first. The page charts that run in `web/charts.js`. The addon and the watcher stay light: no per-frame work, and the watcher sleeps between polls. Do not move chart work into the game client.

You are finishing RaidGate, a WoW Forever recorder. The game addon is Lua. Everything else is Rust. Hosting is on Amarillo. This machine only tails the combat log and POSTs a summary to https://raidgate.appnest.cc/api/v1/fights with User-Agent `RaidGate/1.0` and the bearer token. Do not print the token. Do not upload the raw log.

## What 1.0 got wrong

- A fight with an empty zone is open world. It was still scored as an invite to Barrow Deeps. Storm was marked yes. A world fight must not produce yes, backup, or no. The invite is `skip`. The analysis says it is not a raid pull.
- S and S+ are already withheld when the zone is empty. Keep that.
- Healing is field 32 minus field 33 on advanced lines. Field 31 is healed-to-HP. Do not put field 32 into overheal.
- Spell damage is field 31. Swing damage is field 28. Never add `SWING_DAMAGE_LANDED`.
- After stripping `-(PvP|PvE|RP|Normal)-(US|EU|KR|TW|CN)`, the last hyphen piece is the realm. `Roshjan-Frigks-PvP-US` is Roshjan on Frigks. `Van-Gogh-PvP-US` is Van on Gogh. Do not glue them back together.
- Fewer than 12 inspected slots is partial, not F, and cannot be invite yes.
- Gear letters: F under 500, D to 741, C to 783, B 784–915, A from 916, S from 1049, S+ from 1122. A full epic item-level 66 set is 916.
- The board must prefer the newest named fight over a trailing scrap of world combat.

## Done means

`cargo test --workspace` passes. Version strings that a person sees say 1.1. The watcher user agent stays `RaidGate/1.0`. A world fight's invite is `skip`. A named raid still uses yes, backup, and no.
