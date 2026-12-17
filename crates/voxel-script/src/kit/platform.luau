-- kit/platform: A solid platform that travels between points; players ride on it.
--
-- Use: script = "kit/platform" on an entity of kind "platform" with a
--   `size` ([width x, height y, depth z]; default 2 x 0.5 x 2) and a model
--   of the same size so players see it. Entities of kind "platform" are
--   solid: players stand on the box and move with it.
--
-- Props:
--   move (position, no default): how far it travels from where it is
--     placed, like [0, 0, 8]; it goes there and back.
--   points (list of positions, no default): instead of `move`, places to
--     visit in turn, like [[10, 5, 0], [10, 5, 12]]. It starts where it is placed.
--   speed (number, default 2): metres per second.
--   wait (number, default 1): seconds it rests at each point.
--   loop (true/false, default false): after the last point go straight to
--     the first (a circuit) instead of back the way it came.
--   active (true/false, default true): false = it waits until
--     platform.set_active turns it on.
--
-- Functions:
--   platform.set_active(name_or_id, on): start or stop one.
--
-- Events:
--   "platform_stop" (id, point): it reached point number `point` (1 = where it started).

local kit = require("kit/core")

local platform = {}

local all = {}

function platform.set_active(name_or_id, on)
    local id = name_or_id
    if type(id) == "string" then
        id = game.find(id)
    end
    local self = id and all[id]
    if self then
        self.active = on and true or false
    end
end

function platform.init(self)
    local e = game.entity(self.id)
    self.pos = { x = e.pos.x, y = e.pos.y, z = e.pos.z }
    self.yaw = e.yaw
    self.points = { { x = e.pos.x, y = e.pos.y, z = e.pos.z } }
    local list = game.prop(self.id, "points")
    if type(list) == "table" then
        for _, p in list do
            local v = kit.vec(p)
            if v then
                table.insert(self.points, v)
            end
        end
    end
    local move = kit.vec(game.prop(self.id, "move"))
    if move then
        table.insert(self.points, { x = e.pos.x + move.x, y = e.pos.y + move.y, z = e.pos.z + move.z })
    end
    self.speed = math.max(0.05, kit.prop(self.id, "speed", 2))
    self.wait = math.max(0, kit.prop(self.id, "wait", 1))
    self.loop = kit.prop(self.id, "loop", false)
    self.active = kit.prop(self.id, "active", true)
    self.target = 2
    self.dir = 1
    self.rest_until = game.time() + self.wait
    all[self.id] = self
end

function platform.removed(self)
    all[self.id] = nil
end

function platform.tick(self, dt)
    local n = #self.points
    if n < 2 or not self.active or game.time() < self.rest_until then
        return
    end
    local to = self.points[self.target]
    local p = self.pos
    local dx, dy, dz = to.x - p.x, to.y - p.y, to.z - p.z
    local left = math.sqrt(dx * dx + dy * dy + dz * dz)
    local step = self.speed * dt
    if left <= step then
        p.x, p.y, p.z = to.x, to.y, to.z
        game.move(self.id, p, self.yaw)
        self.rest_until = game.time() + self.wait
        local reached = self.target
        if self.loop then
            self.target = self.target % n + 1
        else
            if self.target >= n then
                self.dir = -1
            elseif self.target <= 1 then
                self.dir = 1
            end
            self.target += self.dir
        end
        kit.emit("platform_stop", self.id, reached)
        return
    end
    local f = step / left
    p.x, p.y, p.z = p.x + dx * f, p.y + dy * f, p.z + dz * f
    game.move(self.id, p, self.yaw)
end

return platform
