# Shipping a game to players

How a finished game gets from a project folder to someone else's computer,
what works today, and what is still to decide.

## What players get

Players never install the engine. `voxel package` puts a copy of the
engine and the game into one Mac app:

```
My Game.app/
  Contents/Info.plist            name, id, version, icon
  Contents/MacOS/MyGame          the voxel engine itself
  Contents/Resources/game/       the game project (worlds, scripts, models, sounds)
  Contents/Resources/AppIcon.icns
```

When a player double-clicks it, the engine sees it is inside an app,
copies the game to `~/Library/Application Support/<id>/game` (the app
itself may be read-only) and starts straight into the game, full screen:
no editor, no menus. WASD walks, the mouse looks, Space jumps, Shift
runs, click digs, Shift+click builds, Esc pauses, Esc again quits. A new
version of the app replaces that copy on its first start.

## Make the app

On a Mac, in the game folder:

```sh
voxel play .                                   # play it yourself first
voxel package . --name "My Game" --version 0.1.0 --icon icon.png
```

Output: `dist/My Game.app` and `dist/My Game-0.1.0-mac.zip`. The zip is
what you upload. Defaults can live in the game's `package.toml` so the
command stays `voxel package .`:

```toml
name = "My Game"
id = "com.yourstudio.mygame"   # reverse domain, never change it after release
version = "0.1.0"
icon = "icon.png"              # a square PNG, 1024x1024 is best
```

Packaging refuses a game with script errors or without a default world.
It leaves out what players must not get: `.voxel/`, `dist/`, `.git/`,
`CLAUDE.md`, `.mcp.json`, `.claude/`. Scripts are included as source
(they run on the game's built-in server).

Limits today: the app runs on Apple silicon Macs with macOS 13 or newer
(the kind of Mac that packaged it). Packaging on Linux makes the folder
for tests only.

## The "unidentified developer" warning

macOS checks apps downloaded from the internet. An app that is not
signed with an Apple Developer ID and notarized by Apple opens only after
the player does: right-click the app > Open > Open, or System Settings >
Privacy & Security > Open Anyway. Fine for friends and testers; it puts
off strangers.

To remove it, a one-time setup:

1. Join the Apple Developer Program (a yearly fee; check Apple's current
   price) and create a "Developer ID Application" certificate in Xcode.
2. Sign and notarize each build:
   ```sh
   codesign --force --deep --options runtime --timestamp \
     --sign "Developer ID Application: Your Name (TEAMID)" "dist/My Game.app"
   ditto -c -k --keepParent "dist/My Game.app" upload.zip
   xcrun notarytool submit upload.zip --apple-id you@example.com --team-id TEAMID --wait
   xcrun stapler staple "dist/My Game.app"
   ditto -c -k --keepParent "dist/My Game.app" "dist/My Game-0.1.0-mac.zip"
   ```
   Planned: `voxel package --sign "<identity>" --notarize <keychain profile>`
   doing exactly this.

## Where to put it

| Where | Good for | Cost and effort |
|---|---|---|
| A zip on your site or a GitHub release of the game | Friends, testers | Free; players see the warning unless signed |
| itch.io | Indie releases, game jams, early access | Free to list (itch takes an adjustable share of sales); upload the zip |
| Steam | A real launch | A fee per game (Steam Direct), Valve's review, their SDK for achievements and friends. Needs a Windows build to reach most players |
| Mac App Store | Mac players who only shop there | Apple Developer Program, sandboxing rules, review. Not recommended first |

## Multiplayer games

Every packaged game already runs its own server inside the app for
single player. For playing together:

- **Today:** run `voxel serve <game> --port 7800` on a machine everyone
  can reach; people join from the editor (Play > Join, with address and
  key). The packaged app itself has no join screen yet. Traffic is not
  encrypted yet, so keep it to trusted networks.
- **Planned:** a Linux server build of the game (`voxel serve` on a rented
  server; the Linux engine release already runs it), a join screen in the
  game, and encrypted connections before any public launch.

## What is still to build

In rough order of value:

1. `voxel package --sign/--notarize` (one command for a warning-free app).
2. A start screen (play, join a friend, settings, quit) made with the game
   screens tool, instead of starting straight into the world.
3. Windows build of the engine and `voxel package --target windows` (most
   Steam players use Windows). Needs a Windows test machine.
4. Intel Mac and universal builds (`lipo`), if older Macs matter.
5. Packing worlds: compact the journal (`world_compact`) and bake worlds
   at package time so big worlds load fast and are harder to tamper with.
6. Save games and settings in the player's data folder; crash reports.
7. Steam integration (Steamworks: achievements, friends, invites, servers).
