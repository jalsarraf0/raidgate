-- Records gear and the next raid. The Rust server scores the log.

local JSON_INTERVAL = 30
local INSPECT_INTERVAL = 1
local INSPECT_TIMEOUT = 2
-- Shirt is slot 4. Tabard is slot 19. Neither is gear.
local SLOTS = { 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18 }

local roster = {}
local nextRaid = "deeps"
local booted = false
local lastWrite = 0
local lastPlayerRead = 0
local inspectAt = 0
local inspectCursor = 1
local pendingUnit, pendingGUID, pendingAt = nil, nil, 0
local entryName, announced = nil, false
local driver, window, statusText

local function say(text)
  if DEFAULT_CHAT_FRAME and DEFAULT_CHAT_FRAME.AddMessage then
    DEFAULT_CHAT_FRAME:AddMessage(text)
    return
  end
  if type(print) == "function" then
    print(text)
  end
end

local function now()
  if type(GetTime) == "function" then
    local value = GetTime()
    if type(value) == "number" then
      return value
    end
  end
  return 0
end

local function stamp()
  if type(time) == "function" then
    local ok, value = pcall(time)
    if ok and type(value) == "number" then
      return math.floor(value)
    end
  end
  if type(GetServerTime) == "function" then
    local ok, value = pcall(GetServerTime)
    if ok and type(value) == "number" then
      return math.floor(value)
    end
  end
  return 0
end

local function quote(text)
  text = tostring(text or "")
  text = string.gsub(text, "\\", "\\\\")
  text = string.gsub(text, "\"", "\\\"")
  text = string.gsub(text, "\n", "\\n")
  text = string.gsub(text, "\r", "\\r")
  text = string.gsub(text, "\t", "\\t")
  text = string.gsub(text, "[%z\1-\31]", function(char)
    return string.format("\\u%04x", string.byte(char))
  end)
  return "\"" .. text .. "\""
end

local function playerKey(name, realm)
  if type(realm) == "string" and realm ~= "" then
    return name .. "-" .. realm
  end
  return name
end

local function canonicalRaid(value)
  if value == "deeps" or value == "hyjal" or value == "onyxia" then
    return value
  end
  return "deeps"
end

