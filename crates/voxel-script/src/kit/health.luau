-- kit/health: Hit points for players and other entities: damage, healing, death and respawn.
--
-- Use: local health = require("kit/health") in a script, or script =
--   "kit/health" on an entity that should have hit points. Players get
--   health as soon as anything uses this module. A dead player comes back
--   after a moment at their last checkpoint (kit/checkpoint), or where they
--   started. Other entities are removed when they die. All damage in a
--   game goes through game.damage(target, amount, source): this module
--   listens to it, so weapons (kit/weapon), projectiles (game.shoot),
--   enemies, kill zones and your own scripts all hurt in the same way.
--   Only players and entities with an `hp` prop can be hurt.
--
-- Props:
--   max_hp (number, default 100): full health of this entity.
--   hp (number, default max_hp): health it starts with.
--   keep (true/false, default false): stay in the game after dying.
--   On an entity of kind "rules" the props set the players' health instead:
--   max_hp (default 100), respawn_time (seconds, default 2; -1 = stay
--   dead until health.respawn), safe_time (seconds without damage after
--   respawning, default 1.5), regen (health per second, default 0),
--   damage_numbers (true/false, default false: show the damage taken as
--   rising numbers over whoever took it, game.float_text).
--
-- Functions:
--   health.get(id), health.max(id): current and full health.
--   health.damage(id, amount, by): take health away; `by` (optional) is the
--     entity that did it. Returns true if this killed it. The same as
--     game.damage(id, amount, by).
--   health.heal(id, amount): give health back, up to full.
--   health.set_max(id, max): change full health (and fill it up).
--   health.kill(id, by): kill at once.
--   health.respawn(player): bring a player back now, at full health.
--   health.is_dead(id): true while a player waits to respawn.
--   health.filter(fn): fn(id, amount, by) runs before damage is taken and
--     returns the amount that gets through: armour, shields, immunity
--     (0: nothing). Several run in the order they were added.
--   health.settings: player_max, respawn_time, safe_time, regen,
--     damage_numbers (the same as the "rules" props).
--
-- Events:
--   "damage" (id, amount, by, hp_left): something lost health.
--   "death" (id, by): a player or entity died.
--   "respawn" (player): a player came back.
--
-- Screen values: health, max_health (per player).

local kit = require("kit/core")

local health = {}

health.settings = {
    player_max = 100,
    respawn_time = 2,
    safe_time = 1.5,
    regen = 0,
    damage_numbers = false,
}

-- A rising number over whoever took damage (with damage_numbers on).
local function number(id, amount)
    if not health.settings.damage_numbers then
        return
    end
    local e = game.entity(id)
    if e then
        local text = tostring(math.floor(amount + 0.5))
        pcall(game.float_text, {x = e.pos.x, y = e.pos.y + 1.9, z = e.pos.z}, "-" .. text, {color = "#ff5a4a", height = 0})
    end
end

local safe_until = {}

function health.max(id)
    local m = game.prop(id, "max_hp")
    if type(m) == "number" and m > 0 then
        return m
    end
    return health.settings.player_max
end

function health.get(id)
    local hp = game.prop(id, "hp")
    if type(hp) ~= "number" then
        return health.max(id)
    end
    return hp
end

function health.is_dead(id)
    return game.prop(id, "dead") == true
end

local function show(id)
    if kit.is_player(id) then
        kit.show(id, "health", math.ceil(health.get(id)), "Health")
        kit.show(id, "max_health", health.max(id), false)
    end
end

local function store(id, hp)
    game.set_prop(id, "hp", hp)
    show(id)
end

function health.set_max(id, max)
    if game.entity(id) == nil then
        return
    end
    game.set_prop(id, "max_hp", max)
    store(id, max)
end

function health.heal(id, amount)
    if game.entity(id) == nil or health.is_dead(id) then
        return
    end
    store(id, math.min(health.max(id), health.get(id) + (amount or 0)))
end

