-- kit/core: Shared helpers every kit behaviour uses: kit events, the HUD, players.
--
-- Use: local kit = require("kit/core")
--
-- Functions:
--   kit.on(event, fn): run fn when a kit behaviour reports something
--     ("pickup", "death", "round_start"...). Each behaviour lists its events.
--   kit.emit(event, ...): report an event of your own to every kit.on listener.
--   kit.each_player(fn): run fn(player, name) for everyone playing now and
--     for everyone who joins later.
--   kit.show(player, key, value, label): put a value on the player's screen
--     (player = nil: everyone). With a game screen it sets the screen value
--     `key`; without one it shows a text line "label: value".
--   kit.message(player, text, seconds): a message in the middle of the
--     screen for a few seconds (player = nil: everyone).
--   kit.screen(name): show game screen assets/ui/<name>.toml to everyone,
--     now and when they join; kit values then go to it instead of the text line.
--   kit.prop(id, key, default): an entity prop, or default when it is not set.
--   kit.vec(value): a position {x, y, z} from a prop written as [x, y, z].
--   kit.players(): the players as a list of {id, pos}, read once per tick.
--     Each call gives a list of its own: change it freely (add allies, sort
--     it), nobody else sees that.
--   kit.name(player): the player's name.
--   kit.is_player(id): true for players.
--   kit.dist(a, b): metres between two positions.
--   kit.reach(player_pos, pos, radius): true when a player standing at
--     player_pos touches something at pos.
--   kit.nearest_player(pos, radius): the nearest living player within
--     radius metres and how far it is, or nil.
--   kit.sound(name, pos) and kit.effect(name, pos): like game.sound and
--     game.effect, but "" or an unknown name is silently skipped.
--   kit.time_text(seconds): "1:05.3".
--
-- Events:
--   "leave" (player, name): a player left.

local kit = {}

kit.settings = {
    -- Show kit values as a line of text (game.hud). kit.screen turns it off.
    text_hud = true,
    -- The game screen kit.screen chose, if any.
    screen = nil,
}

---------------------------------------------------------------- events

local listeners = {}

function kit.on(event, fn)
    if type(event) ~= "string" or type(fn) ~= "function" then
        error("kit.on(event, fn): event is a name and fn a function", 2)
    end
    local list = listeners[event]
    if not list then
        list = {}
        listeners[event] = list
    end
    table.insert(list, fn)
end

-- Milestones every game shares, recorded for telemetry (game.track) with
-- the player they are about: who comes first in these events' arguments.
local MILESTONES = {
    pickup = true, checkpoint = true, death = true, killzone = true,
    race_start = true, race_finish = true, quest_start = true,
    quest_done = true, win = true,
}

local function player_arg(id)
    if type(id) ~= "number" then
        return nil
    end
    for _, p in game.players() do
        if p == id then
            return id
        end
    end
    return nil
end

function kit.emit(event, ...)
    if MILESTONES[event] then
        local who = player_arg((...))
        if event ~= "death" or who then
            game.track(event, who)
        end
    end
    local list = listeners[event]
    if not list then
        return
    end
    for _, fn in table.clone(list) do
        local ok, err = pcall(fn, ...)
        if not ok then
            -- Report it as a script error without stopping the other listeners.
            local text = tostring(err)
            game.after(0, function()
                error(text, 0)
            end)
        end
    end
end

---------------------------------------------------------------- wind-ups

-- A blow players can see coming (kit/npc, kit/enemy): a clip plays and the
-- blow lands at its "hit" or "launch" event, or after a set time.
local winding = {}

game.on("clip_event", function(id, name)
    local w = winding[id]
    if w and not w.timed and (name == "hit" or name == "launch") then
        winding[id] = nil
        game.cancel(w.timer)
        w.land()
    end
end)

