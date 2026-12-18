-- kit/score: Points for players and teams, with a winner when someone reaches the target.
--
-- Use: local score = require("kit/score") in a script. Optionally put
--   script = "kit/score" on an entity of kind "rules" to set it up with props.
--
-- Props:
--   win_score (number, default 0): the first player (or team) to reach
--     this many points wins; 0 = no target.
--   teams (text, default ""): team names separated by commas, like
--     "red,blue". Players are then put in the smallest team as they join.
--
-- Functions:
--   score.get(player), score.set(player, points), score.add(player, points).
--   score.reset(): everyone back to 0 (a new round).
--   score.board(): the players sorted best first: {{player, name, score}...}.
--   score.leader(): the best player and their score, or nil.
--   score.teams({"red", "blue"}): turn teams on.
--   score.team(player), score.set_team(player, name), score.team_score(name).
--   score.settings: win_score, teams.
--
-- Events:
--   "score" (player, total, change): a player's points changed.
--   "win" (player, team): someone reached win_score (team is nil without teams).
--   "team" (player, team): a player was put in a team.
--
-- Screen values: score (per player); top (text, the leader, for everyone);
--   score_<team> for each team; team (per player).

local kit = require("kit/core")

local score = {}

score.settings = {
    win_score = 0,
    teams = nil,
}

local won = false

function score.get(player)
    local s = game.prop(player, "score")
    return if type(s) == "number" then s else 0
end

function score.team(player)
    local t = game.prop(player, "team")
    return if type(t) == "string" then t else nil
end

function score.team_score(name)
    local total = 0
    for _, p in game.players() do
        if score.team(p) == name then
            total += score.get(p)
        end
    end
    return total
end

function score.board()
    local list = {}
    for _, p in game.players() do
        table.insert(list, { player = p, name = kit.name(p), score = score.get(p) })
    end
    table.sort(list, function(a, b)
        if a.score ~= b.score then
            return a.score > b.score
        end
        return a.player < b.player
    end)
    return list
end

function score.leader()
    local first = score.board()[1]
    if first then
        return first.player, first.score
    end
    return nil
end

local function refresh()
    local first = score.board()[1]
    if first and first.score > 0 then
        kit.show(nil, "top", first.name .. " " .. first.score, "Best")
    else
        kit.show(nil, "top", nil, "Best")
    end
    if score.settings.teams then
        for _, name in score.settings.teams do
            kit.show(nil, "score_" .. name, score.team_score(name), name)
        end
    end
end

function score.set(player, points)
    if game.entity(player) == nil then
        return
    end
    local before = score.get(player)
    game.set_prop(player, "score", points)
    kit.show(player, "score", points, "Score")
    refresh()
    if points ~= before then
        kit.emit("score", player, points, points - before)
    end
    local target = score.settings.win_score
    if target > 0 and not won then
        local team = score.team(player)
        local total = if team and score.settings.teams then score.team_score(team) else points
        if total >= target then
            won = true
            kit.emit("win", player, if score.settings.teams then team else nil)
        end
    end
end

function score.add(player, points)
    score.set(player, score.get(player) + (points or 1))
end

function score.reset()
    won = false
    for _, p in game.players() do
        game.set_prop(p, "score", 0)
        kit.show(p, "score", 0, "Score")
    end
    refresh()
end

function score.set_team(player, name)
    game.set_prop(player, "team", name)
    kit.show(player, "team", name, "Team")
    refresh()
    kit.emit("team", player, name)
end

local function smallest_team()
    local best, best_n = nil, math.huge
    for _, name in score.settings.teams do
        local n = 0
        for _, p in game.players() do
            if score.team(p) == name then
                n += 1
            end
        end
        if n < best_n then
            best, best_n = name, n
        end
    end
    return best
end

function score.teams(names)
    if type(names) == "string" then
        local list = {}
        for name in string.gmatch(names, "[%w_%-]+") do
            table.insert(list, name)
        end
        names = list
    end
    if type(names) ~= "table" or #names == 0 then
        score.settings.teams = nil
        return
    end
    score.settings.teams = names
    for _, p in game.players() do
        if not table.find(names, score.team(p)) then
            score.set_team(p, smallest_team())
        end
    end
    refresh()
end

kit.each_player(function(player)
    kit.show(player, "score", score.get(player), "Score")
    if score.settings.teams and not table.find(score.settings.teams, score.team(player)) then
        score.set_team(player, smallest_team())
    end
    refresh()
end)

kit.on("leave", function()
    game.after(0, refresh)
end)

function score.init(self)
    score.settings.win_score = kit.prop(self.id, "win_score", score.settings.win_score)
    local teams = game.prop(self.id, "teams")
    if teams ~= nil and teams ~= "" then
        score.teams(teams)
    end
end

return score
