--! Runs the addon against the stand-in client and checks what it does, without a game.
--!
--! The client is a Lua 5.4 interpreter that runs client.lua, loads the addon in the
--! order the .toc names, and then the calls in this file. It needs no project build.
--!
--!     cargo run -p streamdock-ui --bin studio -- --addon-tests
--!
--! exits non-zero when anything below fails.

local M = _G.__MOCK
for k in pairs(_G) do M.globalsBefore[k] = true end

local function loadAddon(name)
    local chunk, err = load(_G["__SRC_" .. name], name)
    if not chunk then error(name .. ": " .. tostring(err), 0) end
    local ok, runErr = pcall(chunk)
    if not ok then error(name .. ": " .. tostring(runErr), 0) end
end

-- What the client has already loaded from the previous session.
_G.DeckhandBridgeDB = {
    version = 1,
    slots = {
        slot2 = { kind = "spell", id = 772, name = "Rend", icon = 132155, spellID = 772, label = "Rend" },
    },
    updated = 1764700000,
    interface = 16001,
}

for _, f in ipairs({ "Core.lua", "Bindings.lua", "UI.lua", "Slash.lua", "Compat.lua" }) do
    loadAddon(f)
end

local Bridge = _G.DeckhandBridgeAPI
assert(Bridge, "the API table is not shared between the addon's files")
Bridge:Fire("ADDON_LOADED", "DeckhandBridge")
Bridge:Fire("PLAYER_LOGIN")

local results = {}
local function check(name, cond, detail)
    table.insert(results, { name = name, ok = cond and true or false, detail = detail or "" })
end

local function slotButton(i) return _G["DeckhandSlot" .. i] end

-- The hidden buttons the bindings click.
check("fifteen secure buttons exist", (function()
    for i = 1, 15 do
        local b = slotButton(i)
        if not b or not b.secure then return false end
    end
    return true
end)())
check("secure buttons take both click directions", (function()
    for i = 1, 15 do
        local c = slotButton(i).clicks
        if not c or #c ~= 2 or c[1] ~= "AnyDown" or c[2] ~= "AnyUp" then return false end
    end
    return true
end)())
check("secure buttons never take the mouse", slotButton(1).clickEnabled == false)
check("the addon frame does not shadow the addon's own name", rawget(_G, "DeckhandBridge") == nil)

-- A slot saved last session was already on the button when the addon loaded.
check("a saved slot arms its button when the addon loads",
    slotButton(2).attrs.type == "spell" and slotButton(2).attrs.spell == 772,
    "type=" .. tostring(slotButton(2).attrs.type) .. " spell=" .. tostring(slotButton(2).attrs.spell))

local panel = Bridge.buildPanel()

-- Dropping a spell from the action bar.
M.cursor = { "spell", 12, "spell", 133 }
panel.tiles[1]:Fire("OnReceiveDrag")
check("a spell drop is stored", DeckhandBridgeDB.slots.slot1 and DeckhandBridgeDB.slots.slot1.kind == "spell")
check("a spell drop keeps name and icon",
    DeckhandBridgeDB.slots.slot1.name == "Fireball" and DeckhandBridgeDB.slots.slot1.icon == 135812)
check("a spell drop arms the button",
    slotButton(1).attrs.type == "spell" and slotButton(1).attrs.spell == 133)
check("the drop clears the cursor", M.cursor == nil)

-- Dropping a macro: it keeps its own icon, which is a texture fileID, not a spell id.
M.cursor = { "macro", 3 }
panel.tiles[3]:Fire("OnReceiveDrag")
local macroSlot = DeckhandBridgeDB.slots.slot3
check("a macro drop is stored", macroSlot and macroSlot.kind == "macro" and macroSlot.id == 3)
check("a macro keeps its own icon", macroSlot.icon == 134400, "icon=" .. tostring(macroSlot.icon))
check("a macro drop arms the button",
    slotButton(3).attrs.type == "macro" and slotButton(3).attrs.macro == 3)

-- Dropping an item.
M.cursor = { "item", 5, "|cff9d9d9d|Hitem:5|h[Healthstone]|h|r" }
panel.tiles[4]:Fire("OnReceiveDrag")
check("an item drop keeps name and icon",
    DeckhandBridgeDB.slots.slot4 and DeckhandBridgeDB.slots.slot4.kind == "item" and
    DeckhandBridgeDB.slots.slot4.name == "Healthstone" and DeckhandBridgeDB.slots.slot4.icon == 134400)
check("an item drop arms the button with the item:ID string",
    slotButton(4).attrs.type == "item" and slotButton(4).attrs.item == "item:5",
    "item=" .. tostring(slotButton(4).attrs.item))