-- Wind up a blow of `id`: play `clip` once if its rig has it, then call
-- land(). `seconds` (a number) lands it that long after; nil lands it at
-- the clip's "hit" or "launch" event, or at 0.6 of the clip's length if it
-- has none, and after `fallback` seconds without a clip. False if `id` is
-- winding up already. land() checks itself that the blow still lands.
function kit.windup(id, clip, seconds, fallback, land)
    if winding[id] then
        return false
    end
    local clips = game.clips(id)
    local length = if type(clip) == "string" and clip ~= "" then clips[clip] else nil
    if length then
        game.play(id, clip, { once = true })
    end
    local wait = seconds or (if length then length * 0.6 else fallback)
    if wait <= 0 then
        land()
        return true
    end
    local w = { land = land, timed = seconds ~= nil or length == nil }
    w.timer = game.after(wait, function()
        if winding[id] == w then
            winding[id] = nil
            land()
        end
    end)
    winding[id] = w
    return true
end

-- Is `id` winding up a blow?
function kit.winding(id)
    return winding[id] ~= nil
end

-- Stop a wind-up without the blow (it was removed).
function kit.end_windup(id)
    local w = winding[id]
    if w then
        winding[id] = nil
        game.cancel(w.timer)
    end
end

---------------------------------------------------------------- small helpers

function kit.prop(id, key, default)
    local v = game.prop(id, key)
    if v == nil then
        return default
    end
    return v
end

function kit.vec(v)
    if type(v) ~= "table" then
        return nil
    end
    if v.x ~= nil then
        return { x = v.x, y = v.y or 0, z = v.z or 0 }
    end
    if v[1] ~= nil then
        return { x = v[1], y = v[2] or 0, z = v[3] or 0 }
    end
    return nil
end

function kit.dist(a, b)
    local dx, dy, dz = a.x - b.x, a.y - b.y, a.z - b.z
    return math.sqrt(dx * dx + dy * dy + dz * dz)
end

-- A player's feet are at player_pos and they are about 1.8 m tall.
function kit.reach(player_pos, pos, radius)
    local dx, dz = player_pos.x - pos.x, player_pos.z - pos.z
    if dx * dx + dz * dz > radius * radius then
        return false
    end
    local dy = pos.y - player_pos.y
    return dy > -radius - 0.5 and dy < 1.8 + radius
end

function kit.sound(name, pos, volume)
    if type(name) ~= "string" or name == "" or name == "none" then
        return
    end
    pcall(game.sound, name, pos, volume)
end

function kit.effect(name, pos, dir)
    if type(name) ~= "string" or name == "" or name == "none" or pos == nil then
        return
    end
    pcall(game.effect, name, pos, dir)
end

function kit.time_text(seconds)
    seconds = math.max(0, seconds or 0)
    local m = math.floor(seconds / 60)
    local s = seconds - m * 60
    return string.format("%d:%04.1f", m, s)
end

---------------------------------------------------------------- players

local names = {} -- player id -> name, for everyone in the game
local each = {}

for _, p in game.players() do
    local e = game.entity(p)
    names[p] = (e and e.name ~= "" and e.name) or "player"
end

function kit.is_player(id)
    if names[id] then
        return true
    end
    local e = game.entity(id)
    return e ~= nil and e.is_player
end

function kit.name(player)
    return names[player] or "player"
end

function kit.each_player(fn)
    table.insert(each, fn)
    for _, p in game.players() do
        if names[p] then
            fn(p, names[p])
        end
    end
end

local cache_tick, cache = -1, {}

-- The players this tick, shared: only for reading.
local function players_now()
    local t = game.tick()
    if t ~= cache_tick then
        cache_tick = t
        cache = {}
        for _, p in game.players() do
            local e = game.entity(p)
            if e then
                table.insert(cache, { id = p, pos = e.pos })
            end
        end
    end
    return cache
end