function health.respawn(player)
    local e = game.entity(player)
    if e == nil then
        return
    end
    local at = kit.vec(e.props.checkpoint) or kit.vec(e.props.spawn_pos) or e.pos
    local yaw = e.props.checkpoint_yaw
    game.move(player, { x = at.x, y = at.y + 0.1, z = at.z }, if type(yaw) == "number" then yaw else nil)
    game.set_prop(player, "dead", nil)
    safe_until[player] = game.time() + health.settings.safe_time
    store(player, health.max(player))
    kit.emit("respawn", player)
end

local function die(id, by)
    local player = kit.is_player(id)
    game.set_prop(id, "hp", 0)
    if player then
        game.set_prop(id, "dead", true)
        show(id)
        kit.message(id, "You are out! Coming back...", math.max(1, health.settings.respawn_time))
        pcall(game.sound_to, id, "hurt")
    end
    kit.emit("death", id, by)
    if player then
        local wait = health.settings.respawn_time
        if wait >= 0 then
            game.after(math.max(wait, 0.05), function()
                if health.is_dead(id) then
                    health.respawn(id)
                end
            end)
        end
    elseif game.entity(id) ~= nil and not game.prop(id, "keep") then
        game.remove(id)
    end
end

local filters = {}

function health.filter(fn)
    table.insert(filters, fn)
end

-- Every game.damage call ends up here.
local function take(id, amount, by)
    amount = amount or 0
    if amount <= 0 or game.entity(id) == nil or health.is_dead(id) then
        return false
    end
    if not kit.is_player(id) and type(game.prop(id, "hp")) ~= "number" then
        -- Things without health (props, platforms, debris) shrug it off.
        return false
    end
    if (safe_until[id] or 0) > game.time() then
        return false
    end
    for _, fn in filters do
        amount = fn(id, amount, by) or amount
        if amount <= 0 then
            return false
        end
    end
    local hp = health.get(id) - amount
    number(id, amount)
    if hp <= 0 then
        kit.emit("damage", id, amount, by, 0)
        die(id, by)
        return true
    end
    store(id, hp)
    kit.emit("damage", id, amount, by, hp)
    return false
end

game.on("damage", take)

function health.damage(id, amount, by)
    if type(amount) ~= "number" or game.entity(id) == nil then
        return false
    end
    return game.damage(id, amount, by)
end

function health.kill(id, by)
    if game.entity(id) == nil or health.is_dead(id) then
        return
    end
    safe_until[id] = nil
    die(id, by)
end

-- Players: full health on joining, and remember where they started.
kit.each_player(function(player)
    local e = game.entity(player)
    if e and e.props.spawn_pos == nil then
        game.set_prop(player, "spawn_pos", e.pos)
    end
    if e and e.props.dead then
        health.respawn(player)
    elseif e and type(e.props.hp) ~= "number" then
        store(player, health.max(player))
    else
        show(player)
    end
end)

kit.on("leave", function(player)
    safe_until[player] = nil
end)

game.every(1, function()
    local regen = health.settings.regen
    if regen <= 0 then
        return
    end
    for _, p in game.players() do
        if not health.is_dead(p) and health.get(p) < health.max(p) then
            health.heal(p, regen)
        end
    end
end)

function health.init(self)
    if self.kind == "rules" then
        local s = health.settings
        s.player_max = kit.prop(self.id, "max_hp", s.player_max)
        s.respawn_time = kit.prop(self.id, "respawn_time", s.respawn_time)
        s.safe_time = kit.prop(self.id, "safe_time", s.safe_time)
        s.regen = kit.prop(self.id, "regen", s.regen)
        s.damage_numbers = kit.prop(self.id, "damage_numbers", s.damage_numbers)
        for _, p in game.players() do
            if game.prop(p, "max_hp") == nil and not health.is_dead(p) then
                store(p, s.player_max)
            end
        end
        return
    end
    if type(game.prop(self.id, "max_hp")) ~= "number" then
        game.set_prop(self.id, "max_hp", 100)
    end
    if type(game.prop(self.id, "hp")) ~= "number" then
        game.set_prop(self.id, "hp", health.max(self.id))
    end
end

return health
