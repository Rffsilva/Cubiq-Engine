-- kit/door: A wall of blocks that opens for players: by a trigger, a key, or just coming close.
--
-- Use: script = "kit/door" on an entity with a `size`: the door is the box
--   of that size standing on the entity's position ([width x, height y,
--   depth z], centred in x and z). The door fills that box with blocks
--   when the game starts and removes them to open.
--
-- Props:
--   material (text, default "bark"): what the door is made of.
--   open_on (text, default ""): name of a trigger entity; the door opens
--     when a player walks into that trigger (a pressure plate, a button).
--   key (text, default ""): item a player must hold (see kit/pickup `item`)
--     and come close with. With no open_on and no key, the door opens for
--     anyone who comes close.
--   use_key (true/false, default false): opening takes one key away.
--   radius (number, default 3): how close "close" is, metres.
--   close_after (number, default 0): seconds until it shuts again; 0 = stays open.
--   starts_open (true/false, default false).
--   sound (text, default "whoosh"): "" = none.
--   locked_message (text, default "It is locked. Find the key!"): shown to
--     players who come close without the key; "" = none.
--
-- Functions:
--   door.open(name_or_id), door.close(name_or_id), door.is_open(name_or_id).
--
-- Events:
--   "door_open" (id, player): a door opened (player may be nil).
--   "door_close" (id).

local kit = require("kit/core")

local door = {}

local doors = {} -- id -> self

local function box(self)
    local s, p = self.size, self.pos
    return { x = p.x - s.x / 2, y = p.y, z = p.z - s.z / 2 }, { x = p.x + s.x / 2, y = p.y + s.y, z = p.z + s.z / 2 }
end

local function player_inside(self)
    local lo, hi = box(self)
    for _, p in kit.players() do
        local q = p.pos
        if q.x > lo.x - 0.4 and q.x < hi.x + 0.4 and q.z > lo.z - 0.4 and q.z < hi.z + 0.4 and q.y > lo.y - 1.9 and q.y < hi.y then
            return true
        end
    end
    return false
end

local function do_open(self, who)
    if self.is_open then
        return
    end
    local lo, hi = box(self)
    game.box(lo, hi, nil)
    self.is_open = true
    self.opened_at = game.time()
    kit.sound(self.sound, self.pos)
    kit.emit("door_open", self.id, who)
end

local function do_close(self)
    if not self.is_open then
        return true
    end
    if player_inside(self) then
        return false
    end
    local lo, hi = box(self)
    game.box(lo, hi, self.material)
    self.is_open = false
    kit.sound(self.sound, self.pos)
    kit.emit("door_close", self.id)
    return true
end

local function lookup(name_or_id)
    local id = name_or_id
    if type(id) == "string" then
        id = game.find(id)
    end
    return id and doors[id]
end

function door.open(name_or_id)
    local self = lookup(name_or_id)
    if self then
        do_open(self, nil)
    end
end

function door.close(name_or_id)
    local self = lookup(name_or_id)
    if self then
        return do_close(self)
    end
end

function door.is_open(name_or_id)
    local self = lookup(name_or_id)
    return self ~= nil and self.is_open
end

game.on("enter", function(trigger, who, trigger_name)
    if trigger_name == "" then
        return
    end
    for _, self in doors do
        if self.open_on == trigger_name then
            do_open(self, who)
        end
    end
end)

function door.init(self)
    local e = game.entity(self.id)
    self.pos = e.pos
    self.size = e.size or { x = 2, y = 3, z = 0.5 }
    self.material = kit.prop(self.id, "material", "bark")
    self.open_on = kit.prop(self.id, "open_on", "")
    self.key = kit.prop(self.id, "key", "")
    self.use_key = kit.prop(self.id, "use_key", false)
    self.radius = kit.prop(self.id, "radius", 3)
    self.close_after = kit.prop(self.id, "close_after", 0)
    self.sound = kit.prop(self.id, "sound", "whoosh")
    self.locked_message = kit.prop(self.id, "locked_message", "It is locked. Find the key!")
    self.told = {}
    self.is_open = true
    doors[self.id] = self
    if kit.prop(self.id, "starts_open", false) then
        local lo, hi = box(self)
        game.box(lo, hi, nil)
    else
        local lo, hi = box(self)
        game.box(lo, hi, self.material)
        self.is_open = false
    end
end

function door.removed(self)
    doors[self.id] = nil
end

function door.tick(self)
    if (game.tick() + self.id) % 5 ~= 0 then
        return
    end
    if self.is_open then
        if self.close_after > 0 and game.time() - self.opened_at >= self.close_after then
            do_close(self)
        end
        return
    end
    if self.open_on ~= "" and self.key == "" then
        return
    end
    local centre = { x = self.pos.x, y = self.pos.y, z = self.pos.z }
    for _, p in kit.players() do
        if kit.reach(p.pos, centre, self.radius) and not game.prop(p.id, "dead") then
            if self.key == "" then
                do_open(self, p.id)
                return
            end
            -- A key is a player prop (kit/pickup) and a saved item (game.give).
            local held = game.prop(p.id, self.key)
            local as_prop = if type(held) == "number" then held elseif held then 1 else 0
            local n = math.max(as_prop, game.count(p.id, self.key))
            if n > 0 then
                if self.use_key then
                    if as_prop > 0 then
                        game.set_prop(p.id, self.key, if as_prop > 1 then as_prop - 1 else nil)
                    end
                    game.take(p.id, self.key, 1)
                end
                do_open(self, p.id)
                return
            elseif self.locked_message ~= "" and (self.told[p.id] or -100) < game.time() - 5 then
                self.told[p.id] = game.time()
                kit.message(p.id, self.locked_message, 3)
            end
        end
    end
end

return door
