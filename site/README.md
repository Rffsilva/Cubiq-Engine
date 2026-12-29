# cubiqengine.com

The landing page: plain HTML, CSS and one script, with no build step. Look at it with
`python3 -m http.server -d site/public` and open http://localhost:8000.

- Download links point at a fixed release and `site.js` moves them to the newest one.
  When the page changes anyway, raise the fixed version in `index.html` too.
- `demos.html` offers the games of Rffsilva/Cubiq-game-studio, and Loamhold from Rffsilva/Loamhold (`data-repo`). `demos.js` moves each link to the game's newest
  release in its repository (tag `<game>-v<version>`, files ending in `-mac.zip` and `-windows.zip`). A new game needs an entry by hand.
- `loamhold/` is the website of Loamhold, https://cubiqengine.com/loamhold/, with a look of its own. It used to be `docs/` in
  Rffsilva/Loamhold, which now only sends visitors here. Its `site.js` moves the downloads to the newest main release and shows or hides
  text by version (`data-since`, `data-until`). When a main version comes out, raise the fixed links there and in `demos.html`
  before the old release is deleted: the check fails on a download that is gone.
- `node site/check.mjs` checks links, scripts and downloads. A pull request that only touches `site/` runs that
  (`.github/workflows/site.yml`) instead of the engine's tests.
- Every number on the page comes from a measurement or a real run. Check it before changing it.
- `llms.txt` is the page for agents. `_headers` sets the response headers, `wrangler.jsonc` the Cloudflare setup.
- Cloudflare publishes this folder when a change to it reaches `main` (Worker `cubiq-engine`, root directory `site`).
- To publish by hand: `npx wrangler deploy` in this folder.
- The pictures come from release 0.7.0, those of Loamhold and Moonlit Blade from the studio's `media/`; the films from Emberwick, Moonlit Blade and
  `examples/demos/breakers-yard`. `housecat-trailer.mp4` is the trailer from the studio's `sources/housecat/trailer`, made smaller. `flare-duel.mp4` is seconds 7 to 10 of our own epic battle film, without sound.
- `media/engine-start.mp3` is Hum, not the recording: `sound_match` wrote it after Frederik_Sunne's engine start
  (freesound.org/people/Frederik_Sunne/sounds/324138, CC BY, in the V8 version of the CC-Sounds pack in Fris0uman/CDDA-Soundpacks)
  and scored it 93 of 100. Keep the credit on the page. The bars in `site.js` are its loudness; compute them again with a new sound.
