-- kit/talker: Someone players talk to: pressing interact (E) near it starts a dialogue.
--
-- Use: script = "kit/talker" on an entity (a villager with rig =
--   "player", a sign, a statue) and name the dialogue in its props.
--   A player within 3 m who presses the interact button (E in the editor;
--   bots: play_step with act = "interact") gets the conversation, and the
--   character turns to face them. Dialogue choices can start quests and
--   check saved data (see kit/quests).
--
-- Props:
--   dialogue (text): the dialogue to start: assets/dialogue/<name>.toml.
--   start (text, default ""): the node to start at; "" = the dialogue's start.
--   hint (text, default "E: talk"): shown to a player who comes close;
--     "" = no hint.
--   hint_radius (number, default 3): how close shows the hint, metres.
--   face (true/false, default true): turn to the player who talks to it.
--
-- Functions:
--   talker.talk(name_or_id, player): start its dialogue for a player now.
--
-- Events:
--   "talk" (player, id, dialogue): a player started talking to one.

local kit = require("kit/core")

local talker = {}
local all = {}

local function open(self, player)
    local dialogue = kit.prop(self.id, "dialogue", "")
    if type(dialogue) ~= "string" or dialogue == "" then
        game.log("kit/talker: entity '" .. self.name .. "' has no props.dialogue")
        return
    end
    local e = game.entity(self.id)
    local p = game.entity(player)
    if e == nil or p == nil then
        return
    end
    if kit.prop(self.id, "face", true) and not game.walking(self.id) then
        local yaw = math.deg(math.atan2(p.pos.z - e.pos.z, p.pos.x - e.pos.x))
        game.move(self.id, e.pos, yaw)
    end
    local start = kit.prop(self.id, "start", "")
    local ok, err = pcall(game.talk, player, dialogue, if start ~= "" then start else nil)
    if not ok then
        game.log("kit/talker: " .. tostring(err))
        return
    end
    kit.emit("talk", player, self.id, dialogue)
end

function talker.talk(name_or_id, player)
    local id = if type(name_or_id) == "string" then game.find(name_or_id) else name_or_id
    local self = id and all[id]
    if self then
        open(self, player)
    end
end

function talker.init(self)
    all[self.id] = self
    self.near = {}
end

function talker.removed(self)
    all[self.id] = nil
end

function talker.interact(self, player)
    open(self, player)
end

function talker.tick(self)
    if (game.tick() + self.id) % 10 ~= 0 then
        return
    end
    local hint = kit.prop(self.id, "hint", "E: talk")
    if type(hint) ~= "string" or hint == "" then
        return
    end
    local e = game.entity(self.id)
    if e == nil then
        return
    end
    local radius = kit.prop(self.id, "hint_radius", 3)
    for _, p in kit.players() do
        local near = kit.dist(p.pos, e.pos) <= radius
        if near and not self.near[p.id] then
            kit.message(p.id, hint, 2)
        end
        self.near[p.id] = near or nil
    end
end

return talker
