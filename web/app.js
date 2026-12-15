"use strict";

(function () {
  var TOKEN_KEY = "raidgate.token";
  var ZONES = {
    deeps: "Barrow Deeps",
    hyjal: "Hyjal Summit",
    onyxia: "Onyxia's Lair",
    mc: "Molten Core",
    bwl: "Blackwing Lair",
    aq: "Ahn'Qiraj",
    naxx: "Naxxramas"
  };

  var token = readToken();
  var editing = false;
  var refused = false;
  var filter = "all";
  var metric = "damage";
  var report = null;
  var people = [];
  var run = null;
  var raidOutcome = null;
  var peopleOutcome = null;
  var namedOnly = true;
  var selectedId = null;
  var pick = { raid: null, people: null };
  var loadGen = 0;
  var wideQuery = window.matchMedia("(min-width: 1600px)");
  var narrowQuery = window.matchMedia("(max-width: 760px)");

  var form = document.getElementById("token-form");
  var input = document.getElementById("token-input");
  var saved = document.getElementById("token-saved");
  var statusEl = document.getElementById("status");
  var metaEl = document.getElementById("raid-meta");
  var subEl = document.getElementById("raid-sub");
  var raidRows = document.getElementById("raid-rows");
  var peopleRows = document.getElementById("people-rows");
  var raidWrap = document.getElementById("raid-wrap");
  var peopleWrap = document.getElementById("people-wrap");
  var raidEmpty = document.getElementById("raid-empty");
  var peopleEmpty = document.getElementById("people-empty");
  var raidBoard = document.getElementById("raid-board");
  var peopleBoard = document.getElementById("people-board");
  var raidDetail = document.getElementById("raid-detail");
  var peopleDetail = document.getElementById("people-detail");
  var runSection = document.getElementById("run-section");
  var runMeta = document.getElementById("run-meta");
  var runCharts = document.getElementById("run-charts");

  function readToken() {
    try {
      return localStorage.getItem(TOKEN_KEY) || "";
    } catch (e) {
      return "";
    }
  }

  function writeToken(value) {
    try {
      localStorage.setItem(TOKEN_KEY, value);
      return true;
    } catch (e) {
      return false;
    }
  }

  function zoneName(code) {
    var raw = asLabel(code);
    if (!raw) return "";
    return ZONES[raw.toLowerCase()] || raw;
  }

  function asLabel(value) {
    if (value == null) return "";
    if (typeof value === "string" || typeof value === "number") return String(value).trim();
    return "";
  }

  function titleCase(value) {
    return asLabel(value).replace(/\b\w/g, function (ch) { return ch.toUpperCase(); });
  }

  function fmt(value) {
    if (value == null || value === "") return "\u2014";
    var num = typeof value === "number" ? value : Number(value);
    if (typeof value === "string" && value.trim() === "") return "\u2014";
    if (!Number.isFinite(num)) return String(value);
    return new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 }).format(num);
  }

  function fmtInt(value) {
    if (value == null || value === "") return "\u2014";
    var num = Number(value);
    if (!Number.isFinite(num)) return String(value);
    return new Intl.NumberFormat(undefined, { maximumFractionDigits: 0 }).format(num);
  }

  function fmtTime(value) {
    if (value == null || value === "") return "";
    var date;
    if (typeof value === "number") date = new Date(value < 1e12 ? value * 1000 : value);
    else date = new Date(value);
    if (Number.isNaN(date.getTime())) return String(value);
    return new Intl.DateTimeFormat(undefined, {
      month: "short",
      day: "numeric",
      hour: "numeric",
      minute: "2-digit"
    }).format(date);
  }

  function roleLabel(role) {
    var key = asLabel(role).toLowerCase();
    if (key === "dps") return "Damage";
    if (key === "healer") return "Healer";
    if (key === "tank") return "Tank";
    return asLabel(role) || "\u2014";
  }

  function roleMatch(player) {
    if (filter === "all") return true;
    return asLabel(player.role).toLowerCase() === filter;
  }

  function tierInfo(tier) {
    var raw = asLabel(tier);
    var compact = raw.toUpperCase().replace(/\s+/g, "");
    var cls = "";
    if (compact === "S+") cls = "tier-sp";
    else if (compact === "F") cls = "tier-f";
    else if (compact === "D") cls = "tier-d";
    else if (compact === "C") cls = "tier-c";
    else if (compact === "B") cls = "tier-b";
    else if (compact === "A") cls = "tier-a";
    else if (compact === "S") cls = "tier-s";
    return { text: raw || "\u2014", cls: cls };
  }

  function gearTierCell(player) {
    var letter = asLabel(player.gearTier);
    if (letter) return tierInfo(letter);
    var score = fmt(player.gearScore);
    return { text: score === "\u2014" ? "partial" : score + " partial", cls: "" };
  }

  function inviteInfo(value) {
    var raw = asLabel(value).toLowerCase();
    if (raw === "skip") return { text: "not a raid", cls: "pill-other" };
    if (raw === "yes" || raw === "backup" || raw === "no") return { text: raw, cls: "pill-" + raw };
    if (!raw) return { text: "\u2014", cls: "pill-other" };
    return { text: raw, cls: "pill-other" };
  }

  function keyOf(player, index) {
    return String(index) + "\t" + (player.name || "") + "\t" + (player.realm || "");
  }

  function visible(list) {
    var out = [];
    list.forEach(function (player, index) {
      if (roleMatch(player)) out.push({ player: player, key: keyOf(player, index) });
    });
    return out;
  }

  function subline(player, withRaid) {
    var bits = [];
    if (player.class) bits.push(titleCase(player.class));
    if (player.realm) bits.push(asLabel(player.realm));
    if (withRaid && player.zone) bits.push(zoneName(player.zone));
    if (withRaid && player.receivedAt) bits.push(fmtTime(player.receivedAt));
    return bits.join(" \u00b7 ");
  }

  function setStatus(lines, bad) {
    statusEl.textContent = lines.filter(Boolean).join("\n");
    statusEl.classList.toggle("bad", !!bad && lines.some(Boolean));
  }

  function syncTokenUI() {
    var panel = document.getElementById("token-panel");
    var show = refused || editing;
    if (panel) panel.hidden = !show;
    var showForm = show;
    form.hidden = !showForm;
    saved.hidden = !token || showForm;
  }

  function el(tag, className, text) {
    var node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    return node;
  }

  function invitePill(value) {
    var info = inviteInfo(value);
    return el("span", "pill " + info.cls, info.text);
  }

  function textItem(item) {
    if (item == null) return "";
    if (typeof item === "string") return item;
    if (typeof item === "number" || typeof item === "boolean") return String(item);
    try { return JSON.stringify(item); } catch (e) { return ""; }
  }

  function addList(parent, heading, items) {
    parent.appendChild(el("h3", "", heading));
    var clean = (items || []).map(textItem).filter(function (item) { return item !== ""; });
    if (!clean.length) {
      parent.appendChild(el("p", "muted", "None."));
      return;
    }
    var ul = document.createElement("ul");
    clean.forEach(function (item) {
      ul.appendChild(el("li", "", item));
    });
    parent.appendChild(ul);
  }

  function fillDetail(aside, player) {
    aside.replaceChildren();
    if (!player) {
      aside.hidden = true;
      return;
    }
    aside.hidden = false;
    var head = el("div", "detail-head");
    head.appendChild(el("h3", "", player.name || "\u2014"));
    head.appendChild(invitePill(player.invite));
    aside.appendChild(head);

    var sub = subline(player, true);
    if (sub) aside.appendChild(el("p", "muted", sub));

    var scores = el("div", "scores");
    var scorePairs = player.dpsScore == null && player.damage != null
      ? [["Damage", player.damage], ["Healing", player.healing], ["Taken", player.damageTaken]]
      : [["Damage score", player.dpsScore], ["Healing score", player.healScore], ["Tank score", player.tankScore]];
    scorePairs.forEach(function (pair) {
      var box = document.createElement("div");
      box.appendChild(el("span", "k", pair[0]));
      box.appendChild(el("span", "num", fmt(pair[1])));
      scores.appendChild(box);
    });
    aside.appendChild(scores);

    var spells = spellBreakdown(player);
    if (spells.length) addList(aside, "Spells", spells);
    if (metric === "healing" && (Number(player.overheal) || 0) > 0) {
      var gross = (Number(player.healing) || 0) + (Number(player.overheal) || 0);
      var pct = gross ? Math.round(100 * player.overheal / gross) : 0;
      aside.appendChild(el("p", "muted", fmtInt(player.overheal) + " overheal (" + pct + "% of healing cast)."));
    }
    addList(aside, "Analysis", Array.isArray(player.analysis) ? player.analysis : []);
    addList(aside, "Invite rule", Array.isArray(player.rubricReasons) ? player.rubricReasons : []);

    if (Array.isArray(player.analysis) && player.analysis.length) {
      return;
    }
    aside.appendChild(el("h3", "", "Coach"));
    var coachState = asLabel(player.coachStatus).toLowerCase();
    if (coachState === "error") {
      aside.appendChild(el("p", "", "The Grok note did not come back. The rubric above is the invite mark."));
      return;
    }
    if (coachState === "pending" || player.coach == null) {
      aside.appendChild(el("p", "", "The Grok note is not in yet."));
      return;
    }
    var summary = player.coach.summary == null ? "" : String(player.coach.summary).trim();
    aside.appendChild(el("p", "summary", summary || "No summary."));
    addList(aside, "Better", Array.isArray(player.coach.better) ? player.coach.better : []);
  }

  var CLASS_COLOR = {
    WARRIOR: "#C69B6D",
    PALADIN: "#F48CBA",
    HUNTER: "#AAD372",
    ROGUE: "#FFF468",
    PRIEST: "#FFFFFF",
    SHAMAN: "#0070DD",
    MAGE: "#3FC7EB",
    WARLOCK: "#8788EE",
    DRUID: "#FF7C0A"
  };

  function classColor(name) {
    return CLASS_COLOR[String(name || "").toUpperCase()] || "#f3ead7";
  }

  function metricAmount(player) {
    if (metric === "healing") return Number(player.healing) || 0;
    if (metric === "taken") return Number(player.damageTaken) || 0;
    return Number(player.damage) || 0;
  }

  function metricRate(player) {
    if (metric === "healing") return Number(player.hps) || 0;
    if (metric === "taken") return Number(player.dtps) || 0;
    return Number(player.dps) || 0;
  }

  function addCell(tr, className, text) {
    tr.appendChild(el("td", className, text));
  }

  function spellBreakdown(player) {
    var spells = Array.isArray(player.spells) ? player.spells : [];
    var groups = [
      ["damage", "Damage"],
      ["heal", "Healing"]
    ];
    var lines = [];
    groups.forEach(function (group) {
      var rows = spells.filter(function (spell) { return spell.kind === group[0]; });
      if (!rows.length) return;
      var total = rows.reduce(function (sum, spell) { return sum + (Number(spell.amount) || 0); }, 0) || 1;
      var head = rows.length && spells.some(function (spell) { return spell.kind !== group[0]; });
      if (head) lines.push(group[1]);
      var shown = rows.slice(0, 5);
      var rest = rows.slice(5).reduce(function (sum, spell) { return sum + (Number(spell.amount) || 0); }, 0);
      shown.forEach(function (spell) {
        var pct = Math.round(1000 * (Number(spell.amount) || 0) / total) / 10;
        lines.push(spell.name + "  " + pct + "%  " + fmtInt(spell.amount));
      });
      if (rest > 0) lines.push("Other  " + (Math.round(1000 * rest / total) / 10) + "%  " + fmtInt(rest));
    });
    return lines;
  }

  function drawRows(tbody, list, withRaid, selectedKey) {
    var everyone = list || [];
    var max = 1;
    var sum = 0;
    everyone.forEach(function (player) {
      var amount = metricAmount(player);
      if (amount > max) max = amount;
      sum += amount;
    });
    if (!sum) sum = 1;
    var rows = visible(everyone);
    rows.sort(function (left, right) {
      return metricAmount(right.player) - metricAmount(left.player);
    });
    tbody.replaceChildren();
    if (!rows.length) {
      var empty = document.createElement("tr");
      var note = el("td", "muted", "Nobody in this view.");
      note.colSpan = 5;
      empty.appendChild(note);
      tbody.appendChild(empty);
      return;
    }
    rows.forEach(function (row) {
      var player = row.player;
      var amount = metricAmount(player);
      var tr = document.createElement("tr");
      tr.dataset.key = row.key;
      tr.tabIndex = 0;
      if (row.key === selectedKey) tr.setAttribute("aria-selected", "true");
      var name = el("td", "name");
      var who = el("span", "who", player.name || "\u2014");
      who.style.color = classColor(player.class);
      name.appendChild(who);
      var underBits = [];
      if (player.class) underBits.push(titleCase(player.class));
      if (player.role) underBits.push(roleLabel(player.role));
      var gear = gearTierCell(player);
      if (gear.text) underBits.push(gear.text === "partial" ? "partial" : "gear " + gear.text);
      if (withRaid && player.realm) underBits.push(asLabel(player.realm));
      if (underBits.length) name.appendChild(el("span", "sub", underBits.join(" \u00b7 ")));
      tr.appendChild(name);
      var meter = el("td", "meter");
      var track = el("div", "meter-track");
      var fill = el("div", "meter-fill");
      fill.style.width = Math.max(0, Math.min(100, (amount / max) * 100)) + "%";
      fill.style.background = classColor(player.class);
      var label = el("span", "meter-label", fmtInt(amount) + " \u00b7 " + Math.round(100 * amount / sum) + "%");
      track.appendChild(fill);
      track.appendChild(label);
      meter.appendChild(track);
      if (metric === "healing" && (Number(player.overheal) || 0) > 0) {
        var gross = amount + (Number(player.overheal) || 0);
        var over = gross ? Math.round(100 * player.overheal / gross) : 0;
        meter.appendChild(el("span", "sub", over + "% overheal"));
      }
      tr.appendChild(meter);
      addCell(tr, "num", fmt(metricRate(player)));
      addCell(tr, "num", fmtInt(player.deaths));
      var inviteCell = el("td", "invite-cell");
      inviteCell.appendChild(invitePill(player.invite));
      tr.appendChild(inviteCell);
      tbody.appendChild(tr);
    });
  }

  function layoutMode() {
    if (wideQuery.matches) return "beside";
    if (narrowQuery.matches) return "stack";
    return "under";
  }

  function mountDetail(board, tbody, aside, key) {
    var old = tbody.querySelector(".detail-row");
    if (old) old.remove();
    if (!key || aside.hidden) {
      board.classList.remove("has-side");
      board.appendChild(aside);
      return;
    }
    var mode = layoutMode();
    if (mode === "beside") {
      board.appendChild(aside);
      board.classList.add("has-side");
      return;
    }
    board.classList.remove("has-side");
    if (mode === "stack") {
      board.appendChild(aside);
      return;
    }
    var row = tbody.querySelector('tr[data-key="' + CSS.escape(key) + '"]');
    if (!row) {
      board.appendChild(aside);
      return;
    }
    var holder = document.createElement("tr");
    holder.className = "detail-row";
    var cell = document.createElement("td");
    cell.colSpan = 5;
    cell.appendChild(aside);
    holder.appendChild(cell);
    row.after(holder);
  }

  function findPlayer(list, key) {
    if (!key) return null;
    for (var i = 0; i < list.length; i++) {
      if (keyOf(list[i], i) === key && roleMatch(list[i])) return list[i];
    }
    return null;
  }

  function restoreFocus(tbody, key) {
    if (!tbody || !key) return;
    var again = tbody.querySelector('tr[data-key="' + CSS.escape(key) + '"]');
    if (again) again.focus();
  }

  function focusedRow() {
    var active = document.activeElement;
    if (!active || !active.dataset || !active.dataset.key) return null;
    if (raidRows.contains(active)) return { which: "raid", key: active.dataset.key };
    if (peopleRows.contains(active)) return { which: "people", key: active.dataset.key };
    return null;
  }

  function renderHeader() {
    if (!report) {
      metaEl.textContent = "";
      subEl.textContent = "";
      return;
    }
    var parts = [];
    var zone = zoneName(report.zone);
    var realm = asLabel(report.realm);
    var next = zoneName(report.nextRaid);
    if (zone) parts.push(zone);
    if (realm) parts.push(realm);
    if (next) parts.push("Next " + next);
    metaEl.textContent = parts.join(" \u00b7 ");
    var sub = [];
    var when = fmtTime(report.receivedAt);
    if (when) sub.push("Received " + when);
    if (typeof report.seconds === "number" && report.seconds > 0) sub.push(fmt(report.seconds) + " seconds");
    if (report.duplicate) sub.push("Duplicate upload.");
    subEl.textContent = sub.join(" \u00b7 ");
  }

  function asRun(data) {
    if (!data || typeof data !== "object" || !Array.isArray(data.fights)) return null;
    return data;
  }

  function featuredId(fights) {
    var index;
    for (index = fights.length - 1; index >= 0; index -= 1) {
      if (String(fights[index].zone || "").trim()) return fights[index].id;
    }
    return fights.length ? fights[fights.length - 1].id : null;
  }

  function applySelection() {
    if (!run || !run.fights.length) return;
    var chosen = null;
    var index;
    for (index = 0; index < run.fights.length; index += 1) {
      if (run.fights[index].id === selectedId) chosen = run.fights[index];
    }
    if (!chosen) {
      var id = featuredId(run.fights);
      for (index = 0; index < run.fights.length; index += 1) {
        if (run.fights[index].id === id) chosen = run.fights[index];
      }
    }
    if (!chosen) return;
    selectedId = chosen.id;
    report = chosen;
    if (run.nextRaid && !report.nextRaid) report.nextRaid = run.nextRaid;
  }

  function majority(counts) {
    var best = "";
    var seen = -1;
    Object.keys(counts).forEach(function (key) {
      if (counts[key] > seen) {
        seen = counts[key];
        best = key;
      }
    });
    return best;
  }

  function dropTwo(letter) {
    var order = ["F", "D", "C", "B", "A", "S", "S+"];
    var index = order.indexOf(letter);
    if (index < 0) return "F";
    return order[Math.max(0, index - 2)];
  }

  function rankLetter(value, peers, deaths) {
    if (!value) return "F";
    var higher = {};
    peers.forEach(function (sample) {
      if (sample > value) higher[sample] = true;
    });
    var ahead = Object.keys(higher).length;
    var letter = ahead === 0 ? "A" : ahead === 1 ? "B" : ahead === 2 ? "C" : "F";
    return deaths >= 3 ? dropTwo(letter) : letter;
  }

  function namedBosses(fights) {
    return (fights || []).filter(function (fight) {
      return String(fight.zone || "").trim();
    });
  }

  function runPeople(fights) {
    var bosses = namedBosses(fights);
    if (!bosses.length) return [];
    var seconds = bosses.reduce(function (sum, fight) {
      return sum + (Number(fight.seconds) || 0);
    }, 0);
    if (seconds <= 0) seconds = 1;
    var by = {};
    bosses.forEach(function (fight) {
      (fight.players || []).forEach(function (player) {
        if (!player.name) return;
        var row = by[player.name];
        if (!row) {
          row = {
            name: player.name,
            realm: player.realm || "",
            class: player.class || "",
            gearScore: player.gearScore,
            gearTier: player.gearTier || "",
            damage: 0,
            healing: 0,
            overheal: 0,
            damageTaken: 0,
            deaths: 0,
            spells: {},
            roles: {},
            invites: { yes: 0, backup: 0, no: 0, skip: 0, n: 0 }
          };
          by[player.name] = row;
        }
        row.damage += Number(player.damage) || 0;
        row.healing += Number(player.healing) || 0;
        row.overheal += Number(player.overheal) || 0;
        row.damageTaken += Number(player.damageTaken) || 0;
        row.deaths += Number(player.deaths) || 0;
        (player.spells || []).forEach(function (spell) {
          if (!spell || !spell.name) return;
          var key = (spell.kind || "") + "\0" + spell.name;
          row.spells[key] = (row.spells[key] || 0) + (Number(spell.amount) || 0);
        });
        var role = String(player.role || "").toLowerCase();
        if (role) row.roles[role] = (row.roles[role] || 0) + 1;
        var invite = String(player.invite || "").toLowerCase();
        if (Object.prototype.hasOwnProperty.call(row.invites, invite)) row.invites[invite] += 1;
        row.invites.n += 1;
        if (player.class) row.class = player.class;
        if (player.realm) row.realm = player.realm;
        if (player.gearScore != null) {
          row.gearScore = player.gearScore;
          row.gearTier = player.gearTier || "";
        }
      });
    });
    var list = Object.keys(by).map(function (name) { return by[name]; });
    list.forEach(function (row) {
      var role = majority(row.roles) || "dps";
      row.role = role;
      row.dps = row.damage / seconds;
      row.hps = row.healing / seconds;
      row.dtps = row.damageTaken / seconds;
      function peers(metric, want) {
        return list.filter(function (other) {
          return majority(other.roles) === want;
        }).map(function (other) { return other[metric]; });
      }
      var inRole = function (want) { return role === want; };
      row.dpsTier = inRole("dps") ? rankLetter(row.damage, peers("damage", "dps"), row.deaths) : (row.damage > 0 && row.deaths < 3 ? "A" : row.damage > 0 ? "C" : "F");
      row.healTier = inRole("healer") ? rankLetter(row.healing, peers("healing", "healer"), row.deaths) : (row.healing > 0 && row.deaths < 3 ? "A" : row.healing > 0 ? "C" : "F");
      row.tankTier = inRole("tank") ? rankLetter(row.damageTaken, peers("damageTaken", "tank"), row.deaths) : (row.damageTaken > 0 && row.deaths < 3 ? "A" : row.damageTaken > 0 ? "C" : "F");
      var inv = row.invites;
      if (inv.n && inv.yes === inv.n) row.invite = "yes";
      else if (inv.no) row.invite = "no";
      else if (inv.backup || inv.yes) row.invite = "backup";
      else row.invite = "skip";
      var seen = row.roles[role] || 0;
      var totalDamage = list.reduce(function (sum, other) { return sum + other.damage; }, 0);
      var share = totalDamage ? Math.round(100 * row.damage / totalDamage) : 0;
      row.analysis = [
        row.name + " across " + bosses.length + " bosses: " + fmtInt(row.damage) + " damage (" + share + "% of the run), " + fmtInt(row.healing) + " healing, " + fmtInt(row.damageTaken) + " damage taken, " + row.deaths + " deaths.",
        "Marked " + roleLabel(role).toLowerCase() + " on " + seen + " of " + bosses.length + " bosses.",
        "Invite is " + row.invite + ". " + inv.yes + " yes, " + inv.backup + " backup, " + inv.no + " no."
      ];
      if (!row.gearTier) {
        row.analysis.push("Gear inspect is still partial, so this cannot be a yes.");
      } else {
        row.analysis.push("Gear score " + fmtInt(row.gearScore) + " is " + row.gearTier + ".");
      }
      row.rubricReasons = [inv.yes + " of " + bosses.length + " bosses are yes."];
      row.spells = Object.keys(row.spells).map(function (key) {
        var parts = key.split("\0");
        return { kind: parts[0], name: parts.slice(1).join("\0"), amount: row.spells[key] };
      }).sort(function (a, b) { return b.amount - a.amount; });
      row.dpsScore = null;
      row.healScore = null;
      row.tankScore = null;
    });
    list.sort(function (a, b) {
      return (b.damage - a.damage) || a.name.localeCompare(b.name);
    });
    return list;
  }

  function rosterForRun() {
    if (!run || !Array.isArray(run.fights)) return null;
    var built = runPeople(run.fights);
    return built.length ? built : null;
  }

  function runSentence(fights) {
    var bosses = fights.filter(function (fight) { return String(fight.zone || "").trim(); });
    var list = bosses.length ? bosses : fights;
    var deaths = 0;
    var by = {};
    list.forEach(function (fight) {
      (fight.players || []).forEach(function (player) {
        if (!player.name) return;
        deaths += Number(player.deaths) || 0;
        var row = by[player.name] || { yes: 0, backup: 0, no: 0, n: 0 };
        var invite = String(player.invite || "").toLowerCase();
        if (invite === "yes" || invite === "backup" || invite === "no") row[invite] += 1;
        row.n += 1;
        by[player.name] = row;
      });
    });
    var yes = [];
    var backup = [];
    var no = [];
    Object.keys(by).sort().forEach(function (name) {
      var row = by[name];
      if (row.n && row.yes === row.n) yes.push(name);
      else if (row.no) no.push(name);
      else if (row.backup) backup.push(name);
    });
    function nameList(names) {
      if (names.length < 2) return names.join("");
      if (names.length === 2) return names[0] + " and " + names[1];
      return names.slice(0, -1).join(", ") + ", and " + names[names.length - 1];
    }
    var bits = [
      bosses.length + (bosses.length === 1 ? " boss" : " bosses"),
      deaths + (deaths === 1 ? " death" : " deaths")
    ];
    if (yes.length) bits.push(nameList(yes) + (yes.length === 1 ? " is yes on every boss" : " are yes on every boss"));
    if (backup.length) bits.push(nameList(backup) + (backup.length === 1 ? " stays backup" : " stay backup"));
    if (no.length) bits.push(nameList(no) + (no.length === 1 ? " has a no" : " have a no"));
    var next = zoneName((run && run.nextRaid) || (report && report.nextRaid));
    if (next) bits.push("Next " + next);
    return bits.join(". ") + ".";
  }

  function renderRun() {
    var fights = run && Array.isArray(run.fights) ? run.fights : [];
    if (runSection) runSection.hidden = fights.length < 1;
    if (!fights.length || !runCharts) return;
    if (runMeta) runMeta.textContent = runSentence(fights);
    if (window.RaidGateCharts) {
      RaidGateCharts.draw(runCharts, fights, {
        namedOnly: namedOnly,
        selectedId: selectedId,
        onSelect: function (fight) {
          if (!fight || fight.id === selectedId) return;
          selectedId = fight.id;
          pick.raid = null;
          applySelection();
          render();
        }
      });
    }
  }

  function sectionVisibility(outcome, list) {
    if (!outcome) return "empty";
    if (outcome.kind === "refused" || outcome.kind === "http" || outcome.kind === "badjson" || outcome.kind === "network") {
      return "off";
    }
    if (outcome.kind === "missing" || !list.length) return "empty";
    return "table";
  }

  function render() {
    renderRun();
    renderHeader();
    var raidList = report && Array.isArray(report.players) ? report.players : [];
    var roster = rosterForRun() || people;
    var raidMode = sectionVisibility(raidOutcome, raidList);
    var peopleMode = sectionVisibility(rosterForRun() ? { kind: "ok" } : peopleOutcome, roster);
    var raidPlayer = findPlayer(raidList, pick.raid);
    var person = findPlayer(roster, pick.people);
    if (!raidPlayer) pick.raid = null;
    if (!person) pick.people = null;

    raidWrap.hidden = raidMode !== "table";
    raidEmpty.hidden = raidMode !== "empty";
    peopleWrap.hidden = peopleMode !== "table";
    peopleEmpty.hidden = peopleMode !== "empty";

    var held = focusedRow();
    if (raidMode === "table") {
      drawRows(raidRows, raidList, false, pick.raid);
      fillDetail(raidDetail, raidPlayer);
      mountDetail(raidBoard, raidRows, raidDetail, pick.raid);
    } else {
      raidRows.replaceChildren();
      fillDetail(raidDetail, null);
      mountDetail(raidBoard, raidRows, raidDetail, null);
    }
    if (peopleMode === "table") {
      drawRows(peopleRows, roster, false, pick.people);
      fillDetail(peopleDetail, person);
      mountDetail(peopleBoard, peopleRows, peopleDetail, pick.people);
    } else {
      peopleRows.replaceChildren();
      fillDetail(peopleDetail, null);
      mountDetail(peopleBoard, peopleRows, peopleDetail, null);
    }
    if (held && held.which === "raid") restoreFocus(raidRows, held.key);
    if (held && held.which === "people") restoreFocus(peopleRows, held.key);
  }

  function errorLine(label, outcome) {
    if (!outcome) return "";
    if (outcome.kind === "http") return label + ": HTTP " + outcome.status + ".";
    if (outcome.kind === "badjson") return label + ": HTTP " + outcome.status + " was not JSON.";
    if (outcome.kind === "network") return label + " request failed.";
    return "";
  }

  function renderStatus() {
    if (refused) {
      setStatus(["The token was refused. HTTP 401."], true);
      return;
    }
    var lines = [errorLine("Latest report", raidOutcome), errorLine("Player list", peopleOutcome)].filter(Boolean);
    setStatus(lines, lines.length > 0);
  }

  async function fetchOne(url) {
    try {
      var headers = { Accept: "application/json" };
      if (token) headers.Authorization = "Bearer " + token;
      var res = await fetch(url, {
        method: "GET",
        cache: "no-store",
        headers: headers
      });
      if (res.status === 401) return { kind: "refused", status: 401 };
      if (res.status === 404) return { kind: "missing", status: 404 };
      if (!res.ok) return { kind: "http", status: res.status };
      var text = await res.text();
      if (!text.trim()) return { kind: "ok", data: null, status: res.status };
      try {
        return { kind: "ok", data: JSON.parse(text), status: res.status };
      } catch (e) {
        return { kind: "badjson", status: res.status };
      }
    } catch (e) {
      return { kind: "network" };
    }
  }

  function asReport(data) {
    if (!data || typeof data !== "object" || Array.isArray(data)) return null;
    return data;
  }

  function asPeople(data) {
    if (!data || typeof data !== "object" || !Array.isArray(data.players)) return [];
    return data.players;
  }

  async function load() {
    var gen = ++loadGen;
    refused = false;
    syncTokenUI();
    setStatus(["Loading."], false);
    var pair = await Promise.all([
      fetchOne("/api/v1/fights/latest"),
      fetchOne("/api/v1/players"),
      fetchOne("/api/v1/runs/latest")
    ]);
    if (gen !== loadGen) return;
    raidOutcome = pair[0];
    peopleOutcome = pair[1];
    refused = raidOutcome.kind === "refused" || peopleOutcome.kind === "refused";
    report = raidOutcome.kind === "ok" ? asReport(raidOutcome.data) : null;
    people = peopleOutcome.kind === "ok" ? asPeople(peopleOutcome.data) : [];
    run = pair[2].kind === "ok" ? asRun(pair[2].data) : null;
    if (report && !Array.isArray(report.players)) report.players = [];
    selectedId = null;
    if (run) applySelection();
    pick.raid = null;
    pick.people = null;
    syncTokenUI();
    renderStatus();
    render();
  }

  function toggle(which, key) {
    pick[which] = pick[which] === key ? null : key;
    render();
  }

  function onTable(tbody, which) {
    tbody.addEventListener("click", function (ev) {
      var tr = ev.target.closest("tr");
      if (!tr || !tr.dataset.key) return;
      toggle(which, tr.dataset.key);
    });
    tbody.addEventListener("keydown", function (ev) {
      if (ev.key !== "Enter" && ev.key !== " ") return;
      var tr = ev.target.closest("tr");
      if (!tr || !tr.dataset.key) return;
      ev.preventDefault();
      toggle(which, tr.dataset.key);
    });
  }

  function setScope(bossesOnly) {
    namedOnly = bossesOnly;
    var bosses = document.getElementById("scope-bosses");
    var all = document.getElementById("scope-all");
    if (bosses) bosses.setAttribute("aria-pressed", bossesOnly ? "true" : "false");
    if (all) all.setAttribute("aria-pressed", bossesOnly ? "false" : "true");
    render();
  }

  var scopeBosses = document.getElementById("scope-bosses");
  var scopeAll = document.getElementById("scope-all");
  if (scopeBosses) scopeBosses.addEventListener("click", function () { setScope(true); });
  if (scopeAll) scopeAll.addEventListener("click", function () { setScope(false); });

  function applyMetricLabels() {
    var amount = metric === "healing" ? "Healing" : metric === "taken" ? "Taken" : "Damage";
    var rate = metric === "healing" ? "HPS" : metric === "taken" ? "DTPS" : "DPS";
    document.querySelectorAll(".meter-amount").forEach(function (node) { node.textContent = amount; });
    document.querySelectorAll(".meter-rate").forEach(function (node) { node.textContent = rate; });
  }

  document.querySelectorAll(".filters button[data-metric]").forEach(function (button) {
    button.addEventListener("click", function () {
      metric = button.getAttribute("data-metric") || "damage";
      document.querySelectorAll(".filters button[data-metric]").forEach(function (other) {
        other.setAttribute("aria-pressed", other === button ? "true" : "false");
      });
      applyMetricLabels();
      render();
    });
  });

  document.querySelectorAll(".filters button[data-filter]").forEach(function (button) {
    button.addEventListener("click", function () {
      filter = button.getAttribute("data-filter");
      document.querySelectorAll(".filters button[data-filter]").forEach(function (other) {
        other.setAttribute("aria-pressed", other === button ? "true" : "false");
      });
      render();
    });
  });

  form.addEventListener("submit", function (ev) {
    ev.preventDefault();
    var value = input.value.trim().replace(/^Bearer\s+/i, "");
    if (!value) {
      setStatus(["Enter a token."], true);
      return;
    }
    if (!writeToken(value)) {
      setStatus(["This browser blocked local storage."], true);
      return;
    }
    token = value;
    input.value = "";
    editing = false;
    refused = false;
    syncTokenUI();
    load();
  });

  document.getElementById("token-replace").addEventListener("click", function () {
    editing = true;
    syncTokenUI();
    input.focus();
  });

  function onLayoutChange() {
    if (raidOutcome || peopleOutcome) render();
  }
  if (wideQuery.addEventListener) {
    wideQuery.addEventListener("change", onLayoutChange);
    narrowQuery.addEventListener("change", onLayoutChange);
  }

  onTable(raidRows, "raid");
  onTable(peopleRows, "people");
  syncTokenUI();
  render();
  load();
})();
