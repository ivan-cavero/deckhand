--! Deckhand Bridge: the panel you open with /deckhand.
--!
--! One place for all fifteen slots. Dropping happens here: an action bar hands the
--! spell, item or macro over as the cursor's payload, which an ordinary frame is
--! allowed to read. Pressing the deck keys never goes through this panel; the hidden
--! secure buttons in Core.lua do that.

local Bridge = _G.DeckhandBridgeAPI

local TILE = 40
local GAP = 5
local PANEL_W = 5 * TILE + 4 * GAP + 48
local PANEL_H = 336

local function makeTile(p, i, column, row)
    local b = CreateFrame("Button", nil, p)
    b:SetSize(TILE, TILE)
    b:SetPoint("TOPLEFT", p, "TOPLEFT", 24 + column * (TILE + GAP), -104 - row * (TILE + GAP))

    local border = b:CreateTexture(nil, "BACKGROUND")
    border:SetAllPoints(b)
    border:SetColorTexture(0.06, 0.06, 0.07, 1)

    b.icon = b:CreateTexture(nil, "ARTWORK")
    b.icon:SetPoint("TOPLEFT", 2, -2)
    b.icon:SetPoint("BOTTOMRIGHT", -2, 2)
    b.icon:SetTexCoord(0.08, 0.92, 0.08, 0.92)

    local gloss = b:CreateTexture(nil, "OVERLAY")
    gloss:SetPoint("TOPLEFT", 2, -2)
    gloss:SetPoint("TOPRIGHT", -2, -2)
    gloss:SetHeight(7)
    gloss:SetColorTexture(1, 1, 1, 0.10)

    b.index = b:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    b.index:SetPoint("TOPLEFT", 3, -2)
    b.index:SetText(tostring(i))
    b.index:SetTextColor(1, 0.82, 0.25)
    b.index:SetShadowColor(0, 0, 0, 1)

    b.name = b:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    b.name:SetPoint("BOTTOMLEFT", 3, 2)
    b.name:SetPoint("BOTTOMRIGHT", -3, 2)
    b.name:SetJustifyH("LEFT")
    b.name:SetTextColor(1, 1, 1)
    b.name:SetShadowColor(0, 0, 0, 1)
    b.name:SetShadowOffset(1, -1)
    b.name:SetWordWrap(false)

    b.empty = b:CreateFontString(nil, "OVERLAY", "GameFontHighlightCenter")
    b.empty:SetAllPoints(b)
    b.empty:SetText("+")
    b.empty:SetTextColor(1, 1, 1, 0.25)

    local hl = b:CreateTexture(nil, "HIGHLIGHT")
    hl:SetAllPoints(b)
    hl:SetColorTexture(1, 0.82, 0.25, 0.20)

    local function take()
        if InCombatLockdown() then
            Bridge.toast("Deckhand: a slot cannot be changed in combat.")
            return
        end
        local thing = Bridge.cursorThing()
        if not Bridge.replayable(thing) then
            if thing then
                Bridge.toast("Deckhand: " .. Bridge.describe(thing) .. " cannot be pressed from the deck.")
            else
                Bridge.toast("Deckhand: drag a spell, item or macro here first.")
            end
            return
        end
        Bridge.store(i, thing)
        Bridge.toast("Deckhand: " .. Bridge.describe(thing) .. " on slot " .. i .. ".")
        ClearCursor()
    end

    -- A drop arrives as OnReceiveDrag, not as a click, and that is the one event the
    -- game lets an addon read for a spell, item or macro held by the cursor.
    b:SetScript("OnReceiveDrag", take)
    b:SetScript("OnMouseUp", function(_, button)
        if button ~= "RightButton" then return end
        if InCombatLockdown() then
            Bridge.toast("Deckhand: a slot cannot be changed in combat.")
            return
        end
        if Bridge.slot(i) then
            Bridge.store(i, nil)
            Bridge.toast("Deckhand: slot " .. i .. " is empty again.")
        end
    end)

    b:SetScript("OnEnter", function(self)
        local slot = Bridge.slot(i)
        GameTooltip:SetOwner(self, "ANCHOR_RIGHT")
        if slot then
            GameTooltip:SetText(slot.name or "?", 1, 1, 1, 1, true)
            GameTooltip:AddLine("Deck key " .. i .. ": " .. Bridge.bindingLabel(i), 1, 0.82, 0.25)
            if slot.body and #slot.body > 0 then
                local body = slot.body:gsub("|", "||")
                GameTooltip:AddLine(body:sub(1, 300), 0.6, 0.6, 0.6, true)
            end
            GameTooltip:AddLine("Right-click to clear", 0.5, 0.5, 0.5)
        else
            GameTooltip:SetText("Deck key " .. i)
            GameTooltip:AddLine("Drag a spell, item or macro from an action bar here.", 0.6, 0.6, 0.6, true)
            GameTooltip:AddLine(Bridge.bindingLabel(i), 1, 0.82, 0.25)
        end
        GameTooltip:Show()
    end)
    b:SetScript("OnLeave", function()
        GameTooltip:Hide()
    end)

    return b
