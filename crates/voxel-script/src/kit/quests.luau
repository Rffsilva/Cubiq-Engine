-- kit/quests: Quests for players: steps with goals done in order, rewards, progress kept in saved player data.
--
-- Use: quests are files assets/quests/<name>.toml (the quest_save tool):
--   a title, steps, rewards. Each step has one goal: "talk_to" (a
--   dialogue), "collect" (hold N of an item), "reach" (come near an entity
--   or a point), "defeat" (beat N entities of a kind or name) or "flag" (a
--   saved value is set, or a script calls quests.progress). This module
--   loads by itself in every game that has quest files, watches the goals
--   and moves players on. Start a quest from a script with
--   game.quest_start(player, name), or from a dialogue choice with
--   set = {quest_<name> = "active"}. Progress is saved player data, so it
--   lasts between sessions, and dialogue choices can ask for it with `if`:
--   quest_<name> ("active" or "done": set once started), quest_<name>_done
--   (true when finished), quest_<name>_<step id> (true while that step is
--   the current one), quest_<name>_step (the step number, from 1) and
--   quest_<name>_count (how far the step is). Players see their quests on
--   the inventory screen (I). Optionally put script = "kit/quests" on an
--   entity of kind "rules" to set it up with props.
--
-- Props:
--   start (text, default ""): quests every player starts with, names
--     separated by commas, like "welcome,herbs".
--   messages (true/false, default true): tell players when a quest
--     starts, moves on and is finished.
--   sound (text, default "goal"): sound a player hears when they finish a
--     quest; "" = none.
--   step_sound (text, default "beep"): sound when a step is done; "" = none.
--
-- Functions:
--   quests.start(player, name): start a quest. Returns false when the
--     player already started or finished it. Also game.quest_start.
--   quests.progress(player, name, amount): count the current step up by
--     amount (default 1) from a script; a step that reaches its count is
--     done. For "flag" steps and anything the goals cannot see. Returns
--     the quest's state afterwards. Also game.quest_progress.
--   quests.state(player, name): "none", "active" or "done", then the
--     step number, how far it is and out of how many. Also game.quest_state.
--   quests.step(player, name): the current step's table {id, text, goal,
--     target, count...}, or nil.
--   quests.list(player): the player's quests: {{name, title, state, step,
--     steps, text, have, need}...}, active ones first.
--   quests.reset(player, name): forget the quest, so it can be started again.
--   quests.info(name): the quest file as a table, or nil.
--   quests.names(): the names of the game's quests.
--   quests.settings: messages, sound, step_sound (the same as the props).
--
-- Events:
--   "quest_start" (player, quest): a player started a quest.
--   "quest_step" (player, quest, step): a player finished step number
--     `step` (the last step too, just before "quest_done").
--   "quest_done" (player, quest): a player finished a quest; the rewards
--     are already theirs. All three also work with game.on.
--
-- Screen values: quest (text: the player's first active quest and its
--   current step, like "Herbs: Find 3 herbs (1/3)").

local kit = require("kit/core")

local quests = {}

quests.settings = {
    messages = true,
    sound = "goal",
    step_sound = "beep",
}

local defs = {} -- name -> quest table, or false when there is none
local start_all = {} -- quests every player starts with

function quests.info(name)
    local d = defs[name]
    if d == nil then
        d = game.quest_info(name) or false
        defs[name] = d
    end
    return d or nil
end

-- The game's quest files do not change while it runs: read the list once.
local names = game.quest_list()

function quests.names()
    return table.clone(names)
end

local function need_def(name, fn)
    if type(name) ~= "string" then
        error(fn .. ": the quest's name is text, like \"herbs\"", 3)
    end
    local d = quests.info(name)
    if d == nil then
        local all = table.concat(names, ", ")
        error(
            fn
                .. ": there is no quest '"
                .. name
                .. "' without problems (quests: "
                .. (if all == "" then "none" else all)
                .. "); quest_check shows what is wrong",
            3
        )
    end
    return d
end

local function k(name, suffix)
    if suffix then
        return "quest_" .. name .. "_" .. suffix
    end
    return "quest_" .. name
end

local function truthy(v)
    return v ~= nil and v ~= false and v ~= 0 and v ~= ""
end

local function tell(player, text, seconds)
    if quests.settings.messages then
        kit.message(player, text, seconds or 3)
    end
end

local function step_line(step, have)
    if step.need > 1 then
        return string.format("%s (%d/%d)", step.line, math.min(have or 0, step.need), step.need)
    end
    return step.line
end

