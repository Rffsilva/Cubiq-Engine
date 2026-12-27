-- Put into the games in compat/games by scripts/keep-game.sh. The first
-- time a player joins it gives them things and changes the world; every
-- time it says what is there. crates/voxel-script/tests/kept_games.rs reads
-- the line. It is run by old engines too: use nothing newer than 0.2.0.

local X, Z = 40, 40

local function what(x, y, z)
    return game.voxel({x, y, z}) or "air"
end

game.on("join", function(player)
    local visits = (game.data(player, "visits") or 0) + 1
    if visits == 1 then
        local y = game.ground(X, Z)
        game.set_data(player, "height", y)
        game.set_data(player, "note", "kept, with ünusual letters")
        game.set_data(player, "brave", true)
        game.give(player, "coin", 10)
        -- A hollow block in the ground, and a ball on a post that breaks
        -- off when the post is dug away (that saves a model of it).
        game.fill({X, y, Z}, 2, "concrete")
        game.dig({X, y + 1, Z}, 0.8)
        for i = 0, 8 do
            game.fill({X + 8, y + i * 0.5, Z}, 0.4, "rock")
        end
        game.fill({X + 8, y + 5, Z}, 1, "snow")
        game.dig({X + 8, y + 2, Z}, 0.8)
    end
    game.set_data(player, "visits", visits)
    local y = game.data(player, "height")
    -- A moment later, when what broke off has broken off.
    game.after(1, function()
        game.log("kept: visit " .. visits .. ", " .. game.count(player, "coin") .. " coins, "
            .. game.data(player, "note") .. ", brave " .. tostring(game.data(player, "brave"))
            .. ", block " .. what(X + 1.5, y, Z) .. ", hollow " .. what(X, y + 1, Z)
            .. ", post " .. what(X + 8, y + 0.5, Z) .. ", ball " .. what(X + 8, y + 5, Z))
    end)
end)
