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

  // The silent clips play when they are on screen, unless the visitor asked for less motion.
  for (const vid of all('.made video')) {
    const btn = vid.parentElement.querySelector('.play');
    const label = () => { btn.textContent = vid.paused ? 'Play' : 'Pause'; };
    let stopped = matchMedia('(prefers-reduced-motion: reduce)').matches;
    vid.addEventListener('play', label); vid.addEventListener('pause', label);
    btn.addEventListener('click', () => { stopped = !vid.paused; if (stopped) vid.pause(); else vid.play().catch(() => {}); });
    const see = new IntersectionObserver(([e]) => { if (!e.isIntersecting) vid.pause(); else if (!stopped) vid.play().catch(() => {}); }, { threshold: .4 });
    see.observe(vid);
  }

  // The loudness of engine-start.mp3, drawn as bars that fill while it plays.
  const loud = [14,34,28,23,32,37,69,64,24,13,98,100,24,64,52,31,35,35,31,32,38,41,27,29,32,24,29,29,23,24,27,20,17,17,25,15,16,19,21,16,21,17,17,18,16,16,13,13,14,14,14,12,11,11,12,10,9,8,9,7,6,6,6,5,4,4,3,3,2,2,2,2];
  $('#wave').innerHTML = loud.map(v => `<i style="height:${v}%"></i>`).join('');
  const bars = all('#wave i'), sound = $('#start');
  const draw = () => {
    const at = sound.ended || !sound.duration ? 0 : sound.currentTime / sound.duration * bars.length;
    bars.forEach((b, i) => b.classList.toggle('on', i < at));
    if (!sound.paused) requestAnimationFrame(draw);
  };
  $('#hear').addEventListener('click', () => { sound.currentTime = 0; sound.play().then(draw).catch(() => {}); });
  sound.addEventListener('ended', draw);

  // One film at a time.
  const films = all('.games video');
  for (const f of films) f.addEventListener('play', () => films.forEach(o => { if (o !== f) o.pause(); }));
}
