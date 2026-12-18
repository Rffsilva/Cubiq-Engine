-- kit/spawner: Makes new entities every few seconds, up to a limit: enemies, coins, anything.
--
-- Use: script = "kit/spawner" on any entity (kind "spawner"). New
--   entities appear around it, standing on the ground.
--
-- Props:
--   spawn_kind (text, default "enemy"): kind of the entities it makes.
--   spawn_script (text, default "kit/enemy"): their script; "" = none.
--   spawn_rig (text, default "player"): rig that draws and animates them;
--     "" = none (then give spawn_model).
--   spawn_model (text, default ""): prefab that draws them.
--   spawn_size (position, no default): their box size, for triggers and platforms.
--   every (number, default 5): seconds between spawns.
--   max (number, default 5): most of its entities alive at once.
--   total (number, default 0): stop after making this many; 0 = no end.
--   radius (number, default 3): they appear within this many metres.
--   first (number, default 1): seconds before the first one.
--   active (true/false, default true): false = wait for spawner.set_active.
--   follow (true/false, default false): the entities walk after the
--     nearest player (for ones without the kit/enemy script, which chases by itself).
--   give (table, default {}): props every spawned entity gets, like
--     {"damage": 20, "run": true} for kit/enemy.
--   The props can be changed while the game runs with game.set_prop.
--
-- Functions:
--   spawner.set_active(name_or_id, on): start or stop one.
--   spawner.spawn_now(name_or_id, count): make some at once (still at most `max` alive).
--   spawner.alive(name_or_id): how many of its entities are alive.
--   spawner.clear(name_or_id): remove everything it made.
--   spawner.all(): ids of all spawners.
--
-- Events:
--   "spawn" (spawner_id, new_id): it made an entity.

local kit = require("kit/core")

local spawner = {}

local all = {}

local function lookup(name_or_id)
    local id = name_or_id
    if type(id) == "string" then
        id = game.find(id)
    end
    return id and all[id]
end

local function alive(self)
    local keep = {}
    for _, id in self.children do
        if game.entity(id) ~= nil then
            table.insert(keep, id)
        end
    end
    self.children = keep
    return #keep
end

local function text_prop(id, key, default)
    local v = kit.prop(id, key, default)
    if type(v) ~= "string" or v == "" then
        return nil
    end
    return v
end

local function spawn_one(self)
    local id = self.id
    local total = kit.prop(id, "total", 0)
    if total > 0 and self.made >= total then
        return nil
    end
    if alive(self) >= kit.prop(id, "max", 5) then
        return nil
    end
    local e = game.entity(id)
    if e == nil then
        return nil
    end
    local r = kit.prop(id, "radius", 3) * math.sqrt(game.random())
    local a = game.random() * math.pi * 2
    local x, z = e.pos.x + math.cos(a) * r, e.pos.z + math.sin(a) * r
    local y = game.ground(x, z)
    if y == nil or math.abs(y - e.pos.y) > 4 then
        x, y, z = e.pos.x, e.pos.y, e.pos.z
    end
    local give = game.prop(id, "give")
    local rig = text_prop(id, "spawn_rig", "player")
    local model = text_prop(id, "spawn_model", "")
    if model then
        rig = text_prop(id, "spawn_rig", "")
    end
    local child = game.spawn({
        kind = kit.prop(id, "spawn_kind", "enemy"),
        pos = { x = x, y = y + 0.05, z = z },
        yaw = game.random(0, 359),
        script = text_prop(id, "spawn_script", "kit/enemy"),
        rig = rig,
        model = model,
        size = kit.vec(game.prop(id, "spawn_size")),
        props = if type(give) == "table" then give else nil,
    })
    self.made += 1
    table.insert(self.children, child)
    kit.emit("spawn", id, child)
    return child
end

local function step(self)
    local id = self.id
    if game.entity(id) == nil then
        return
    end
    local now = game.time()
    if kit.prop(id, "active", true) and self.active ~= false and now >= self.next_at then
        self.next_at = now + math.max(0.1, kit.prop(id, "every", 5))
        spawn_one(self)
    end
    if kit.prop(id, "follow", false) then
        for _, child in self.children do
            if game.entity(child) ~= nil and not game.walking(child) then
                local e = game.entity(child)
                local target = kit.nearest_player(e.pos, 200)
                if target then
                    pcall(game.follow, child, target, 1.5)
                    break -- one path search per look, to spread the work
                end
            end
        end
    end
end

function spawner.set_active(name_or_id, on)
    local self = lookup(name_or_id)
    if self then
        self.active = on and true or false
        game.set_prop(self.id, "active", self.active)
        if self.active then
            self.next_at = math.min(self.next_at, game.time() + kit.prop(self.id, "first", 1))
        end
    end
end

function spawner.spawn_now(name_or_id, count)
    local self = lookup(name_or_id)
    local made = 0
    if self then
        for _ = 1, count or 1 do
            if spawn_one(self) then
                made += 1
            end
        end
    end
    return made
end

function spawner.alive(name_or_id)
    local self = lookup(name_or_id)
    return if self then alive(self) else 0
end

function spawner.clear(name_or_id)
    local self = lookup(name_or_id)
    if self then
        for _, id in self.children do
            if game.entity(id) ~= nil then
                game.remove(id)
            end
        end
        self.children = {}
    end
end

function spawner.all()
    local ids = {}
    for id in all do
        table.insert(ids, id)
    end
    table.sort(ids)
    return ids
end

function spawner.init(self)
    self.children = {}
    self.made = 0
    self.next_at = game.time() + kit.prop(self.id, "first", 1)
    all[self.id] = self
    self.timer = game.every(0.5, function()
        step(self)
    end)
end

function spawner.removed(self)
    all[self.id] = nil
    game.cancel(self.timer)
end

return spawner