function kit.players()
    local out = table.create(#players_now())
    for i, p in players_now() do
        out[i] = { id = p.id, pos = { x = p.pos.x, y = p.pos.y, z = p.pos.z } }
    end
    return out
end

function kit.nearest_player(pos, radius)
    local best, best_d = nil, radius or math.huge
    for _, p in players_now() do
        local d = kit.dist(p.pos, pos)
        if d <= best_d and not game.prop(p.id, "dead") then
            best, best_d = p.id, d
        end
    end
    if best then
        return best, best_d
    end
    return nil
end

---------------------------------------------------------------- HUD

local order = {} -- keys in the order they were first shown
local labels = {} -- key -> label
local shared = {} -- key -> value for everyone
local own = {} -- player -> key -> value
local message_turn = {}

local function text_of(v)
    if type(v) == "number" then
        if v == math.floor(v) then
            return string.format("%d", v)
        end
        return string.format("%.1f", v)
    end
    return tostring(v)
end

local function redraw(player)
    if not kit.settings.text_hud then
        return
    end
    local mine = own[player] or {}
    local parts = {}
    local message = nil
    for _, key in order do
        local v = mine[key]
        if v == nil then
            v = shared[key]
        end
        if v ~= nil and v ~= false and v ~= "" and labels[key] ~= false then
            if key == "message" then
                message = text_of(v)
            elseif labels[key] == "" then
                table.insert(parts, text_of(v))
            else
                table.insert(parts, labels[key] .. ": " .. text_of(v))
            end
        end
    end
    local text = table.concat(parts, "   ")
    if message then
        text = if text == "" then message else text .. "\n" .. message
    end
    game.hud(player, if text == "" then nil else text)
end

function kit.show(player, key, value, label)
    if labels[key] == nil then
        table.insert(order, key)
        labels[key] = if label == nil then key else label
    elseif label ~= nil then
        labels[key] = label
    end
    if type(value) == "string" and #value > 200 then
        value = string.sub(value, 1, 200)
    end
    if player == nil then
        if shared[key] == value then
            return
        end
        shared[key] = value
        game.ui_set(nil, key, value)
        for p in names do
            -- A shared value replaces what each player had under that name.
            if own[p] then
                own[p][key] = nil
            end
            redraw(p)
        end
    elseif names[player] or game.entity(player) then
        local mine = own[player]
        if not mine then
            mine = {}
            own[player] = mine
        end
        if mine[key] == value then
            return
        end
        mine[key] = value
        if value == nil then
            game.ui_set(player, key, shared[key])
        else
            game.ui_set(player, key, value)
        end
        redraw(player)
    end
end

function kit.message(player, text, seconds)
    local who = player or 0
    message_turn[who] = (message_turn[who] or 0) + 1
    local turn = message_turn[who]
    kit.show(player, "message", text, "")
    if text ~= nil and (seconds or 3) > 0 then
        game.after(seconds or 3, function()
            if message_turn[who] == turn then
                kit.show(player, "message", nil)
            end
        end)
    end
end

local function show_screen(player)
    local name = kit.settings.screen
    if not name then
        return
    end
    local ok, err = pcall(game.ui, player, name)
    if not ok then
        game.log("kit.screen: " .. tostring(err) .. "; showing text instead")
        kit.settings.screen = nil
        kit.settings.text_hud = true
    end
end

function kit.screen(name)
    kit.settings.screen = name
    kit.settings.text_hud = name == nil
    if name == nil then
        game.ui(nil, nil)
        return
    end
    for p in names do
        game.hud(p, nil)
        show_screen(p)
    end
end

---------------------------------------------------------------- joining and leaving

game.on("join", function(player, name)
    local known = names[player] ~= nil
    names[player] = name
    -- New players get the values everyone shares.
    for key, value in shared do
        game.ui_set(player, key, value)
    end
    show_screen(player)
    redraw(player)
    if known then
        return
    end
    for _, fn in table.clone(each) do
        fn(player, name)
    end
end)

game.on("leave", function(player, name)
    names[player] = nil
    own[player] = nil
    message_turn[player] = nil
    kit.emit("leave", player, name)
end)

return kit
