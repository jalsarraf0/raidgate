RaidGate = RaidGate or {}
RaidGate.UI = {}

local FILTERS = {
  { id = "all", text = "All" },
  { id = "damage", text = "Damage" },
  { id = "healers", text = "Healers" },
  { id = "tanks", text = "Tanks" },
}

local COLS = {
  { key = "name", text = "Name", width = 124, x = 0 },
  { key = "role", text = "Role", width = 56, x = 124 },
  { key = "gs", text = "GS", width = 44, x = 180 },
  { key = "gear", text = "Gear", width = 36, x = 224 },
  { key = "dps", text = "DPS", width = 52, x = 260 },
  { key = "heal", text = "Heal", width = 52, x = 312 },
  { key = "tank", text = "Tank", width = 52, x = 364 },
  { key = "invite", text = "Invite", width = 76, x = 416 },
}

local TIER_COLOR = {
  F = { 0.62, 0.62, 0.62 },
  D = { 0.63, 0.32, 0.18 },
  C = { 0.12, 1.00, 0.00 },
  B = { 0.00, 0.44, 0.87 },
  A = { 0.64, 0.21, 0.93 },
  S = { 1.00, 0.50, 0.00 },
  ["S+"] = { 1.00, 0.82, 0.00 },
}

local POINTS = {
  CENTER = true, TOP = true, BOTTOM = true, LEFT = true, RIGHT = true,
  TOPLEFT = true, TOPRIGHT = true, BOTTOMLEFT = true, BOTTOMRIGHT = true,
}

local filter = "all"
local rows = {}
local scroll
local scrollChild
local scrollBar
local titleText
local filterButtons = {}
local emptyText

local function paintTexture(texture, red, green, blue, alpha)
  if not texture then
    return
  end
  if texture.SetColorTexture then
    texture:SetColorTexture(red, green, blue, alpha)
    return
  end
  if texture.SetTexture then
    texture:SetTexture("Interface\\Buttons\\WHITE8X8")
    if texture.SetVertexColor then
      texture:SetVertexColor(red, green, blue, alpha)
    end
  end
end

local function justify(key)
  if key == "gs" or key == "dps" or key == "heal" or key == "tank" then
    return "RIGHT"
  end
  return "LEFT"
end

local function classColor(classFile)
  local colors = RAID_CLASS_COLORS
  local color = colors and classFile and colors[classFile]
  if color then
    return color.r or 1, color.g or 1, color.b or 1
  end
  return 1, 1, 1
end

local function formatNumber(value)
  if type(value) ~= "number" or value < 0 then
    return ""
  end
  return string.format("%.0f", value)
end

local function rate(amount, elapsed)
  local seconds = elapsed or 0
  if seconds < 1 then
    seconds = 1
  end
  return (amount or 0) / seconds
end

local function savePosition(frame)
  if not frame.GetPoint then
    return
  end
  local point, _, relPoint, x, y = frame:GetPoint(1)
  if not POINTS[point] then
    return
  end
  if not POINTS[relPoint] then
    relPoint = point
  end
  RaidGate.framePos.point = point
  RaidGate.framePos.relPoint = relPoint
  RaidGate.framePos.x = x or 0
  RaidGate.framePos.y = y or 0
  RaidGate.WriteDB(false)
end

local RAID_NAME = {
  deeps = "Barrow Deeps",
  hyjal = "Hyjal Summit",
  onyxia = "Onyxia's Lair",
  mc = "Molten Core",
  bwl = "Blackwing Lair",
  aq = "Ahn'Qiraj",
  naxx = "Naxxramas",
}

function RaidGate.UI.UpdateTitle()
  if titleText then
    local place = RaidGate.place
    if place and type(place.name) == "string" and place.name ~= "" then
      titleText:SetText("RaidGate - " .. place.name)
      return
    end
    local code = RaidGate.nextRaid or "deeps"
    titleText:SetText("RaidGate - " .. (RAID_NAME[code] or code))
  end
end

local function paintFilters()
  for index = 1, #filterButtons do
    local button = filterButtons[index]
    if button.label then
      if button.filterId == filter then
        button.label:SetTextColor(1, 0.82, 0)
      else
        button.label:SetTextColor(0.85, 0.85, 0.85)
      end
    end
  end
end

