--! Deckhand Bridge: the key bindings that make the deck press the slots.
--!
--! One combination per slot, bound to CLICK DeckhandSlotN:LeftButton. The binding is
--! a hardware event, so the secure button runs inside it and nothing is tainted.
--! The keys are the addon's own: Ctrl+Alt+F1..F12 and Ctrl+Shift+F1..F3, the same
--! pairs Deckhand Studio writes into the profile.

local Bridge = _G.DeckhandBridgeAPI

local function wantedAction(i)
    return "CLICK " .. Bridge.buttonName(i) .. ":LeftButton"
end

-- GetBindingAction is called without checkOverride on purpose: our bindings are normal
-- ones, while an override (a vehicle bar, a dragon ride) is temporary and must not look
-- like a conflict.

-- Are the fifteen combinations still ours? A key the player rebound on purpose shows
-- as false, and the panel says so instead of quietly taking it back.
function Bridge.bindingsIntact()
    for i = 1, Bridge.SLOTS do
        if GetBindingAction(Bridge.binding(i)) ~= wantedAction(i) then
            return false
        end
    end
    return true
end

-- Keys bound to something else would never reach the buttons. Report them so the panel
-- can say which, instead of the player wondering why a key does nothing.
function Bridge.conflicts()
    local taken = {}
    for i = 1, Bridge.SLOTS do
        local action = GetBindingAction(Bridge.binding(i))
        if action ~= "" and action ~= wantedAction(i) then
            taken[i] = action
        end
    end
    return taken
end

-- Binds every combination that is free (or already ours). A key the player has bound
-- to something else is left alone and shows up as a conflict, because silently
-- stealing it would break whichever action they chose.
function Bridge.registerBindings()
    if InCombatLockdown() then
        Bridge.toast("Deckhand: deck keys can only be applied out of combat.")
        return false
    end
    local changed = false
    for i = 1, Bridge.SLOTS do
        local key = Bridge.binding(i)
        local action = GetBindingAction(key, true)
        if action == "" or action == wantedAction(i) then
            if action ~= wantedAction(i) then
                SetBindingClick(key, Bridge.buttonName(i), "LeftButton")
                changed = true
            end
        end
    end
    if changed then
        -- Account-wide, so every character on the client gets the same deck keys.
        SaveBindings(1)
    end
    return true
end

-- Release only what is still ours; another addon's or the player's own bindings stay.
function Bridge.clearBindings()
    if InCombatLockdown() then
        Bridge.toast("Deckhand: bindings cannot change in combat.")
        return false
    end
    local changed = false
    for i = 1, Bridge.SLOTS do
        local key = Bridge.binding(i)
        if GetBindingAction(key) == wantedAction(i) then
            SetBinding(key, "")
            changed = true
        end
    end
    if changed then
        SaveBindings(1)
    end
    return true
end
