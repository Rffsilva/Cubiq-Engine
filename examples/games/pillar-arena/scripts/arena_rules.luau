-- Pillar arena: survive three waves from the four nests.
-- world: arena
local kit = require("kit/core")
local spawner = require("kit/spawner")
local enemy = require("kit/enemy")

local NESTS = {"nest_north", "nest_south", "nest_east", "nest_west"}
local WAVES = 3
local wave = 0
local state = "waiting" -- waiting, fighting, between, won

local function hud_all(text)
    for _, p in game.players() do game.hud(p, text) end
end

local function start_wave()
    wave += 1
    state = "fighting"
    for _, n in NESTS do spawner.spawn_now(n, wave) end
    game.broadcast("Wave " .. wave .. " of " .. WAVES .. "!")
end

game.on("join", function(p)
    game.set_digging(false)
    game.tell(p, "Survive " .. WAVES .. " waves. Shoot with the left mouse button.")
end)

game.after(3, start_wave)

game.every(0.5, function()
    if state ~= "fighting" then return end
    local left = enemy.count()
    if left > 0 then
        hud_all("Wave " .. wave .. " of " .. WAVES .. ": " .. left .. " enemies")
    elseif wave < WAVES then
        state = "between"
        hud_all("Wave " .. wave .. " cleared! Next wave in 3 s")
        game.after(3, start_wave)
    else
        state = "won"
        game.broadcast("All waves beaten. You win!")
        hud_all("You win!")
    end
end)
