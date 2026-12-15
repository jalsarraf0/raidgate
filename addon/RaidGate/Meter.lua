RaidGate = RaidGate or {}
RaidGate.Meter = {}

local PLAYER_MASK = 0x00000400
local PET_MASK = 0x00001000
local GUARDIAN_MASK = 0x00002000

local owners = {}
local live = nil
local frozen = nil

local function hasBit(flags, mask)
  if type(flags) ~= "number" or type(mask) ~= "number" then
    return false
  end
  local lib = bit
  if lib and lib.band then
    return lib.band(flags, mask) == mask
  end
  lib = bit32
  if lib and lib.band then
    return lib.band(flags, mask) == mask
  end
  return math.floor(flags / mask) % 2 == 1
end

local function isPlayer(flags)
  return hasBit(flags, PLAYER_MASK)
end

local function isPetOrGuardian(flags)
  return hasBit(flags, PET_MASK) or hasBit(flags, GUARDIAN_MASK)
end

local function nowUnix()
  if GetServerTime then
    return GetServerTime() or 0
  end
  if time then
    return time() or 0
  end
  return 0
end

local function nowMono()
  if GetTime then
    return GetTime() or 0
  end
  return 0
end

local function zoneName()
  if GetInstanceInfo then
    local name = GetInstanceInfo()
    if type(name) == "string" and name ~= "" then
      return name
    end
  end
  if GetRealZoneText then
    local name = GetRealZoneText()
    if type(name) == "string" and name ~= "" then
      return name
    end
  end
  if GetZoneText then
    return GetZoneText() or ""
  end
  return ""
end

local function newFight()
  return {
    zone = zoneName(),
    startedAt = nowUnix(),
    endedAt = 0,
    seconds = 0,
    startedMono = nowMono(),
    live = true,
    players = {},
  }
end

local function bucket(fight, name)
  local key, base, realm = RaidGate.PlayerKey(name)
  if not key then
    return nil
  end
  local row = fight.players[key]
  if not row then
    row = {
      damage = 0,
      healing = 0,
      overheal = 0,
      damageTaken = 0,
      deaths = 0,
      spells = { damage = {}, healing = {} },
    }
    fight.players[key] = row
    RaidGate.EnsurePlayer(key, base, realm)
  end
  return row
end

local function addSpell(row, kind, spellName, amount)
  if type(spellName) ~= "string" or spellName == "" or type(amount) ~= "number" or amount <= 0 then
    return
  end
  local map = row.spells[kind]
  map[spellName] = (map[spellName] or 0) + amount
end

local function rememberOwner(destGUID, sourceName)
  if type(destGUID) ~= "string" or destGUID == "" then
    return
  end
  local key, base, realm = RaidGate.PlayerKey(sourceName)
  if not key then
    return
  end
  owners[destGUID] = { key = key, name = base, realm = realm }
end

local function ownerFromUnit(guid, unit, petUnit)
  if not UnitGUID then
    return nil
  end
  if UnitExists and not UnitExists(petUnit) then
    return nil
  end
  if UnitGUID(petUnit) ~= guid then
    return nil
  end
  if not UnitName then
    return nil
  end
  local name, realm = UnitName(unit)
  if type(name) ~= "string" or name == "" then
    return nil
  end
  if type(realm) == "string" and realm ~= "" then
    rememberOwner(guid, name .. "-" .. realm)
  else
    rememberOwner(guid, name)
  end
  return owners[guid]
end

local function ownerOf(guid)
  if type(guid) ~= "string" then
    return nil
  end
  if owners[guid] then
    return owners[guid]
  end
  local found = ownerFromUnit(guid, "player", "pet")
  if found then
    return found
  end
  local units = RaidGate.GroupUnits()
  for index = 1, #units do
    local unit = units[index]
    found = ownerFromUnit(guid, unit, unit .. "pet")
    if found then
      return found
    end
  end
  return nil
end

local function actorName(guid, name, flags)
  if isPlayer(flags) then
    return name
  end
  if isPetOrGuardian(flags) or (type(guid) == "string" and owners[guid]) then
    local owner = ownerOf(guid)
    if owner then
      return owner.name .. "-" .. owner.realm
    end
  end
  return nil
end

local function ensureLive()
  if not live then
    live = newFight()
  end
  return live
end

function RaidGate.Meter.OnEncounterStart()
  live = newFight()
end

function RaidGate.Meter.OnEncounterEnd()
  if live then
    local now = nowUnix()
    if not live.zone or live.zone == "" then
      live.zone = zoneName()
    end
    live.endedAt = now
    live.seconds = math.max(0, now - (live.startedAt or now))
    live.live = false
    frozen = live
    live = nil
  end
  RaidGate.WriteDB(true)
end