local function encodePlayer(player)
  local slots = {}
  local items = player.items or {}
  for slot, row in pairs(items) do
    if type(slot) == "number" and type(row) == "table" and type(row.ilvl) == "number" and type(row.quality) == "number" and type(row.equipLoc) == "string" and row.equipLoc ~= "" then
      slots[#slots + 1] = slot
    end
  end
  table.sort(slots)
  local parts = {}
  for index = 1, #slots do
    local slot = slots[index]
    local row = items[slot]
    parts[index] = string.format(
      "{\"slot\":%d,\"ilvl\":%d,\"quality\":%d,\"equipLoc\":%s}",
      math.floor(row.slot or slot),
      math.floor(row.ilvl + 0.5),
      math.floor(row.quality),
      quote(row.equipLoc)
    )
  end
  return string.format(
    "{\"name\":%s,\"realm\":%s,\"class\":%s,\"slots\":%d,\"items\":[%s]}",
    quote(player.name or ""),
    quote(player.realm or ""),
    quote(player.class or ""),
    #parts,
    table.concat(parts, ",")
  ), #parts
end

local function encodeState()
  local blocks = {}
  for _, player in pairs(roster) do
    if type(player) == "table" and type(player.name) == "string" and player.name ~= "" then
      local body, count = encodePlayer(player)
      if count > 0 then
        blocks[playerKey(player.name, player.realm)] = body
      end
    end
  end
  local keys = {}
  for key in pairs(blocks) do
    keys[#keys + 1] = key
  end
  table.sort(keys)
  local body = {}
  for index = 1, #keys do
    body[index] = quote(keys[index]) .. ":" .. blocks[keys[index]]
  end
  return "{\"version\":1,\"nextRaid\":" .. quote(canonicalRaid(nextRaid)) .. ",\"players\":{" .. table.concat(body, ",") .. "}}"
end

local function decodeJSON(text)
  if type(text) ~= "string" or text == "" then
    return nil
  end
  local index, length = 1, #text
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
  local parse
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
        if escaped == "u" then
          local code = tonumber(string.sub(text, index + 2, index + 5), 16) or 0
          out[#out + 1] = (code < 128) and string.char(code) or "?"
          index = index + 6
        else
          local mapped = (escaped == "n" and "\n") or (escaped == "r" and "\r") or (escaped == "t" and "\t") or escaped
          out[#out + 1] = mapped
          index = index + 2
        end
      else
        out[#out + 1] = char
        index = index + 1
      end
    end
    return nil
  end
  local function parseNumber()
    local start = index
    if peek() == "-" then
      index = index + 1
    end
    local saw = false
    while index <= length and peek() >= "0" and peek() <= "9" do
      saw = true
      index = index + 1
    end
    if peek() == "." then
      index = index + 1
      while index <= length and peek() >= "0" and peek() <= "9" do
        saw = true
        index = index + 1
      end
    end
    if not saw then
      return nil
    end
    return tonumber(string.sub(text, start, index - 1))
  end
  local function parseArray()
    index = index + 1
    local list = {}
    skip()
    if peek() == "]" then
      index = index + 1
      return list
    end
    while true do
      list[#list + 1] = parse()
      skip()
      local char = peek()
      if char == "," then
        index = index + 1
      elseif char == "]" then
        index = index + 1
        return list
      else
        return nil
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
        return nil
      end
      local key = parseString()
      skip()
      if peek() ~= ":" then
        return nil
      end
      index = index + 1
      if type(key) == "string" then
        object[key] = parse()
      else
        parse()
      end
      skip()
      local char = peek()
      if char == "," then
        index = index + 1
      elseif char == "}" then
        index = index + 1
        return object
      else
        return nil
      end
    end
  end
  function parse()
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
  local ok, value = pcall(parse)
  if not ok or type(value) ~= "table" then
    return nil
  end
  return value
end

-- UnitName's first return is the whole name. "Van-Gogh" is not a realm split.
local function realmOf(unit, name, fromName)
  if type(fromName) == "string" and fromName ~= "" then
    return fromName
  end
  if type(UnitRealm) == "function" then
    local ok, realm = pcall(UnitRealm, unit)
    if ok and type(realm) == "string" and realm ~= "" then
      return realm
    end
  end
  local function suffix(token)
    if type(token) ~= "string" then
      return nil
    end
    local prefix = name .. "-"
    if string.sub(token, 1, #prefix) == prefix then
      local realm = string.sub(token, #prefix + 1)
      if realm ~= "" then
        return realm
      end
    end
    return nil
  end
  if type(GetUnitName) == "function" then
    local ok, full = pcall(GetUnitName, unit, true)
    local realm = ok and suffix(full) or nil
    if realm then
      return realm
    end
  end
  local fromUnit = suffix(unit)
  if fromUnit then
    return fromUnit
  end
  if type(GetRealmName) == "function" then
    local ok, realm = pcall(GetRealmName)
    if ok and type(realm) == "string" and realm ~= "" then
      return realm
    end
  end
  return ""
end

local function remember(name, realm, classFile)
  if type(name) ~= "string" or name == "" then
    return nil
  end
  if type(realm) ~= "string" then
    realm = ""
  end
  local key = playerKey(name, realm)
  local bare = roster[name]
  if realm ~= "" and type(bare) == "table" and bare ~= roster[key] then
    if type(roster[key]) ~= "table" then
      roster[key] = bare
    else
      roster[key].items = roster[key].items or {}
      for slot, row in pairs(bare.items or {}) do
        if roster[key].items[slot] == nil then
          roster[key].items[slot] = row
        end
      end
    end
    if roster[name] ~= roster[key] then
      roster[name] = nil
    end
  end
  local player = roster[key]
  if type(player) ~= "table" then
    player = { name = name, realm = realm, class = classFile or "", items = {} }
    roster[key] = player
  end
  player.name = name
  if realm ~= "" then
    player.realm = realm
  end
  if type(classFile) == "string" and classFile ~= "" then
    player.class = classFile
  end
  if type(player.items) ~= "table" then
    player.items = {}
  end
  return player
end

local function absorbPlayer(row)
  if type(row) ~= "table" or type(row.name) ~= "string" or row.name == "" then
    return
  end
  local realm = row.realm
  if type(realm) ~= "string" then
    realm = ""
  end
  local classFile = type(row.class) == "string" and row.class or ""
  local player = remember(row.name, realm, classFile)
  if not player or type(row.items) ~= "table" then
    return
  end
  local items = {}
  for _, item in pairs(row.items) do
    if type(item) == "table" and type(item.slot) == "number" and type(item.ilvl) == "number" and type(item.quality) == "number" and type(item.equipLoc) == "string" and item.equipLoc ~= "" then
      local slot = math.floor(item.slot)
      if slot >= 1 and slot <= 18 and slot ~= 4 then
        items[slot] = {
          slot = slot,
          ilvl = math.floor(item.ilvl + 0.5),
          quality = math.floor(item.quality),
          equipLoc = item.equipLoc,
        }
      end
    end
  end
  if next(items) ~= nil then
    player.items = items
  end
end

local function absorbState(data)
  if type(data) ~= "table" then
    return
  end
  nextRaid = canonicalRaid(data.nextRaid)
  local players = data.players
  if type(players) ~= "table" then
    return
  end
  if type(players[1]) == "table" then
    for index = 1, #players do
      absorbPlayer(players[index])
    end
    return
  end
  for _, row in pairs(players) do
    absorbPlayer(row)
  end
end

local function loadDB()
  if type(RAIDGATE_DB) ~= "table" or type(RAIDGATE_DB.json) ~= "string" then
    return
  end
  local data = decodeJSON(RAIDGATE_DB.json)
  if type(data) == "table" then
    absorbState(data)
  end
end

local function onLoaded()
  if booted then
    return
  end
  loadDB()
  booted = true
  lastWrite = now()
end

-- advancedCombatLogging is a cvar. It is not an argument of LoggingCombat.
local function enableLogging()
  pcall(LoggingCombat, true)
  if type(C_CVar) == "table" and type(C_CVar.SetCVar) == "function" then
    pcall(C_CVar.SetCVar, "advancedCombatLogging", "1")
  end
  if type(SetCVar) == "function" then
    pcall(SetCVar, "advancedCombatLogging", "1")
  end
end

local function inCombat()
  if type(InCombatLockdown) == "function" then
    local ok, locked = pcall(InCombatLockdown)
    if ok and locked then
      return true
    end
  end
  if type(UnitAffectingCombat) == "function" then
    local ok, fighting = pcall(UnitAffectingCombat, "player")
    if ok and fighting then
      return true
    end
  end
  return false
end

local function groupSize()
  if type(IsInRaid) == "function" and IsInRaid() and type(GetNumGroupMembers) == "function" then
    return GetNumGroupMembers() or 0
  end
  if type(GetNumRaidMembers) == "function" and (GetNumRaidMembers() or 0) > 0 then
    return GetNumRaidMembers() or 0
  end
  if type(IsInGroup) == "function" and IsInGroup() and type(GetNumGroupMembers) == "function" then
    return GetNumGroupMembers() or 0
  end
  if type(GetNumPartyMembers) == "function" and (GetNumPartyMembers() or 0) > 0 then
    return (GetNumPartyMembers() or 0) + 1
  end
  return 1
end

local function groupUnits()
  local units = {}
  local raid = (type(IsInRaid) == "function" and IsInRaid()) or (type(GetNumRaidMembers) == "function" and (GetNumRaidMembers() or 0) > 0)
  if raid then
    local count = 0
    if type(GetNumGroupMembers) == "function" and type(IsInRaid) == "function" and IsInRaid() then
      count = GetNumGroupMembers() or 0
    elseif type(GetNumRaidMembers) == "function" then
      count = GetNumRaidMembers() or 0
    end
    for index = 1, count do
      units[#units + 1] = "raid" .. index
    end
    return units
  end
  units[1] = "player"
  local count = 0
  if type(GetNumSubgroupMembers) == "function" then
    count = GetNumSubgroupMembers() or 0
  elseif type(GetNumPartyMembers) == "function" then
    count = GetNumPartyMembers() or 0
  elseif type(GetNumGroupMembers) == "function" and type(IsInGroup) == "function" and IsInGroup() then
    count = math.max((GetNumGroupMembers() or 1) - 1, 0)
  end
  for index = 1, count do
    units[#units + 1] = "party" .. index
  end
  return units
end

local function isPlayerUnit(unit)
  if unit == "player" then
    return true
  end
  return type(UnitIsUnit) == "function" and UnitIsUnit(unit, "player") and true or false
end

local function identify(unit)
  if type(UnitName) ~= "function" then
    return nil
  end
  if not isPlayerUnit(unit) and type(UnitExists) == "function" and not UnitExists(unit) then
    return nil
  end
  local name, realm = UnitName(unit)
  if type(name) ~= "string" or name == "" or name == "Unknown" then
    return nil
  end
  local classFile = ""
  if type(UnitClass) == "function" then
    local _, file = UnitClass(unit)
    if type(file) == "string" then
      classFile = file
    end
  end
  return remember(name, realmOf(unit, name, realm), classFile)
end

local function mapRaid(name)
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
  return nil
end

local function instanceInfo()
  local kind, name = "none", ""
  if type(IsInInstance) == "function" then
    local ok, _, instanceType = pcall(IsInInstance)
    if ok and type(instanceType) == "string" and instanceType ~= "" then
      kind = instanceType
    end
  end
  if type(GetInstanceInfo) == "function" then
    local ok, infoName, infoType = pcall(GetInstanceInfo)
    if ok then
      if type(infoName) == "string" and infoName ~= "" then
        name = infoName
      end
      if type(infoType) == "string" and infoType ~= "" then
        if infoType == "party" or infoType == "raid" or (kind ~= "party" and kind ~= "raid") then
          kind = infoType
        end
      end
    end
  end
  return kind, name
end

local function setStatus(text, red, green, blue)
  if not statusText then
    return
  end
  statusText:SetText(text)
  statusText:SetTextColor(red, green, blue)
end

local function showWindow()
  if window and not window:IsShown() then
    window:Show()
  end
end

local function refreshPlace()
  local kind, name = instanceInfo()
  local partyOrRaid = kind == "party" or kind == "raid"
  if partyOrRaid and name ~= "" then
    local code = mapRaid(name)
    if code then
      nextRaid = code
    end
  end
  if partyOrRaid and groupSize() >= 2 then
    if name ~= "" and name ~= entryName then
      if announced then
        say("Left the instance.")
        announced = false
      end
      entryName = name
    end
    local label = entryName or name
    if type(label) == "string" and label ~= "" then
      setStatus("Recording: " .. label, 0.35, 1, 0.35)
    else
      setStatus("Recording", 0.35, 1, 0.35)
    end
    if entryName and not announced then
      announced = true
      say(entryName .. ". Recording.")
      showWindow()
    end
    return
  end
  if not partyOrRaid then
    if announced then
      say("Left the instance.")
    end
    announced = false
    entryName = nil
  end
  setStatus("Not recording", 0.75, 0.75, 0.75)
end

local function itemFromLink(link)
  if type(GetItemInfo) ~= "function" or type(link) ~= "string" or link == "" then
    return nil
  end
  local ok, name, _, quality, ilvl, _, _, _, _, equipLoc = pcall(GetItemInfo, link)
  if not ok or type(name) ~= "string" or name == "" then
    return nil
  end
  if type(quality) ~= "number" or type(ilvl) ~= "number" or type(equipLoc) ~= "string" or equipLoc == "" then
    return nil
  end
  return {
    ilvl = math.floor(ilvl + 0.5),
    quality = math.floor(quality),
    equipLoc = equipLoc,
  }
end

-- GetItemInfo nil is an uncached item. Skip it. Do not store zeros.
local function readUnit(unit, replaceEmpty)
  local player = identify(unit)
  if not player or type(GetInventoryItemLink) ~= "function" then
    return
  end
  local rows, linked, missed = {}, 0, 0
  for index = 1, #SLOTS do
    local slot = SLOTS[index]
    local ok, link = pcall(GetInventoryItemLink, unit, slot)
    if ok and type(link) == "string" and link ~= "" then
      linked = linked + 1
      local info = itemFromLink(link)
      if info then
        info.slot = slot
        rows[slot] = info
      else
        missed = missed + 1
        if player.items[slot] then
          rows[slot] = player.items[slot]
        end
      end
    end
  end
  if linked == 0 or (missed == linked and next(rows) == nil) then
    return
  end
  if replaceEmpty or isPlayerUnit(unit) then
    player.items = rows
    return
  end
  for slot, row in pairs(rows) do
    player.items[slot] = row
  end
end

local function wantInspect(unit)
  if isPlayerUnit(unit) then
    return true
  end
  if type(UnitExists) == "function" and not UnitExists(unit) then
    return false
  end
  if type(UnitIsPlayer) == "function" and not UnitIsPlayer(unit) then
    return false
  end
  if type(UnitIsConnected) == "function" and not UnitIsConnected(unit) then
    return false
  end
  if type(CanInspect) == "function" and not CanInspect(unit) then
    return false
  end
  return true
end

local function nextInspectUnit()
  local units = groupUnits()
  local count = #units
  if count < 1 then
    return nil
  end
  if inspectCursor < 1 or inspectCursor > count then
    inspectCursor = 1
  end
  local start = inspectCursor
  repeat
    local unit = units[inspectCursor]
    inspectCursor = inspectCursor + 1
    if inspectCursor > count then
      inspectCursor = 1
    end
    if wantInspect(unit) then
      return unit
    end
  until inspectCursor == start
  return nil
end

local function finishInspect(replaceEmpty)
  local unit = pendingUnit
  pendingUnit, pendingGUID, pendingAt = nil, nil, 0
  if unit then
    -- Read links before ClearInspectPlayer. Clearing first drops the gear.
    readUnit(unit, replaceEmpty)
  end
  if type(ClearInspectPlayer) == "function" then
    pcall(ClearInspectPlayer)
  end
end

local function pumpInspect(at)
  if type(NotifyInspect) ~= "function" or inCombat() then
    return
  end
  if pendingUnit then
    if at - pendingAt >= INSPECT_TIMEOUT then
      finishInspect(false)
    else
      return
    end
  end
  if at - inspectAt < INSPECT_INTERVAL then
    return
  end
  local unit = nextInspectUnit()
  if not unit then
    return
  end
  inspectAt = at
  local guid = type(UnitGUID) == "function" and UnitGUID(unit) or nil
  local ok, accepted = pcall(NotifyInspect, unit)
  if ok and accepted ~= false then
    pendingUnit, pendingGUID, pendingAt = unit, guid, at
  end
end

local function onInspectReady(guid)
  if not pendingUnit then
    return
  end
  if type(guid) == "string" and guid ~= "" and type(pendingGUID) == "string" and guid ~= pendingGUID then
    return
  end
  finishInspect(true)
end

local function writeDB(force)
  if not booted then
    return
  end
  local at = now()
  if not force and (at - lastWrite) < JSON_INTERVAL then
    return
  end
  if type(RAIDGATE_DB) ~= "table" then
    RAIDGATE_DB = {}
  end
  RAIDGATE_DB.json = encodeState()
  RAIDGATE_DB.updated = stamp()
  lastWrite = at
end

local function tick()
  if not booted then
    return
  end
  refreshPlace()
  local at = now()
  if not inCombat() then
    if at - lastPlayerRead >= 1 then
      lastPlayerRead = at
      readUnit("player")
    end
    pumpInspect(at)
  end
  writeDB(false)
end

local function toggleWindow()
  if not window then
    return
  end
  if window:IsShown() then
    window:Hide()
    return
  end
  refreshPlace()
  window:Show()
end

local function paint(texture, red, green, blue, alpha)
  if not texture then
    return
  end
  if texture.SetColorTexture then
    texture:SetColorTexture(red, green, blue, alpha)
    return
  end
  if texture.SetTexture then
    texture:SetTexture("Interface\\Buttons\\WHITE8X8")
  end
  if texture.SetVertexColor then
    texture:SetVertexColor(red, green, blue, alpha)
  end
end

local function createWindow()
  window = CreateFrame("Frame", "RaidGateFrame", UIParent)
  window:SetSize(260, 72)
  window:SetFrameStrata("MEDIUM")
  window:SetMovable(true)
  window:SetClampedToScreen(true)
  window:EnableMouse(true)
  window:SetPoint("TOP", UIParent, "TOP", 0, -160)
  window:Hide()
  if window.RegisterForDrag then
    window:RegisterForDrag("LeftButton")
  end
  window:SetScript("OnDragStart", function(self)
    self:StartMoving()
  end)
  window:SetScript("OnDragStop", function(self)
    self:StopMovingOrSizing()
  end)
  local background = window:CreateTexture(nil, "BACKGROUND")
  background:SetPoint("TOPLEFT", 0, 0)
  background:SetPoint("BOTTOMRIGHT", 0, 0)
  paint(background, 0.05, 0.04, 0.03, 0.92)
  local title = window:CreateFontString(nil, "OVERLAY", "GameFontNormal")
  title:SetPoint("TOPLEFT", 12, -10)
  title:SetText("RaidGate")
  title:SetTextColor(0.78, 0.61, 0.43)
  statusText = window:CreateFontString(nil, "OVERLAY", "GameFontHighlight")
  statusText:SetPoint("TOPLEFT", 12, -32)
  statusText:SetPoint("RIGHT", window, "RIGHT", -28, 0)
  statusText:SetJustifyH("LEFT")
  if statusText.SetWordWrap then
    statusText:SetWordWrap(true)
  end
  setStatus("Not recording", 0.75, 0.75, 0.75)
  local closeButton = CreateFrame("Button", nil, window)
  closeButton:SetSize(18, 18)
  closeButton:SetPoint("TOPRIGHT", -6, -6)
  local closeText = closeButton:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
  closeText:SetPoint("CENTER")
  closeText:SetText("x")
  closeButton:SetScript("OnClick", function()
    window:Hide()
  end)
end

local function onEvent(event, arg1)
  if event == "ADDON_LOADED" then
    if arg1 == "RaidGate" then
      onLoaded()
    end
    return
  end
  if event == "PLAYER_LOGIN" then
    onLoaded()
    enableLogging()
    refreshPlace()
    return
  end
  if event == "PLAYER_ENTERING_WORLD" or event == "ZONE_CHANGED_NEW_AREA" or event == "GROUP_ROSTER_UPDATE" or event == "PARTY_MEMBERS_CHANGED" or event == "RAID_ROSTER_UPDATE" then
    onLoaded()
    refreshPlace()
    return
  end
  if event == "PLAYER_LEAVING_WORLD" or event == "PLAYER_LOGOUT" then
    onLoaded()
    writeDB(true)
    return
  end
  if event == "PLAYER_EQUIPMENT_CHANGED" then
    if not inCombat() then
      readUnit("player")
    end
    return
  end
  if event == "INSPECT_READY" then
    onInspectReady(arg1)
  end
end

driver = CreateFrame("Frame", "RaidGateDriver", UIParent)
driver:SetSize(1, 1)
driver:SetPoint("TOPLEFT", UIParent, "TOPLEFT", 0, 0)
driver:Show()
createWindow()
local elapsedWait = 0
driver:SetScript("OnUpdate", function(_, elapsed)
  elapsedWait = elapsedWait + (elapsed or 0)
  if elapsedWait < 0.25 then
    return
  end
  elapsedWait = 0
  tick()
end)
driver:SetScript("OnEvent", function(_, event, ...)
  local first = ...
  if first == nil then
    first = arg1
  end
  onEvent(event, first)
end)

local EVENTS = {
  "ADDON_LOADED",
  "PLAYER_LOGIN",
  "PLAYER_ENTERING_WORLD",
  "PLAYER_LEAVING_WORLD",
  "PLAYER_LOGOUT",
  "ZONE_CHANGED_NEW_AREA",
  "GROUP_ROSTER_UPDATE",
  "PARTY_MEMBERS_CHANGED",
  "RAID_ROSTER_UPDATE",
  "PLAYER_EQUIPMENT_CHANGED",
  "INSPECT_READY",
}
for index = 1, #EVENTS do
  driver:RegisterEvent(EVENTS[index])
end

SLASH_RAIDGATE1 = "/raidgate"
SlashCmdList = SlashCmdList or {}
SlashCmdList["RAIDGATE"] = function()
  toggleWindow()
end
