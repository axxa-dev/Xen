import MarkdownIt from 'markdown-it';

const md = new MarkdownIt({html: false});
const escape = md.utils.escapeHtml;
const encodePath = path => path.split('/').map(encodeURIComponent).join('/');
const docURL = file => '/docs' + (('/' + encodePath(file)).replace(/\/README\.md$/i, '').replace(/\.md$/i, ''));
const section = file => file.includes('/') ? file.slice(0, file.lastIndexOf('/')) : '';
const sectionName = file => section(file).replaceAll('/', ' / ').replaceAll('-', ' ') || 'Guide';
function label(doc) {
  if (doc.file === 'README.md') return 'Overview';
  const name = doc.title.replace(/^XEN(?:\s+[—–-])?\s+/i, '');
  return name.charAt(0).toUpperCase() + name.slice(1);
}

function renderBody(doc, docs, source) {
  const outline = [];
  const ids = new Set();
  const tokens = md.parse(doc.body, {});
  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i];
    if (token.type === 'heading_open') {
      const text = tokens[i + 1].children.map(child => child.content).join('');
      const base = text.toLowerCase().trim().replace(/[^\p{L}\p{M}\p{N}\s_-]/gu, '').replace(/\s/g, '-');
      let id = base || 'section';
      for (let n = 1; ids.has(id); n++) id = base + '-' + n;
      ids.add(id);
      token.attrSet('id', id);
      if (token.tag === 'h2') outline.push({id, text});
    }
    for (const child of token.children ?? []) {
      const image = child.type === 'image';
      if (!image && child.type !== 'link_open') continue;
      const attr = image ? 'src' : 'href';
      const url = child.attrGet(attr);
      if (!url || url.startsWith('#')) continue;
      if (/^(?:[\w+.-]+:|\/\/)/i.test(url)) {
        if (image) { child.type = 'text'; child.attrs = null; }
        continue;
      }
      const dest = new URL(url, 'https://repository.invalid/docs/' + encodePath(doc.file));
      const local = docs.find(item => '/docs/' + encodePath(item.file) === dest.pathname);
      const link = local ? docURL(local.file) : source + dest.pathname;
      child.attrSet(attr, link + (image && local ? '?raw=1' : '') + dest.hash);
    }
  }
  const body = md.renderer.render(tokens, md.options, {});
  return {outline, body};
}

function renderDocument(doc, docs, source) {
  if (doc.file.endsWith('.md')) return renderBody(doc, docs, source);
  const headline = '<h1>' + escape(doc.title) + '</h1>';
  if (doc.body === undefined) {
    if (/\.(png|webp|jpe?g|gif)$/i.test(doc.file)) {
      return {outline:[], body:headline + '<img alt="' + escape(doc.title) + '" src="' + docURL(doc.file) + '?raw=1">'};
    }
    return {outline:[], body:headline + '<p><a href="' + source + '/docs/' + encodePath(doc.file) + '">Open file on GitHub ↗</a></p>'};
  }
  if (doc.file.endsWith('.json')) {
    const data = JSON.parse(doc.body);
    if (data.unreleased && Array.isArray(data.releases)) {
      const groups = Object.entries(data.unreleased).map(([name, list]) =>
        '<h2>' + escape(name) + '</h2><ul>' + list.map(line => '<li>' + md.renderInline(line) + '</li>').join('') + '</ul>');
      const releases = data.releases.length ? '<h2>Releases</h2><pre>' + escape(JSON.stringify(data.releases, null, 2)) + '</pre>' : '';
      return {outline:[], body:headline + '<h2>Unreleased</h2>' + groups.join('') + releases};
    }
  }
  return {outline:[], body:headline + '<pre>' + escape(doc.body) + '</pre>'};
}

function navigation(docs, current) {
  const groups = new Map();
  for (const doc of docs) {
    const group = sectionName(doc.file);
    if (!groups.has(group)) groups.set(group, []);
    groups.get(group).push(doc);
  }
  return [...groups].map(([group, entries]) => {
    const links = entries.map(doc => '<a href="' + docURL(doc.file) + '" data-file="' + escape(doc.file) + '"' +
      (doc === current ? ' aria-current="page"' : '') + '>' + escape(label(doc)) + '</a>');
    return '<section><h2>' + escape(group) + '</h2>' + links.join('') + '</section>';
  }).join('');
}

export function findDocument(pathname, docs) {
  const path = pathname.replace(/\/$/, '');
  return docs.find(d => docURL(d.file) === path || '/docs/' + encodePath(d.file) === path);
}

