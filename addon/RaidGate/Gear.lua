RaidGate = RaidGate or {}
RaidGate.Gear = {}

local SCALE = 1.8618
local INSPECT_SLOTS = { 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18 }

local SLOT_MOD = {
  INVTYPE_HEAD = 1,
  INVTYPE_CHEST = 1,
  INVTYPE_ROBE = 1,
  INVTYPE_WEAPONMAINHAND = 1,
  INVTYPE_WEAPONOFFHAND = 1,
  INVTYPE_WEAPON = 1,
  INVTYPE_SHIELD = 1,
  INVTYPE_HOLDABLE = 1,
  INVTYPE_2HWEAPON = 2,
  INVTYPE_LEGS = 1,
  INVTYPE_SHOULDER = 0.75,
  INVTYPE_WAIST = 0.75,
  INVTYPE_FEET = 0.75,
  INVTYPE_HAND = 0.75,
  INVTYPE_NECK = 0.5625,
  INVTYPE_WRIST = 0.5625,
  INVTYPE_FINGER = 0.5625,
  INVTYPE_TRINKET = 0.5625,
  INVTYPE_CLOAK = 0.5625,
  INVTYPE_RANGED = 0.3164,
  INVTYPE_THROWN = 0.3164,
  INVTYPE_RANGEDRIGHT = 0.3164,
  INVTYPE_RELIC = 0.3164,
  INVTYPE_BODY = 0,
  INVTYPE_TABARD = 0,
}

local HUNTER_MELEE = {
  INVTYPE_WEAPON = true,
  INVTYPE_WEAPONMAINHAND = true,
  INVTYPE_WEAPONOFFHAND = true,
  INVTYPE_2HWEAPON = true,
}

local HUNTER_RANGED = {
  INVTYPE_RANGED = true,
  INVTYPE_THROWN = true,
  INVTYPE_RANGEDRIGHT = true,
}

local lastInspectAt = 0
local pendingGuid = nil
local pendingAt = 0

local function coefficients(ilvl, rarity)
  -- Epics under ilvl 100 keep the vanilla coefficient pair. The <=120 epic pair under-scores them.
  if ilvl < 100 and rarity == 4 then
    return 0.25, 1.6275
  end
  if ilvl <= 120 then
    if rarity == 4 then return 26, 1.2 end
    if rarity == 3 then return 0.75, 1.8 end
    if rarity == 2 then return 8, 2 end
    return nil
  end
  if rarity == 4 then return 91.45, 0.65 end
  if rarity == 3 then return 81.375, 0.8125 end
  if rarity == 2 then return 73, 1 end
  return nil
end

local function itemScore(ilvl, quality, equipLoc)
  local slotMod = SLOT_MOD[equipLoc]
  if not slotMod or slotMod == 0 then
    return 0
  end
  if type(ilvl) ~= "number" or type(quality) ~= "number" then
    return 0
  end
  local qualityScale = 1
  local rarity = quality
  if rarity == 5 then
    qualityScale = 1.3
    rarity = 4
  elseif rarity == 0 or rarity == 1 then
    qualityScale = 0.005
    rarity = 2
  elseif rarity == 7 then
    rarity = 3
    ilvl = 187.05
  end
  local offset, divisor = coefficients(ilvl, rarity)
  if not offset then
    return 0
  end
  local score = math.floor(((ilvl - offset) / divisor) * slotMod * SCALE * qualityScale)
  if score < 0 then
    score = 0
  end
  return score
end

