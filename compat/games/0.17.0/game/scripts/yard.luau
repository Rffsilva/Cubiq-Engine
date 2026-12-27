-- The breakers' yard: hit things and see what gives.
-- world: yard
--
-- Three tools with different power. What a blow breaks is not decided
-- here: walls have the strength of their material (see breaking.toml of the
-- world), objects the strength in their `breaks` property, and the gold
-- wall, the safe and the gatehouse never break.

local TOOLS = {
    key1 = {name = "Hammer", model = "hammer", power = 3, radius = 0.45, range = 3.2, wait = 0.35, push = 3, chunks = 5},
    key2 = {name = "Sledgehammer", model = "sledge", power = 6, radius = 0.6, range = 3.4, wait = 0.6, push = 5, chunks = 8},
    key3 = {name = "Rocket launcher", model = "launcher", power = 10, radius = 1.3, wait = 0.9},
}
local held, ready, score = {}, {}, {}

local function show(p)
    local t = held[p]
    game.hud(p, t.name .. " (power " .. t.power .. ")   1 Hammer 3   2 Sledgehammer 6   3 Rocket 10   Broken: " .. (score[p] or 0))
end

local function take(p, which)
    held[p] = TOOLS[which]
    game.hold(p, held[p].model, nil, held[p].how)
    show(p)
end

-- "brick_red, 900" as words: what gave way, what did not.
local function most(list)
    local best, n = nil, 0
    for name, count in list do
        if count > n then best, n = name, count end
    end
    return best and (best:gsub("_?%d+$", ""):gsub("_", " "))
end

local function report(at, s)
    if next(s.broken) == nil and #s.objects == 0 then
        local weak = false
        for _, c in s.cracked do weak = weak or c > 0 end
        if weak then
            for _, c in s.cracked do game.float_text(at, math.floor(c * 100) .. "% cracked", {color = "#ffd27a", size = 30}) end
        elseif next(s.held) then
            game.float_text(at, most(s.held) .. " holds", {color = "#9fd0ff", size = 30})
        end
    end
end

game.on("join", function(p)
    game.set_digging(false)
    take(p, "key2")
    game.tell(p, "Hit things with the left mouse button. 1, 2 and 3 change the tool.")
end)

game.on("action", function(p, which, aim, eye)
    if TOOLS[which] then return take(p, which) end
    if which ~= "primary" or (ready[p] or 0) > game.time() then return end
    local t = held[p]
    ready[p] = game.time() + t.wait
    if not t.range then
        local from = {x = eye.x + aim.x * 0.9, y = eye.y + aim.y * 0.9 - 0.15, z = eye.z + aim.z * 0.9}
        game.shoot{from = from, dir = aim, speed = 32, owner = p, model = "rocket", explode = t.radius, radius = 0.12, life = 4}
        game.sound("whoosh", eye)
        return
    end
    game.swing(p)
    local hit = game.hit_scan(eye, aim, t.range, p)
    if not hit then return end
    if hit.id and game.entity(hit.id).rig then
        -- Characters are not things: they never break.
        return game.float_text(hit.point, "Characters never break", {color = "#ffe28a", size = 34, seconds = 1.5})
    end
    report(hit.point, game.strike{pos = hit.point, radius = t.radius, power = t.power, dir = aim, push = t.push, chunks = t.chunks, by = p})
end)

game.on("broken", function(b)
    if b.by and held[b.by] then
        score[b.by] = (score[b.by] or 0) + 1
        show(b.by)
    end
end)

-- One sees the sign of what one looks at.
local seen = {}
game.every(0.1, function()
    for _, p in game.players() do
        local aim, eye = game.aim(p)
        local hit = game.hit_scan(eye, aim, 40, p)
        local best, id = 2.6, nil
        for _, s in (hit and game.entities("sign") or {}) do
            local at = game.entity(s).pos
            local far = math.sqrt((at.x - hit.point.x) ^ 2 + (at.z - hit.point.z) ^ 2)
            if far < best then best, id = far, s end
        end
        if id ~= seen[p] then
            if seen[p] then game.label(seen[p], nil) end
            seen[p] = id
            if id then
                local text = game.prop(id, "text")
                local color = if string.find(text, "never") then "#9fd0ff" else "#ffffff"
                game.label(id, text, {color = color, size = 30, height = 0, player = p})
            end
        end
    end
end)
