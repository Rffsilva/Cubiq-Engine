-- kit/enemy: A walking enemy that chases players it can see and hurts them on touch.
--
-- Use: script = "kit/enemy" on an entity with rig = "player" (or your own
--   rig), or let a kit/spawner make them. Players lose health (kit/health).
--   Players beat an enemy with a weapon (kit/weapon; any game.damage
--   hurts it) or by jumping on its head. An enemy that is hit goes after
--   whoever hit it. For enemies that patrol, shoot or flee use kit/npc.
--
-- Props:
--   damage (number, default 10): health a touch takes from a player.
--   hit_every (number, default 1): seconds between its hits.
--   reach (number, default 1.4): how close counts as touching, metres.
--   attack_clip (text, default "attack"): the clip it plays as it winds up
--     a hit, if its rig has it; "" = none.
--   windup (number, default: the clip's "hit" event): seconds from the
--     start of a hit to the blow, while it stands still. With no such
--     event the blow comes at 0.6 of the clip, without a clip after 0.3 s.
--     It lands only if the target is still within reach and the enemy was
--     not stunned (busy_until) or beaten meanwhile. 0 = at once, on touch.
--   sight (number, default 20): how far it notices players, metres.
--   needs_sight (true/false, default true): only chase players it can
--     really see (not through walls).
--   run (true/false, default false): it runs instead of walking.
--   max_hp (number, default 30): its health (a weapon's damage takes from it).
--   hurt_effect (text, default "sparks"): effect shown on it when it is hit.
--   stomp (true/false, default true): a player landing on it hurts it.
--   stomp_damage (number, default 1000): health a stomp takes from it.
--   points (number, default 1): score for the player who beats it (kit/score).
--   targets (text, default "player"): what it goes after, a list of
--     entity kinds: "player,pet" also hunts pets, "pet" only pets. Others
--     need an `hp` prop to be hurt (kit/health).
--
-- Any script can take an enemy over for a while (stunned, frozen, scared,
-- in a cutscene): game.set_prop(id, "busy_until", game.time() + 3) and it
-- neither looks, walks nor hits by itself until then (game.stop(id) first,
-- or send it somewhere with game.walk_to). A player whose `hidden` prop is
-- true is not noticed or chased.
--
-- Functions:
--   enemy.count(): enemies alive now.
--   enemy.clear(): remove them all.
--
-- Events:
--   "enemy_windup" (enemy_id, player): an enemy starts a hit (a sound, a flash).
--   "enemy_hit" (enemy_id, player, damage): an enemy hurt a player.
--   "enemy_down" (enemy_id, player): a player beat an enemy (player may be nil).
--   Also "death" from kit/health for both players and enemies.

local kit = require("kit/core")
local health = require("kit/health")
local score = require("kit/score")

local enemy = {}

local all = {}

local function busy(id)
    return (game.prop(id, "busy_until") or 0) > game.time()
end

-- Players (and other targets) it leaves alone.
local function unseen(id)
    return game.prop(id, "dead") or game.prop(id, "hidden")
end

-- What it may go after now: {id, pos} for every target of its kinds.
local function candidates(self)
    if self.kinds.player and not self.others then
        return kit.players()
    end
    local out = {}
    if self.kinds.player then
        for _, p in kit.players() do
            table.insert(out, p)
        end
    end
    for kind in self.kinds do
        if kind ~= "player" then
            for _, id in game.entities(kind) do
                local e = game.entity(id)
                if e and id ~= self.id then
                    table.insert(out, { id = id, pos = e.pos })
                end
            end
        end
    end
    return out
end

local function is_target(self, id)
    if kit.is_player(id) then
        return self.kinds.player == true
    end
    local e = game.entity(id)
    return e ~= nil and self.kinds[e.kind] == true
end

function enemy.count()
    local n = 0
    for _ in all do
        n += 1
    end
    return n
end

function enemy.clear()
    for id in all do
        if game.entity(id) ~= nil then
            game.remove(id)
        end
    end
end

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
    kit.emit("enemy_down", id, killer)
end)

-- Hit by a player: show it, and go after them even without seeing them.
kit.on("damage", function(id, _, by, left)
    local self = all[id]
    if not self or left <= 0 then
        return
    end
    local e = game.entity(id)
    if e then
        kit.effect(self.hurt_effect, { x = e.pos.x, y = e.pos.y + 1, z = e.pos.z })
    end
    if by and by ~= self.target and is_target(self, by) and not unseen(by) and not busy(id) then
        local ok, found = pcall(game.follow, id, by, 0.8, { run = self.run, later = true })
        if ok and found then
            self.target = by
        end
    end
end)

local function drop_target(self)
    if self.target then
        self.target = nil
        game.stop(self.id)
    end
end

local function think(self)
    local e = game.entity(self.id)
    if e == nil or busy(self.id) or kit.winding(self.id) then
        return
    end
    local t = self.target
    if t then
        local te = game.entity(t)
        if te == nil or te.props.dead or te.props.hidden or kit.dist(te.pos, e.pos) > self.sight * 1.5 then
            drop_target(self)
        elseif not game.walking(self.id) then
            -- Lost the path (it got stuck or was stopped): look again.
            self.target = nil
        end
    end
    if self.target then
        return
    end
    -- The nearest one it can see and get to.
    local near = {}
    for _, p in candidates(self) do
        local d = kit.dist(p.pos, e.pos)
        if d <= self.sight and not unseen(p.id) then
            table.insert(near, { id = p.id, d = d })
        end
    end
    table.sort(near, function(a, b)
        return if a.d == b.d then a.id < b.id else a.d < b.d
    end)
    for _, p in near do
        if not self.needs_sight or game.can_see(self.id, p.id) then
            local ok, found = pcall(game.follow, self.id, p.id, 0.8, { run = self.run, later = true })
            if ok and found then
                self.target = p.id
            end
            return
        end
    end
end

function enemy.init(self)
    local id = self.id
    self.damage = kit.prop(id, "damage", 10)
    self.hit_every = kit.prop(id, "hit_every", 1)
    self.reach = kit.prop(id, "reach", 1.4)
    self.attack_clip = kit.prop(id, "attack_clip", "attack")
    self.windup = kit.prop(id, "windup", nil)
    self.sight = kit.prop(id, "sight", 20)
    self.needs_sight = kit.prop(id, "needs_sight", true)
    self.run = kit.prop(id, "run", false)
    self.stomp = kit.prop(id, "stomp", true)
    self.stomp_damage = kit.prop(id, "stomp_damage", 1000)
    self.points = kit.prop(id, "points", 1)
    self.hurt_effect = kit.prop(id, "hurt_effect", "sparks")
    self.kinds = {}
    self.others = false
    for kind in string.gmatch(tostring(kit.prop(id, "targets", "player")), "[^,%s]+") do
        self.kinds[kind] = true
        if kind ~= "player" then
            self.others = true
        end
    end
    if type(game.prop(id, "max_hp")) ~= "number" then
        game.set_prop(id, "max_hp", 30)
    end
    if type(game.prop(id, "hp")) ~= "number" then
        game.set_prop(id, "hp", game.prop(id, "max_hp"))
    end
    self.next_hit = 0
    self.last_y = {}
    all[id] = self
    -- Enemies take turns looking for players, so their path searches spread out.
    self.timer = game.every(0.5 + (id % 7) / 30, function()
        think(self)
    end)
end

function enemy.removed(self)
    all[self.id] = nil
    kit.end_windup(self.id)
    game.cancel(self.timer)
end

function enemy.stuck(self)
    self.target = nil
end

function enemy.tick(self)
    -- A slow moment can cut a script's step short: finish setting up.
    if not self.timer then
        enemy.init(self)
    end
    local e = game.entity(self.id)
    if e == nil or busy(self.id) then
        return
    end
    local pos = e.pos
    local now = game.time()
    for _, p in candidates(self) do
        local q = p.pos
        local dx, dz = q.x - pos.x, q.z - pos.z
        local flat = dx * dx + dz * dz
        local above = q.y - pos.y
        local before = self.last_y[p.id]
        self.last_y[p.id] = q.y
        if flat < 9 and not unseen(p.id) then
            if self.stomp and kit.is_player(p.id) and flat < 0.7 * 0.7 and above > 0.7 and above < 2.2 and before and q.y < before - 0.01 then
                health.damage(self.id, self.stomp_damage, p.id)
                return
            end
            if now >= self.next_hit and not kit.winding(self.id) and flat <= self.reach * self.reach and math.abs(above) < 1.6 then
                self.next_hit = now + self.hit_every
                local target = p.id
                game.stop(self.id)
                game.move(self.id, pos, math.deg(math.atan2(dz, dx)))
                kit.emit("enemy_windup", self.id, target)
                kit.windup(self.id, self.attack_clip, self.windup, 0.3, function()
                    local me, te = game.entity(self.id), game.entity(target)
                    if me == nil or te == nil or unseen(target) or busy(self.id) or health.get(self.id) <= 0 then
                        return
                    end
                    -- Stepped out of reach: the blow misses.
                    local rx, rz = te.pos.x - me.pos.x, te.pos.z - me.pos.z
                    local r = self.reach * 1.25
                    if rx * rx + rz * rz > r * r or math.abs(te.pos.y - me.pos.y) >= 1.6 then
                        return
                    end
                    kit.sound("hurt", te.pos)
                    kit.emit("enemy_hit", self.id, target, self.damage)
                    health.damage(target, self.damage, self.id)
                end)
                return
            end
        end
    end
end

return enemy