-- A /use macro resolves the item it uses.
M.cursor = { "macro", 4 }
panel.tiles[5]:Fire("OnReceiveDrag")
check("a use-macro records the item it uses", DeckhandBridgeDB.slots.slot5.itemID == 5,
    "itemID=" .. tostring(DeckhandBridgeDB.slots.slot5 and DeckhandBridgeDB.slots.slot5.itemID))

-- Clearing a slot.
panel.tiles[4]:Fire("OnMouseUp", "RightButton")
check("a right click clears the slot", DeckhandBridgeDB.slots.slot4 == nil)
check("a cleared slot disarms its button", slotButton(4).attrs.type == nil)

-- Bindings: the player already uses F2 for something.
M.bindings = { ["CTRL-ALT-F2"] = "SPELL Rend" }
Bridge.registerBindings()
check("a free key is bound to our button", M.bindings["CTRL-ALT-F1"] == "CLICK DeckhandSlot1:LeftButton")
check("a key the player owns is left alone", M.bindings["CTRL-ALT-F2"] == "SPELL Rend",
    "F2=" .. tostring(M.bindings["CTRL-ALT-F2"]))
check("the last slots use the second modifier",
    M.bindings["CTRL-SHIFT-F3"] == "CLICK DeckhandSlot15:LeftButton")
check("bindings are saved account wide", M.savedWhich == 1, "which=" .. tostring(M.savedWhich))
check("bindings are only saved when they change", M.saves == 2, "saves=" .. tostring(M.saves))

check("a conflict is reported", Bridge.conflicts()[2] == "SPELL Rend")
check("bindings are not intact while a key is taken", Bridge.bindingsIntact() == false)

Bridge.toggle()
check("the panel warns about the conflict",
    panel.hint.text:find("another action", 1, true) ~= nil, panel.hint.text)

-- Slash commands.
local beforeStatus = #M.chat
SlashCmdList["DECKHAND"]("status")
local status = table.concat(M.chat, "\n")
check("status gives the filled count", status:find("4 of 15 slots", 1, true) ~= nil)
check("status names the taken key", status:find("CTRL + ALT + F2", 1, true) ~= nil)
local beforeKeys = #M.chat
SlashCmdList["DECKHAND"]("keys")
check("keys lists fifteen rows", #M.chat - beforeKeys >= 15)
SlashCmdList["DECKHAND"]("unbind")
check("unbind releases only our keys",
    M.bindings["CTRL-ALT-F1"] == "" and M.bindings["CTRL-ALT-F2"] == "SPELL Rend",
    "F1=" .. tostring(M.bindings["CTRL-ALT-F1"]) .. " F2=" .. tostring(M.bindings["CTRL-ALT-F2"]))

-- In combat nothing may change.
M.combat = true
M.cursor = { "spell", 12, "spell", 133 }
panel.tiles[6]:Fire("OnReceiveDrag")
check("a drop in combat is refused", DeckhandBridgeDB.slots.slot6 == nil)
check("a drop in combat says why", (function()
    for _, t in ipairs(M.toasts) do
        if t:find("combat", 1, true) then return true end
    end
    return false
end)())
check("binding in combat is refused", Bridge.registerBindings() == false)
M.combat = false

SlashCmdList["DECKHAND"]("clear")
local filled = 0
for i = 1, 15 do
    if Bridge.slot(i) then filled = filled + 1 end
end
check("clear empties every slot", filled == 0, "filled=" .. tostring(filled))
check("clear disarms every button", slotButton(1).attrs.type == nil)

-- What the game writes for Deckhand Studio to read.
DeckhandBridgeDB.slots.slot1 = {
    kind = "spell", id = 133, name = "Fireball", icon = 135812, label = "Fireball", spellID = 133,
}
DeckhandBridgeDB.slots.slot7 = {
    kind = "macro", id = 3, name = "Pull", icon = 134400, body = "/cast Charge", label = "Pull",
}
DeckhandBridgeDB.slots.slot8 = {
    kind = "item", id = 5, name = "Healthstone", icon = 134400, label = "Healthst", itemID = 5,
}
DeckhandBridgeDB.updated = GetServerTime()
DeckhandBridgeDB.interface = select(4, GetBuildInfo())
M.savedFile = "DeckhandBridgeDB = " .. M.serialize(DeckhandBridgeDB)

-- A misfire is only reported, not raised, so the simulator keeps going.
M.unexpectedGlobals = {}
for k in pairs(_G) do
    if not M.globalsBefore[k] then table.insert(M.unexpectedGlobals, k) end
end

return { results = results, savedFile = M.savedFile, toasts = M.toasts, errors = M.errors }
