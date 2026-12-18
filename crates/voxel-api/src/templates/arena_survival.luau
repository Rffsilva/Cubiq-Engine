-- Arena survival: enemies come in waves, each wave bigger than the last. Stay alive.
--
-- Made by the "arena_survival" game template. This file is yours: change it.
-- It is the script of the entity named "arena_survival" (kind "rules"). The
-- next line keeps it from starting in worlds without that entity:
-- world: none
-- The entity's props are the settings:
--   waves (default 5), wave_time (seconds a wave lasts, default 25),
--   rest (seconds between waves, default 6),
--   enemies (how many are alive at once in wave 1, default 3),
--   more_each_wave (default 2), enemy_damage (default 10),
--   intro (true/false: play the cutscene "arena_survival_intro")
-- Enemies come out of the "spawner" entities (script "kit/spawner").
-- Players fight with the weapon of the entity "blaster" or "sword" (script
-- "kit/weapon": its props are damage, range, cooldown...), attacking with
-- the left mouse button or F; jumping on an enemy's head beats it too.
-- Hearts (kind "heart", script "kit/pickup") give health back. Players'
-- health is set by the entity "arena_health".

local kit = require("kit/core")
local score = require("kit/score")
local health = require("kit/health")
local spawner = require("kit/spawner")
local enemy = require("kit/enemy")
local weapon = require("kit/weapon")

local Game = {}

function Game.init(self)
    local id = self.id
    local waves = kit.prop(id, "waves", 5)
    local wave_time = kit.prop(id, "wave_time", 25)
    local rest = kit.prop(id, "rest", 6)
    local first = kit.prop(id, "enemies", 3)
    local more = kit.prop(id, "more_each_wave", 2)
    local damage = kit.prop(id, "enemy_damage", 10)
    local intro = kit.prop(id, "intro", true)

    local wave = 0
    local running = false
    local start_wave
    -- The timer that starts or ends the next wave (one at a time), so the
    -- game can be stopped when everyone has left.
    local pending = nil

    local function later(seconds, fn)
        pending = game.after(seconds, function()
            pending = nil
            fn()
        end)
    end

    -- Clicks attack here; they do not dig holes into the arena.
    game.set_digging(false)

    kit.screen("arena_survival_hud")
    kit.show(nil, "info", "Get ready!", "")

    -- Share `count` enemies between the spawners, or switch them all off.
    local function set_spawners(count)
        local ids = spawner.all()
        for i, s in ids do
            local share = 0
            if count > 0 then
                share = math.floor(count / #ids) + (if i <= count % #ids then 1 else 0)
            end
            if share > 0 then
                game.set_prop(s, "max", share)
                game.set_prop(s, "give", {
                    damage = damage + (wave - 1) * 2,
                    run = wave >= 3,
                    sight = 80,
                    needs_sight = false,
                })
            end
            spawner.set_active(s, share > 0)
        end
    end

    -- Everyone left: put the arena back, so whoever joins next starts at
    -- wave 1 instead of walking into the end of somebody else's wave.
    local function stop()
        if pending then
            game.cancel(pending)
            pending = nil
        end
        running = false
        wave = 0
        set_spawners(0)
        enemy.clear()
        score.reset()
        kit.show(nil, "info", "Get ready!", "")
    end

    local function next_or_wait()
        if #game.players() == 0 then
            stop()
            return
        end
        start_wave()
    end

    local function end_wave()
        set_spawners(0)
        enemy.clear()
        for _, p in game.players() do
            if not health.is_dead(p) then
                score.add(p, 10)
            end
        end
        if wave >= waves then
            local best, points = score.leader()
            kit.message(nil, "You survived! " .. (if best then kit.name(best) .. " has " .. points .. " points." else ""), rest + 3)
            kit.sound("goal", nil)
            kit.show(nil, "info", "Starting again soon...", "")
            wave = 0
            later(rest + 4, function()
                score.reset()
                next_or_wait()
            end)
        else
            kit.message(nil, "Wave " .. wave .. " cleared! Next wave in " .. rest .. " seconds.", math.max(1, rest - 1))
            later(rest, next_or_wait)
        end
    end

    start_wave = function()
        wave += 1
        kit.show(nil, "info", "Wave " .. wave .. " of " .. waves, "")
        kit.message(nil, "Wave " .. wave .. "!", 2)
        kit.sound("beep", nil)
        set_spawners(first + (wave - 1) * more)
        later(wave_time, end_wave)
    end

    kit.each_player(function(player)
        local wait = 3
        if intro then
            local ok, seconds = pcall(game.cutscene, player, "arena_survival_intro")
            if ok then
                wait += seconds
            end
        end
        local mine = weapon.of(player)
        if mine then
            game.tell(
                player,
                "Enemies come in waves. Attack them with your " .. mine.name .. " (left mouse or F), and grab hearts for health."
            )
        else
            game.tell(player, "Enemies come in waves. Jump on their heads to beat them, and grab hearts for health.")
        end
        if not running then
            running = true
            later(wait, next_or_wait)
        end
    end)

    kit.on("leave", function(who)
        for _, p in game.players() do
            if p ~= who then
                return
            end
        end
        stop()
    end)

    kit.on("death", function(who)
        if kit.is_player(who) then
            score.set(who, math.max(0, score.get(who) - 5))
        end
    end)
end

return Game
