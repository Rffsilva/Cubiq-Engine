"""A small Python client for `cubiq gym`: Cubiq games as training
environments, with the reset/step shape reinforcement-learning code
expects. No packages needed.

    from cubiq_gym import Gym
    with Gym("path/to/game") as gym:
        env = gym.make("a", reward={"win": {"hud_contains": "wins with"}})
        obs = env.reset()
        obs, reward, done, truncated, info = env.step(ticks=10, inputs=[{"bot": "p1", "move": [1, 0]}])

Several environments step at the same time with gym.step_all({...}).
Run this file for a demo: a greedy bot that walks to the nearest coin.
"""

import json
import math
import subprocess
import sys


class Gym:
    def __init__(self, project, cubiq="cubiq"):
        self.proc = subprocess.Popen(
            [cubiq, "gym", project],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
            bufsize=1,
        )

    def call(self, **msg):
        self.proc.stdin.write(json.dumps(msg) + "\n")
        self.proc.stdin.flush()
        answer = json.loads(self.proc.stdout.readline())
        if not answer.get("ok"):
            raise RuntimeError(f"{answer.get('error')} ({answer.get('hint', '')})")
        return answer

    def make(self, name, world=None, bots=("p1",), reward=None):
        msg = {"cmd": "make", "env": name, "bots": list(bots), "reward": reward or {}}
        if world:
            msg["world"] = world
        self.call(**msg)
        return Env(self, name)

    def step_all(self, steps):
        """steps: {env name: {"ticks": n, "inputs": [...]}} -> {env name: (obs, reward, done, truncated, info)}"""
        results = self.call(cmd="step_all", steps=steps)["results"]
        return {name: _transition(r) for name, r in results.items()}

    def close(self):
        try:
            self.call(cmd="quit")
        except Exception:
            pass
        self.proc.wait(timeout=10)

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()


def _transition(r):
    if not r.get("ok"):
        raise RuntimeError(r.get("error"))
    info = {"why": r["why"], "episode_ticks": r["episode_ticks"], "episode_reward": r["episode_reward"]}
    return r["obs"], r["reward"], r["done"], r["truncated"], info


class Env:
    def __init__(self, gym, name):
        self.gym, self.name = gym, name

    def reset(self):
        return self.gym.call(cmd="reset", env=self.name)["obs"]

    def step(self, ticks=10, inputs=(), until=None):
        msg = {"cmd": "step", "env": self.name, "ticks": ticks, "inputs": list(inputs)}
        if until:
            msg["until"] = until
        return _transition(self.gym.call(**msg))


def greedy(obs, bot="p1", kind="coin"):
    """Walk to the nearest thing of `kind`."""
    targets = [t for t in obs["near"] if t["kind"] == kind]
    if not targets:
        return [{"bot": bot, "move": [math.cos(obs["tick"] / 90), math.sin(obs["tick"] / 90)]}]
    return [{"bot": bot, "toward": targets[0]["pos"], "run": True}]


if __name__ == "__main__":
    project = sys.argv[1] if len(sys.argv) > 1 else "."
    cubiq = sys.argv[2] if len(sys.argv) > 2 else "cubiq"
    with Gym(project, cubiq) as gym:
        env = gym.make("demo", reward={"win": {"hud_contains": "wins with"}, "tick_reward": -0.001, "max_ticks": 6000})
        obs = env.reset()
        done = truncated = False
        while not (done or truncated):
            obs, reward, done, truncated, info = env.step(ticks=15, inputs=greedy(obs))
            if info["why"]:
                print(f"tick {obs['tick']}: {', '.join(info['why'])} (reward {reward:+.2f})")
        print(f"episode over at tick {obs['tick']}: total reward {info['episode_reward']:.2f}, won: {done}")
