--! A stand-in for the parts of the client the addon touches: frames, the cursor,
--! key bindings and the spell, item and macro lookups. Lua so the addon runs unmodified.
--!
--! It is deliberately strict about the two things that differ from the docs: item
--! attributes take the "item:ID" string, and an item lookup rejects a bare name.

local M = { errors = {}, chat = {}, toasts = {}, globalsBefore = {} }
_G.__MOCK = M
M.bindings = {}
M.saves = 0
M.savedWhich = nil
M.cursor = nil
M.combat = false
M.bindClicks = {}
M.frameNames = {}

local function Widget(kind, name, parent)
    local f = {
        kind = kind, name = name, parent = parent, scripts = {}, shown = true,
        attrs = {}, points = {}, strata = nil, w = 0, h = 0, text = "",
        children = {}, alpha = 1, clickEnabled = true,
    }
    function f:SetSize(w, h) self.w, self.h = w, h end
    function f:SetWidth(w) self.w = w end
    function f:SetHeight(h) self.h = h end
    function f:GetWidth() return self.w end
    function f:GetHeight() return self.h end
    function f:GetLeft() return nil end
    function f:GetBottom() return nil end
    function f:GetTop() return nil end
    function f:GetRight() return nil end
    function f:SetPoint() end
    function f:ClearAllPoints() self.points = {} end
    function f:GetPoint() return nil end
    function f:SetAllPoints() end
    function f:SetScript(ev, fn) self.scripts[ev] = fn end
    function f:GetScript(ev) return self.scripts[ev] end
    function f:Fire(ev, ...)
        local s = self.scripts[ev]
        if s then return s(self, ...) end
        -- No script under that name: it is an event, and the client routes events
        -- through OnEvent with the frame, the event, then the payload.
        local onEvent = self.scripts.OnEvent
        if onEvent then return onEvent(self, ev, ...) end
        return nil
    end
    function f:Show() self.shown = true end
    function f:Hide() self.shown = false end
    function f:IsShown() return self.shown end
    function f:SetShown(v) self.shown = v and true or false end
    function f:SetAlpha(v) self.alpha = v end
    function f:GetAlpha() return self.alpha end
    function f:SetText(t) self.text = tostring(t) end
    function f:GetText() return self.text end
    function f:SetJustifyH() end
    function f:SetJustifyV() end
    function f:SetTextColor() end
    function f:SetShadowColor() end
    function f:SetShadowOffset() end
    function f:SetWordWrap() end
    function f:SetFont() end
    function f:SetTexture(t) self.texture = t end
    function f:GetTexture() return self.texture end
    function f:SetTexCoord() end
    function f:SetColorTexture() end
    function f:SetBlendMode() end
    function f:SetDrawLayer() end
    function f:SetVertexColor() end
    function f:SetAttribute(k, v) if v == nil then self.attrs[k] = nil else self.attrs[k] = v end end
    function f:GetAttribute(k) return self.attrs[k] end
    function f:SetMouseClickEnabled(v) self.clickEnabled = v end
    function f:SetMouseMotionEnabled() end
    function f:EnableMouse() end
    function f:RegisterForClicks(...) self.clicks = { ... } end
    function f:RegisterForDrag() end
    function f:SetMovable() end
    function f:StartMoving() end
    function f:StopMovingOrSizing() end
    function f:SetFrameStrata(s) self.strata = s end
    function f:GetFrameStrata() return self.strata end
    function f:RegisterEvent(ev) self.events = self.events or {}; self.events[ev] = true end
    function f:UnregisterEvent(ev) if self.events then self.events[ev] = nil end end
    function f:IsEventRegistered(ev) return self.events and self.events[ev] end
    function f:CreateTexture() local c = Widget("Texture", nil, self); self.children[#self.children+1] = c; return c end
    function f:CreateFontString() local c = Widget("FontString", nil, self); self.children[#self.children+1] = c; return c end
    function f:SetFrameLevel() end
    function f:GetName() return self.name end
    function f:CreateMaskTexture() return Widget("Mask") end
    function f:AddLine(...) end
    function f:SetOwner() end
    function f:AddMessage(...) table.insert(M.chat, table.concat({ ... }, " ")) end
    return f
end
M.Widget = Widget

function CreateFrame(kind, name, parent, template)
    local f = Widget(kind, name, parent)
    f.template = template
    if template and template:find("SecureActionButtonTemplate", 1, true) then
        f.secure = true
    end
    if template and template:find("BasicFrameTemplate", 1, true) then
        f.TitleText = Widget("FontString", nil, f)
    end
    if name then
        if rawget(_G, name) ~= nil then
            M.errors[#M.errors+1] = "frame name already taken: " .. name
        end
        M.frameNames[name] = f
        rawset(_G, name, f)
    end
    return f
end

UIParent = Widget("Frame", "UIParent")
M.UIParent = UIParent

GameTooltip = Widget("GameTooltip")
function GameTooltip:SetOwner() end
function GameTooltip:SetText(t) self.text = t end
function GameTooltip:AddLine(l) self.lastLine = l end
function GameTooltip:Show() self.shown = true end
function GameTooltip:Hide() self.shown = false end

UIErrorsFrame = Widget("Frame")
function UIErrorsFrame:AddMessage(t) table.insert(M.toasts, t) end

DEFAULT_CHAT_FRAME = Widget("Frame")
function DEFAULT_CHAT_FRAME:AddMessage(t) table.insert(M.chat, t) end

SlashCmdList = {}

function InCombatLockdown() return M.combat end
function ClearCursor() M.cursor = nil; M.cursorCleared = (M.cursorCleared or 0) + 1 end
function GetCursorInfo()
    if not M.cursor then return nil end
    return M.cursor[1], M.cursor[2], M.cursor[3], M.cursor[4]
end
function GetServerTime() return 1764781200 end
function GetBuildInfo() return "1.60.1", "71139", "Dec 3 2026", 16001 end

M.spells = {
    [133] = { name = "Fireball", texture = 135812 },
    [772] = { name = "Rend", texture = 132155 },
}
C_Spell = {
    GetSpellTexture = function(id) local s = M.spells[id]; return s and s.texture or nil end,
    GetSpellName = function(id) local s = M.spells[id]; return s and s.name or nil end,
}
M.items = {
    [5] = { name = "Healthstone", icon = 134400 },
}
C_Item = {
    GetItemInfoInstant = function(info)
        -- The client takes an id, "item:ID" or a full link, never a bare name.
        local id = info
        if type(info) == "string" then
            id = tonumber(info:match("item:(%d+)"))
            if not id then
                M.errors[#M.errors+1] = "GetItemInfoInstant got a name: " .. info
                return nil
            end
        end
        local it = M.items[id]
        if not it then return nil end
        return id, "Consumable", "Misc", "", it.icon, 4, 0
    end,
    GetItemNameByID = function(id) local it = M.items[id]; return it and it.name or nil end,
}
M.macros = {
    [3] = { name = "Pull", icon = 134400, body = "/cast Charge" },
    [4] = { name = "Bandage", icon = 133684, body = "/use Healthstone", item = "Healthstone" },
}
function GetMacroInfo(id) local m = M.macros[id]; if not m then return nil end; return m.name, m.icon, m.body end
function GetMacroSpell(id) local m = M.macros[id]; return m and m.spell or nil end
function GetMacroItem(id)
    local m = M.macros[id]
    if not m or not m.item then return nil end
    local itemID
    for k, v in pairs(M.items) do if v.name == m.item then itemID = k end end
    return m.item, itemID and ("|cffffffff|Hitem:" .. itemID .. "|h[" .. m.item .. "]|h|r") or nil
end

function GetBindingAction(key, checkOverride) return M.bindings[key] or "" end
function SetBindingClick(key, button, mouseButton)
    M.bindings[key] = "CLICK " .. button .. ":" .. (mouseButton or "LeftButton")
    M.bindClicks[#M.bindClicks+1] = { key = key, button = button }
    return true
end
function SetBinding(key, action) M.bindings[key] = action; return true end
function GetCurrentBindingSet() return 1 end
function SaveBindings(which) M.saves = M.saves + 1; M.savedWhich = which end

-- The shape WoW's own writer produces, near enough: quoted keys, tabs, one entry per
-- line, a trailing comma after each entry.
function M.serialize(value, indent, out)
    indent = indent or ""
    out = out or {}
    if type(value) == "table" then
        table.insert(out, "{")
        local keys = {}
        for k in pairs(value) do table.insert(keys, k) end
        table.sort(keys)
        for _, k in ipairs(keys) do
            local v = value[k]
            table.insert(out, indent .. '\t["' .. tostring(k) .. '"] = ' ..
                (type(v) == "table" and M.serialize(v, indent .. "\t") or
                    type(v) == "string" and string.format("%q", v) or tostring(v)) .. ",")
        end
        table.insert(out, indent .. "}")
    end
    return table.concat(out, "\n")
end
