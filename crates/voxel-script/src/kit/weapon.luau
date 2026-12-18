-- kit/weapon: A weapon players attack with: a melee swing, a shot or an explosive, on the attack button.
--
-- Use: script = "kit/weapon" on an entity. On an entity of kind "rules"
--   every player holds the weapon from the start. On any other entity
--   (give it a model) the weapon lies in the level and a player who walks
--   up to it takes it. Players attack with the primary action (left mouse
--   or F in the editor; bots: play_step with act = "primary"), aiming
--   where they look. What is hit takes game.damage, so players, kit/enemy,
--   kit/npc and anything with kit/health lose health. The weapon's name is
--   the entity's name.
--
-- Props:
--   mode (text, default "melee"): "melee" (a swing that hits what is
--     right in front) or "ranged" (a shot).
--   damage (number, default 10): health one hit takes.
--   range (number, default 2.2 for melee, 40 for ranged): how far it
--     reaches, metres.
--   cooldown (number, default 0.4): seconds between attacks.
--   button (text, default "primary"): "primary" or "secondary".
--   speed (number, default 40): ranged: how fast the projectile flies,
--     metres per second; 0 = it hits at once, in a straight line.
--   gravity (number, default 0): ranged: how much the projectile drops,
--     m/s² (9.8 for an arrow or a thrown thing).
--   explode (number, default 0): ranged: the projectile blows a hole of
--     this radius (metres, up to 4) into the world where it lands and
--     hurts everything in it; loose pieces fall.
--   effect (text, default "sparks"): effect where it hits; "" = none.
--   sound (text, default "whoosh"): sound of the attack; "" = none.
--   hit_sound (text, default "impact"): sound where it hits; "" = none.
--   model (text, default ""): ranged: prefab drawn as the projectile.
--   clip (text, default ""): clip of the attacker's rig played on each attack.
--   take_radius (number, default 1.2): how close a player must come to
--     take a weapon that lies in the level, metres.
--   keep (true/false, default false): a weapon lying in the level stays
--     there after someone took it, so everyone can have one.
--
-- Functions:
--   weapon.give(player, config): hand a player a weapon; config is a table
--     of the props above plus name, or the name or id of a weapon entity.
--   weapon.take(player): take a player's weapon away.
--   weapon.of(player): the config of the weapon a player holds, or nil.
--   weapon.attack(attacker, config, from, dir): make any entity attack
--     from a position in a direction (kit/npc uses it). Returns the list
--     of entities a melee or instant hit touched.
--   weapon.config(name_or_id): a weapon entity's props as a config table.
--
-- Events:
--   "weapon_taken" (player, weapon_name): a player got a weapon.
--   "attack" (attacker, weapon_name): someone attacked.
--   "weapon_hit" (attacker, target, damage): a swing or instant shot hit
--     an entity (projectiles report through the "projectile_hit" game event).
--
-- Screen values: weapon (the name of the weapon the player holds).

local kit = require("kit/core")
require("kit/health")

local weapon = {}

local held = {} -- player -> config
local ready_at = {} -- attacker -> game time of its next attack
local starters = {} -- configs every player starts with (rules entities)
local warned = {}

local function fill(c)
    if c.filled then
        return c
    end
    local mode = if c.mode == "ranged" then "ranged" else "melee"
    local function num(v, default)
        return if type(v) == "number" then v else default
    end
    local function text(v, default)
        return if type(v) == "string" then v else default
    end
    return {
        filled = true,
        name = text(c.name, "weapon"),
        mode = mode,
        damage = num(c.damage, 10),
        range = math.max(0.5, num(c.range, if mode == "ranged" then 40 else 2.2)),
        cooldown = math.max(0, num(c.cooldown, 0.4)),
        button = if c.button == "secondary" then "secondary" else "primary",
        speed = math.clamp(num(c.speed, 40), 0, 300),
        gravity = num(c.gravity, 0),
        explode = math.clamp(num(c.explode, 0), 0, 4),
        effect = text(c.effect, "sparks"),
        sound = text(c.sound, "whoosh"),
        hit_sound = text(c.hit_sound, "impact"),
        model = text(c.model, ""),
        clip = text(c.clip, ""),
    }
end

local function entity_id(x)
    if type(x) == "string" then
        return game.find(x)
    end
    return x
end

function weapon.config(name_or_id)
    local id = entity_id(name_or_id)
    local e = id and game.entity(id)
    if e == nil then
        return nil
    end
    local c = table.clone(e.props)
    c.name = if e.name ~= "" then e.name else "weapon"
    return fill(c)
end

function weapon.of(player)
    return held[player]
end

