# Cubiq games as training environments

`cubiq gym <project>` runs a game project's worlds as environments for
other AIs (reinforcement learning, search, evolution): reset, step,
observation, reward, over JSON lines, as fast as the machine runs, with
several games stepping in parallel (`step_all`). `cubiq gym --help`
prints the protocol.

`cubiq_gym.py` is a client with no dependencies. Try it on any game:

```sh
cubiq new coins --template coin_hunt
python3 examples/gym/cubiq_gym.py coins
```

A greedy bot walks to the nearest coin until it wins and prints the
reward it earned. Change `greedy` for your own policy.
