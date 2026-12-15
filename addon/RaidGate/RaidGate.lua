RaidGate = RaidGate or {}

local ADDON = "RaidGate"
local PREFIX = "|cffc69b6dRaidGate|r"
local JSON_INTERVAL = 30
local VALID_RAID = {
  deeps = true, hyjal = true, onyxia = true,
  mc = true, bwl = true, aq = true, naxx = true,
}
local POINTS = {
  CENTER = true, TOP = true, BOTTOM = true, LEFT = true, RIGHT = true,
  TOPLEFT = true, TOPRIGHT = true, BOTTOMLEFT = true, BOTTOMRIGHT = true,
}

RaidGate.players = {}
RaidGate.nextRaid = "deeps"
RaidGate.framePos = { point = "CENTER", relPoint = "CENTER", x = 0, y = 0 }

local ARRAY_META = { __isarray = true }

function RaidGate.Array(list)
  return setmetatable(list or {}, ARRAY_META)
end

local function isArray(value)
  if type(value) ~= "table" then
    return false
  end
  local meta = getmetatable(value)
  if type(meta) == "table" and meta.__isarray then
    return true
  end
  local count = 0
  local maxIndex = 0
  for key in pairs(value) do
    if type(key) ~= "number" or key < 1 or key ~= math.floor(key) then
      return false
    end
    count = count + 1
    if key > maxIndex then
      maxIndex = key
    end
  end
  return count > 0 and maxIndex == count
end

local function utf8Char(codepoint)
  if codepoint < 0 or codepoint > 0x10FFFF then
    return "?"
  end
  if codepoint < 0x80 then
    return string.char(codepoint)
  end
  if codepoint < 0x800 then
    return string.char(
      0xC0 + math.floor(codepoint / 0x40),
      0x80 + (codepoint % 0x40)
    )
  end
  if codepoint < 0x10000 then
    return string.char(
      0xE0 + math.floor(codepoint / 0x1000),
      0x80 + (math.floor(codepoint / 0x40) % 0x40),
      0x80 + (codepoint % 0x40)
    )
  end
  return string.char(
    0xF0 + math.floor(codepoint / 0x40000),
    0x80 + (math.floor(codepoint / 0x1000) % 0x40),
    0x80 + (math.floor(codepoint / 0x40) % 0x40),
    0x80 + (codepoint % 0x40)
  )
end

