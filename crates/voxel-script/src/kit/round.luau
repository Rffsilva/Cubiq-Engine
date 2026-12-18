-- kit/round: Runs the game in rounds: waiting for players, countdown, playing, ended, again.
--
-- Use: script = "kit/round" on an entity of kind "rules", or call
--   round.setup{...} from a script. Other scripts listen to its events to
--   start and stop their part of the game.
--
-- Props:
--   min_players (number, default 1): players needed to start.
--   countdown (number, default 3): seconds of "3, 2, 1" before playing.
--   length (number, default 120): seconds a round lasts; 0 = until
--     round.finish is called.
--   intermission (number, default 6): seconds the result stays before the
--     next round.
--   auto_restart (true/false, default true): start another round by itself.
--   end_on_win (true/false, default true): finish the round when
--     kit/score reports a winner.
--   to_start (true/false, default true): put players back where they
--     started at the beginning of each round.
--
-- Functions:
--   round.setup{min_players = 2, length = 90, ...}: the same settings from a script.
--   round.state(): "off", "waiting", "countdown", "playing" or "ended".
--   round.number(): 1 for the first round.
--   round.time_left(): seconds left in this state (nil if it has no end).
--   round.finish(text, reason): end the round now; `text` is shown to
--     everyone ("Ann wins!").
--   round.start(): skip the waiting and begin the countdown.
--
-- Events:
--   "round_reset" (number): a new round is being prepared: put things back.
--   "round_countdown" (seconds_left).
--   "round_start" (number): playing begins.
--   "round_end" (number, reason, text): reason is "time", "win" or what
--     round.finish was given.
--   "round_state" (state, previous).
--
-- Screen values (everyone): state, round, time ("1:05.0" left while
--   playing), ended (true while the result shows; a button with id
--   "kit_restart" starts the next round at once).

local kit = require("kit/core")

local round = {}

round.settings = {
    min_players = 1,
    countdown = 3,
    length = 120,
    intermission = 6,
    auto_restart = true,
    end_on_win = true,
    to_start = true,
}

local state = "off"
local number = 0
local ends_at = nil
local last_shown = nil
local timer = nil

function round.state()
    return state
end

function round.number()
    return number
end

function round.time_left()
    if ends_at == nil then
        return nil
    end
    return math.max(0, ends_at - game.time())
end

local function go(next_state, seconds)
    local previous = state
    state = next_state
    ends_at = if seconds and seconds > 0 then game.time() + seconds else nil
    last_shown = nil
    kit.show(nil, "state", next_state, false)
    kit.show(nil, "ended", next_state == "ended", false)
    if next_state ~= "playing" then
        kit.show(nil, "time", nil, "Time")
    end
    kit.emit("round_state", next_state, previous)
end

local function prepare()
    number += 1
    kit.show(nil, "round", number, "Round")
    if round.settings.to_start then
        for _, p in game.players() do
            local at = kit.vec(game.prop(p, "spawn_pos"))
            if at and not game.prop(p, "dead") then
                game.set_prop(p, "checkpoint", nil)
                game.set_prop(p, "checkpoint_id", nil)
                game.set_prop(p, "checkpoint_order", nil)
                game.move(p, { x = at.x, y = at.y + 0.1, z = at.z })
            end
        end
    end
    kit.emit("round_reset", number)
    if round.settings.countdown > 0 then
        go("countdown", round.settings.countdown)
    else
        go("playing", round.settings.length)
        kit.emit("round_start", number)
    end
end

function round.start()
    if state == "waiting" or state == "ended" or state == "off" then
        prepare()
    end
end

function round.finish(text, reason)
    if state ~= "playing" then
        return
    end
    go("ended", if round.settings.auto_restart then round.settings.intermission else 0)
    kit.message(nil, text or "Round over!", math.max(2, round.settings.intermission))
    kit.sound("goal", nil)
    kit.emit("round_end", number, reason or "finish", text)
end

local function step()
    local players = #game.players()
    if state == "waiting" then
        if players >= round.settings.min_players then
            prepare()
        end
        return
    end
    if state ~= "ended" and players < math.min(1, round.settings.min_players) then
        -- Everyone left: wait again.
        kit.message(nil, nil)
        go("waiting")
        return
    end
    local left = round.time_left()
    if state == "countdown" then
        local n = math.ceil(left or 0)
        if n ~= last_shown and n > 0 then
            last_shown = n
            kit.message(nil, tostring(n), 1.2)
            kit.sound("beep", nil)
            kit.emit("round_countdown", n)
        end
        if (left or 0) <= 0 then
            go("playing", round.settings.length)
            kit.message(nil, "Go!", 1.5)
            kit.emit("round_start", number)
        end
    elseif state == "playing" then
        if left ~= nil then
            local n = math.ceil(left)
            if n ~= last_shown then
                last_shown = n
                kit.show(nil, "time", kit.time_text(n), "Time")
            end
            if left <= 0 then
                round.finish("Time is up!", "time")
            end
        end
    elseif state == "ended" then
        if left ~= nil and left <= 0 then
            prepare()
        end
    end
end

function round.setup(options)
    for key, value in options or {} do
        if round.settings[key] ~= nil then
            round.settings[key] = value
        end
    end
    if state == "off" then
        go("waiting")
        kit.message(nil, "Waiting for players...", 0)
    end
    if not timer then
        timer = game.every(0.2, step)
    end
end

kit.on("win", function(player, team)
    if round.settings.end_on_win and state == "playing" then
        round.finish((team or kit.name(player)) .. " wins!", "win")
    end
end)

kit.each_player(function(player)
    local e = game.entity(player)
    if e and e.props.spawn_pos == nil then
        game.set_prop(player, "spawn_pos", e.pos)
    end
end)

game.on("ui_click", function(_, button)
    if button == "kit_restart" and state == "ended" then
        prepare()
    end
end)

function round.init(self)
    local options = {}
    for key in round.settings do
        local v = game.prop(self.id, key)
        if v ~= nil then
            options[key] = v
        end
    end
    round.setup(options)
end

return round
