# RaidGate for WoW Forever

This is for World of Warcraft: Forever, the level-60 game in the `_forever_` folder. The addon interface number is 16001. A Classic or retail copy of another addon will not load here.

## What it does

One person in the raid records the log. Everyone's damage, healing, and tanking are scored from F, D, C, B, A, S, to S+. Gear uses the GearScoreLite formula on the items Forever reports. The server stores it. A Grok login on the server writes a note about what to improve and whether to invite them. The letter grades come from the formula. Grok writes the note.

The raids this rule is written for are the ones open in Forever: Barrow Deeps (10 players), Hyjal Summit (20), and Onyxia's Lair (40).

## Install the addon

Copy `addon/RaidGate` into `World of Warcraft/_forever_/Interface/AddOns/RaidGate`. On the character screen, enable RaidGate. Log in, type `/raidgate`, then type `/raidgate log` once. That turns on combat logging for the Forever client.

## What the window means

Gear is items. DPS is damage per second. Heal is healing per second. Tank is damage taken per second. Click a name to set their role to damage, healer, or tank.

When the group zones into a dungeon or a raid, RaidGate reads the instance and turns the combat log on. Barrow Deeps, Hyjal Summit, and Onyxia's Lair set the score by themselves. Any other instance is marked as a dungeon or a raid and still logged.

`/raidgate next deeps` scores the group for Barrow Deeps. `/raidgate next hyjal` is Hyjal Summit. `/raidgate next onyxia` is Onyxia's Lair. A new install starts on Barrow Deeps. You only need the command when you want to override what the instance name chose.

## Tiers

F is below a set of level-60 quest greens. D is those greens, from gear score 500. C is dungeon blues, from 742. B starts at 784. A starts at 916. S starts at 1049. S+ starts at 1122. These cuts are this guild's rule, built from the public GearScoreLite formula on level-60 item levels. They are not a Blizzard gear check. A small group cannot produce S or S+. S+ needs at least 8 people in that role, a top-10% performance, and no deaths. A 10-player Barrow Deeps run will not show S+.

## Invite rule

The mark is yes, backup, or no.

Yes means the gear letter and the role letter both meet that Forever raid, and deaths are inside the cap.

Backup means one miss. The gear or the role is a single letter short, or deaths are at most two over the cap. Missing gear is also a backup when the role letter is at least C and deaths are inside the cap.

No means two or more misses, or deaths are three or more over the cap.

In a group smaller than 4, three deaths drop that role's letter two steps. A becomes C. That drop counts as a letter miss.

Barrow Deeps wants gear C, damage C, healing C, and tank B. Death caps are 6 for damage, 4 for healers, and 2 for tanks.

Hyjal Summit wants gear B, damage B, healing B, and tank A. Death caps are 8, 6, and 3.

Onyxia's Lair wants gear B, damage B, healing B, and tank A. It is one fight, so the death caps are 4, 3, and 2.

## After the raid

Find `Logs/WoWCombatLog.txt` in the `_forever_` folder. Run the uploader with the server address and the token the raid leader gave you. Give both the log and, if it exists, `WTF/Account/<account>/SavedVariables/RaidGate.lua`. Do not post the token in guild chat screenshots.

From this folder, after Barrow Deeps:

```
python3 uploader/raidgate_upload.py "World of Warcraft/_forever_/Logs/WoWCombatLog.txt" --server https://raidgate.appnest.cc --token TOKEN --next-raid deeps --saved "World of Warcraft/_forever_/WTF/Account/ACCOUNT/SavedVariables/RaidGate.lua"
```

Use `--next-raid hyjal` after Hyjal Summit, or `--next-raid onyxia` after Onyxia's Lair. The default is `deeps`. `--note` is optional.

Saved variables alone:

```
python3 uploader/raidgate_upload.py --saved "World of Warcraft/_forever_/WTF/Account/ACCOUNT/SavedVariables/RaidGate.lua" --server https://raidgate.appnest.cc --token TOKEN
```

## The website

Open https://raidgate.appnest.cc . Paste the token once. Click a name to read the Grok note. Filters: All, Damage, Healers, Tanks.

## Privacy

The site stores character names, gear, and combat numbers. Do not send account passwords.

## Run the server

This is for the person who hosts it.

On dominus-nobara the API and Postgres run in Docker. Their files stay on `/mnt/nvmer0/services/raidgate`. The token and the database password live in that folder's `.env`. That file is not in git.

```
bash deploy/up.sh
```

Grok must already be logged in with grok.com. Do not set an xAI API key. The coach drops billed API keys from the environment. After a log is stored, run:

```
python3 coach/worker.py --once
```

That writes the note and, when `PEER_DATABASE_URL` is set, copies new raids to the other host. The copy is meant for amarillo. Guild members open https://raidgate.appnest.cc , paste the token, and click a name.
