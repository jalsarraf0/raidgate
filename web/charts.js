"use strict";

(function () {
  var PALETTE = [
    "#e0c48a", "#4aa3df", "#b06cff", "#3fae4a", "#e07a5f",
    "#7ec8c3", "#f0c14a", "#d48ad4", "#8fbf6a", "#c4b49a"
  ];
  var OTHER = "#6d6254";
  var NS = "http://www.w3.org/2000/svg";

  function el(tag, className, text) {
    var node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    return node;
  }

  function svgEl(tag) {
    return document.createElementNS(NS, tag);
  }

  function zoneOf(fight) {
    if (fight && fight.chartZone) return fight.chartZone;
    var zone = String((fight && fight.zone) || "").trim();
    return zone || "trash";
  }

  function labelGaps(fights) {
    var upcoming = "";
    var index;
    for (index = fights.length - 1; index >= 0; index -= 1) {
      var zone = String(fights[index].zone || "").trim();
      if (zone) {
        fights[index].chartZone = zone;
        upcoming = zone;
      } else {
        fights[index].chartZone = upcoming ? "Before " + upcoming : "Trash";
      }
    }
  }

  function named(fight) {
    return String((fight && fight.zone) || "").trim().length > 0;
  }

  function compact(value) {
    var num = Number(value) || 0;
    var sign = num < 0 ? "-" : "";
    num = Math.abs(num);
    if (num >= 1000000) return sign + (num / 1000000).toFixed(1) + "m";
    if (num >= 10000) return sign + Math.round(num / 1000) + "k";
    if (num >= 1000) return sign + (num / 1000).toFixed(1) + "k";
    return sign + String(Math.round(num));
  }

  function colors(names) {
    var sorted = names.slice().sort(function (a, b) { return a.localeCompare(b); });
    var map = {};
    sorted.forEach(function (name, index) {
      map[name] = PALETTE[index % PALETTE.length];
    });
    return map;
  }

  function rank(fights, key) {
    var totals = {};
    fights.forEach(function (fight) {
      (fight.players || []).forEach(function (player) {
        var name = player.name || "";
        if (!name) return;
        totals[name] = (totals[name] || 0) + (Number(player[key]) || 0);
      });
    });
    var names = Object.keys(totals).sort(function (a, b) {
      return (totals[b] - totals[a]) || a.localeCompare(b);
    });
    return {
      top: names.slice(0, 8),
      rest: names.slice(8),
      totals: totals,
      color: colors(names)
    };
  }

  function valueOf(fight, name, key) {
    var found = 0;
    (fight.players || []).some(function (player) {
      if (player.name !== name) return false;
      found = Number(player[key]) || 0;
      return true;
    });
    return found;
  }

  function othersOf(fight, rest, key) {
    var sum = 0;
    rest.forEach(function (name) { sum += valueOf(fight, name, key); });
    return sum;
  }

  function setReadout(node, text) {
    if (node) node.textContent = text;
  }

  function stacked(title, key, fights, state) {
    var card = el("section", "chart-card");
    card.appendChild(el("h3", "", title));
    var ranked = rank(fights, key);
    var keys = ranked.top.slice();
    if (ranked.rest.length) keys.push("Others");
    if (!keys.length) {
      card.appendChild(el("p", "muted", "No " + title.toLowerCase() + " in this run."));
      return card;
    }
    var sums = fights.map(function (fight) {
      var sum = 0;
      ranked.top.forEach(function (name) { sum += valueOf(fight, name, key); });
      sum += othersOf(fight, ranked.rest, key);
      return sum;
    });
    var max = Math.max.apply(null, sums.concat([1]));
    var width = Math.max(720, fights.length * 64);
    var height = 300;
    var left = 52;
    var right = 12;
    var top = 16;
    var bottom = 78;
    var plotW = width - left - right;
    var plotH = height - top - bottom;
    var gap = Math.min(18, plotW / fights.length * 0.28);
    var barW = (plotW - gap * fights.length) / fights.length;

    var scroll = el("div", "chart-scroll");
    var svg = svgEl("svg");
    svg.setAttribute("viewBox", "0 0 " + width + " " + height);
    svg.setAttribute("role", "img");
    svg.setAttribute("aria-label", title + " for each fight");
    svg.setAttribute("width", String(width));
    svg.setAttribute("height", String(height));

    [0, 0.5, 1].forEach(function (step) {
      var y = top + plotH - plotH * step;
      var line = svgEl("line");
      line.setAttribute("x1", String(left));
      line.setAttribute("x2", String(width - right));
      line.setAttribute("y1", String(y));
      line.setAttribute("y2", String(y));
      line.setAttribute("stroke", "#3a3124");
      svg.appendChild(line);
      var label = svgEl("text");
      label.setAttribute("x", String(left - 6));
      label.setAttribute("y", String(y + 4));
      label.setAttribute("text-anchor", "end");
      label.setAttribute("fill", "#cbbfa6");
      label.setAttribute("font-size", "11");
      label.textContent = compact(max * step);
      svg.appendChild(label);
    });

    fights.forEach(function (fight, index) {
      var x = left + index * (barW + gap) + gap / 2;
      var selected = fight.id === state.selectedId;
      if (selected) {
        var mark = svgEl("rect");
        mark.setAttribute("x", String(x - 3));
        mark.setAttribute("y", String(top - 4));
        mark.setAttribute("width", String(barW + 6));
        mark.setAttribute("height", String(plotH + 8));
        mark.setAttribute("fill", "none");
        mark.setAttribute("stroke", "#e0c48a");
        mark.setAttribute("stroke-width", "1.5");
        svg.appendChild(mark);
      }
      var cursor = top + plotH;
      var hit = svgEl("rect");
      hit.setAttribute("x", String(x - gap / 2));
      hit.setAttribute("y", String(top));
      hit.setAttribute("width", String(barW + gap));
      hit.setAttribute("height", String(plotH + bottom - 8));
      hit.setAttribute("fill", "transparent");
      hit.style.cursor = "pointer";
      var deaths = (fight.players || []).reduce(function (sum, player) {
        return sum + (Number(player.deaths) || 0);
      }, 0);
      var bossTip = zoneOf(fight) + " · " + compact(sums[index]) + " " + title.toLowerCase();
      if (deaths) bossTip += " · " + deaths + (deaths === 1 ? " death" : " deaths");
      var bossTitle = svgEl("title");
      bossTitle.textContent = bossTip + ". Click to open this fight.";
      hit.appendChild(bossTitle);
      hit.addEventListener("click", function () {
        if (state.onSelect) state.onSelect(fight);
      });
      hit.addEventListener("mouseenter", function () { setReadout(state.readout, bossTip); });
      svg.appendChild(hit);
      function push(name, amount, color) {
        if (amount <= 0) return;
        var h = (amount / max) * plotH;
        cursor -= h;
        var rect = svgEl("rect");
        rect.setAttribute("x", String(x));
        rect.setAttribute("y", String(cursor));
        rect.setAttribute("width", String(Math.max(barW, 1)));
        rect.setAttribute("height", String(Math.max(h, 0.5)));
        rect.setAttribute("fill", color);
        rect.style.cursor = "pointer";
        var tip = zoneOf(fight) + " · " + name + " · " + title + " " + compact(amount);
        var titleNode = svgEl("title");
        titleNode.textContent = tip;
        rect.appendChild(titleNode);
        rect.addEventListener("mouseenter", function () { setReadout(state.readout, tip); });
        rect.addEventListener("click", function () {
          if (state.onSelect) state.onSelect(fight);
        });
        svg.appendChild(rect);
      }
      ranked.top.forEach(function (name) {
        push(name, valueOf(fight, name, key), ranked.color[name] || PALETTE[0]);
      });
      if (ranked.rest.length) push("Others", othersOf(fight, ranked.rest, key), OTHER);

      var text = svgEl("text");
      text.setAttribute("x", "0");
      text.setAttribute("y", "0");
      text.setAttribute("fill", selected ? "#f0c14a" : "#cbbfa6");
      text.setAttribute("font-size", "11");
      text.setAttribute("transform", "translate(" + (x + barW / 2) + " " + (height - 10) + ") rotate(-55)");
      text.setAttribute("text-anchor", "end");
      var label = zoneOf(fight);
      text.textContent = label.length > 16 ? label.slice(0, 15) + "…" : label;
      svg.appendChild(text);
      if (deaths) {
        var markText = svgEl("text");
        markText.setAttribute("x", String(x + barW / 2));
        markText.setAttribute("y", String(top + 12));
        markText.setAttribute("text-anchor", "middle");
        markText.setAttribute("fill", "#e7b2a2");
        markText.setAttribute("font-size", "11");
        markText.textContent = String(deaths);
        svg.appendChild(markText);
      }
    });

    scroll.appendChild(svg);
    card.appendChild(scroll);
    var legend = el("div", "chart-legend");
    ranked.top.forEach(function (name) {
      var item = el("span", "legend-item");
      var swatch = el("i", "swatch");
      swatch.style.background = ranked.color[name] || PALETTE[0];
      item.appendChild(swatch);
      item.appendChild(document.createTextNode(name + " " + compact(ranked.totals[name])));
      legend.appendChild(item);
    });
    if (ranked.rest.length) {
      var other = el("span", "legend-item");
      var swatch = el("i", "swatch");
      swatch.style.background = OTHER;
      other.appendChild(swatch);
      var otherSum = ranked.rest.reduce(function (sum, name) {
        return sum + (ranked.totals[name] || 0);
      }, 0);
      other.appendChild(document.createTextNode("Others " + compact(otherSum)));
      legend.appendChild(other);
    }
    card.appendChild(legend);
    return card;
  }

  function inviteCard(fights, state) {
    var card = el("section", "chart-card");
    card.appendChild(el("h3", "", "Invite across the run"));
    var names = [];
    var seen = {};
    fights.forEach(function (fight) {
      (fight.players || []).forEach(function (player) {
        if (!player.name || seen[player.name]) return;
        seen[player.name] = true;
        names.push(player.name);
      });
    });
    names.sort(function (a, b) {
      var da = 0;
      var db = 0;
      fights.forEach(function (fight) {
        da += valueOf(fight, a, "damage");
        db += valueOf(fight, b, "damage");
      });
      return db - da || a.localeCompare(b);
    });
    if (!names.length) {
      card.appendChild(el("p", "muted", "No players in this run."));
      return card;
    }
    var scroll = el("div", "chart-scroll");
    var table = el("table", "invite-grid");
    var head = el("tr");
    head.appendChild(el("th", "", "Name"));
    fights.forEach(function (fight) {
      var th = el("th", "");
      var button = el("button", "boss-link", zoneOf(fight));
      button.type = "button";
      button.setAttribute("aria-pressed", fight.id === state.selectedId ? "true" : "false");
      button.addEventListener("click", function () {
        if (state.onSelect) state.onSelect(fight);
      });
      th.appendChild(button);
      head.appendChild(th);
    });
    var thead = el("thead");
    thead.appendChild(head);
    table.appendChild(thead);
    var body = el("tbody");
    names.forEach(function (name) {
      var tr = el("tr");
      tr.appendChild(el("th", "", name));
      fights.forEach(function (fight) {
        var player = null;
        (fight.players || []).some(function (row) {
          if (row.name !== name) return false;
          player = row;
          return true;
        });
        var invite = player ? String(player.invite || "").toLowerCase() : "";
        var letter = invite === "yes" ? "Y" : invite === "backup" ? "B" : invite === "no" ? "N" : invite === "skip" ? "·" : "";
        var cell = el("td", "invite-cell cell-" + (invite || "empty"), letter || "—");
        if (player) {
          cell.title = name + " · " + zoneOf(fight) + " · " + (invite || "no call") + " · " + (player.role || "");
        }
        tr.appendChild(cell);
      });
      body.appendChild(tr);
    });
    table.appendChild(body);
    scroll.appendChild(table);
    card.appendChild(scroll);
    card.appendChild(el("p", "hint", "Y is yes, B is backup, N is no, and a dot is not a raid."));
    return card;
  }

  function totalsCard(fights) {
    var card = el("section", "chart-card");
    card.appendChild(el("h3", "", "Run totals"));
    var grid = el("div", "totals");
    ["damage", "healing", "damageTaken"].forEach(function (key) {
      var label = key === "damageTaken" ? "Damage taken" : key.charAt(0).toUpperCase() + key.slice(1);
      var block = el("div", "total-block");
      block.appendChild(el("h3", "", label));
      var ranked = rank(fights, key);
      var max = 1;
      ranked.top.concat(ranked.rest).forEach(function (name) {
        max = Math.max(max, ranked.totals[name] || 0);
      });
      var names = ranked.top.concat(ranked.rest);
      if (!names.length) {
        block.appendChild(el("p", "muted", "None."));
        grid.appendChild(block);
        return;
      }
      names.forEach(function (name) {
        var row = el("div", "hbar");
        var amount = ranked.totals[name] || 0;
        var caption = el("span", "hbar-name", name);
        var track = el("span", "hbar-track");
        var fill = el("span", "hbar-fill");
        fill.style.width = Math.max(2, (amount / max) * 100) + "%";
        fill.style.background = ranked.color[name] || OTHER;
        track.appendChild(fill);
        var num = el("span", "hbar-num", compact(amount));
        row.appendChild(caption);
        row.appendChild(track);
        row.appendChild(num);
        block.appendChild(row);
      });
      grid.appendChild(block);
    });
    card.appendChild(grid);
    return card;
  }

  function draw(root, fights, state) {
    var readout = el("p", "readout", "Hover a bar. Click a boss to open that score.");
    var source = fights || [];
    labelGaps(source);
    var shown = source.filter(function (fight) {
      return state && state.namedOnly ? named(fight) : true;
    });
    root.replaceChildren(readout);
    state.readout = readout;
    if (!shown.length) {
      root.appendChild(el("p", "empty", "No named fights in this upload."));
      return;
    }
    root.appendChild(stacked("Damage", "damage", shown, state));
    root.appendChild(stacked("Healing", "healing", shown, state));
    root.appendChild(stacked("Damage taken", "damageTaken", shown, state));
    root.appendChild(inviteCard(shown, state));
    root.appendChild(totalsCard(shown));
  }

  window.RaidGateCharts = { draw: draw };
})();
