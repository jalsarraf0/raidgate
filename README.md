# RaidGate

## What it does

One person in the raid records the log. Everyone's damage, healing, and tanking are scored from F, D, C, B, A, S, to S+. Gear uses the classic GearScore formula. The server stores it. A Grok login on the server writes a note about what to improve and whether to invite them. The letter grades come from the formula. Grok writes the note.

## Install the addon

Copy `addon/RaidGate` into `World of Warcraft/_forever_/Interface/AddOns/RaidGate`. The interface number is 16001. At the character screen, enable RaidGate. Type `/raidgate` in game. Type `/raidgate log` once. That turns on combat logging.

## What the window means

Gear is items. DPS is damage per second. Heal is healing per second. Tank is damage taken per second. Click a name to set their role to damage, healer, or tank. `/raidgate next mc` picks the next raid the invite rule uses. `bwl`, `aq`, and `naxx` work the same way.

## Tiers

F is below a set of level-60 quest greens. D is those greens. C is dungeon blues (about 742 gear score). B is pre-raid. A is a full Molten Core epic set (916). S is Blackwing (1049). S+ is Ahn'Qiraj and Naxx (1122 and up). These cuts are this guild's rule, built from the public GearScoreLite formula. They are not Blizzard's. A small group cannot produce S or S+. S+ needs at least 8 people in that role, a top-10% performance, and no deaths.

## Invite rule

The mark is yes, backup, or no.

Yes means the gear letter and the role letter both meet the raid, and deaths are inside the cap.

Backup means one miss. The gear or the role is a single letter short, or deaths are at most two over the cap. Missing gear is also a backup when the role letter is at least C and deaths are inside the cap.

No means two or more misses, or deaths are three or more over the cap.

In a group smaller than 4, three deaths drop that role's letter two steps. A becomes C. That drop counts as a letter miss.

Molten Core wants gear C, damage C, healing C, and tank B. Death caps are 8 for damage, 6 for healers, and 3 for tanks.

Blackwing Lair wants gear A, damage B, healing B, and tank A. Death caps are 6, 4, and 2.

Ahn'Qiraj wants gear S, damage B, healing B, and tank A. Death caps are 6, 4, and 2.

Naxxramas wants gear S, damage A, healing A, and tank S. Death caps are 4, 3, and 1.

## After the raid

Find `Logs/WoWCombatLog.txt` in the `_forever_` folder. Run the uploader with the server address and the token the raid leader gave you. Give both the log and, if it exists, `WTF/Account/<account>/SavedVariables/RaidGate.lua`. Do not post the token in guild chat screenshots.

From this folder:

```
python3 uploader/raidgate_upload.py "World of Warcraft/_forever_/Logs/WoWCombatLog.txt" --server SERVER --token TOKEN --next-raid mc --saved "World of Warcraft/_forever_/WTF/Account/ACCOUNT/SavedVariables/RaidGate.lua"
```

Saved variables alone:

```
python3 uploader/raidgate_upload.py --saved "World of Warcraft/_forever_/WTF/Account/ACCOUNT/SavedVariables/RaidGate.lua" --server SERVER --token TOKEN
```

`--next-raid` is `mc`, `bwl`, `aq`, or `naxx`. It defaults to `mc`. `--note` is optional.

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