local function scoreItems(items, class)
  local scores = {}
  local mainIndex = nil
  local offIndex = nil
  for index = 1, #items do
    local item = items[index]
    scores[index] = itemScore(item.ilvl, item.quality, item.equipLoc)
    if item.slot == 16 then
      mainIndex = index
    elseif item.slot == 17 then
      offIndex = index
    end
  end
  -- Titan's Grip: a two-hander in the main hand plus any offhand item halves both weapon scores.
  if mainIndex and offIndex and items[mainIndex].equipLoc == "INVTYPE_2HWEAPON" then
    scores[mainIndex] = math.floor(scores[mainIndex] * 0.5)
    scores[offIndex] = math.floor(scores[offIndex] * 0.5)
  end
  if class == "HUNTER" then
    for index = 1, #items do
      local equipLoc = items[index].equipLoc
      if HUNTER_MELEE[equipLoc] then
        scores[index] = math.floor(scores[index] * 0.3164)
      elseif HUNTER_RANGED[equipLoc] then
        scores[index] = math.floor(scores[index] * 5.3224)
      end
    end
  end
  local total = 0
  local ilvlSum = 0
  local count = 0
  for index = 1, #items do
    if scores[index] < 0 then
      scores[index] = 0
    end
    items[index].score = scores[index]
    total = total + scores[index]
    if type(items[index].ilvl) == "number" then
      ilvlSum = ilvlSum + items[index].ilvl
      count = count + 1
    end
  end
  local average = 0
  if count > 0 then
    average = math.floor((ilvlSum / count) + 0.5)
  end
  return total, average
end

local function tierFor(score, known)
  if not known then
    return ""
  end
  score = score or 0
  if score >= 1122 then return "S+" end
  if score >= 1049 then return "S" end
  if score >= 916 then return "A" end
  if score >= 784 then return "B" end
  if score >= 742 then return "C" end
  if score >= 500 then return "D" end
  return "F"
end

local function itemID(link)
  if type(link) ~= "string" then
    return nil
  end
  return tonumber(string.match(link, "item:(%d+)"))
end

local function requestItem(link)
  local id = itemID(link)
  if not id then
    return
  end
  if C_Item and C_Item.RequestLoadItemDataByID then
    pcall(C_Item.RequestLoadItemDataByID, id)
  end
end

local function lookupItem(link)
  if type(link) ~= "string" then
    return nil
  end
  local name, quality, ilvl, equipLoc
  if GetItemInfo then
    name, _, quality, ilvl, _, _, _, _, equipLoc = GetItemInfo(link)
  end
  if not name and C_Item and C_Item.GetItemInfo then
    name, _, quality, ilvl, _, _, _, _, equipLoc = C_Item.GetItemInfo(link)
  end
  if (type(ilvl) ~= "number" or ilvl == 0) and GetDetailedItemLevelInfo then
    local detailed = GetDetailedItemLevelInfo(link)
    if type(detailed) == "number" and detailed > 0 then
      ilvl = detailed
    end
  end
  if not name or quality == nil or type(equipLoc) ~= "string" or equipLoc == "" then
    requestItem(link)
    return nil
  end
  if type(ilvl) ~= "number" then
    ilvl = 0
  end
  return quality, ilvl, equipLoc
end

local function commitItems(player, items)
  local total, average = scoreItems(items, player.class)
  player.items = items
  player.gearScore = total
  player.avgItemLevel = average
  player.known = true
  player.gearTier = tierFor(total, true)
  player.pending = nil
  player.pendingTries = 0
  player.emptyReads = 0
  RaidGate.WriteDB(false)
end

