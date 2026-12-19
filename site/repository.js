const link = document.querySelector('.repository');
fetch('/api/stars').then(async response => {
  if (!response.ok) return;
  const {stars} = await response.json();
  if (!Number.isSafeInteger(stars) || stars < 0) return;
  const label = stars.toLocaleString('en') + (stars === 1 ? ' star' : ' stars');
  link.querySelector('.count').textContent = stars.toLocaleString('en', {notation: 'compact'});
  link.setAttribute('aria-label', 'XEN on GitHub, ' + label);
  link.title = label + ' on GitHub';
}).catch(() => {
  // The static repository link also works offline or without the Worker.
});