export function renderGuide(pathname, publication, repo) {
  const {documents, commit} = publication.data;
  const docs = [...documents].sort((a,b) => section(a.file).localeCompare(section(b.file)) ||
    Number(b.file === 'README.md') - Number(a.file === 'README.md') || a.file.localeCompare(b.file));
  const doc = findDocument(pathname, docs);
  const source = 'https://github.com/' + repo + '/blob/' + commit;
  const revision = '<a class="revision" href="https://github.com/' + repo + '/commit/' + commit + '">' +
    (publication.current ? 'GitHub · ' : 'Saved copy · ') + commit.slice(0, 9) + '</a>';
  const aside = '<aside class="manual-nav" id="documents"><label for="filter">Documentation</label>' +
    '<input type="search" placeholder="Find a page…" autocomplete="off" id="filter" aria-label="Filter documentation by title or path">' +
    '<div class="chapters">' + navigation(docs, doc) + '<p id="no-results" hidden>No matching pages</p></div></aside>';
  if (!doc) return {status:404, title:'Page not found', html:aside + '<article><h1>Page not found</h1><p><a href="/docs">Browse documentation</a></p></article>'};
  const {outline, body} = renderDocument(doc, docs, source);
  let toc = '';
  if (outline.length) {
    toc = '<aside class="outline"><h2>On this page</h2>' + outline.map(({id,text}) =>
      '<a href="#' + encodeURIComponent(id) + '">' + escape(text) + '</a>').join('') + '</aside>';
  }
  const index = docs.indexOf(doc);
  const neighbor = (other, side) => other ? '<a href="' + docURL(other.file) + '"><small>' + side + '</small>' + escape(label(other)) + '</a>' : '<span></span>';
  const article = '<article><div class="doc-meta">' + revision + '<a href="' + source + '/docs/' + encodePath(doc.file) + '">Source ↗</a></div>' +
    body + '<div class="neighbors">' + neighbor(docs[index-1], 'Previous') + neighbor(docs[index+1], 'Next') + '</div></article>';
  return {status:200, title:escape(doc.title), html:aside + article + toc};
}

// The applications stand on their page in this order. A profile that is not named here follows, by its file name.
const order = ['athena', 'minerva', 'heresia', 'peersus'].map(name => 'apps/' + name + '.md');
const place = ({file}) => order.includes(file) ? order.indexOf(file) : order.length;

export function renderApps({data, current}, repo) {
  const project = 'https://github.com/' + repo;
  const source = project + '/blob/' + data.commit;
  const articles = data.documents.filter(doc => /^apps\/[^/]+\.md$/.test(doc.file) && doc.file !== 'apps/README.md')
    .sort((a, b) => place(a) - place(b));
  const entries = articles.map(doc => {
    const {body} = renderBody(doc, data.documents, source);
    return '<article>' + body.replace('<h1 ', '<h2 ').replace('</h1>', '</h2>') + '</article>';
  });
  // One whose own text says that it is still to come stands below the others, under a heading.
  const upcoming = entries.filter(entry => entry.includes('<strong>Upcoming'));
  const present = entries.filter(entry => !upcoming.includes(entry));
  const label = current ? 'GitHub · ' : 'Saved copy · ';
  const revision = '<a class="revision" href="' + project + '/commit/' + data.commit + '">' + label + data.commit.slice(0, 9) + '</a>';
  if (!entries.length) return {status:503, html:'<p>Application list unavailable.</p>' + revision};
  const later = upcoming.length ? '<section class="upcoming" aria-labelledby="upcoming"><h2 id="upcoming">Upcoming</h2>' + upcoming.join('') + '</section>' : '';
  return {status:200, html:present.join('') + later + revision};
}

/** The pages of the site at `origin`, with every published guide at the revision the documentation shows. */
export function sitemap({data}, origin) {
  const pages = ['/', '/apps', '/architecture', '/try',
    ...data.documents.filter(doc => doc.file.endsWith('.md')).map(doc => docURL(doc.file))];
  const entries = [...new Set(pages)].map(path => '<url><loc>' + escape(origin + path) + '</loc></url>');
  return '<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n' +
    entries.join('\n') + '\n</urlset>\n';
}

export async function documentation(request, env, publication, repo) {
  const url = new URL(request.url);
  const file = publication.data.documents.find(d => '/docs/' + encodePath(d.file) === url.pathname);
  if (file && url.searchParams.has('raw') && /\.(png|webp|jpe?g|gif)$/i.test(file.file)) {
    const source = 'https://raw.githubusercontent.com/' + repo + '/' + publication.data.commit + url.pathname;
    const asset = await fetch(source, {signal:AbortSignal.timeout(10000)});
    if (!asset.ok) return new Response('Image unavailable', {status:502});
    const type = asset.headers.get('content-type');
    if (!/^image\/(png|webp|jpeg|gif)\b/i.test(type)) return new Response(null, {status:415});
    return new Response(asset.body, {headers:{'Content-Type':type, 'Cache-Control':'public, max-age=120','X-Content-Type-Options':'nosniff'}});
  }
  const apps = url.pathname === '/apps';
  const shell = await env.ASSETS.fetch(new URL(apps ? '/apps' : '/docs', url));
  if (!shell.ok) return shell;
  const page = apps ? renderApps(publication, repo) : renderGuide(url.pathname, publication, repo);
  const html = (await shell.text()).replace('<!--title-->', () => page.title + ' · ')
    .replace('<!--reader-->', () => page.html);
  const headers = new Headers({'Content-Type':'text/html; charset=utf-8', 'Cache-Control':'no-cache', 'X-Source-Revision':publication.data.commit, 'X-Source-Status':publication.current ? 'github' : 'snapshot'});
  for (const name of ['Content-Security-Policy','Referrer-Policy','X-Content-Type-Options','Permissions-Policy']) {
    if (shell.headers.has(name)) headers.set(name, shell.headers.get(name));
  }
  return new Response(request.method === 'HEAD' ? null : html, {status:page.status, headers});
}
