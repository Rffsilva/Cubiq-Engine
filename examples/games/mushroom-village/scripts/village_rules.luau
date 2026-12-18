-- Mushroom village: help the herbalist and the guard.
-- world: village
game.on("join", function(p)
    game.tell(p, "Talk to the villagers with E. Press I to see your quests.")
    game.hud(p, "Talk to the herbalist and the guard")
end)

game.on("quest_done", function(p, quest)
    local both = game.quest_state(p, "mushrooms") == "done" and game.quest_state(p, "goblins") == "done"
    if both then
        game.hud(p, "The village is saved. You win!")
        game.sound_to(p, "goal")
    else
        game.hud(p, "Quest done! One more to go.")
    end
end)