end

local DEFAULT_HINT = "Drag a spell, item or macro from an action bar onto a slot. "
    .. "Deck keys press it in game; Studio reads the slots and builds the profile."

function Bridge.buildPanel()
    if Bridge.panel then return Bridge.panel end
    local p = CreateFrame("Frame", "DeckhandBridgePanel", UIParent, "BasicFrameTemplateWithInset")
    p:SetSize(PANEL_W, PANEL_H)
    p:SetPoint("CENTER")
    p:SetFrameStrata("DIALOG")
    p:SetMovable(true)
    p:EnableMouse(true)
    p:RegisterForDrag("LeftButton")
    p:SetScript("OnDragStart", p.StartMoving)
    p:SetScript("OnDragStop", p.StopMovingOrSizing)
    p.TitleText:SetText("Deckhand Bridge")

    local hint = p:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    hint:SetPoint("TOPLEFT", p, "TOPLEFT", 24, -30)
    hint:SetPoint("TOPRIGHT", p, "TOPRIGHT", -24, -30)
    hint:SetJustifyH("LEFT")
    hint:SetText(DEFAULT_HINT)
    p.hint = hint

    p.tiles = {}
    for i = 1, Bridge.SLOTS do
        p.tiles[i] = makeTile(p, i, (i - 1) % 5, math.floor((i - 1) / 5))
    end

    local close = CreateFrame("Button", nil, p, "UIPanelButtonTemplate")
    close:SetSize(96, 24)
    close:SetPoint("BOTTOMRIGHT", p, "BOTTOMRIGHT", -24, 16)
    close:SetText("Close")
    close:SetScript("OnClick", function() p:Hide() end)

    local sync = CreateFrame("Button", nil, p, "UIPanelButtonTemplate")
    sync:SetSize(170, 24)
    sync:SetPoint("LEFT", p, "LEFT", 24, 0)
    sync:SetPoint("BOTTOM", p, "BOTTOM", 0, 16)
    sync:SetText("Re-apply deck keys")
    sync:SetScript("OnClick", function()
        Bridge.registerBindings()
        Bridge.onChanged()
        Bridge.say("deck keys re-applied.")
    end)

    local keys = p:CreateFontString(nil, "OVERLAY", "GameFontNormalSmall")
    keys:SetPoint("BOTTOMLEFT", p, "BOTTOMLEFT", 24, 46)
    keys:SetPoint("BOTTOMRIGHT", p, "BOTTOMRIGHT", -24, 46)
    keys:SetJustifyH("LEFT")
    keys:SetTextColor(0.7, 0.68, 0.62)
    keys:SetText("Keys: Ctrl+Alt+F1..F12, then Ctrl+Shift+F1..F3")
    p.keys = keys

    p:Hide()
    Bridge.panel = p
    return p
end

function Bridge.refresh()
    local p = Bridge.panel
    if not p then return end
    for i = 1, Bridge.SLOTS do
        local tile = p.tiles[i]
        local slot = Bridge.slot(i)
        tile.icon:SetShown(slot ~= nil)
        if slot then
            tile.icon:SetTexture(slot.icon or "Interface\\ICONS\\INV_Misc_QuestionMark")
            tile.name:SetText(slot.label or slot.name or "")
        else
            tile.name:SetText("")
        end
        tile.empty:SetShown(slot == nil)
    end
    local taken = Bridge.conflicts()
    local conflicts = 0
    for _ in pairs(taken) do conflicts = conflicts + 1 end
    if conflicts > 0 then
        p.hint:SetText(("Deckhand: %d of the 15 keys belong to another action, so those slots do not "
            .. "reach the game. Free them in Key Bindings, then press Re-apply deck keys."):format(conflicts))
        p.hint:SetTextColor(1, 0.55, 0.35)
    else
        p.hint:SetText(DEFAULT_HINT)
        p.hint:SetTextColor(1, 1, 1)
    end
end

-- Core calls this after any slot changes; the panel is this file's business.
function Bridge.onChanged()
    Bridge.refresh()
end

function Bridge.toggle()
    local p = Bridge.buildPanel()
    if p:IsShown() then
        p:Hide()
    else
        p:Show()
        Bridge.refresh()
    end
end
