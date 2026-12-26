-- Joints, vehicles and limp figures, one of each. E uses what is near.

local USUAL = "E: door, bridge, crane, get in. WASD drives, Space is the handbrake."

local door, bridge, van, raft = game.find("door"), game.find("bridge"), game.find("van"), game.find("raft")
local crate, arm = game.find("crate"), game.find("arm")

-- The crane: its arm turns on the mast, its rope winds the crate up.
local slew = game.joint{kind = "hinge", name = "slew", a = arm, at = {0, 7, -14}, motor = {speed = 20, to = 0}}
local rope = game.joint{kind = "rope", name = "cable", a = crate, b = arm, at = {4, 1, -14}, to = {4, 6.9, -14},
  length = 6.2}
local lifted = false

local function near(player, id, metres)
  local a, b = game.entity(player).pos, game.entity(id).pos
  local dx, dz = a.x - b.x, a.z - b.z
  return dx * dx + dz * dz < metres * metres
end

-- A motor that goes between two places.
local function toggle(joint, there, speed)
  local now = game.joint_info(joint).angle
  game.set_joint(joint, {motor = {speed = speed, to = now < there / 2 and there or 0}})
end

-- Sitting: hips down, thighs forward, shins hanging.
local function pose(player, sits)
  local function turn(z) return sits and {turn = {0, 0, z}} or nil end
  game.bend(player, "hips", sits and {shift = {0, -0.4, 0}} or nil)
  for _, side in {"_l", "_r"} do
    game.bend(player, "leg" .. side, turn(80))
    game.bend(player, "knee" .. side, turn(-75))
    game.bend(player, "arm" .. side, turn(60))
  end
end

local function use(player)
  if game.seat(player) then
    pose(player, false)
    return game.stand(player)
  end
  for _, ride in {van, raft} do
    if near(player, ride, ride == van and 3.5 or 6) then
      local how = ride == van and {at = {0.55, 0.4, -0.4}} or {at = {-0.8, 0.35, 0}, eye = 1.6}
      pose(player, ride == van)
      return game.sit(player, ride, how)
    end
  end
  if near(player, door, 2.5) then
    toggle(game.joints(door)[1], 100, 120)
  elseif near(player, bridge, 5) then
    toggle(game.joints(bridge)[1], 80, 40)
  elseif game.entity(player).pos.z < -8 then
    lifted = not lifted
    game.set_joint(rope, {motor = {speed = 1.5, to = lifted and 2.5 or 6.2}})
    game.set_joint(slew, {motor = {speed = 20, to = lifted and 90 or 0}})
  end
end

game.on("join", function(player) game.hud(player, USUAL) end)
game.on("action", function(player, which)
  if which == "interact" then use(player) end
end)
-- Whoever is run over is thrown and gets up after a while.
game.on("run_into", function(who, by, speed)
  local v = game.body(by).velocity
  game.limp(who, {push = {v.x, v.y + 2, v.z}, seconds = 3})
end)
-- K: fall over, any time.
game.set_keys{controls = {fall = "K"}}
game.on("control", function(player, name, down)
  if name == "fall" and down then game.limp(player, {push = {0, 2, 0}, seconds = 2}) end
end)