function RaidGate.Meter.OnCombatLog()
  if not CombatLogGetCurrentEventInfo then
    return
  end
  -- Prefix is 11 values. Suffix starts at index 12.
  -- Swing amount is the first suffix number. Spell amount follows spellId, spellName, spellSchool.
  local info = { CombatLogGetCurrentEventInfo() }
  local subevent = info[2]
  local sourceGUID = info[4]
  local sourceName = info[5]
  local sourceFlags = info[6]
  local destGUID = info[8]
  local destName = info[9]
  local destFlags = info[10]
  if type(subevent) ~= "string" then
    return
  end

  if subevent == "SPELL_SUMMON" then
    if isPlayer(sourceFlags) and isPetOrGuardian(destFlags) then
      rememberOwner(destGUID, sourceName)
    end
    return
  end

  if subevent == "UNIT_DIED" then
    if live and isPlayer(destFlags) then
      local row = bucket(live, destName)
      if row then
        row.deaths = row.deaths + 1
      end
    end
    return
  end

  local amount, extra, spellName, kind
  if subevent == "SWING_DAMAGE" then
    kind = "damage"
    amount = tonumber(info[12]) or 0
    spellName = "Melee"
  elseif subevent == "SPELL_DAMAGE" or subevent == "SPELL_PERIODIC_DAMAGE" or subevent == "RANGE_DAMAGE" then
    kind = "damage"
    spellName = info[13]
    amount = tonumber(info[15]) or 0
  elseif subevent == "SPELL_HEAL" or subevent == "SPELL_PERIODIC_HEAL" then
    kind = "heal"
    spellName = info[13]
    amount = tonumber(info[15]) or 0
    extra = tonumber(info[16]) or 0
  else
    return
  end

  if kind == "damage" then
    if amount <= 0 then
      return
    end
    local fight = ensureLive()
    local actor = actorName(sourceGUID, sourceName, sourceFlags)
    if actor then
      local row = bucket(fight, actor)
      if row then
        row.damage = row.damage + amount
        addSpell(row, "damage", spellName, amount)
      end
    end
    if isPlayer(destFlags) and not isPlayer(sourceFlags) and type(destName) == "string" then
      local row = bucket(fight, destName)
      if row then
        row.damageTaken = row.damageTaken + amount
      end
    end
    return
  end

  if not live then
    return
  end
  if amount <= 0 and (not extra or extra <= 0) then
    return
  end
  local actor = actorName(sourceGUID, sourceName, sourceFlags)
  if not actor then
    return
  end
  local row = bucket(live, actor)
  if not row then
    return
  end
  if amount > 0 then
    row.healing = row.healing + amount
    addSpell(row, "healing", spellName, amount)
  end
  if extra and extra > 0 then
    row.overheal = row.overheal + extra
  end
end

function RaidGate.Meter.Display()
  local fight = live or frozen
  if not fight then
    return nil, 0
  end
  local elapsed
  if fight.live then
    elapsed = math.max(0, nowMono() - (fight.startedMono or nowMono()))
  else
    elapsed = fight.seconds or 0
  end
  return fight, elapsed
end

function RaidGate.Meter.Snapshot()
  local fight = live or frozen
  if not fight then
    return nil
  end
  local seconds = fight.seconds or 0
  local endedAt = fight.endedAt or 0
  if fight.live then
    seconds = math.floor(math.max(0, nowMono() - (fight.startedMono or nowMono())))
    endedAt = 0
  end
  return {
    zone = fight.zone or "",
    startedAt = fight.startedAt or 0,
    endedAt = endedAt,
    seconds = seconds,
    players = fight.players,
  }
end

function RaidGate.Meter.Suggest(key, fight)
  local row = fight and fight.players and fight.players[key]
  if not row then
    return "dps"
  end
  local damage = row.damage or 0
  local healing = row.healing or 0
  local taken = row.damageTaken or 0
  if healing > damage * 2 and healing > 0 then
    return "healer"
  end
  if taken > damage and taken > 0 then
    local highest = true
    for _, other in pairs(fight.players) do
      if (other.damageTaken or 0) > taken then
        highest = false
        break
      end
    end
    if highest then
      return "tank"
    end
  end
  return "dps"
end

function RaidGate.Meter.Restore(data)
  if live or type(data) ~= "table" then
    return
  end
  local hasPlayers = type(data.players) == "table" and next(data.players) ~= nil
  if not hasPlayers and (data.startedAt or 0) == 0 and (data.endedAt or 0) == 0 then
    return
  end
  local fight = {
    zone = type(data.zone) == "string" and data.zone or "",
    startedAt = type(data.startedAt) == "number" and data.startedAt or 0,
    endedAt = type(data.endedAt) == "number" and data.endedAt or 0,
    seconds = type(data.seconds) == "number" and data.seconds or 0,
    live = false,
    players = {},
  }
  if type(data.players) == "table" then
    for key, raw in pairs(data.players) do
      if type(key) == "string" and type(raw) == "table" then
        local spells = { damage = {}, healing = {} }
        if type(raw.spells) == "table" then
          for index = 1, #raw.spells do
            local spell = raw.spells[index]
            if type(spell) == "table" and type(spell.name) == "string" and (spell.kind == "damage" or spell.kind == "healing") then
              spells[spell.kind][spell.name] = type(spell.amount) == "number" and spell.amount or 0
            end
          end
        end
        fight.players[key] = {
          damage = type(raw.damage) == "number" and raw.damage or 0,
          healing = type(raw.healing) == "number" and raw.healing or 0,
          overheal = type(raw.overheal) == "number" and raw.overheal or 0,
          damageTaken = type(raw.damageTaken) == "number" and raw.damageTaken or 0,
          deaths = type(raw.deaths) == "number" and raw.deaths or 0,
          spells = spells,
        }
        local base, realm = RaidGate.SplitName(key)
        RaidGate.EnsurePlayer(key, base, realm)
      end
    end
  end
  frozen = fight
end
