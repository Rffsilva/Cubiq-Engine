-- Coin hunt: collect more coins than anyone else before the time runs out.
--
-- Made by the "coin_hunt" game template. This file is yours: change it.
-- It is the script of the entity named "coin_hunt" (kind "rules"). The
-- next line keeps it from starting in worlds without that entity:
-- world: none
-- The entity's props are the settings:
--   time (seconds a round lasts, default 120)
--   countdown (seconds before a round starts, default 3)
--   intermission (seconds the result shows, default 8)
--   intro (true/false: play the cutscene "coin_hunt_intro" to new players)
-- The coins are entities of kind "coin" with script "kit/pickup": add,
-- move or remove them in the editor; their `value` prop is their points.

local kit = require("kit/core")
local score = require("kit/score")
local round = require("kit/round")

local Game = {}

-- Where the level's coins are, to put them all back for each round.
local coins = {}

local function put_coins_back()
    for _, id in game.entities("coin") do
        game.remove(id)
    end
    for _, coin in coins do
        game.spawn(coin)
    end
    kit.show(nil, "info", #coins .. " coins to find", "")
end

local function winner_text()
    local best, points = score.leader()
    if best == nil or points == 0 then
        return "Nobody found a coin!"
    end
    return kit.name(best) .. " wins with " .. points .. (if points == 1 then " coin!" else " coins!")
end

function Game.init(self)
    for _, id in game.entities("coin") do
        local e = game.entity(id)
        table.insert(coins, {
            kind = e.kind,
            name = e.name,
            pos = e.pos,
            yaw = e.yaw,
            model = e.model,
            script = e.script,
            props = e.props,
        })
    end
    kit.screen("coin_hunt_hud")
    kit.show(nil, "info", #coins .. " coins to find", "")

    local intro = kit.prop(self.id, "intro", true)
    kit.each_player(function(player)
        if intro then
            pcall(game.cutscene, player, "coin_hunt_intro")
        end
        game.tell(player, "Collect more coins than anyone else before the time runs out.")
    end)

    kit.on("round_reset", function()
        score.reset()
        put_coins_back()
    end)

    kit.on("pickup", function(player, id, info)
        if info.kind ~= "coin" then
            return
        end
        -- The coin being taken is still counted here.
        local left = #game.entities("coin") - 1
        kit.show(nil, "info", if left == 1 then "1 coin left" else left .. " coins left", "")
        if left <= 0 and round.state() == "playing" then
            round.finish(winner_text(), "all_coins")
        end
    end)

    kit.on("round_end", function(number, reason)
        if reason == "time" then
            kit.message(nil, "Time is up! " .. winner_text(), 6)
        end
    end)

    round.setup({
        min_players = 1,
        length = kit.prop(self.id, "time", 120),
        countdown = kit.prop(self.id, "countdown", 3),
        intermission = kit.prop(self.id, "intermission", 8),
    })
end

return Game
