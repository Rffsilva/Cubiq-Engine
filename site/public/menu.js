{
  // The phone menu opens and closes by itself (it is a <details>). This closes it after a choice.
  const menu = document.querySelector('.menu'), close = () => { menu.open = false; };
  menu.addEventListener('click', e => { if (e.target.closest('a')) close(); });
  document.addEventListener('click', e => { if (!menu.contains(e.target)) close(); });
  document.addEventListener('keydown', e => { if (e.key === 'Escape' && menu.open) { close(); menu.querySelector('summary').focus(); } });
}