local function ensureRow(index)
  local row = rows[index]
  if row then
    return row
  end
  row = CreateFrame("Button", nil, scrollChild)
  row:SetHeight(18)
  row:SetPoint("TOPLEFT", scrollChild, "TOPLEFT", 0, -((index - 1) * 18))
  row:SetPoint("TOPRIGHT", scrollChild, "TOPRIGHT", 0, -((index - 1) * 18))
  if row.RegisterForClicks then
    row:RegisterForClicks("LeftButtonUp")
  end
  row.texts = {}
  for colIndex = 1, #COLS do
    local col = COLS[colIndex]
    local text = row:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
    text:SetPoint("LEFT", row, "LEFT", col.x + 2, 0)
    text:SetWidth(col.width - 4)
    text:SetJustifyH(justify(col.key))
    row.texts[col.key] = text
  end
  local highlight = row:CreateTexture(nil, "BACKGROUND")
  highlight:SetAllPoints()
  paintTexture(highlight, 1, 1, 1, 0.08)
  highlight:Hide()
  row.highlight = highlight
  row:SetScript("OnEnter", function(self)
    if self.highlight then
      self.highlight:Show()
    end
  end)
  row:SetScript("OnLeave", function(self)
    if self.highlight then
      self.highlight:Hide()
    end
  end)
  row:SetScript("OnClick", function(self)
    if self.playerKey then
      RaidGate.CycleRole(self.playerKey)
      RaidGate.UI.Refresh()
    end
  end)
  rows[index] = row
  return row
end

function RaidGate.UI.Refresh()
  if not RaidGateFrame or not RaidGateFrame:IsShown() then
    return
  end
  if RaidGate.SyncGroup then
    RaidGate.SyncGroup()
  end
  local fight, elapsed = nil, 0
  if RaidGate.Meter and RaidGate.Meter.Display then
    fight, elapsed = RaidGate.Meter.Display()
  end
  local list = {}
  for key, player in pairs(RaidGate.players) do
    local role, automatic = RaidGate.EffectiveRole(key, fight)
    local include = filter == "all"
      or (filter == "damage" and role == "dps")
      or (filter == "healers" and role == "healer")
      or (filter == "tanks" and role == "tank")
    if include then
      local stats = fight and fight.players and fight.players[key]
      list[#list + 1] = {
        key = key,
        name = player.name or key,
        class = player.class,
        role = role,
        auto = automatic,
        gs = player.known and (player.gearScore or 0) or -1,
        tier = player.known and (player.gearTier or "") or "",
        dps = stats and rate(stats.damage, elapsed) or -1,
        hps = stats and rate(stats.healing, elapsed) or -1,
        tps = stats and rate(stats.damageTaken, elapsed) or -1,
        known = player.known and true or false,
      }
    end
  end
  table.sort(list, function(left, right)
    local leftValue, rightValue
    if filter == "damage" then
      leftValue, rightValue = left.dps, right.dps
    elseif filter == "healers" then
      leftValue, rightValue = left.hps, right.hps
    elseif filter == "tanks" then
      leftValue, rightValue = left.tps, right.tps
    else
      leftValue, rightValue = left.gs, right.gs
    end
    if leftValue ~= rightValue then
      return leftValue > rightValue
    end
    if left.name ~= right.name then
      return left.name < right.name
    end
    return left.key < right.key
  end)

  for index = 1, #list do
    local entry = list[index]
    local row = ensureRow(index)
    row.playerKey = entry.key
    row:Show()
    local nameRed, nameGreen, nameBlue = classColor(entry.class)
    row.texts.name:SetText(entry.name)
    row.texts.name:SetTextColor(nameRed, nameGreen, nameBlue)
    row.texts.role:SetText(entry.role or "")
    if entry.auto then
      row.texts.role:SetTextColor(0.6, 0.6, 0.6)
    else
      row.texts.role:SetTextColor(1, 1, 1)
    end
    row.texts.gs:SetText(formatNumber(entry.gs))
    row.texts.gs:SetTextColor(1, 1, 1)
    local tierColor = TIER_COLOR[entry.tier] or { 1, 1, 1 }
    row.texts.gear:SetText(entry.tier or "")
    row.texts.gear:SetTextColor(tierColor[1], tierColor[2], tierColor[3])
    row.texts.dps:SetText(formatNumber(entry.dps))
    row.texts.dps:SetTextColor(1, 1, 1)
    row.texts.heal:SetText(formatNumber(entry.hps))
    row.texts.heal:SetTextColor(1, 1, 1)
    row.texts.tank:SetText(formatNumber(entry.tps))
    row.texts.tank:SetTextColor(1, 1, 1)
    if entry.known and entry.tier ~= "" then
      row.texts.invite:SetText("gear " .. entry.tier)
      row.texts.invite:SetTextColor(tierColor[1], tierColor[2], tierColor[3])
    else
      row.texts.invite:SetText("no gear")
      row.texts.invite:SetTextColor(0.62, 0.62, 0.62)
    end
  end
  for index = #list + 1, #rows do
    rows[index].playerKey = nil
    rows[index]:Hide()
  end
  if emptyText then
    if #list == 0 then
      emptyText:Show()
    else
      emptyText:Hide()
    end
  end
  local height = #list * 18
  if height < 1 then
    height = 1
  end
  if scrollChild then
    scrollChild:SetHeight(height)
  end
  if scroll and scrollBar and scroll.GetHeight then
    local range = height - scroll:GetHeight()
    if range < 0 then
      range = 0
    end
    if scrollBar.maxRange ~= range then
      scrollBar.maxRange = range
      scrollBar:SetMinMaxValues(0, range)
    end
    local current = scroll:GetVerticalScroll()
    if current > range then
      scroll:SetVerticalScroll(range)
      scrollBar:SetValue(range)
    end
  end
  paintFilters()
