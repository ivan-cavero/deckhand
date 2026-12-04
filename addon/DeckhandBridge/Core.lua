--! Deckhand Bridge: the deck's 15 keys as in-game action buttons.
--!
--! The deck sends Ctrl+Alt+F1..F12, then Ctrl+Shift+F1..F3, when a key goes down.
--! Each combination is bound to a hidden secure button with SetBindingClick, so the
--! cast happens inside a hardware event, from secure code: spells, items, macros and
--! cast sequences all work.
--!
--! The visible panel is an ordinary frame. Dragging a spell onto it only records what
--! it is; the secure buttons do the casting and are never on screen.
--!
--! What you drop is kept in DeckhandBridgeDB. Deckhand Studio reads it from
--! WTF\SavedVariables and builds a profile from it. The game writes that file on
--! /reload or logout, never before.

local ADDON = "DeckhandBridge"
-- The frame is not called DeckhandBridge: that global name belongs to the addon's
-- namespace table in this client, and a frame would shadow it for other addons.
local Bridge = CreateFrame("Frame", "DeckhandBridgeFrame", UIParent)
-- Named frames get a global. Every other file of this addon uses this one table, so
-- nothing depends on the order the client loads the files in.
_G.DeckhandBridgeAPI = Bridge

Bridge.SLOTS = 15
Bridge.KEY_SPACE = 12
Bridge.secure = {}

local db

local function state()
    if not db then
        db = _G.DeckhandBridgeDB
        if not db then
            db = {}
            _G.DeckhandBridgeDB = db
        end
        db.version = db.version or 1
        db.slots = db.slots or {}
    end
    return db
end

function Bridge.slot(i)
    return state().slots["slot" .. i]
end

-- Slots 1..12 use Ctrl+Alt+F1..F12. The game has no F13-F24, so the last three use
-- Ctrl+Shift+F1..F3. The Studio side uses the same pairs.
function Bridge.binding(i)
    if i <= Bridge.KEY_SPACE then
        return "CTRL-ALT-F" .. i
    end
    return "CTRL-SHIFT-F" .. (i - Bridge.KEY_SPACE)
end

function Bridge.bindingLabel(i)
    return (Bridge.binding(i):gsub("%-", " + "))
end

function Bridge.buttonName(i)
    return "DeckhandSlot" .. i
end

function Bridge.toast(text)
    if UIErrorsFrame then
        UIErrorsFrame:AddMessage(text, 1.0, 0.82, 0.25, 1.0)
    end
end

function Bridge.say(text)
    DEFAULT_CHAT_FRAME:AddMessage("|cffffd770Deckhand|r " .. text)
end

---------------------------------------------------------------------------
-- What the cursor is holding
---------------------------------------------------------------------------

-- GetCursorInfo returns a different shape per kind:
--   item   -> id, link
--   spell  -> spellbook index, BOOKTYPE_SPELL, spellID, baseSpellID
--   macro  -> macro index
-- so only the first value is common ground.

local function spellTexture(spellID)
    if not spellID then return nil end
    return C_Spell.GetSpellTexture(spellID)
end

local function spellName(spellID)
    if not spellID then return nil end
    return C_Spell.GetSpellName(spellID)
end

local function itemTexture(itemID)
    if not itemID then return nil end
    return select(5, C_Item.GetItemInfoInstant(itemID))
end

-- A macro's icon is a texture fileID of its own, not a spell id: the action bar shows
-- exactly that picture for a cast sequence or a /use macro.
local function macroThing(id)
    local name, icon, body = GetMacroInfo(id)
    if not name then return nil end
    local spell = GetMacroSpell(id)
    local itemName, itemLink = GetMacroItem(id)
    local itemID
    if itemLink then
        itemID = C_Item.GetItemInfoInstant(itemLink)
    elseif itemName then
        itemID = C_Item.GetItemInfoInstant(itemName)
    end
    return {
        kind = "macro",
        id = id,
        name = name,
        label = name:sub(1, 10),
        icon = icon,
        spellID = spell,
        itemID = itemID,
        body = body,
    }
end

function Bridge.cursorThing()
    local kind, first, second, third = GetCursorInfo()
    if not kind then return nil end
    if kind == "spell" then
        local id = third or first
        return {
            kind = "spell",
            id = id,
            name = spellName(id),
            icon = spellTexture(id),
            spellID = id,
        }
    elseif kind == "item" then
        return {
            kind = "item",
            id = first,
            name = C_Item.GetItemNameByID(first) or second,
            icon = itemTexture(first),
            itemID = first,
        }
    elseif kind == "macro" then
        return macroThing(first)
    end
    return { kind = kind }
