-- Village: a small role-playing game. Talk to the villagers, fetch herbs
-- for the elder, take the smith's sword and drive off the wolves.
--
-- Made by the "village" game template. This file is yours: change it.
-- It is the script of the entity named "village" (kind "rules") and does
-- nothing in worlds without that entity. The entity's props are the
-- settings:
--   sword_damage (default 15), sword_range (metres, default 2.4)
--   herbs (how many herbs the elder's quest takes; the same number as
--     the first step of the quest "village_herbs")
--   intro (true/false: play the cutscene "village_intro" to new players)
-- What makes the game is mostly not in this file:
--   * The villagers are entities of kind "villager" with script
--     "kit/talker"; their `dialogue` prop names what they say
--     (dialogues village_elder, village_smith, village_traveller).
--   * The quests are the files village_herbs and village_wolves (the
--     quest tools show them). Dialogue choices start them and move them
--     on by setting saved values (set = {quest_village_herbs = "active"}),
--     and kit/quests does the rest: counting herbs and wolves, rewards.
--   * Herbs are entities of kind "herb" with script "kit/pickup" (item
--     "herb"); wolves are kind "wolf" with script "kit/npc".
--   * Players' health is set by the entity "village_health".
-- Players open their items and quests with I. Everything a player has
-- done is saved with their name and is there when they come back.

local kit = require("kit/core")
local quests = require("kit/quests")
local weapon = require("kit/weapon")

local Game = {}

function Game.init(self)
    local id = self.id
    local intro = kit.prop(id, "intro", true)
    local herbs = kit.prop(id, "herbs", 3)
    local sword = {
        name = "sword",
        mode = "melee",
        damage = kit.prop(id, "sword_damage", 15),
        range = kit.prop(id, "sword_range", 2.4),
        cooldown = 0.4,
    }

    -- Clicks talk and fight here; they do not dig up the village.
    game.set_digging(false)
    kit.screen("village_hud")

    -- The smith's dialogue sets village_sword; the sword itself is handed
    -- over here, again each time the player comes back.
    local function arm(player)
        if game.data(player, "village_sword") and weapon.of(player) == nil then
            weapon.give(player, sword)
            if game.count(player, "sword") == 0 then
                game.give(player, "sword", 1)
                kit.message(player, "You got a sword! Attack with the left mouse button or F.", 4)
            end
        end
    end

    -- A line that says what to do when no quest is running.
    local function hint(player)
        local herbs_state = quests.state(player, "village_herbs")
        local wolves_state = quests.state(player, "village_wolves")
        local text = "I: items and quests"
        if herbs_state == "none" and wolves_state == "none" then
            text = "Talk to the villagers (walk up to one and press E)"
        elseif herbs_state == "done" and wolves_state == "done" then
            text = "The village is safe. Well done!"
        elseif herbs_state == "none" then
            text = "Elder Mara by the well needs help"
        elseif wolves_state == "none" then
            text = "Smith Bram has a sword to spare"
        end
        kit.show(player, "info", text, "")
    end

    kit.each_player(function(player)
        if intro then
            pcall(game.cutscene, player, "village_intro")
        end
        game.tell(player, "Welcome to the village. Walk up to a villager and press E to talk. I shows your items and quests.")
        arm(player)
        hint(player)
    end)

    game.on("talk_end", function(player, dialogue)
        if dialogue == "village_smith" then
            arm(player)
        end
    end)

    kit.on("quest_start", function(player)
        hint(player)
    end)

    kit.on("quest_done", function(player, quest)
        if quest == "village_herbs" then
            -- The elder keeps the herbs.
            game.take(player, "herb", math.min(herbs, game.count(player, "herb")))
        elseif quest == "village_wolves" then
            game.broadcast(kit.name(player) .. " drove off the wolves!")
        end
        hint(player)
    end)
end

return Game
