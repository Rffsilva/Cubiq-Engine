{
  const ua = navigator.userAgent, phone = /iPhone|iPad|Android/.test(ua) || (/Mac/.test(ua) && navigator.maxTouchPoints > 1);
  const os = phone ? null : /Windows/.test(ua) ? 'windows' : /Mac/.test(ua) ? 'mac' : null;
  if (os) for (const a of document.querySelectorAll(`.dl [data-for=${os}], .dl [data-os=${os}]`)) a.classList.add('mine');

  // The links in the page are working releases. This moves each game to its newest one,
  // tagged <game>-v<version> in its own repository (data-repo) or else the studio's.
  const studio = 'Rffsilva/Cubiq-game-studio';
  const num = v => v.split('.').map(Number);
  const newer = (a, b) => { const x = num(a), y = num(b); for (let i = 0; i < 3; i++) if ((x[i] || 0) !== (y[i] || 0)) return (x[i] || 0) > (y[i] || 0); return false; };
  const games = [...document.querySelectorAll('[data-game]')], home = game => game.dataset.repo || studio;
  for (const repo of new Set(games.map(home))) fetch(`https://api.github.com/repos/${repo}/releases?per_page=100`).then(r => r.ok ? r.json() : []).then(rels => {
    for (const game of games.filter(g => home(g) === repo)) {
      const shown = game.querySelector('.gver'), links = [...game.querySelectorAll('[data-for]')], versions = [];
      // A release can have files for one system only, so each link finds its own newest version.
      for (const a of links) {
        let best = /-v([\d.]+)\//.exec(a.href)[1], file = null;
        for (const rel of rels) {
          const m = /^(.+)-v([\d.]+)$/.exec(rel.tag_name);
          if (rel.draft || rel.prerelease || !m || m[1] !== game.dataset.game || !newer(m[2], best)) continue;
          const found = rel.assets.find(f => f.name.endsWith(`-${a.dataset.for}.zip`));
          if (found && found.browser_download_url.startsWith(`https://github.com/${repo}/`)) { best = m[2]; file = found; }
        }
        versions.push(best);
        if (!file) continue;
        a.href = file.browser_download_url;
        a.querySelector('.size').textContent = Math.round(file.size / 1e6) + ' MB';
      }
      shown.textContent = versions.every(v => v === versions[0]) ? versions[0]
        : links.map((a, i) => `${versions[i]} for ${a.querySelector('strong').textContent}`).join(', ');
    }
  }).catch(() => {});
}
