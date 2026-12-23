{
  const $ = s => document.querySelector(s), all = s => document.querySelectorAll(s);

  // Which download fits this computer. Phones and Intel Macs can't be told apart reliably, so nothing is hidden.
  const ua = navigator.userAgent, phone = /iPhone|iPad|Android/.test(ua) || (/Mac/.test(ua) && navigator.maxTouchPoints > 1);
  const os = phone ? null : /Windows/.test(ua) ? 'windows-x86_64' : /Mac/.test(ua) ? 'macos-arm64' : /Linux/.test(ua) ? 'linux-x86_64' : null;
  if (os) {
    $(`[data-os=${os}]`).classList.add('mine');
    $('#main-dl').textContent = 'Get Cubiq for ' + { 'windows-x86_64': 'Windows', 'macos-arm64': 'Mac', 'linux-x86_64': 'Linux' }[os];
  }

  // The links in the page are a working release. This moves them to the newest one.
  fetch('https://api.github.com/repos/Rffsilva/Cubiq-Engine/releases/latest').then(r => r.ok ? r.json() : null).then(rel => {
    if (!rel || !/^v[\d.]+$/.test(rel.tag_name)) return;
    const links = [...all('[data-os]')].map(a => [a, rel.assets.find(f => f.name.includes(a.dataset.os))]);
    if (links.some(([, f]) => !f || !f.browser_download_url.startsWith('https://github.com/Rffsilva/Cubiq-Engine/'))) return;
    for (const [a, f] of links) { a.href = f.browser_download_url; a.querySelector('.size').textContent = Math.round(f.size / 1e6) + ' MB'; }
    for (const v of all('.ver')) v.textContent = rel.tag_name;
  }).catch(() => {});

  for (const b of all('[data-copy]')) b.addEventListener('click', async () => {
    const el = document.getElementById(b.dataset.copy);
    try { await navigator.clipboard.writeText(el.textContent); b.textContent = 'Copied'; }
    catch { getSelection().selectAllChildren(el); b.textContent = 'Selected'; }
    setTimeout(() => { b.textContent = 'Copy'; }, 1800);
  });

  // The waving child plays when it is on screen, unless the visitor asked for less motion.
  const vid = $('.made video'), btn = $('.play');
  const label = () => { btn.textContent = vid.paused ? 'Play' : 'Pause'; };
  let stopped = matchMedia('(prefers-reduced-motion: reduce)').matches;
  vid.addEventListener('play', label); vid.addEventListener('pause', label);
  btn.addEventListener('click', () => { stopped = !vid.paused; if (stopped) vid.pause(); else vid.play().catch(() => {}); });
  const see = new IntersectionObserver(([e]) => { if (!e.isIntersecting) vid.pause(); else if (!stopped) vid.play().catch(() => {}); }, { threshold: .4 });
  see.observe(vid);

  // The loudness of lamp-light.mp3, drawn as bars that fill while it plays.
  const loud = [43,3,42,18,74,100,89,73,70,62,54,52,50,45,39,48,61,60,55,59,48,52,48,48,49,45,41,41,41,36,35,33,32,31,29,32,31,28,25,20,21,17,15,14,12,12,11,10,10,10,10,10,8,8,8,7,7,6,6,6,5,4,4,4,3,3,3,2,2,2,2,2];
  $('#wave').innerHTML = loud.map(v => `<i style="height:${v}%"></i>`).join('');
  const bars = all('#wave i'), lamp = $('#lamp');
  const draw = () => {
    const at = lamp.ended || !lamp.duration ? 0 : lamp.currentTime / lamp.duration * bars.length;
    bars.forEach((b, i) => b.classList.toggle('on', i < at));
    if (!lamp.paused) requestAnimationFrame(draw);
  };
  $('#hear').addEventListener('click', () => { lamp.currentTime = 0; lamp.play().then(draw).catch(() => {}); });
  lamp.addEventListener('ended', draw);

  // One film at a time.
  const films = all('.games video');
  for (const f of films) f.addEventListener('play', () => films.forEach(o => { if (o !== f) o.pause(); }));
}