local function escapeString(text)
  local out = {}
  for index = 1, #text do
    local char = string.sub(text, index, index)
    local byte = string.byte(char)
    if char == "\\" then
      out[#out + 1] = "\\\\"
    elseif char == "\"" then
      out[#out + 1] = "\\\""
    elseif char == "\n" then
      out[#out + 1] = "\\n"
    elseif char == "\r" then
      out[#out + 1] = "\\r"
    elseif char == "\t" then
      out[#out + 1] = "\\t"
    elseif byte < 32 then
      out[#out + 1] = string.format("\\u%04x", byte)
    else
      out[#out + 1] = char
    end
  end
  return table.concat(out)
end

local function encodeNumber(value)
  if value ~= value or value == math.huge or value == -math.huge then
    return "0"
  end
  if value % 1 == 0 and math.abs(value) < 1e15 then
    return string.format("%.0f", value)
  end
  local text = string.format("%.6f", value)
  text = string.gsub(text, "0+$", "")
  text = string.gsub(text, "%.$", "")
  return text
end

local encodeValue

local function encodeArray(value)
  local parts = {}
  for index = 1, #value do
    parts[index] = encodeValue(value[index])
  end
  return "[" .. table.concat(parts, ",") .. "]"
end

local function encodeObject(value)
  local keys = {}
  for key in pairs(value) do
    if type(key) == "string" then
      keys[#keys + 1] = key
    end
  end
  table.sort(keys)
  local parts = {}
  for index = 1, #keys do
    local key = keys[index]
    parts[index] = "\"" .. escapeString(key) .. "\":" .. encodeValue(value[key])
  end
  return "{" .. table.concat(parts, ",") .. "}"
end

encodeValue = function(value)
  local kind = type(value)
  if kind == "string" then
    return "\"" .. escapeString(value) .. "\""
  end
  if kind == "number" then
    return encodeNumber(value)
  end
  if kind == "boolean" then
    if value then
      return "true"
    end
    return "false"
  end
  if kind == "table" then
    if isArray(value) then
      return encodeArray(value)
    end
    return encodeObject(value)
  end
  return "null"
end

function RaidGate.EncodeJSON(value)
  return encodeValue(value)
end

function RaidGate.DecodeJSON(text)
  if type(text) ~= "string" or text == "" then
    return nil
  end
  local index = 1
  local length = #text

  local function peek()
    return string.sub(text, index, index)
  end

  local function skip()
    while index <= length do
      local char = peek()
      if char ~= " " and char ~= "\n" and char ~= "\r" and char ~= "\t" then
        break
      end
      index = index + 1
    end
  end

  local parseValue

  local function parseString()
    index = index + 1
    local out = {}
    while index <= length do
      local char = peek()
      if char == "\"" then
        index = index + 1
        return table.concat(out)
      end
      if char == "\\" then
        local escaped = string.sub(text, index + 1, index + 1)
        if escaped == "\"" or escaped == "\\" or escaped == "/" then
          out[#out + 1] = escaped
          index = index + 2
        elseif escaped == "n" then
          out[#out + 1] = "\n"
          index = index + 2
        elseif escaped == "r" then
          out[#out + 1] = "\r"
          index = index + 2
        elseif escaped == "t" then
          out[#out + 1] = "\t"
          index = index + 2
        elseif escaped == "u" then
          local hex = string.sub(text, index + 2, index + 5)
          local codepoint = tonumber(hex, 16) or 0
          out[#out + 1] = utf8Char(codepoint)
          index = index + 6
        else
          out[#out + 1] = escaped
          index = index + 2
        end
      else
        out[#out + 1] = char
        index = index + 1
      end
    end
    error("unterminated json string")
  end

  local function parseNumber()
    local start = index
    if peek() == "-" then
      index = index + 1
    end
    local sawDigit = false
    local sawDot = false
    local sawExp = false
    while index <= length do
      local char = peek()
      if char >= "0" and char <= "9" then
        sawDigit = true
        index = index + 1
      elseif char == "." and not sawDot and not sawExp then
        sawDot = true
        index = index + 1
      elseif (char == "e" or char == "E") and not sawExp and sawDigit then
        sawExp = true
        sawDigit = false
        index = index + 1
        local sign = peek()
        if sign == "+" or sign == "-" then
          index = index + 1
        end
      else
        break
      end
    end
    if not sawDigit then
      error("bad json number")
    end
    local number = tonumber(string.sub(text, start, index - 1))
    if number == nil then
      error("bad json number")
    end
    return number
  end

  local function parseArray()
    index = index + 1
    local array = RaidGate.Array()
    skip()
    if peek() == "]" then
      index = index + 1
      return array
    end
    while true do
      array[#array + 1] = parseValue()
      skip()
      local char = peek()
      if char == "," then
        index = index + 1
      elseif char == "]" then
        index = index + 1
        return array
      else
        error("bad json array")
      end
    end
  end

  local function parseObject()
    index = index + 1
    local object = {}
    skip()
    if peek() == "}" then
      index = index + 1
      return object
    end
    while true do
      skip()
      if peek() ~= "\"" then
        error("bad json key")
      end
      local key = parseString()
      skip()
      if peek() ~= ":" then
        error("bad json object")
      end
      index = index + 1
      object[key] = parseValue()
      skip()
      local char = peek()
      if char == "," then
        index = index + 1
      elseif char == "}" then
        index = index + 1
        return object
      else
        error("bad json object")
      end
    end
  end

  parseValue = function()
    skip()
    local char = peek()
    if char == "\"" then
      return parseString()
    end
    if char == "{" then
      return parseObject()
    end
    if char == "[" then
      return parseArray()
    end
    if char == "t" and string.sub(text, index, index + 3) == "true" then
      index = index + 4
      return true
    end
    if char == "f" and string.sub(text, index, index + 4) == "false" then
      index = index + 5
      return false
    end
    if char == "n" and string.sub(text, index, index + 3) == "null" then
      index = index + 4
      return nil
    end
    return parseNumber()
  end

  local value = parseValue()
  skip()
  return value
end

function RaidGate.Print(message)
  local line = PREFIX .. " " .. tostring(message)
  if print then
    print(line)
    return
  end
  if DEFAULT_CHAT_FRAME and DEFAULT_CHAT_FRAME.AddMessage then
    DEFAULT_CHAT_FRAME:AddMessage(line)
  end
end

function RaidGate.Realm()
  local realm = GetRealmName and GetRealmName() or nil
  if type(realm) ~= "string" or realm == "" then
    return "Vashai"
  end
  return realm
end

function RaidGate.SplitName(name)
  if type(name) ~= "string" or name == "" then
    return nil, nil
  end
  local base, realm = string.match(name, "^([^%-]+)%-(.+)$")
  if base and realm and realm ~= "" then
    return base, realm
  end
  return name, nil
end

function RaidGate.PlayerKey(name, realm)
  local base, embedded = RaidGate.SplitName(name)
  if not base then
    return nil
  end
  if not embedded or embedded == "" then
    embedded = realm
  end
  if type(embedded) ~= "string" or embedded == "" then
    embedded = RaidGate.Realm()
  end
  return base .. "-" .. embedded, base, embedded
end

function RaidGate.EnsurePlayer(key, name, realm)
  local player = RaidGate.players[key]
  if player then
    if type(name) == "string" and name ~= "" then
      player.name = name
    end
    if type(realm) == "string" and realm ~= "" then
      player.realm = realm
    end
    return player
  end
  local base, embedded = name, realm
  if type(base) ~= "string" or base == "" then
    base, embedded = RaidGate.SplitName(key)
  end
  player = {
    name = base or key,
    realm = embedded or RaidGate.Realm(),
    class = "",
    role = "",
    gearScore = 0,
    avgItemLevel = 0,
    gearTier = "",
    items = {},
    known = false,
  }
  RaidGate.players[key] = player
  return player
end

function RaidGate.UnitIdentity(unit)
  if UnitExists and not UnitExists(unit) then
    return nil
  end
  if not UnitName then
    return nil
  end
  local name, realm = UnitName(unit)
  if type(name) ~= "string" or name == "" then
    return nil
  end
  if type(realm) ~= "string" or realm == "" then
    realm = RaidGate.Realm()
  end
  local _, classFile
  if UnitClass then
    _, classFile = UnitClass(unit)
  end
  return name .. "-" .. realm, name, realm, classFile
end

function RaidGate.GroupUnits()
  local units = {}
  local inRaid = false
  if IsInRaid then
    inRaid = IsInRaid() and true or false
  elseif GetNumRaidMembers and GetNumRaidMembers() > 0 then
    inRaid = true
  end
  if inRaid then
    local count = 0
    if GetNumGroupMembers then
      count = GetNumGroupMembers() or 0
    elseif GetNumRaidMembers then
      count = GetNumRaidMembers() or 0
    end
    for index = 1, count do
      units[#units + 1] = "raid" .. index
    end
    return units
  end
  units[#units + 1] = "player"
  local count = 0
  if GetNumSubgroupMembers then
    count = GetNumSubgroupMembers() or 0
  elseif GetNumPartyMembers then
    count = GetNumPartyMembers() or 0
  end
  for index = 1, count do
    units[#units + 1] = "party" .. index
  end
  return units
end

function RaidGate.UnitByGUID(guid)
  if type(guid) ~= "string" or guid == "" or not UnitGUID then
    return nil
  end
  if UnitGUID("player") == guid then
    return "player"
  end
  local units = RaidGate.GroupUnits()
  for index = 1, #units do
    if UnitGUID(units[index]) == guid then
      return units[index]
    end
  end
  if UnitGUID("target") == guid then
    return "target"
  end
  if UnitGUID("mouseover") == guid then
    return "mouseover"
  end
  return nil
end

function RaidGate.SyncGroup()
  local units = RaidGate.GroupUnits()
  for index = 1, #units do
    local key, name, realm, classFile = RaidGate.UnitIdentity(units[index])
    if key then
      local player = RaidGate.EnsurePlayer(key, name, realm)
      if type(classFile) == "string" and classFile ~= "" then
        player.class = classFile
      end
    end
  end
end

function RaidGate.AppendTopSpells(into, map, kind)
  if type(map) ~= "table" then
    return
  end
  local list = {}
  for name, amount in pairs(map) do
    if type(name) == "string" and type(amount) == "number" and amount > 0 then
      list[#list + 1] = { name = name, amount = amount, kind = kind }
    end
  end
  table.sort(list, function(left, right)
    if left.amount == right.amount then
      return left.name < right.name
    end
    return left.amount > right.amount
  end)
  local limit = #list
  if limit > 8 then
    limit = 8
  end
  for index = 1, limit do
    into[#into + 1] = list[index]
  end
end

function RaidGate.EffectiveRole(key, fight)
  local player = RaidGate.players[key]
  local role = player and player.role or ""
  if role == "dps" or role == "healer" or role == "tank" then
    return role, false
  end
  if RaidGate.Meter and RaidGate.Meter.Suggest then
    return RaidGate.Meter.Suggest(key, fight), true
  end
  return "dps", true
end

function RaidGate.CycleRole(key)
  local player = RaidGate.players[key]
  if not player then
    return
  end
  local nextRole = { dps = "healer", healer = "tank", tank = "", [""] = "dps" }
  local role = player.role
  if role ~= "dps" and role ~= "healer" and role ~= "tank" then
    role = ""
  end
  player.role = nextRole[role]
  RaidGate.WriteDB(false)
end

local function clampOffset(value)
  if type(value) ~= "number" then
    return 0
  end
  if value > 2000 then
    return 2000
  end
  if value < -2000 then
    return -2000
  end
  return value
end

local function applyFrame(frame)
  if type(frame) ~= "table" then
    return
  end
  local point = frame.point
  local relPoint = frame.relPoint
  if not POINTS[point] then
    point = "CENTER"
  end
  if not POINTS[relPoint] then
    relPoint = point
  end
  RaidGate.framePos.point = point
  RaidGate.framePos.relPoint = relPoint
  RaidGate.framePos.x = clampOffset(frame.x)
  RaidGate.framePos.y = clampOffset(frame.y)
end

function RaidGate.ApplyState(data)
  if type(data) ~= "table" then
    return
  end
  if VALID_RAID[data.nextRaid] then
    RaidGate.nextRaid = data.nextRaid
  end
  applyFrame(data.frame)
  if type(data.players) == "table" then
    for key, raw in pairs(data.players) do
      if type(key) == "string" and type(raw) == "table" then
        local player = RaidGate.EnsurePlayer(key, raw.name, raw.realm)
        if type(raw.class) == "string" then
          player.class = raw.class
        end
        if raw.role == "dps" or raw.role == "healer" or raw.role == "tank" then
          player.role = raw.role
        else
          player.role = ""
        end
        player.gearScore = type(raw.gearScore) == "number" and raw.gearScore or 0
        player.avgItemLevel = type(raw.avgItemLevel) == "number" and raw.avgItemLevel or 0
        player.gearTier = type(raw.gearTier) == "string" and raw.gearTier or ""
        player.items = {}
        if type(raw.items) == "table" then
          for index = 1, #raw.items do
            local item = raw.items[index]
            if type(item) == "table" then
              player.items[#player.items + 1] = {
                slot = item.slot,
                ilvl = item.ilvl,
                quality = item.quality,
                equipLoc = item.equipLoc,
                score = item.score,
              }
            end
          end
        end
        player.known = player.gearTier ~= "" or #player.items > 0
      end
    end
  end
  if type(data.fight) == "table" and RaidGate.Meter and RaidGate.Meter.Restore then
    RaidGate.Meter.Restore(data.fight)
  end
end

function RaidGate.BuildState()
  local players = {}
  for key, player in pairs(RaidGate.players) do
    local items = RaidGate.Array()
    local gearScore = 0
    local avgItemLevel = 0
    local gearTier = ""
    if player.known then
      local source = player.items or {}
      for index = 1, #source do
        local item = source[index]
        items[#items + 1] = {
          slot = item.slot or 0,
          ilvl = item.ilvl or 0,
          quality = item.quality or 0,
          equipLoc = item.equipLoc or "",
          score = item.score or 0,
        }
      end
      gearScore = player.gearScore or 0
      avgItemLevel = player.avgItemLevel or 0
      gearTier = player.gearTier or ""
    end
    players[key] = {
      name = player.name or "",
      realm = player.realm or "",
      class = player.class or "",
      role = player.role or "",
      gearScore = gearScore,
      avgItemLevel = avgItemLevel,
      gearTier = gearTier,
      items = items,
    }
  end

  local fightOut = {
    zone = "",
    startedAt = 0,
    endedAt = 0,
    seconds = 0,
    players = {},
  }
  local sourceFight = RaidGate.Meter and RaidGate.Meter.Snapshot and RaidGate.Meter.Snapshot()
  if sourceFight then
    fightOut.zone = sourceFight.zone or ""
    fightOut.startedAt = sourceFight.startedAt or 0
    fightOut.endedAt = sourceFight.endedAt or 0
    fightOut.seconds = sourceFight.seconds or 0
    for key, row in pairs(sourceFight.players or {}) do
      local spells = RaidGate.Array()
      RaidGate.AppendTopSpells(spells, row.spells and row.spells.damage, "damage")
      RaidGate.AppendTopSpells(spells, row.spells and row.spells.healing, "healing")
      fightOut.players[key] = {
        damage = row.damage or 0,
        healing = row.healing or 0,
        overheal = row.overheal or 0,
        damageTaken = row.damageTaken or 0,
        deaths = row.deaths or 0,
        spells = spells,
      }
    end
  end

  return {
    version = 1,
    realm = RaidGate.Realm(),
    nextRaid = RaidGate.nextRaid or "deeps",
    players = players,
    fight = fightOut,
    frame = {
      point = RaidGate.framePos.point or "CENTER",
      relPoint = RaidGate.framePos.relPoint or "CENTER",
      x = RaidGate.framePos.x or 0,
      y = RaidGate.framePos.y or 0,
    },
  }
end

function RaidGate.LoadDB()
  if type(RAIDGATE_DB) ~= "table" then
    RAIDGATE_DB = { json = "", updated = 0 }
  end
  if type(RAIDGATE_DB.json) ~= "string" then
    RAIDGATE_DB.json = ""
  end
  if type(RAIDGATE_DB.updated) ~= "number" then
    RAIDGATE_DB.updated = 0
  end
  if RAIDGATE_DB.json ~= "" then
    local ok, data = pcall(RaidGate.DecodeJSON, RAIDGATE_DB.json)
    if ok and type(data) == "table" then
      RaidGate.ApplyState(data)
    end
  end
  if not VALID_RAID[RaidGate.nextRaid] then
    RaidGate.nextRaid = "deeps"
  end
end

function RaidGate.WriteDB(force)
  local now = GetTime and GetTime() or nil
  if not force and now and RaidGate.lastWrite and (now - RaidGate.lastWrite) < JSON_INTERVAL then
    return
  end
  local built, payload = pcall(RaidGate.BuildState)
  if not built or type(payload) ~= "table" then
    return
  end
  local encoded, json = pcall(RaidGate.EncodeJSON, payload)
  if not encoded or type(json) ~= "string" then
    return
  end
  if type(RAIDGATE_DB) ~= "table" then
    RAIDGATE_DB = {}
  end
  RAIDGATE_DB.json = json
  local updated = 0
  if GetServerTime then
    updated = GetServerTime() or 0
  elseif time then
    updated = time() or 0
  end
  RAIDGATE_DB.updated = updated
  if now then
    RaidGate.lastWrite = now
  end
end

local didLoginLog = false

local function setAdvancedLogging()
  if C_CVar and C_CVar.SetCVar then
    C_CVar.SetCVar("advancedCombatLogging", "1")
  elseif SetCVar then
    SetCVar("advancedCombatLogging", "1")
  end
end

local function groupSize()
  if IsInRaid and IsInRaid() and GetNumGroupMembers then
    return GetNumGroupMembers() or 0
  end
  if IsInGroup and IsInGroup() and GetNumGroupMembers then
    return GetNumGroupMembers() or 0
  end
  if GetNumRaidMembers and (GetNumRaidMembers() or 0) > 0 then
    return GetNumRaidMembers()
  end
  if GetNumPartyMembers and (GetNumPartyMembers() or 0) > 0 then
    return (GetNumPartyMembers() or 0) + 1
  end
  return 1
end

local function readInstance()
  local inside, kind = false, "none"
  if IsInInstance then
    local ok, inInstance, instanceType = pcall(IsInInstance)
    if ok then
      inside = inInstance and true or false
      if type(instanceType) == "string" and instanceType ~= "" then
        kind = instanceType
      end
    end
  end
  local name, maxPlayers, instanceId = "", 0, 0
  if GetInstanceInfo then
    local ok, infoName, infoType, _, _, infoMax, _, _, infoId = pcall(GetInstanceInfo)
    if ok then
      if type(infoName) == "string" then
        name = infoName
      end
      if type(infoType) == "string" and infoType ~= "" then
        kind = infoType
      end
      if type(infoMax) == "number" then
        maxPlayers = infoMax
      end
      if type(infoId) == "number" then
        instanceId = infoId
      end
    end
  end
  if kind == "party" or kind == "raid" then
    inside = true
  end
  return inside, kind, name, maxPlayers, instanceId
end

local function codeForInstance(name)
  local lower = string.lower(name or "")
  if string.find(lower, "barrow", 1, true) or string.find(lower, "deeps", 1, true) then
    return "deeps"
  end
  if string.find(lower, "hyjal", 1, true) then
    return "hyjal"
  end
  if string.find(lower, "onyxia", 1, true) then
    return "onyxia"
  end
  if string.find(lower, "molten core", 1, true) then
    return "mc"
  end
  if string.find(lower, "blackwing", 1, true) then
    return "bwl"
  end
  if string.find(lower, "naxx", 1, true) then
    return "naxx"
  end
  if string.find(lower, "ahn", 1, true) and string.find(lower, "qiraj", 1, true) then
    return "aq"
  end
  return nil
end

function RaidGate.DetectPlace()
  local inside, kind, name, maxPlayers, instanceId = readInstance()
  local grouped = groupSize() >= 2
  local inInstance = inside and (kind == "party" or kind == "raid") and grouped
  if not inInstance then
    if RaidGate.place then
      RaidGate.place = nil
      RaidGate.Print("Left the instance.")
      if RaidGate.UI and RaidGate.UI.UpdateTitle then
        RaidGate.UI.UpdateTitle()
      end
    end
    return
  end
  local key = tostring(instanceId) .. ":" .. (name or "")
  if RaidGate.place and RaidGate.place.key == key then
    return
  end
  local code = codeForInstance(name)
  RaidGate.place = {
    key = key,
    name = name or "",
    kind = kind,
    maxPlayers = maxPlayers,
    code = code or "",
  }
  RaidGate.EnableLogging(true)
  if code and VALID_RAID[code] and code ~= RaidGate.nextRaid then
    RaidGate.nextRaid = code
    RaidGate.WriteDB(false)
  end
  if RaidGate.UI and RaidGate.UI.UpdateTitle then
    RaidGate.UI.UpdateTitle()
  end
  if RaidGate.UI and RaidGate.UI.Show then
    RaidGate.UI.Show()
  end
  local shown = name ~= "" and name or "Instance"
  if code then
    RaidGate.Print(shown .. ". Scoring this raid.")
  elseif kind == "raid" then
    RaidGate.Print(shown .. ". Raid detected. Combat log is on.")
  else
    RaidGate.Print(shown .. ". Dungeon detected. Combat log is on.")
  end
end

local function detectSoon()
  if C_Timer and C_Timer.After then
    C_Timer.After(1, RaidGate.DetectPlace)
    return
  end
  RaidGate.DetectPlace()
end

function RaidGate.EnableLogging(fromSlash)
  if fromSlash then
    if LoggingCombat then
      pcall(LoggingCombat, true)
    end
    -- advancedCombatLogging is a cvar, not an argument of LoggingCombat.
    pcall(setAdvancedLogging)
    return
  end
  if didLoginLog then
    return
  end
  didLoginLog = true
  local on = false
  if LoggingCombat then
    local ok, state = pcall(LoggingCombat)
    on = ok and state and true or false
  end
  if not on then
    if LoggingCombat then
      pcall(LoggingCombat, true)
    end
    pcall(setAdvancedLogging)
  end
end

function RaidGate.Slash(message)
  message = string.lower(message or "")
  message = string.match(message, "^%s*(.-)%s*$") or ""
  if message == "" or message == "toggle" or message == "show" then
    if RaidGate.UI and RaidGate.UI.Toggle then
      RaidGate.UI.Toggle()
    end
    return
  end
  if message == "log" then
    RaidGate.EnableLogging(true)
    RaidGate.Print("combat log enabled")
    return
  end
  local raid = string.match(message, "^next%s+(%S+)$")
  if message == "next" or raid then
    if raid and VALID_RAID[raid] then
      RaidGate.nextRaid = raid
      RaidGate.WriteDB(false)
      if RaidGate.UI and RaidGate.UI.UpdateTitle then
        RaidGate.UI.UpdateTitle()
      end
      RaidGate.Print("next raid set to " .. raid)
    else
      RaidGate.Print("usage: /raidgate next deeps|hyjal|onyxia")
    end
    return
  end
  RaidGate.Print("usage: /raidgate, /raidgate log, /raidgate next deeps|hyjal|onyxia")
end

SLASH_RAIDGATE1 = "/raidgate"
SlashCmdList = SlashCmdList or {}
SlashCmdList["RAIDGATE"] = function(message)
  RaidGate.Slash(message)
end

function RaidGate.StartTimers()
  if RaidGate.timersStarted then
    return
  end
  RaidGate.timersStarted = true
  if C_Timer and C_Timer.NewTicker then
    C_Timer.NewTicker(1, function()
      if RaidGate.Gear and RaidGate.Gear.Tick then
        RaidGate.Gear.Tick()
      end
    end)
    C_Timer.NewTicker(JSON_INTERVAL, function()
      RaidGate.WriteDB(false)
    end)
    C_Timer.NewTicker(0.5, function()
      if RaidGate.UI and RaidGate.UI.Refresh and RaidGateFrame and RaidGateFrame:IsShown() then
        RaidGate.UI.Refresh()
      end
    end)
    return
  end
  local eventFrame = RaidGate.eventFrame
  if not eventFrame then
    return
  end
  local gearWait, jsonWait, uiWait = 0, 0, 0
  eventFrame:SetScript("OnUpdate", function(_, elapsed)
    elapsed = elapsed or 0
    gearWait = gearWait + elapsed
    jsonWait = jsonWait + elapsed
    uiWait = uiWait + elapsed
    if gearWait >= 1 then
      gearWait = 0
      if RaidGate.Gear and RaidGate.Gear.Tick then
        RaidGate.Gear.Tick()
      end
    end
    if jsonWait >= JSON_INTERVAL then
      jsonWait = 0
      RaidGate.WriteDB(false)
    end
    if uiWait >= 0.5 then
      uiWait = 0
      if RaidGate.UI and RaidGate.UI.Refresh and RaidGateFrame and RaidGateFrame:IsShown() then
        RaidGate.UI.Refresh()
      end
    end
  end)
end

local eventFrame = CreateFrame("Frame")
RaidGate.eventFrame = eventFrame

eventFrame:SetScript("OnEvent", function(_, event, ...)
  if event == "ADDON_LOADED" then
    local name = ...
    if name ~= ADDON then
      return
    end
    RaidGate.LoadDB()
    if RaidGate.UI and RaidGate.UI.Restore then
      RaidGate.UI.Restore()
    end
    return
  end
  if event == "PLAYER_LOGIN" then
    RaidGate.EnableLogging(false)
    RaidGate.SyncGroup()
    if RaidGate.Gear and RaidGate.Gear.ReadUnit then
      RaidGate.Gear.ReadUnit("player")
    end
    RaidGate.StartTimers()
    RaidGate.WriteDB(false)
    detectSoon()
    return
  end
  if event == "PLAYER_ENTERING_WORLD" or event == "ZONE_CHANGED_NEW_AREA" then
    detectSoon()
    return
  end
  if event == "PLAYER_LEAVING_WORLD" or event == "PLAYER_LOGOUT" then
    -- Reload and logout flush SavedVariables from this table, so do not wait out the 30s window.
    RaidGate.WriteDB(true)
    return
  end
  if event == "PLAYER_EQUIPMENT_CHANGED" then
    if RaidGate.Gear and RaidGate.Gear.ReadUnit then
      RaidGate.Gear.ReadUnit("player")
    end
    return
  end
  if event == "INSPECT_READY" then
    if RaidGate.Gear and RaidGate.Gear.OnInspectReady then
      RaidGate.Gear.OnInspectReady(...)
    end
    return
  end
  if event == "COMBAT_LOG_EVENT_UNFILTERED" then
    if RaidGate.Meter and RaidGate.Meter.OnCombatLog then
      RaidGate.Meter.OnCombatLog()
    end
    return
  end
  if event == "ENCOUNTER_START" then
    if RaidGate.Meter and RaidGate.Meter.OnEncounterStart then
      RaidGate.Meter.OnEncounterStart()
    end
    return
  end
  if event == "ENCOUNTER_END" then
    if RaidGate.Meter and RaidGate.Meter.OnEncounterEnd then
      RaidGate.Meter.OnEncounterEnd()
    end
    return
  end
  if event == "GROUP_ROSTER_UPDATE" or event == "PARTY_MEMBERS_CHANGED" or event == "RAID_ROSTER_UPDATE" then
    RaidGate.SyncGroup()
    detectSoon()
  end
end)

eventFrame:RegisterEvent("ADDON_LOADED")
eventFrame:RegisterEvent("PLAYER_LOGIN")
eventFrame:RegisterEvent("PLAYER_LEAVING_WORLD")
eventFrame:RegisterEvent("PLAYER_LOGOUT")
eventFrame:RegisterEvent("PLAYER_EQUIPMENT_CHANGED")
eventFrame:RegisterEvent("INSPECT_READY")
eventFrame:RegisterEvent("COMBAT_LOG_EVENT_UNFILTERED")
eventFrame:RegisterEvent("ENCOUNTER_START")
eventFrame:RegisterEvent("ENCOUNTER_END")
eventFrame:RegisterEvent("GROUP_ROSTER_UPDATE")
eventFrame:RegisterEvent("PARTY_MEMBERS_CHANGED")
eventFrame:RegisterEvent("RAID_ROSTER_UPDATE")
eventFrame:RegisterEvent("PLAYER_ENTERING_WORLD")
eventFrame:RegisterEvent("ZONE_CHANGED_NEW_AREA")