-- Make step number i the player's current one.
local function enter(player, name, d, i)
    local before = d.steps[i - 1]
    if before and before.id then
        game.set_data(player, k(name, before.id), nil)
    end
    game.set_data(player, k(name, "step"), i)
    game.set_data(player, k(name, "count"), 0)
    local step = d.steps[i]
    if step.id then
        game.set_data(player, k(name, step.id), true)
    end
end

local function current(player, name, d)
    local i = game.data(player, k(name, "step"))
    if type(i) ~= "number" or d.steps[i] == nil then
        return nil
    end
    return i, d.steps[i]
end

local function finish(player, name, d)
    local last = d.steps[#d.steps]
    if last.id then
        game.set_data(player, k(name, last.id), nil)
    end
    game.set_data(player, k(name, "step"), nil)
    game.set_data(player, k(name, "count"), nil)
    game.set_data(player, k(name), "done")
    game.set_data(player, k(name, "done"), true)
    local r = d.rewards or {}
    for item, n in r.items or {} do
        local ok, err = pcall(game.give, player, item, n)
        if not ok then
            game.log("quest " .. name .. ": could not give " .. item .. ": " .. tostring(err))
        end
    end
    for key, value in r.data or {} do
        game.set_data(player, key, value)
    end
    if type(r.score) == "number" and r.score ~= 0 then
        require("kit/score").add(player, r.score)
    end
    tell(player, "Quest complete: " .. d.title, 4)
    if quests.settings.sound ~= "" then
        pcall(game.sound_to, player, quests.settings.sound)
    end
    kit.emit("quest_done", player, name)
end

-- The current step is done: move on, or finish the quest.
local function complete(player, name, d, i)
    local step = d.steps[i]
    if step.goal == "collect" and step.take then
        game.take(player, step.target, step.need)
    end
    game.set_data(player, k(name, "count"), step.need)
    kit.emit("quest_step", player, name, i)
    -- A listener may have reset the quest.
    if game.data(player, k(name)) ~= "active" or game.data(player, k(name, "step")) ~= i then
        return
    end
    if i >= #d.steps then
        finish(player, name, d)
        return
    end
    enter(player, name, d, i + 1)
    tell(player, d.title .. ": " .. step_line(d.steps[i + 1], 0), 4)
    if quests.settings.step_sound ~= "" then
        pcall(game.sound_to, player, quests.settings.step_sound)
    end
end

local function begin(player, name, d)
    game.set_data(player, k(name), "active")
    enter(player, name, d, 1)
    tell(player, "New quest: " .. d.title, 4)
    kit.emit("quest_start", player, name)
end

function quests.start(player, name)
    local d = need_def(name, "quest_start(player, name)")
    if game.entity(player) == nil then
        return false
    end
    if game.data(player, k(name)) ~= nil then
        return false
    end
    begin(player, name, d)
    return true
end

function quests.state(player, name)
    local v = game.data(player, k(name))
    if v == "done" then
        return "done"
    end
    if v ~= "active" then
        return "none"
    end
    local d = quests.info(name)
    if d == nil then
        return "active"
    end
    local i, step = current(player, name, d)
    if i == nil then
        return "active", 1, 0, d.steps[1].need
    end
    local have = game.data(player, k(name, "count"))
    return "active", i, if type(have) == "number" then have else 0, step.need
end

function quests.step(player, name)
    local d = quests.info(name)
    if d == nil or game.data(player, k(name)) ~= "active" then
        return nil
    end
    local _, step = current(player, name, d)
    return step or d.steps[1]
end

function quests.progress(player, name, amount)
    local d = need_def(name, "quest_progress(player, name, amount)")
    if amount ~= nil and type(amount) ~= "number" then
        error("quest_progress(player, name, amount): amount is a number (default 1)", 2)
    end
    if game.data(player, k(name)) ~= "active" then
        return quests.state(player, name)
    end
    local i, step = current(player, name, d)
    if i == nil then
        enter(player, name, d, 1)
        i, step = 1, d.steps[1]
    end
    local have = game.data(player, k(name, "count"))
    have = (if type(have) == "number" then have else 0) + (amount or 1)
    have = math.max(0, math.min(have, step.need))
    game.set_data(player, k(name, "count"), have)
    if have >= step.need then
        complete(player, name, d, i)
    end
    return quests.state(player, name)
end

function quests.reset(player, name)
    local d = quests.info(name)
    for _, suffix in { "step", "count", "done" } do
        game.set_data(player, k(name, suffix), nil)
    end
    if d then
        for _, step in d.steps do
            if step.id then
                game.set_data(player, k(name, step.id), nil)
            end
        end
    end
    game.set_data(player, k(name), nil)
end

function quests.list(player)
    local active, done = {}, {}
    for _, name in names do
        local d = quests.info(name)
        local state, i, have, need = quests.state(player, name)
        if d and state ~= "none" then
            local row = {
                name = name,
                title = d.title,
                state = state,
                step = i or #d.steps,
                steps = #d.steps,
                text = if state == "active" then d.steps[i].line else "",
                have = have or 0,
                need = need or 1,
            }
            table.insert(if state == "done" then done else active, row)
        end
    end
    for _, row in done do
        table.insert(active, row)
    end
    return active
end

---------------------------------------------------------------- watching the goals

-- Where a "reach" step wants the player, or nil.
local function reach_pos(step)
    if step.at then
        return kit.vec(step.at)
    end
    local id = game.find(step.target)
    local e = id and game.entity(id)
    return e and e.pos
end

local function check(player, pos, name, d)
    local i, step = current(player, name, d)
    if i == nil then
        -- Started by a dialogue choice (set = {quest_<name> = "active"}).
        begin(player, name, d)
        return
    end
    local goal = step.goal
    if goal == "collect" then
        local have = math.min(game.count(player, step.target), step.need)
        if game.data(player, k(name, "count")) ~= have then
            game.set_data(player, k(name, "count"), have)
        end
        if have >= step.need then
            complete(player, name, d, i)
        end
    elseif goal == "reach" then
        local at = reach_pos(step)
        if at and kit.dist(pos, at) <= (step.radius or 3) then
            complete(player, name, d, i)
        end
    elseif goal == "flag" then
        if truthy(game.data(player, step.target)) then
            complete(player, name, d, i)
        end
    end
end

-- Every active quest of a player whose current step has this goal.
local function each_active(player, goal, fn)
    for _, name in names do
        if game.data(player, k(name)) == "active" then
            local d = quests.info(name)
            if d then
                local i, step = current(player, name, d)
                if i and step.goal == goal then
                    fn(name, d, i, step)
                end
            end
        end
    end
end

local function watch(player, pos)
    local shown = nil
    for _, name in names do
        if game.data(player, k(name)) == "active" then
            local d = quests.info(name)
            if d then
                check(player, pos, name, d)
                if shown == nil and game.data(player, k(name)) == "active" then
                    local _, step = current(player, name, d)
                    if step then
                        shown = d.title .. ": " .. step_line(step, game.data(player, k(name, "count")))
                    end
                end
            end
        end
    end
    kit.show(player, "quest", shown, "Quest")
end

game.every(0.2, function()
    for _, p in kit.players() do
        watch(p.id, p.pos)
    end
end)

game.on("talk_end", function(player, dialogue)
    -- A choice of this conversation may have started a quest.
    local e = game.entity(player)
    if e == nil then
        return
    end
    watch(player, e.pos)
    each_active(player, "talk_to", function(name, d, i, step)
        if step.target == dialogue then
            complete(player, name, d, i)
        end
    end)
end)

game.on("enter", function(_, who, trigger_name)
    if trigger_name == "" or not kit.is_player(who) then
        return
    end
    each_active(who, "reach", function(name, d, i, step)
        if step.target == trigger_name then
            complete(who, name, d, i)
        end
    end)
end)

kit.on("death", function(id, by)
    if by == nil or not kit.is_player(by) then
        return
    end
    local e = game.entity(id)
    if e == nil then
        return
    end
    each_active(by, "defeat", function(name, _, _, step)
        if step.target == e.kind or (e.name ~= "" and step.target == e.name) then
            quests.progress(by, name, 1)
        end
    end)
end)

kit.each_player(function(player)
    for _, name in start_all do
        if quests.info(name) and game.data(player, k(name)) == nil then
            quests.start(player, name)
        end
    end
end)

function quests.init(self)
    if self.kind ~= "rules" then
        return
    end
    local s = quests.settings
    s.messages = kit.prop(self.id, "messages", s.messages) and true or false
    s.sound = tostring(kit.prop(self.id, "sound", s.sound))
    s.step_sound = tostring(kit.prop(self.id, "step_sound", s.step_sound))
    local start = kit.prop(self.id, "start", "")
    if type(start) == "string" then
        for name in string.gmatch(start, "[^,%s]+") do
            if quests.info(name) == nil then
                game.log("kit/quests: props.start names the quest '" .. name .. "', which the game does not have")
            else
                table.insert(start_all, name)
                for _, p in kit.players() do
                    if game.data(p.id, k(name)) == nil then
                        quests.start(p.id, name)
                    end
                end
            end
        end
    end
end

return quests
