-- kit/checkpoint: A place players come back to after dying or falling.
--
-- Use: script = "kit/checkpoint" on a "trigger" box players walk through,
--   or on any other entity (a flag model) that players touch.
--
-- Props:
--   radius (number, default 2): how close a player must come, metres
--     (triggers use their box instead).
--   order (number, default 0): with an order, a player only takes
--     checkpoints with a higher order than the one they hold, so walking
--     back does not undo progress. 0 = always taken.
--   message (text, default "Checkpoint!"): shown to the player; "" = none.
--   sound (text, default "beep"): "" = none.
--
-- Functions:
--   checkpoint.set(player, pos, yaw): set a player's respawn place yourself.
--   checkpoint.clear(player): back to where they started.
--   checkpoint.send(player): move the player to their checkpoint now.
--
-- Events:
--   "checkpoint" (player, id, order): a player reached a new checkpoint.

local kit = require("kit/core")

local checkpoint = {}

function checkpoint.set(player, pos, yaw)
    local p = kit.vec(pos)
    game.set_prop(player, "checkpoint", p)
    game.set_prop(player, "checkpoint_yaw", yaw)
end

function checkpoint.clear(player)
    game.set_prop(player, "checkpoint", nil)
    game.set_prop(player, "checkpoint_yaw", nil)
    game.set_prop(player, "checkpoint_order", nil)
    game.set_prop(player, "checkpoint_id", nil)
end

function checkpoint.send(player)
    local e = game.entity(player)
    if e == nil then
        return
    end
    local at = kit.vec(e.props.checkpoint) or kit.vec(e.props.spawn_pos)
    if at then
        game.move(player, { x = at.x, y = at.y + 0.1, z = at.z }, e.props.checkpoint_yaw)
    end
end

kit.each_player(function(player)
    local e = game.entity(player)
    if e and e.props.spawn_pos == nil then
        game.set_prop(player, "spawn_pos", e.pos)
    end
end)

function checkpoint.init(self)
    local e = game.entity(self.id)
    self.pos = e.pos
    self.yaw = e.yaw
    self.radius = kit.prop(self.id, "radius", 2)
    self.order = kit.prop(self.id, "order", 0)
    self.trigger = self.kind == "trigger"
end

function checkpoint.reach(self, who)
    if not kit.is_player(who) or game.prop(who, "dead") then
        return
    end
    if game.prop(who, "checkpoint_id") == self.id then
        return
    end
    if self.order > 0 and (game.prop(who, "checkpoint_order") or 0) >= self.order then
        return
    end
    checkpoint.set(who, self.pos, self.yaw)
    game.set_prop(who, "checkpoint_id", self.id)
    game.set_prop(who, "checkpoint_order", self.order)
    local message = kit.prop(self.id, "message", "Checkpoint!")
    if message ~= "" then
        kit.message(who, message, 2)
    end
    local sound = kit.prop(self.id, "sound", "beep")
    if sound ~= "" then
        pcall(game.sound_to, who, sound)
    end
    kit.emit("checkpoint", who, self.id, self.order)
end

function checkpoint.enter(self, who)
    checkpoint.reach(self, who)
end

function checkpoint.tick(self)
    if self.trigger or (game.tick() + self.id) % 3 ~= 0 then
        return
    end
    for _, p in kit.players() do
        if kit.reach(p.pos, self.pos, self.radius) then
            checkpoint.reach(self, p.id)
        end
    end
end

return checkpoint
