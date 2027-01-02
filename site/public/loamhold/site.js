{
  const ua = navigator.userAgent, touch = navigator.maxTouchPoints > 1;
  const os = /Windows/.test(ua) ? 'windows' : /Mac/.test(ua) && !touch && !/iPhone|iPad/.test(ua) ? 'mac' : null;
  const links = [...document.querySelectorAll('[data-for]')];
  for (const a of document.querySelectorAll('[data-os]')) if (a.dataset.os === os) a.classList.add('mine');

  // The launcher's links never change. Those of the zips are a working release; this moves them to the
  // newest one that has both files.
  const home = 'https://github.com/Rffsilva/Loamhold/';
  fetch('https://api.github.com/repos/Rffsilva/Loamhold/releases/latest').then(r => r.ok ? r.json() : null).then(rel => {
    const v = rel && /^loamhold-v([\d.]+)$/.exec(rel.tag_name);
    if (!v) return;
    const files = links.map(a => rel.assets.find(f => f.name.endsWith(`-${a.dataset.for}.zip`)));
    if (!files.every(f => f && f.browser_download_url.startsWith(home))) return;
    links.forEach((a, i) => {
      a.href = files[i].browser_download_url;
      a.querySelector('small').textContent = Math.round(files[i].size / 1e6) + ' MB';
    });
    document.getElementById('version').textContent = v[1];
    // Text that is only true from a version on (data-since), or only before it (data-until).
    const num = t => t.split('.').reduce((n, x) => n * 1000 + Number(x), 0);
    for (const e of document.querySelectorAll('[data-since],[data-until]'))
      e.hidden = e.dataset.since ? num(v[1]) < num(e.dataset.since) : num(v[1]) >= num(e.dataset.until);
  }).catch(() => {});
}
