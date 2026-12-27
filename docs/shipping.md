# Shipping a game to players

How a finished game gets from a project folder to someone else's computer,
what works today, and what is still to decide.

## What players get

Players never install the engine. `cubiq package` puts a copy of the
engine and the game into one Mac app (and, if you ask, a Windows folder;
see "Windows players" below):

```
My Game.app/
  Contents/Info.plist            name, id, version, icon
  Contents/MacOS/MyGame          the Cubiq engine itself
  Contents/Resources/game/       the game project (worlds, scripts, models, sounds)
  Contents/Resources/AppIcon.icns
```

When a player double-clicks it, the engine sees it is inside an app,
copies the game to `~/Library/Application Support/<id>/game` (the app
itself may be read-only) and starts straight into the game, full screen:
no editor, no menus. WASD walks, the mouse looks, Space jumps, Shift
runs, click digs, Shift+click builds, Esc pauses, Esc again quits. An Xbox,
PlayStation or Switch controller works too, plugged in or over Bluetooth,
at any time (`cubiq pads` shows what the computer sees of it). A new
version of the app replaces that copy on its first start.

## Make the app

On a Mac, in the game folder:

```sh
cubiq play .                                   # play it yourself first
cubiq package . --name "My Game" --version 0.1.0 --icon icon.png
```

Output: `dist/My Game.app` and `dist/My Game-0.1.0-mac.zip`. The zip is
what you upload. Defaults can live in the game's `package.toml` so the
command stays `cubiq package .`:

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

## Windows players

The same command makes a Windows build, from your Mac:

```sh
cubiq package . --platform mac,windows        # both; or --platform windows
```

or put `platforms = ["mac", "windows"]` in `package.toml`. Output:

```
dist/My Game/MyGame.exe                    the Windows Cubiq engine
dist/My Game/game/                         the game project
dist/My Game-0.1.0-windows.zip             what you upload
```

Players extract the zip and double-click `MyGame.exe`. The game is copied
to `%APPDATA%\<id>\game` on first start, like the Mac app does. It runs on
64-bit Windows 10 or 11 with a Direct3D 12 (or Vulkan) graphics card, and
needs nothing else installed.

On a Mac or Linux, the Windows engine is not on your computer, so the
first Windows package downloads the Windows build of the same engine
version from the GitHub release (checked against its `SHA256SUMS`) and
keeps it in `~/.voxel/engines/`. Offline, or with an engine built from
source, pass one yourself: `--windows-engine path/to/cubiq.exe`. On a
Windows PC, `cubiq package .` makes the Windows build with the engine
that runs it.

Not yet on Windows: a custom `.exe` icon (`--icon` only changes the Mac
app), and code signing. Unsigned, Windows SmartScreen says "Windows
protected your PC" on first start; players click More info > Run anyway.
Signing needs a code-signing certificate (from a certificate authority,
or Microsoft's Trusted Signing service) and `signtool sign`; not done by
`cubiq package` yet.

## The "unidentified developer" warning

macOS checks apps downloaded from the internet. An app that is not
signed with an Apple Developer ID and notarized by Apple opens only after
the player tries once, then goes to System Settings > Privacy & Security >
Open Anyway. Fine for friends and testers; it puts
off strangers.

`cubiq package` signs and notarizes the app by itself once this Mac is set
up. You do this once:

1. Join the [Apple Developer Program](https://developer.apple.com/programs/)
   (a yearly fee; a free Apple developer account is not enough).
2. In Keychain Access, choose Keychain Access > Certificate Assistant >
   Request a Certificate From a Certificate Authority. Leave "CA Email"
   empty and choose "Saved to disk".
3. At [developer.apple.com](https://developer.apple.com/account/resources/certificates/add)
   create a **Developer ID Application** certificate (G2 Sub-CA) from that
   file, download it and double-click it.
4. At [account.apple.com](https://account.apple.com), under Sign-In and
   Security, make an app-specific password. Then save it in the keychain:
   ```sh
   xcrun notarytool store-credentials voxel-notary
   ```
   Press Return at the API key question, then give your Apple account's
   email, that password and your Team ID.

From then on `cubiq package .` signs the app, sends it to Apple (usually a
few minutes), attaches Apple's approval to the app and zips it. Players
double-click it and confirm once that they want to open a download. The
certificate and the password stay in your keychain.

| Flag | What it does |
|---|---|
| `--no-notarize` | Sign but do not send to Apple: quicker while trying things |
| `--no-sign` | Neither |
| `--sign "<name>"` | Use this certificate, when the keychain has several |
| `--notarize <profile>` | Use credentials saved under another name, and stop if Apple refuses |

If notarizing fails, the app is still made, and the notes say what Apple
answered.

Apple's first check for a new account can take hours or days. `cubiq
package` waits 30 minutes, then prints the command that shows how the check
is going and the one that attaches the approval later. Do not send the
same game again meanwhile.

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

- **From the game's menu:** a script opens the ready-made "Play together"
  screen (`game.play_together`) or uses `game.host` and `game.join` in a
  menu of its own. One player hosts and sends the address and key, the
  others type them.
- **From a terminal:** the packaged program takes `--host`, or
  `--join ADDRESS --key KEY --name NAME`, like `cubiq play`.
- **A server that is always on:** `cubiq serve "My Game.app"` (or the
  Windows folder, or the project) on a machine everyone can reach, such as
  a rented Linux server with the Linux engine release; or the packaged
  program itself: `MyGame serve`.

Connections are encrypted. Whoever hosts needs the UDP port (7800 by
default) open to the others: over the internet that means forwarding it in
the router. There is no relay or list of open games yet.

## What is still to build

In rough order of value:

1. `cubiq package --sign/--notarize` (one command for a warning-free app).
2. A start screen (play, play together, settings, quit) made with the game
   screens tool, instead of starting straight into the world.
3. Windows: a custom `.exe` icon and code signing. The Windows build and
   `cubiq package --platform windows` exist; they are tested in CI on
   Windows Server (software Direct3D), and still need a real Windows PC
   with a GPU to try the game on.
4. Intel Mac and universal builds (`lipo`), if older Macs matter.
5. Packing worlds: compact the journal (`world_compact`) and bake worlds
   at package time so big worlds load fast and are harder to tamper with.
6. Save games and settings in the player's data folder; crash reports.
7. Steam integration (Steamworks: achievements, friends, invites, servers).
