-- Coin cave: collect every coin before the time runs out.
-- world: hill
local kit = require("kit/core")
local pickup = require("kit/pickup")

local LIMIT = 180
local total = 0
local over = false

local function show(p)
    local left = math.max(0, math.floor(LIMIT - game.time()))
    game.hud(p, "Coins: " .. (game.prop(p, "coins") or 0) .. "  Left: " .. pickup.count() .. "  Time: " .. left)
end

game.on("join", function(p, name)
    total = pickup.count()
    game.set_prop(p, "coins", 0)
    game.tell(p, "Find all " .. total .. " coins! One is in the cave, one on top of the hill.")
    show(p)
end)

kit.on("pickup", function(p, id, info)
    game.set_prop(p, "coins", (game.prop(p, "coins") or 0) + 1)
    -- the coin taken is still counted until it is removed
    if pickup.count() <= 1 and not over then
        over = true
        game.broadcast((game.entity(p).name or "Someone") .. " found the last coin. You win!")
        for _, q in game.players() do game.hud(q, "You win!") end
    end
end)

game.every(1, function()
    if over then return end
    if game.time() >= LIMIT then
        over = true
        game.broadcast("Time is up!")
        for _, q in game.players() do game.hud(q, "Time is up! Coins left: " .. pickup.count()) end
        return
    end
    for _, q in game.players() do show(q) end
end)