end

local function setFilter(id)
  filter = id
  if scroll and scroll.SetVerticalScroll then
    scroll:SetVerticalScroll(0)
  end
  if scrollBar and scrollBar.SetValue then
    scrollBar.maxRange = nil
    scrollBar:SetValue(0)
  end
  RaidGate.UI.Refresh()
end

function RaidGate.UI.Restore()
  local frame = RaidGateFrame
  if not frame then
    return
  end
  local pos = RaidGate.framePos or {}
  local point = POINTS[pos.point] and pos.point or "CENTER"
  local relPoint = POINTS[pos.relPoint] and pos.relPoint or point
  frame:ClearAllPoints()
  frame:SetPoint(point, UIParent, relPoint, pos.x or 0, pos.y or 0)
end

function RaidGate.UI.Show()
  if RaidGateFrame and RaidGateFrame.Show then
    RaidGateFrame:Show()
  end
end

function RaidGate.UI.Toggle()
  if not RaidGateFrame then
    return
  end
  if RaidGateFrame:IsShown() then
    RaidGateFrame:Hide()
  else
    RaidGateFrame:Show()
  end
end

local function createMain()
  local frame
  local ok, created = pcall(CreateFrame, "Frame", "RaidGateFrame", UIParent, "BackdropTemplate")
  if ok and created then
    frame = created
  else
    frame = CreateFrame("Frame", "RaidGateFrame", UIParent)
  end
  frame:SetSize(548, 420)
  frame:SetFrameStrata("MEDIUM")
  frame:SetMovable(true)
  frame:SetClampedToScreen(true)
  frame:EnableMouse(true)
  frame:SetPoint("CENTER", UIParent, "CENTER", 0, 0)
  frame:Hide()
  if frame.SetBackdrop then
    pcall(frame.SetBackdrop, frame, {
      bgFile = "Interface\\DialogFrame\\UI-DialogBox-Background",
      edgeFile = "Interface\\Tooltips\\UI-Tooltip-Border",
      tile = true,
      tileSize = 16,
      edgeSize = 16,
      insets = { left = 4, right = 4, top = 4, bottom = 4 },
    })
    if frame.SetBackdropColor then
      pcall(frame.SetBackdropColor, frame, 0.05, 0.05, 0.05, 0.95)
    end
  end
  local background = frame:CreateTexture(nil, "BACKGROUND")
  background:SetPoint("TOPLEFT", 4, -4)
  background:SetPoint("BOTTOMRIGHT", -4, 4)
  paintTexture(background, 0.05, 0.04, 0.03, 0.92)

  local titleBar = CreateFrame("Frame", nil, frame)
  titleBar:SetPoint("TOPLEFT", 8, -6)
  titleBar:SetPoint("TOPRIGHT", -28, -6)
  titleBar:SetHeight(22)
  titleBar:EnableMouse(true)
  if titleBar.RegisterForDrag then
    titleBar:RegisterForDrag("LeftButton")
  end
  titleBar:SetScript("OnDragStart", function()
    frame:StartMoving()
  end)
  titleBar:SetScript("OnDragStop", function()
    frame:StopMovingOrSizing()
    savePosition(frame)
  end)
  titleText = titleBar:CreateFontString(nil, "OVERLAY", "GameFontNormal")
  titleText:SetPoint("LEFT", titleBar, "LEFT", 4, 0)
  titleText:SetTextColor(0.78, 0.61, 0.43)

  local closeOk, closeButton = pcall(CreateFrame, "Button", nil, frame, "UIPanelCloseButton")
  if not closeOk or not closeButton then
    closeButton = CreateFrame("Button", nil, frame)
    closeButton:SetSize(20, 20)
    closeButton:SetPoint("TOPRIGHT", -6, -6)
    local closeText = closeButton:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
    closeText:SetPoint("CENTER")
    closeText:SetText("X")
    closeButton:SetScript("OnClick", function()
      frame:Hide()
    end)
  else
    closeButton:SetPoint("TOPRIGHT", 2, 2)
  end

  local x = 10
  for index = 1, #FILTERS do
    local spec = FILTERS[index]
    local button = CreateFrame("Button", nil, frame)
    button:SetSize(78, 20)
    button:SetPoint("TOPLEFT", frame, "TOPLEFT", x, -30)
    local buttonBg = button:CreateTexture(nil, "BACKGROUND")
    buttonBg:SetAllPoints()
    paintTexture(buttonBg, 0.16, 0.12, 0.08, 0.95)
    local label = button:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
    label:SetPoint("CENTER")
    label:SetText(spec.text)
    button.label = label
    button.filterId = spec.id
    button:SetScript("OnClick", function()
      setFilter(spec.id)
    end)
    filterButtons[#filterButtons + 1] = button
    x = x + 84
  end

  local header = CreateFrame("Frame", nil, frame)
  header:SetPoint("TOPLEFT", 12, -54)
  header:SetPoint("TOPRIGHT", -24, -54)
  header:SetHeight(16)
  for index = 1, #COLS do
    local col = COLS[index]
    local text = header:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
    text:SetPoint("LEFT", header, "LEFT", col.x, 0)
    text:SetWidth(col.width)
    text:SetJustifyH(justify(col.key))
    text:SetText(col.text)
    text:SetTextColor(0.9, 0.8, 0.5)
  end

  scroll = CreateFrame("ScrollFrame", nil, frame)
  scroll:SetPoint("TOPLEFT", 12, -72)
  scroll:SetPoint("BOTTOMRIGHT", -24, 12)
  scroll:EnableMouseWheel(true)
  scrollChild = CreateFrame("Frame", nil, scroll)
  scrollChild:SetSize(500, 1)
  scroll:SetScrollChild(scrollChild)
  scroll:SetScript("OnSizeChanged", function(self)
    scrollChild:SetWidth(self:GetWidth() or 500)
  end)
  scroll:SetScript("OnMouseWheel", function(self, delta)
    local step = 54
    local maxScroll = 0
    if self.GetVerticalScrollRange then
      maxScroll = self:GetVerticalScrollRange() or 0
    end
    local nextPos = (self:GetVerticalScroll() or 0) - (delta or 0) * step
    if nextPos < 0 then
      nextPos = 0
    end
    if nextPos > maxScroll then
      nextPos = maxScroll
    end
    self:SetVerticalScroll(nextPos)
    if scrollBar then
      scrollBar:SetValue(nextPos)
    end
  end)

  emptyText = scroll:CreateFontString(nil, "OVERLAY", "GameFontHighlightSmall")
  emptyText:SetPoint("TOP", scroll, "TOP", 0, -8)
  emptyText:SetText("No players")
  emptyText:Hide()

  scrollBar = CreateFrame("Slider", nil, frame)
  scrollBar:SetOrientation("VERTICAL")
  scrollBar:SetPoint("TOPRIGHT", -8, -72)
  scrollBar:SetPoint("BOTTOMRIGHT", -8, 12)
  scrollBar:SetWidth(12)
  scrollBar:SetMinMaxValues(0, 0)
  scrollBar:SetValue(0)
  local thumb = scrollBar:CreateTexture(nil, "OVERLAY")
  thumb:SetSize(12, 28)
  paintTexture(thumb, 0.78, 0.62, 0.32, 0.95)
  scrollBar:SetThumbTexture(thumb)
  scrollBar:SetScript("OnValueChanged", function(_, value)
    scroll:SetVerticalScroll(value or 0)
  end)

  frame:SetScript("OnShow", function()
    RaidGate.UI.UpdateTitle()
    RaidGate.UI.Refresh()
  end)

  -- UISpecialFrames closes this frame on Escape.
  UISpecialFrames = UISpecialFrames or {}
  local listed = false
  for index = 1, #UISpecialFrames do
    if UISpecialFrames[index] == "RaidGateFrame" then
      listed = true
      break
    end
  end
  if not listed then
    UISpecialFrames[#UISpecialFrames + 1] = "RaidGateFrame"
  end
  RaidGateFrame = frame
  return frame
end

function RaidGate.UI.Init()
  if RaidGateFrame then
    return
  end
  createMain()
  RaidGate.UI.UpdateTitle()
  paintFilters()
end

RaidGate.UI.Init()
