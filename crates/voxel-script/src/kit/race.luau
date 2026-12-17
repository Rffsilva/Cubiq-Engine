-- kit/race: A timed run from a start line to a finish line, with gates and laps.
--
-- Use: script = "kit/race" on "trigger" boxes: one with role "start", one
--   with role "finish" (or use laps on a circuit, where the start line is
--   also the finish), and optional gates in between that must be passed
--   in order. The clock starts when a player crosses the start.
--
-- Props:
--   role (text, default "start"): "start", "finish" or "gate".
--   race (text, default "race"): name of the race, when a level has several.
--   order (number, default 1): for gates: 1 is the first gate, 2 the next...
--   laps (number, default 0): on the start line of a circuit: how many
--     times round. 0 = not a circuit, the race ends at the "finish" trigger.
--   radius (number, default 2.5): for entities that are not triggers: how
--     close a player must come, metres.
--
-- Functions:
--   race.running(player): name of the race the player is timing, or nil.
--   race.time(player): seconds since they started, or nil.
--   race.best(player, race_name): their best time, or nil.
--   race.stop(player): give up the run.
--   race.results(race_name): finished times this game, fastest first:
--     {{player, name, time}...}.
--
-- Events:
--   "race_start" (player, race_name).
--   "race_gate" (player, race_name, order).
--   "race_lap" (player, race_name, lap, lap_time).
--   "race_finish" (player, race_name, time, is_best).
--
-- Screen values (per player): time ("0:12.3"), lap ("2/3"), best ("0:10.1").

local kit = require("kit/core")

local race = {}

local runs = {} -- player -> {race, t0, lap, lap_t0, gate}
local gates = {} -- race name -> highest gate order
local laps = {} -- race name -> laps of its start line
local results = {} -- race name -> list

function race.running(player)
    local r = runs[player]
    return r and r.race
end

function race.time(player)
    local r = runs[player]
    return r and (game.time() - r.t0)
end

function race.best(player, name)
    local b = game.prop(player, "best_" .. (name or "race"))
    return if type(b) == "number" then b else nil
end

function race.stop(player)
    if runs[player] then
        runs[player] = nil
        kit.show(player, "time", nil)
        kit.show(player, "lap", nil)
    end
end

function race.results(name)
    return results[name or "race"] or {}
end

local function begin(player, name)
    local now = game.time()
    runs[player] = { race = name, t0 = now, lap = 1, lap_t0 = now, gate = 1 }
    kit.show(player, "time", kit.time_text(0), "Time")
    if (laps[name] or 0) > 1 then
        kit.show(player, "lap", "1/" .. laps[name], "Lap")
    end
    local best = race.best(player, name)
    if best then
        kit.show(player, "best", kit.time_text(best), "Best")
    end
    kit.message(player, "Go!", 1.5)
    pcall(game.sound_to, player, "beep")
    kit.emit("race_start", player, name)
end

local function finish(player, r)
    local time = game.time() - r.t0
    runs[player] = nil
    local best = race.best(player, r.race)
    local is_best = best == nil or time < best
    if is_best then
        game.set_prop(player, "best_" .. r.race, time)
        kit.show(player, "best", kit.time_text(time), "Best")
    end
    kit.show(player, "time", kit.time_text(time), "Time")
    local list = results[r.race]
    if not list then
        list = {}
        results[r.race] = list
    end
    table.insert(list, { player = player, name = kit.name(player), time = time })
    table.sort(list, function(a, b)
        return a.time < b.time
    end)
    kit.message(player, "Finished in " .. kit.time_text(time) .. (if is_best then " - your best!" else ""), 4)
    pcall(game.sound_to, player, "goal")
    kit.emit("race_finish", player, r.race, time, is_best)
end

local function cross(self, player)
    if not kit.is_player(player) or game.prop(player, "dead") then
        return
    end
    local name = self.race
    local r = runs[player]
    if r and r.race ~= name then
        r = nil
    end
    local all_gates = r ~= nil and r.gate > (gates[name] or 0)
    if self.role == "start" then
        local n = self.laps
        if r == nil or n < 1 then
            begin(player, name)
        elseif all_gates and game.time() - r.lap_t0 >= 3 then
            local now = game.time()
            kit.emit("race_lap", player, name, r.lap, now - r.lap_t0)
            if r.lap >= n then
                finish(player, r)
            else
                r.lap += 1
                r.lap_t0 = now
                r.gate = 1
                kit.show(player, "lap", r.lap .. "/" .. n, "Lap")
                pcall(game.sound_to, player, "beep")
            end
        end
    elseif self.role == "gate" then
        if r and r.gate == self.order then
            r.gate += 1
            pcall(game.sound_to, player, "beep")
            kit.emit("race_gate", player, name, self.order)
        end
    elseif self.role == "finish" then
        if r and all_gates then
            finish(player, r)
        elseif r then
            kit.message(player, "You missed a gate!", 2)
        end
    end
end

game.every(0.1, function()
    for player, r in runs do
        if game.entity(player) == nil then
            runs[player] = nil
        else
            kit.show(player, "time", kit.time_text(game.time() - r.t0), "Time")
        end
    end
end)

kit.on("leave", function(player)
    runs[player] = nil
end)

function race.init(self)
    local id = self.id
    self.role = kit.prop(id, "role", "start")
    self.race = kit.prop(id, "race", "race")
    self.order = kit.prop(id, "order", 1)
    self.laps = kit.prop(id, "laps", 0)
    self.radius = kit.prop(id, "radius", 2.5)
    self.trigger = self.kind == "trigger"
    self.pos = game.entity(id).pos
    self.near = {}
    if self.role == "gate" then
        gates[self.race] = math.max(gates[self.race] or 0, self.order)
    elseif self.role == "start" then
        laps[self.race] = self.laps
    end
end

function race.enter(self, who)
    cross(self, who)
end

function race.tick(self)
    if self.trigger or (game.tick() + self.id) % 2 ~= 0 then
        return
    end
    for _, p in kit.players() do
        local near = kit.reach(p.pos, self.pos, self.radius)
        if near and not self.near[p.id] then
            cross(self, p.id)
        end
        self.near[p.id] = near or nil
    end
end

return race
