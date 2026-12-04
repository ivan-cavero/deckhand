--! Deckhand Bridge: slash commands and the addon compartment entry.

local Bridge = _G.DeckhandBridgeAPI

SLASH_DECKHAND1 = "/deckhand"
SLASH_DECKHAND2 = "/dbridge"
SlashCmdList["DECKHAND"] = function(message)
    local cmd = (message:match("^(%S*)") or ""):lower()
    if cmd == "" or cmd == "show" then
        Bridge.toggle()
    elseif cmd == "keys" then
        for i = 1, Bridge.SLOTS do
            local s = Bridge.slot(i)
            Bridge.say(("%2d  %-10s  %s"):format(i, s and (s.label or s.name or "?") or "(empty)", Bridge.bindingLabel(i)))
        end
    elseif cmd == "rebind" then
        if Bridge.registerBindings() then
            Bridge.refresh()
            Bridge.say("deck keys re-applied.")
        end
    elseif cmd == "unbind" then
        Bridge.clearBindings()
        Bridge.refresh()
        Bridge.say("deck keys released. /deckhand rebind to take them back.")
    elseif cmd == "clear" or cmd == "reset" then
        if InCombatLockdown() then
            Bridge.toast("Deckhand: cannot clear slots in combat.")
        else
            for i = 1, Bridge.SLOTS do Bridge.store(i, nil) end
            Bridge.say("every slot is empty.")
        end
    elseif cmd == "status" then
        local filled = 0
        for i = 1, Bridge.SLOTS do
            if Bridge.slot(i) then filled = filled + 1 end
        end
        local taken = Bridge.conflicts()
        local count = 0
        for _ in pairs(taken) do count = count + 1 end
        Bridge.say(("%s, %d of 15 slots filled, %d key conflict(s)."):format(
            Bridge.bindingsIntact() and "bound" or "not fully bound", filled, count))
        for i, action in pairs(taken) do
            Bridge.say(("%s is used by %s."):format(Bridge.bindingLabel(i), action))
        end
    else
        Bridge.say("/deckhand | /deckhand keys | /deckhand rebind | "
            .. "/deckhand unbind | /deckhand clear | /deckhand status")
    end
end

-- The addon compartment entry named by AddonCompartmentFunc in the .toc file.
function DeckhandBridge_OnCompartmentClick()
    Bridge.toggle()
end
