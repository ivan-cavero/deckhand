--! Keeps the panel reachable: a saved position from a bigger screen, or a window
--! resize, must not leave it under the minimap or off the edge.

local Bridge = _G.DeckhandBridgeAPI

local function clampPanel()
    local p = Bridge.panel
    if not p then return end
    local width, height = p:GetWidth(), p:GetHeight()
    local left, bottom = p:GetLeft(), p:GetBottom()
    if not left or not bottom then return end
    local uiWidth, uiHeight = UIParent:GetWidth(), UIParent:GetHeight()
    local x = math.max(0, math.min(left, uiWidth - width))
    local y = math.max(0, math.min(bottom, uiHeight - height))
    p:ClearAllPoints()
    p:SetPoint("BOTTOMLEFT", UIParent, "BOTTOMLEFT", x, y)
end

local guard = CreateFrame("Frame")
guard:RegisterEvent("UI_SCALE_CHANGED")
guard:RegisterEvent("DISPLAY_SIZE_CHANGED")
guard:SetScript("OnEvent", clampPanel)
