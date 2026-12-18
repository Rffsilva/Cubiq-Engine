-- kit/pickup: Something players collect by touching it: a coin, a key, a heart.
--
-- Use: script = "kit/pickup" on an entity. Give it a model so players can
--   see it (any kind, like "coin"), or make it a "trigger" box.
--
-- Props:
--   value (number, default 1): points for the player (kit/score). 0 = none.
--   item (text, default ""): also give the player this item: it goes into
--     their saved inventory (game.give; the inventory screen shows it and
--     quests count it) and the player's prop of that name counts up
--     ("key_red" opens a kit/door with key = "key_red").
--   heal (number, default 0): health given back (kit/health).
--   radius (number, default 1.2): how close a player must come, metres
--     (triggers use their box instead).
--   respawn (number, default 0): seconds until it comes back; 0 = gone for good.
--   sound (text, default "coin"): sound when taken; "" = none.
--   effect (text, default "sparks"): particle effect when taken; "" = none.
--   spin (number, default 90): degrees per second it turns; 0 = still.
--   message (text, default ""): told to the player who takes it.
--
-- Functions:
--   pickup.count(): how many pickups are in the game now.
--   pickup.give(player, item, count): give an item without a pickup.
--   pickup.has(player, item): how many of an item the player holds.
--
-- Events:
--   "pickup" (player, id, info): a player took one. info = {name, kind,
--     value, item, heal, pos}.

local kit = require("kit/core")
local score = require("kit/score")

local pickup = {}

local count = 0

function pickup.count()
    return count
end

local function prop_count(player, item)
    local n = game.prop(player, item)
    if type(n) == "number" then
        return n
    end
    return if n then 1 else 0
end

function pickup.has(player, item)
    -- Items are also in the player's saved inventory (game.give), which
    -- still has them after the player comes back.
    local saved = 0
    if kit.is_player(player) then
        local ok, n = pcall(game.count, player, item)
        saved = if ok and type(n) == "number" then n else 0
    end
    return math.max(prop_count(player, item), saved)
end

function pickup.give(player, item, n)
    game.set_prop(player, item, prop_count(player, item) + (n or 1))
    if kit.is_player(player) then
        pcall(game.give, player, item, n or 1)
    end
end

function pickup.init(self)
    count += 1
    local e = game.entity(self.id)
    self.pos = e.pos
    self.yaw = e.yaw
    self.radius = kit.prop(self.id, "radius", 1.2)
    self.spin = kit.prop(self.id, "spin", 90)
    self.trigger = self.kind == "trigger"
end

function pickup.removed(self)
    count -= 1
end

function pickup.take(self, who)
    if self.taken or not kit.is_player(who) or game.prop(who, "dead") then
        return
    end
    local e = game.entity(self.id)
    if e == nil then
        return
    end
    self.taken = true
    local props = e.props
    local value = if props.value == nil then 1 else props.value
    local item = props.item
    local heal = props.heal or 0
    if type(value) == "number" and value ~= 0 then
        score.add(who, value)
    end
    if type(item) == "string" and item ~= "" then
        pickup.give(who, item, 1)
    else
        item = nil
    end
    if heal > 0 then
        require("kit/health").heal(who, heal)
    end
    local centre = { x = e.pos.x, y = e.pos.y + 0.5, z = e.pos.z }
    kit.sound(if props.sound == nil then "coin" else props.sound, centre)
    kit.effect(if props.effect == nil then "sparks" else props.effect, centre)
    if type(props.message) == "string" and props.message ~= "" then
        kit.message(who, props.message, 3)
    end
    kit.emit("pickup", who, self.id, {
        name = e.name,
        kind = e.kind,
        value = value,
        item = item,
        heal = heal,
        pos = e.pos,
    })
    local again = props.respawn or 0
    if again > 0 then
        game.after(again, function()
            game.spawn({
                kind = e.kind,
                name = e.name,
                pos = e.pos,
                yaw = e.yaw,
                model = e.model,
                size = e.size,
                script = e.script,
                rig = e.rig,
                props = props,
            })
        end)
    end
    game.remove(self.id)
end

function pickup.enter(self, who)
    pickup.take(self, who)
end

function pickup.tick(self, dt)
    if self.taken then
        return
    end
    if self.spin ~= 0 then
        self.yaw = (self.yaw + self.spin * dt) % 360
        game.move(self.id, self.pos, self.yaw)
    end
    if self.trigger or (game.tick() + self.id) % 2 ~= 0 then
        return
    end
    for _, p in kit.players() do
        if kit.reach(p.pos, self.pos, self.radius) then
            pickup.take(self, p.id)
            return
        end
    end
end

return pickup
