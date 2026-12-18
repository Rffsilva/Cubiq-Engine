-- scripts/main.luau: the game's starting script. It runs once when the
-- game starts. Replace it with your own rules; `script_reference` (MCP)
-- or the engine's docs/scripting.md lists everything scripts can do.

game.on("join", function(player, name)
    game.broadcast(name .. " joined")
    game.hud(player, "Welcome to {{title}}! Explore, dig (click) and build (Shift+click).")
    game.after(8, function()
        game.hud(player, nil)
    end)
end)
