// The applications as /apps shows them: the profiles are read from that page, so the two cannot differ.
export async function gallery(place) {
  const response = await fetch('/apps');
  if (!response.ok) return;
  const page = new DOMParser().parseFromString(await response.text(), 'text/html');
  const panels = [...page.querySelectorAll('.applications article')].map(profile => {
    const title = profile.querySelector('h2'), picture = profile.querySelector('img');
    const [about, status] = [...profile.querySelectorAll('p')].filter(p => !p.querySelector('img'));
    if (!title || !about) return null;
    const panel = document.createElement('a');
    panel.className = 'panel';
    panel.href = '/apps#' + title.id;
    panel.dataset.app = title.id;
    panel.classList.toggle('later', !!profile.closest('.upcoming'));
    if (picture) {
      const image = document.createElement('img');
      Object.assign(image, {alt: '', loading: 'lazy', decoding: 'async', src: picture.getAttribute('src')});
      panel.append(image);
    }
    for (const [tag, text] of [['h3', title.textContent], ['small', status?.querySelector('strong')?.textContent.replace(/\.$/, '')], ['p', about.textContent]]) {
      if (!text) continue;
      const line = document.createElement(tag);
      line.textContent = text;
      panel.append(line);
    }
    return panel;
  }).filter(Boolean);
  if (panels.length) { place.replaceChildren(...panels); place.hidden = false; }
}
