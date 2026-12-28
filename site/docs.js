const menu = document.getElementById('documents');
if (menu) {
  const toggle = document.getElementById('browse');
  const search = document.getElementById('filter');
  const chapters = menu.querySelector('.chapters');
  const narrow = matchMedia('(max-width: 860px)');
  function browse(open) {
    menu.hidden = narrow.matches && !open;
    toggle.hidden = !narrow.matches;
    toggle.setAttribute('aria-expanded', String(!menu.hidden));
    if (open) search.focus();
  }
  browse(false);
  narrow.addEventListener('change', () => browse(false));
  toggle.onclick = () => browse(menu.hidden);
  const selected = menu.querySelector('[aria-current]');
  if (selected) chapters.scrollTop = selected.offsetTop - chapters.clientHeight / 3;
  search.oninput = () => {
    const query = search.value.toLowerCase().trim();
    for (const link of chapters.querySelectorAll('a')) {
      link.hidden = !(link.textContent + ' ' + link.dataset.file).toLowerCase().includes(query);
    }
    for (const group of chapters.querySelectorAll('section')) group.hidden = !group.querySelector('a:not([hidden])');
    document.getElementById('no-results').hidden = !!chapters.querySelector('a:not([hidden])');
  };
  document.addEventListener('keydown', event => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key === '/' && event.target !== search) {
      event.preventDefault();
      browse(true);
    } else if (event.key === 'Escape' && event.target === search) {
      search.value = '';
      search.oninput();
      browse(false);
      if (narrow.matches) toggle.focus(); else search.blur();
    } else if (event.key === 'Enter' && event.target === search) {
      chapters.querySelector('a:not([hidden])')?.click();
    }
  });
}