local function partialItems(pending)
  local keep = {}
  for index = 1, #pending do
    local item = pending[index]
    if not item.pending and item.equipLoc then
      keep[#keep + 1] = item
    end
  end
  return keep
end

local function giveUp(player)
  local pending = player.pending or {}
  player.pendingTries = 0
  commitItems(player, partialItems(pending))
end

local function readUnit(unit)
  if not GetInventoryItemLink or not RaidGate.UnitIdentity then
    return
  end
  local key, name, realm, classFile = RaidGate.UnitIdentity(unit)
  if not key then
    return
  end
  local player = RaidGate.EnsurePlayer(key, name, realm)
  if type(classFile) == "string" and classFile ~= "" then
    player.class = classFile
  end
  local resolved = {}
  local missing = false
  for index = 1, #INSPECT_SLOTS do
    local slot = INSPECT_SLOTS[index]
    local link = GetInventoryItemLink(unit, slot)
    if link then
      local quality, ilvl, equipLoc = lookupItem(link)
      if not quality then
        missing = true
        resolved[#resolved + 1] = { slot = slot, link = link, pending = true }
      else
        resolved[#resolved + 1] = {
          slot = slot,
          link = link,
          ilvl = ilvl,
          quality = quality,
          equipLoc = equipLoc,
        }
      end
    end
  end
  local isPlayer = unit == "player" or (UnitIsUnit and UnitIsUnit(unit, "player"))
  if missing then
    player.pending = resolved
    player.pendingLive = isPlayer and true or false
    if isPlayer then
      player.pendingTries = (player.pendingTries or 0) + 1
      if player.pendingTries >= 20 then
        giveUp(player)
      end
    end
    return
  end
  if #resolved == 0 and not player.known then
    -- A failed inspect can return no links while a previous pass is still waiting on the item cache.
    if type(player.pending) == "table" and not isPlayer then
      return
    end
    -- An empty paper doll on the first inspect is often "not ready", not a naked character.
    player.emptyReads = (player.emptyReads or 0) + 1
    if player.emptyReads < 3 then
      return
    end
  end
  commitItems(player, resolved)
end

local function retryPending()
  for _, player in pairs(RaidGate.players) do
    if type(player.pending) == "table" and not player.pendingLive then
      local missing = false
      local pending = player.pending
      for index = 1, #pending do
        local item = pending[index]
        if item.pending and item.link then
          local quality, ilvl, equipLoc = lookupItem(item.link)
          if not quality then
            missing = true
          else
            item.pending = nil
            item.quality = quality
            item.ilvl = ilvl
            item.equipLoc = equipLoc
          end
        end
      end
      if not missing then
        commitItems(player, partialItems(pending))
      else
        player.pendingTries = (player.pendingTries or 0) + 1
        if player.pendingTries >= 20 then
          giveUp(player)
        end
      end
    end
  end
end

local function needsInspect(unit)
  local key = RaidGate.UnitIdentity(unit)
  if not key then
    return false
  end
  local player = RaidGate.players[key]
  if player and player.pending and not player.pendingLive then
    return false
  end
  if not player or not player.known then
    return true
  end
  return false
end

local function inspectNext()
  if not NotifyInspect then
    return
  end
  -- NotifyInspect is refused in combat, and the client only accepts about one call a second.
  if InCombatLockdown and InCombatLockdown() then
    return
  end
  if UnitAffectingCombat and UnitAffectingCombat("player") then
    return
  end
  local now = GetTime and GetTime() or 0
  if pendingGuid and (now - pendingAt) > 2 then
    pendingGuid = nil
  end
  if now - lastInspectAt < 1 then
    return
  end
  local units = RaidGate.GroupUnits()
  for index = 1, #units do
    local unit = units[index]
    local isPlayer = unit == "player" or (UnitIsUnit and UnitIsUnit(unit, "player"))
    if not isPlayer and (not UnitExists or UnitExists(unit)) and needsInspect(unit) then
      if not CanInspect or CanInspect(unit) then
        local ok = pcall(NotifyInspect, unit)
        if ok then
          lastInspectAt = now
          pendingGuid = UnitGUID and UnitGUID(unit) or nil
          pendingAt = now
          return
        end
      end
    end
  end
end

local function onInspectReady(guid)
  local ours = type(guid) == "string" and pendingGuid ~= nil and guid == pendingGuid
  local unit = type(guid) == "string" and RaidGate.UnitByGUID(guid) or nil
  if unit then
    -- Read the links before ClearInspectPlayer. Clearing first drops the inspected gear.
    readUnit(unit)
  end
  if ours then
    pendingGuid = nil
    if ClearInspectPlayer then
      ClearInspectPlayer()
    end
  end
end

local function tick()
  readUnit("player")
  retryPending()
  inspectNext()
end

RaidGate.Gear.ItemScore = itemScore
RaidGate.Gear.ScoreItems = scoreItems
RaidGate.Gear.Tier = tierFor
RaidGate.Gear.ReadUnit = readUnit
RaidGate.Gear.OnInspectReady = onInspectReady
RaidGate.Gear.Tick = tick
