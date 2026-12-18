-- Parkour: jump from platform to platform up to the golden one, against the clock.
--
-- Made by the "parkour" game template. This file is yours: change it.
-- It is the script of the entity named "parkour" (kind "rules"). The
-- next line keeps it from starting in worlds without that entity:
-- world: none
-- The entity's props are the settings:
--   back_after (seconds after finishing until the player is put back at
--     the start, default 5; 0 = stay)
--   intro (true/false: play the cutscene "parkour_intro" to new players)
-- Falling is handled by the entity "parkour_fall" (script "kit/killzone",
-- prop `below`): a player under that height goes back to their last
-- checkpoint. Checkpoints are the "trigger" entities with script
-- "kit/checkpoint"; the clock is the two triggers with script "kit/race".
-- The moving platforms are entities of kind "platform" (script
-- "kit/platform"). The fixed platforms are ordinary blocks: reshape them
-- with the editing tools.

local kit = require("kit/core")
local race = require("kit/race")
local checkpoint = require("kit/checkpoint")

local Game = {}

function Game.init(self)
    kit.screen("parkour_hud")
    kit.show(nil, "info", "Jump to the golden platform!", "")

    local intro = kit.prop(self.id, "intro", true)
    local back_after = kit.prop(self.id, "back_after", 5)
    local falls = {}

    kit.each_player(function(player)
        if intro then
            pcall(game.cutscene, player, "parkour_intro")
        end
        game.tell(player, "Jump from platform to platform. Flags save your place; the golden platform is the goal.")
    end)

    kit.on("race_start", function(player)
        falls[player] = 0
        kit.show(player, "falls", 0, "Falls")
    end)

    kit.on("death", function(who)
        if kit.is_player(who) and race.running(who) then
            falls[who] = (falls[who] or 0) + 1
            kit.show(who, "falls", falls[who], "Falls")
        end
    end)

    kit.on("race_finish", function(player, name, time)
        local n = falls[player] or 0
        game.broadcast(kit.name(player) .. " reached the top in " .. kit.time_text(time) .. " with " .. n .. (if n == 1 then " fall" else " falls"))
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

    kit.on("leave", function(player)
        falls[player] = nil
    end)
end

return Game
