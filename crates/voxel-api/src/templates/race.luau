-- Race: run from the start line through every gate to the finish, as fast as you can.
--
-- Made by the "race" game template. This file is yours: change it.
-- It is the script of the entity named "race" (kind "rules"). The
-- next line keeps it from starting in worlds without that entity:
-- world: none
-- The entity's props are the settings:
--   back_after (seconds after finishing until the player is put back at
--     the start, default 4; 0 = stay at the finish)
--   intro (true/false: play the cutscene "race_intro" to new players)
-- The start, gates and finish are "trigger" entities with script
-- "kit/race" (props role and order): move them to change the track.

local kit = require("kit/core")
local race = require("kit/race")
local checkpoint = require("kit/checkpoint")

local Game = {}

function Game.init(self)
    kit.screen("race_hud")
    kit.show(nil, "info", "Run through the gates to the finish!", "")

    local intro = kit.prop(self.id, "intro", true)
    local back_after = kit.prop(self.id, "back_after", 4)
    local gates = 0
    for _, id in game.entities("trigger") do
        if game.prop(id, "role") == "gate" then
            gates += 1
        end
    end

    kit.each_player(function(player)
        if intro then
            pcall(game.cutscene, player, "race_intro")
        end
        game.tell(player, "Cross the start line, pass every gate in order, and reach the finish.")
    end)

    kit.on("race_gate", function(player, name, order)
        kit.message(player, "Gate " .. order .. " of " .. gates, 1.5)
    end)

    kit.on("race_finish", function(player, name, time, is_best)
        game.broadcast(kit.name(player) .. " finished in " .. kit.time_text(time))
        local fastest = race.results(name)[1]
        if fastest then
            kit.show(nil, "top", fastest.name .. " " .. kit.time_text(fastest.time), "Fastest")
        end
        if back_after > 0 then
            game.after(back_after, function()
                if game.entity(player) ~= nil and race.running(player) == nil then
                    checkpoint.clear(player)
                    checkpoint.send(player)
                end
            end)
        end
    end)
end

return Game