function weapon.give(player, config)
    if game.entity(player) == nil then
        return
    end
    if type(config) ~= "table" then
        local found = weapon.config(config)
        if found == nil then
            error("weapon.give(player, config): there is no weapon entity '" .. tostring(config) .. "'", 2)
        end
        config = found
    end
    local c = fill(config)
    held[player] = c
    game.set_prop(player, "weapon", c.name)
    if kit.is_player(player) then
        kit.show(player, "weapon", c.name, "Weapon")
    end
    kit.emit("weapon_taken", player, c.name)
end

function weapon.take(player)
    if held[player] == nil then
        return
    end
    held[player] = nil
    if game.entity(player) ~= nil then
        game.set_prop(player, "weapon", nil)
        kit.show(player, "weapon", nil)
    end
end

local function ahead(from, dir, d)
    return { x = from.x + dir.x * d, y = from.y + dir.y * d, z = from.z + dir.z * d }
end

function weapon.attack(attacker, config, from, dir)
    local c = fill(config)
    local len = math.sqrt(dir.x * dir.x + dir.y * dir.y + dir.z * dir.z)
    if len < 1e-6 then
        return {}
    end
    dir = { x = dir.x / len, y = dir.y / len, z = dir.z / len }
    kit.sound(c.sound, from)
    if c.clip ~= "" then
        pcall(game.play, attacker, c.clip)
    end
    kit.emit("attack", attacker, c.name)
    if c.mode == "ranged" and c.speed > 0 then
        local shot = {
            from = ahead(from, dir, 0.3),
            dir = dir,
            speed = math.max(0.5, c.speed),
            gravity = c.gravity,
            life = math.clamp(c.range / math.max(0.5, c.speed), 0.05, 30),
            owner = attacker,
            damage = c.damage,
            explode = c.explode,
            effect = c.effect,
            sound = c.hit_sound,
            model = if c.model ~= "" then c.model else nil,
        }
        local ok, err = pcall(game.shoot, shot)
        if not ok then
            -- A missing effect, sound or model: say so once, shoot without.
            if not warned[c.name] then
                warned[c.name] = true
                game.log("kit/weapon '" .. c.name .. "': " .. tostring(err))
            end
            shot.effect, shot.sound, shot.model = nil, nil, nil
            pcall(game.shoot, shot)
        end
        return {}
    end
    local hit = {}
    local at = nil
    if c.mode == "ranged" then
        local h = game.hit_scan(from, dir, c.range, attacker)
        if h then
            at = h.point
            if h.id then
                hit = { h.id }
            end
        end
    else
        -- A swing: everything in a ball right in front of the attacker.
        local half = c.range / 2
        hit = game.hit_sphere(ahead(from, dir, half), half + 0.2, attacker)
    end
    if at then
        kit.effect(c.effect, at)
    end
    for _, target in hit do
        local e = game.entity(target)
        if e then
            local where = at or { x = e.pos.x, y = e.pos.y + 1, z = e.pos.z }
            if not at then
                kit.effect(c.effect, where)
            end
            kit.sound(c.hit_sound, where)
            kit.emit("weapon_hit", attacker, target, c.damage)
            game.damage(target, c.damage, attacker)
        end
    end
    return hit
end

game.on("action", function(player, which, aim, eye)
    local c = held[player]
    if c == nil or which ~= c.button or game.prop(player, "dead") then
        return
    end
    local now = game.time()
    if now < (ready_at[player] or 0) - 0.001 then
        return
    end
    ready_at[player] = now + c.cooldown
    weapon.attack(player, c, eye, aim)
end)

kit.each_player(function(player)
    for _, c in starters do
        weapon.give(player, c)
    end
end)

kit.on("leave", function(player)
    held[player] = nil
    ready_at[player] = nil
end)

function weapon.init(self)
    local c = weapon.config(self.id)
    if self.kind == "rules" then
        table.insert(starters, c)
        for _, p in game.players() do
            weapon.give(p, c)
        end
        return
    end
    local radius = kit.prop(self.id, "take_radius", 1.2)
    local keep = kit.prop(self.id, "keep", false)
    self.timer = game.every(0.2, function()
        local e = game.entity(self.id)
        if e == nil then
            return
        end
        for _, p in kit.players() do
            if held[p.id] ~= c and kit.reach(p.pos, e.pos, radius) and not game.prop(p.id, "dead") then
                weapon.give(p.id, c)
                kit.sound("coin", e.pos)
                kit.message(p.id, "You have the " .. c.name .. ".", 2)
                if not keep then
                    game.remove(self.id)
                    return
                end
            end
        end
    end)
end

function weapon.removed(self)
    if self.timer then
        game.cancel(self.timer)
    end
end

return weapon
