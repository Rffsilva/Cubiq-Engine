-- kit/killzone: A deadly area: lava, spikes, or the drop below a level.
--
-- Use: script = "kit/killzone" on a "trigger" box (lava, spikes). For
--   "everything below this height", put it on any entity and set `below`.
--   Players lose health (kit/health) and respawn at their checkpoint.
--
-- Props:
--   damage (number, default 0): health taken on touching it; 0 = kills at once.
--   per_second (number, default 0): health taken every second while a
--     player stays inside (a trigger only).
--   below (number, no default): players lower than this height (y, metres)
--     are caught, wherever they are. No trigger box is needed.
--   message (text, default ""): shown to the player who is caught.
--   sound (text, default ""): played where it happens.
--
-- Events:
--   "killzone" (player, id): a player touched a kill zone.

local kit = require("kit/core")
local health = require("kit/health")

local killzone = {}

function killzone.init(self)
    self.damage = kit.prop(self.id, "damage", 0)
    self.per_second = kit.prop(self.id, "per_second", 0)
    self.below = game.prop(self.id, "below")
    self.inside = {}
    if self.per_second > 0 then
        self.timer = game.every(1, function()
            for who in self.inside do
                if game.entity(who) == nil then
                    self.inside[who] = nil
                elseif not health.is_dead(who) then
                    health.damage(who, self.per_second, self.id)
                end
            end
        end)
    end
end

function killzone.removed(self)
    if self.timer then
        game.cancel(self.timer)
    end
end

function killzone.hit(self, who)
    if not kit.is_player(who) or health.is_dead(who) then
        return
    end
    local message = kit.prop(self.id, "message", "")
    if message ~= "" then
        kit.message(who, message, 2)
    end
    local e = game.entity(who)
    kit.sound(kit.prop(self.id, "sound", ""), e and e.pos)
    kit.emit("killzone", who, self.id)
    if self.damage > 0 then
        health.damage(who, self.damage, self.id)
    else
        health.kill(who, self.id)
    end
end

function killzone.enter(self, who)
    self.inside[who] = true
    killzone.hit(self, who)
end

function killzone.exit(self, who)
    self.inside[who] = nil
end

function killzone.tick(self)
    if type(self.below) ~= "number" or (game.tick() + self.id) % 5 ~= 0 then
        return
    end
    for _, p in kit.players() do
        if p.pos.y < self.below then
            killzone.hit(self, p.id)
        end
    end
end

return killzone
