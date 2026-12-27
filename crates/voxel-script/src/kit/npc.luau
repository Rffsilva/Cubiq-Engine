-- kit/npc: A character with a mind of its own: it stands guard or patrols, chases and attacks players it sees, flees when badly hurt and goes back home.
--
-- Use: script = "kit/npc" on an entity with rig = "player" (or your own
--   rig). It is always in one state, shown in its `state` prop: "idle"
--   (standing at home), "patrol" (walking between its points), "chase"
--   (going after a player it saw), "attack" (close enough to strike),
--   "flee" (badly hurt, running away) or "return" (walking home after it
--   lost the player or went too far). It finds its way round walls. It has
--   health (kit/health): weapons and game.damage hurt it, and at home it
--   slowly heals.
--
-- Props:
--   patrol (list of positions, default none): points it walks between in
--     turn, like [[5, 0, 0], [5, 0, 8]]; none = it stands at home.
--   wait (number, default 1.5): seconds it rests at each patrol point.
--   hostile (true/false, default true): chase and attack players it sees.
--     false = peaceful: it never attacks, and runs away when hurt.
--   sight (number, default 14): how far it notices players, metres.
--   needs_sight (true/false, default true): only notice players it can
--     really see (not through walls).
--   leash (number, default 30): how far from home it chases, metres;
--     further out it gives up and returns.
--   forget (number, default 3): seconds it keeps after a player it can no
--     longer see before giving up.
--   attack (text, default "melee"): "melee" (strikes from close), "ranged"
--     (stops at a distance and shoots) or "none" (only follows).
--   damage (number, default 10): health one of its attacks takes.
--   range (number, default 1.8 for melee, 12 for ranged): how close it
--     must be to attack, metres.
--   cooldown (number, default 1.2): seconds between its attacks.
--   attack_clip (text, default "attack", ranged "shoot" or else "attack"):
--     the clip it plays as it winds up, if its rig has it; "" = none.
--   windup (number, default: the clip's "hit" or "launch" event): seconds
--     from the start of an attack to the blow, while it stands still. With
--     no such event the blow comes at 0.6 of the clip, without a clip after
--     0.3 s. It lands only if the target is still within reach (melee) and
--     it was not stunned (busy_until) or beaten meanwhile. 0 = at once.
--   speed (number, default 25): ranged: how fast its projectile flies, m/s.
--   gravity (number, default 0): ranged: how much its projectile drops, m/s².
--   explode (number, default 0): ranged: its projectile blows a hole of
--     this radius, metres.
--   effect (text, default "sparks"): effect where its attack hits.
--   sound (text, default "whoosh"): sound of its attack.
--   model (text, default ""): ranged: prefab drawn as its projectile.
--   flee_below (number, default 0.25): it flees when its health is under
--     this share of full health; 0 = it never flees.
--   flee_time (number, default 5): seconds it runs before heading home.
--   heal (number, default 5): health per second it gets back while not
--     fighting or fleeing.
--   run (true/false, default true): it runs when chasing and fleeing.
--   max_hp (number, default 50): its health.
--   points (number, default 2): score for the player who beats it (kit/score).
--   targets (text, default "player"): what it goes after, a list of
--     entity kinds: "player,pet" also hunts pets, "pet" only pets.
--   home (position, default where it was placed): where it returns to.
--
-- Any script can take an npc over for a while (stunned, frozen, scared,
-- in a cutscene): game.set_prop(id, "busy_until", game.time() + 3) and it
-- neither looks, walks nor hits by itself until then (game.stop(id) first,
-- or send it somewhere with game.walk_to). A player whose `hidden` prop is
-- true is not noticed or chased.
--
-- Path searches never make a tick slow: they run in the background
-- (walk_to/follow with `later = true`), each looks at most `path_nodes`
-- places (1000, about 30 m of open ground round it), and all background
-- searches of the game together look at most `nodes_per_tick` places a
-- tick (game.set_path_budget, 2000 by default; the rest go on next tick).
-- A failed way home is tried again a second later. Change them with
-- npc.configure{path_nodes = 3000, nodes_per_tick = 6000}. Searches use
-- each npc's own body: its size, step and jump (game.set_movement).
--
-- Functions:
--   npc.configure(settings): path_nodes and nodes_per_tick, above.
--   npc.state(name_or_id): its state, or nil if there is no such npc.
--   npc.target(name_or_id): the player it is after, or nil.
--   npc.alert(name_or_id, player): send it after a player now.
--   npc.calm(name_or_id): make it give up and walk home.
--   npc.all(): ids of all npcs. npc.count(): how many there are.
--
-- Events:
--   "npc_state" (id, state, before): it changed state.
--   "npc_windup" (id, player): it starts an attack (a sound, a flash).
--   "npc_attack" (id, player): its blow lands, or its shot leaves.
--   "npc_down" (id, player): it was beaten (player may be nil).
--   Also "damage" and "death" from kit/health.

local kit = require("kit/core")
local health = require("kit/health")
local score = require("kit/score")
local weapon = require("kit/weapon")

local npc = {}

local all = {}

local THINK = 0.2

local limits = { path_nodes = 1000, nodes_per_tick = 2000 }

function npc.configure(t)
    for k, v in t do
        if limits[k] == nil then
            error("npc.configure: unknown setting '" .. tostring(k) .. "'; settings are path_nodes and nodes_per_tick", 2)
        end
        if type(v) ~= "number" or v < 1 then
            error("npc.configure: " .. k .. " must be a number of at least 1", 2)
        end
        limits[k] = v
        if k == "nodes_per_tick" then
            game.set_path_budget(v)
        end
    end
end

local function find(x)
    if type(x) == "string" then
        x = game.find(x)
    end
    return x and all[x]
end

function npc.all()
    local ids = {}
    for id in all do
        table.insert(ids, id)
    end
    table.sort(ids)
    return ids
end

function npc.count()
    return #npc.all()
end

function npc.state(name_or_id)
    local self = find(name_or_id)
    return self and self.st
end

function npc.target(name_or_id)
    local self = find(name_or_id)
    return self and self.prey
end

local function set_state(self, state)
    if self.st == state then
        return
    end
    local before = self.st
    self.st = state
    self.since = game.time()
    game.set_prop(self.id, "state", state)
    kit.emit("npc_state", self.id, state, before)
end

-- Start walking to a position (the way is found over the next ticks).
-- False when there is nowhere to stand there.
local function go(self, pos, run, max_nodes)
    max_nodes = max_nodes or limits.path_nodes
    local ok, found = pcall(game.walk_to, self.id, pos, { run = run, max_nodes = max_nodes, later = true })
    return ok and found ~= nil
end

local function rest(self)
    self.prey = nil
    self.rest_until = 0
    set_state(self, if #self.patrol > 0 then "patrol" else "idle")
end

local function go_home(self)
    self.prey = nil
    game.stop(self.id)
    set_state(self, "return")
    self.home_tries = 0
    self.home_retry = 0
    go(self, self.home, false)
end

local function chase(self, player)
    self.prey = player
    self.seen_at = game.time()
    set_state(self, "chase")
    pcall(game.follow, self.id, player, self.stop_at, { run = self.run, max_nodes = limits.path_nodes, later = true })
end

-- The nearest living player it notices from where it stands.
local function look(self, e)
    local best, best_d = nil, self.sight
    local seen = if self.kinds.player then kit.players() else {}
    if self.others then
        seen = table.clone(seen)
        for kind in self.kinds do
            if kind ~= "player" then
                for _, id in game.entities(kind) do
                    local o = game.entity(id)
                    if o and id ~= self.id then
                        table.insert(seen, { id = id, pos = o.pos })
                    end
                end
            end
        end
    end
    for _, p in seen do
        local d = kit.dist(p.pos, e.pos)
        if d <= best_d and not game.prop(p.id, "dead") and not game.prop(p.id, "hidden") and (not self.needs_sight or game.can_see(self.id, p.id)) then
            best, best_d = p.id, d
        end
    end
    return best
end

-- Run to a spot away from the threat (straight away, or a little to a side).
local function flee(self, e, threat)
    self.prey = nil
    self.threat = threat
    self.flee_until = game.time() + self.flee_time
    set_state(self, "flee")
    local te = game.entity(threat)
    local dx, dz = 1, 0
    if te then
        dx, dz = e.pos.x - te.pos.x, e.pos.z - te.pos.z
    end
    local len = math.sqrt(dx * dx + dz * dz)
    if len < 0.01 then
        dx, dz, len = 1, 0, 1
    end
    dx, dz = dx / len, dz / len
    for _, turn in { 0, 0.7, -0.7 } do
        local c, s = math.cos(turn), math.sin(turn)
        local x = e.pos.x + (dx * c - dz * s) * 10
        local z = e.pos.z + (dx * s + dz * c) * 10
        -- A short way only: fleeing ten metres needs no long search.
        local found = go(self, { x = x, y = game.ground(x, z) or e.pos.y, z = z }, self.run, math.min(800, limits.path_nodes))
        if found ~= false then
            return
        end
    end
end

function npc.alert(name_or_id, player)
    local self = find(name_or_id)
    if self and game.entity(player) ~= nil then
        chase(self, player)
    end
end

function npc.calm(name_or_id)
    local self = find(name_or_id)
    if self then
        go_home(self)
    end
end

local function strike(self, e, target, te)
    kit.emit("npc_attack", self.id, target)
    local from = { x = e.pos.x, y = e.pos.y + 1.4, z = e.pos.z }
    local dir = { x = te.pos.x - from.x, y = te.pos.y + 1 - from.y, z = te.pos.z - from.z }
    -- Face the target (it stands still while it strikes from afar).
    if self.attack == "ranged" then
        game.move(self.id, e.pos, math.deg(math.atan2(dir.z, dir.x)))
        weapon.attack(self.id, self.weapon, from, dir)
    else
        kit.sound(self.weapon.sound, from)
        kit.effect(self.weapon.effect, { x = te.pos.x, y = te.pos.y + 1, z = te.pos.z })
        kit.sound("hurt", te.pos)
        game.damage(target, self.damage, self.id)
    end
end

-- An attack players see coming: it stops, faces the target and plays
-- its clip; the blow comes when kit.windup says, if it still can.
local function windup(self, e, target, te)
    game.stop(self.id)
    game.move(self.id, e.pos, math.deg(math.atan2(te.pos.z - e.pos.z, te.pos.x - e.pos.x)))
    kit.emit("npc_windup", self.id, target)
    kit.windup(self.id, self.attack_clip, self.windup, 0.3, function()
        local me, now_te = game.entity(self.id), game.entity(target)
        if me == nil or now_te == nil or me.props.dead or now_te.props.dead then
            return
        end
        if (me.props.busy_until or 0) > game.time() or health.get(self.id) <= 0 then
            return
        end
        -- Stepped out of reach: the blow misses.
        if self.attack ~= "ranged" and kit.dist(now_te.pos, me.pos) > self.range * 1.25 then
            return
        end
        strike(self, me, target, now_te)
    end)
end

local function think(self)
    local e = game.entity(self.id)
    if e == nil or (e.props.busy_until or 0) > game.time() or kit.winding(self.id) then
        return
    end
    local now = game.time()
    local state = self.st
    local calm = state == "idle" or state == "patrol" or state == "return"
    local hp, max = health.get(self.id), health.max(self.id)
    local weak = self.flee_below > 0 and hp < max * self.flee_below

    if weak and state ~= "flee" then
        local threat = self.prey or look(self, e)
        if threat then
            flee(self, e, threat)
            return
        end
    end
    if calm then
        if hp < max and self.heal > 0 then
            health.heal(self.id, self.heal * THINK)
        end
        if self.hostile and not weak then
            local p = look(self, e)
            local pe = p and game.entity(p)
            if pe and kit.dist(pe.pos, self.home) <= self.leash then
                chase(self, p)
                return
            end
        end
    end

    if state == "patrol" then
        if not game.walking(self.id) then
            if self.rest_until == nil then
                -- Just got there: wait a moment.
                self.rest_until = now + self.wait
            elseif now >= self.rest_until then
                self.at = self.at % #self.patrol + 1
                if go(self, self.patrol[self.at], false) then
                    self.rest_until = nil
                else
                    self.rest_until = now + 1
                end
            end
        end
    elseif state == "return" then
        if not game.walking(self.id) and now >= (self.home_retry or 0) then
            self.home_tries += 1
            if kit.dist(e.pos, self.home) < 1.2 or self.home_tries > 15 then
                rest(self)
            elseif go(self, self.home, false) == false then
                -- No way home from here: look again in a second.
                self.home_retry = now + 1
            end
        end
    elseif state == "flee" then
        local te = self.threat and game.entity(self.threat)
        if te == nil or te.props.dead or now >= self.flee_until or kit.dist(te.pos, e.pos) > self.sight * 1.5 then
            go_home(self)
        elseif not game.walking(self.id) then
            flee(self, e, self.threat)
        end
    elseif state == "chase" or state == "attack" then
        local t = self.prey
        local te = t and game.entity(t)
        if te == nil or te.props.dead or te.props.hidden then
            go_home(self)
            return
        end
        local d = kit.dist(te.pos, e.pos)
        local visible = d <= self.sight * 1.5 and (not self.needs_sight or game.can_see(self.id, t))
        if visible then
            self.seen_at = now
        end
        if now - self.seen_at > self.forget or kit.dist(e.pos, self.home) > self.leash then
            go_home(self)
        elseif self.attack ~= "none" and visible and d <= self.range then
            if state ~= "attack" then
                set_state(self, "attack")
                if self.attack == "ranged" then
                    game.stop(self.id)
                end
            end
            if now >= self.next_attack then
                self.next_attack = now + self.cooldown
                windup(self, e, t, te)
            end
        else
            set_state(self, "chase")
            if not game.walking(self.id) then
                pcall(game.follow, self.id, t, self.stop_at, { run = self.run, max_nodes = limits.path_nodes, later = true })
            end
        end
    end
end

-- Hit by a player: go after them, seen or not.
kit.on("damage", function(id, _, by, left)
    local self = all[id]
    local by_e = by and game.entity(by)
    if not self or left <= 0 or not by_e or not (if kit.is_player(by) then self.kinds.player else self.kinds[by_e.kind]) then
        return
    end
    local state = self.st
    if (game.prop(id, "busy_until") or 0) > game.time() then
        return
    end
    if self.hostile and (state == "idle" or state == "patrol" or state == "return") then
        chase(self, by)
    elseif not self.hostile and state ~= "flee" then
        local e = game.entity(id)
        if e then
            flee(self, e, by)
        end
    end
end)

kit.on("death", function(id, by)
    local self = all[id]
    if not self then
        return
    end
    local e = game.entity(id)
    if e then
        kit.effect("smoke", { x = e.pos.x, y = e.pos.y + 0.8, z = e.pos.z })
        kit.sound("impact", e.pos)
    end
    local killer = if by and kit.is_player(by) then by else nil
    if killer and self.points ~= 0 then
        score.add(killer, self.points)
    end
    kit.emit("npc_down", id, killer)
end)

function npc.init(self)
    local id = self.id
    local e = game.entity(id)
    self.patrol = {}
    local points = kit.prop(id, "patrol", {})
    if type(points) == "table" then
        for _, p in points do
            local v = kit.vec(p)
            if v then
                table.insert(self.patrol, v)
            end
        end
    end
    self.wait = kit.prop(id, "wait", 1.5)
    self.hostile = kit.prop(id, "hostile", true)
    self.sight = kit.prop(id, "sight", 14)
    self.kinds = {}
    self.others = false
    for kind in string.gmatch(tostring(kit.prop(id, "targets", "player")), "[^,%s]+") do
        self.kinds[kind] = true
        if kind ~= "player" then
            self.others = true
        end
    end
    self.needs_sight = kit.prop(id, "needs_sight", true)
    self.leash = kit.prop(id, "leash", 30)
    self.forget = kit.prop(id, "forget", 3)
    self.attack = kit.prop(id, "attack", "melee")
    if not self.hostile then
        self.attack = "none"
    end
    self.damage = kit.prop(id, "damage", 10)
    self.range = kit.prop(id, "range", if self.attack == "ranged" then 12 else 1.8)
    self.cooldown = kit.prop(id, "cooldown", 1.2)
    local clips = game.clips(id)
    local clip = if self.attack == "ranged" and clips.shoot then "shoot" else "attack"
    self.attack_clip = kit.prop(id, "attack_clip", clip)
    self.windup = kit.prop(id, "windup", nil)
    self.flee_below = kit.prop(id, "flee_below", 0.25)
    self.flee_time = kit.prop(id, "flee_time", 5)
    self.heal = kit.prop(id, "heal", 5)
    self.run = kit.prop(id, "run", true)
    self.points = kit.prop(id, "points", 2)
    self.home = kit.vec(kit.prop(id, "home", nil)) or e.pos
    self.weapon = {
        name = if e.name ~= "" then e.name else "npc",
        mode = if self.attack == "ranged" then "ranged" else "melee",
        damage = self.damage,
        range = self.range * 2.5,
        speed = kit.prop(id, "speed", 25),
        gravity = kit.prop(id, "gravity", 0),
        explode = kit.prop(id, "explode", 0),
        effect = kit.prop(id, "effect", "sparks"),
        sound = kit.prop(id, "sound", "whoosh"),
        model = kit.prop(id, "model", ""),
    }
    -- How close it walks: within reach for melee, well inside range to shoot.
    self.stop_at = if self.attack == "ranged" then math.max(1.5, self.range * 0.7) else math.max(0.8, self.range * 0.55)
    if type(game.prop(id, "max_hp")) ~= "number" then
        game.set_prop(id, "max_hp", 50)
    end
    if type(game.prop(id, "hp")) ~= "number" then
        game.set_prop(id, "hp", game.prop(id, "max_hp"))
    end
    self.at = 0
    self.next_attack = 0
    self.seen_at = 0
    self.home_tries = 0
    all[id] = self
    rest(self)
    -- Npcs take turns thinking, so their path searches spread out.
    self.timer = game.every(THINK + (id % 5) / 30, function()
        think(self)
    end)
end

function npc.removed(self)
    all[self.id] = nil
    kit.end_windup(self.id)
    game.cancel(self.timer)
end

function npc.stuck(self)
    -- The next thought picks a new way.
    self.rest_until = nil
end

return npc