end

function Bridge.replayable(thing)
    return thing ~= nil and (thing.kind == "spell" or thing.kind == "item" or thing.kind == "macro")
end

function Bridge.describe(thing)
    if thing.kind == "spell" then return "Spell: " .. (thing.name or "?") end
    if thing.kind == "item" then return "Item: " .. (thing.name or "?") end
    if thing.kind == "macro" then return "Macro: " .. (thing.name or "?") end
    return tostring(thing.kind)
end

---------------------------------------------------------------------------
-- Storing
---------------------------------------------------------------------------

-- The hidden button that casts a slot's thing. Attributes, not a script: the secure
-- template runs the protected action itself when the binding click lands.
function Bridge.attributes(i, thing)
    -- Secure attributes cannot be written in combat; the callers already refuse slot
    -- changes then, so this only guards against a stray call.
    if InCombatLockdown() then return end
    local button = Bridge.secure[i]
    if not button then return end
    button:SetAttribute("type", nil)
    button:SetAttribute("spell", nil)
    button:SetAttribute("item", nil)
    button:SetAttribute("macro", nil)
    if not thing then return end
    if thing.kind == "spell" then
        button:SetAttribute("type", "spell")
        button:SetAttribute("spell", thing.spellID or thing.id)
    elseif thing.kind == "item" then
        button:SetAttribute("type", "item")
        -- The item verb takes a macro string ("item:ID"), not a bare number: a
        -- numeric attribute does not use the item on current clients.
        button:SetAttribute("item", "item:" .. tostring(thing.itemID or thing.id))
    elseif thing.kind == "macro" then
        button:SetAttribute("type", "macro")
        button:SetAttribute("macro", thing.id)
    end
end

function Bridge.store(i, thing)
    local s = state()
    if Bridge.replayable(thing) then
        s.slots["slot" .. i] = {
            kind = thing.kind,
            id = thing.id,
            name = thing.name,
            icon = thing.icon,
            spellID = thing.spellID,
            itemID = thing.itemID,
            label = thing.label,
            body = thing.body,
        }
    else
        s.slots["slot" .. i] = nil
    end
    s.updated = GetServerTime()
    s.interface = select(4, GetBuildInfo())
    if Bridge.secure[i] then
        Bridge.attributes(i, thing)
    end
    Bridge.onChanged()
end

-- Files that load after this one replace these two; the defaults keep Core.lua usable
-- if it ever runs alone.
function Bridge.onChanged() end

function Bridge.registerBindings() end

-- Secure buttons are protected frames: they must exist before combat and may only be
-- moved or re-attributed outside it.
function Bridge.buildSecure()
    if InCombatLockdown() then return end
    for i = 1, Bridge.SLOTS do
        local button = Bridge.secure[i]
        if not button then
            button = CreateFrame("Button", Bridge.buttonName(i), UIParent, "SecureActionButtonTemplate")
            button:SetSize(1, 1)
            button:SetPoint("BOTTOMRIGHT", UIParent, "BOTTOMRIGHT", -1, 1)
            button:SetAlpha(0)
            -- The click never comes from the mouse, only from the binding, so the
            -- button must not sit under the cursor and steal it.
            button:SetMouseClickEnabled(false)
            button:SetMouseMotionEnabled(false)
            -- Since Dragonflight the client holds an addon's secure button to the
            -- player's "cast on key down" setting, so registering both directions
            -- makes the key work either way without firing twice.
            button:RegisterForClicks("AnyDown", "AnyUp")
            Bridge.secure[i] = button
        end
        Bridge.attributes(i, Bridge.slot(i))
    end
end

---------------------------------------------------------------------------
-- Lifecycle
---------------------------------------------------------------------------

Bridge:RegisterEvent("ADDON_LOADED")
Bridge:RegisterEvent("PLAYER_LOGIN")
Bridge:RegisterEvent("PLAYER_REGEN_ENABLED")

Bridge:SetScript("OnEvent", function(_, event, arg)
    if event == "ADDON_LOADED" and arg == ADDON then
        state()
        Bridge.buildSecure()
        Bridge.registerBindings()
    elseif event == "PLAYER_LOGIN" then
        state()
        Bridge.buildSecure()
        Bridge.registerBindings()
    elseif event == "PLAYER_REGEN_ENABLED" then
        Bridge.buildSecure()
    end
end)
