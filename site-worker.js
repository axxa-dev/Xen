import fallback from './target/site-reference.json';
import {graph, published} from './worker/published.js';
import {documentation, sitemap} from './worker/documents.js';

const repository = 'axxa-dev/Xen';
const headers = {'User-Agent': 'XEN-website'};
const valid = n => Number.isSafeInteger(n) && n >= 0;

async function starCount() {
  try {
    const api = await fetch('https://api.github.com/repos/' + repository, {
      headers: {...headers, Accept: 'application/vnd.github+json'},
      signal: AbortSignal.timeout(3000),
    });
    if (api.ok) {
      const {stargazers_count} = await api.json();
      if (valid(stargazers_count)) return stargazers_count;
    }
  } catch {
    // The public repository page can still be available when the API fails.
  }

  const page = await fetch('https://github.com/' + repository, {
    headers, signal: AbortSignal.timeout(4000),
  });
  if (!page.ok) return null;
  const data = (await page.text()).match(/<script\b[^>]*data-target="react-app\.embeddedData"[^>]*>([^<]+)<\/script>/);
  if (!data) return null;
  const sidebar = JSON.parse(data[1]).payload?.sidebarAbout;
  if (sidebar?.stargazersPath !== '/' + repository + '/stargazers') return null;
  return sidebar.stargazerCount;
}

export default {
  async fetch(request, env, ctx) {
    const url = new URL(request.url);
    const docs = url.pathname === '/docs' || url.pathname.startsWith('/docs/') || url.pathname === '/apps';
    const map = url.pathname === '/sitemap.xml';
    if (docs || map || url.pathname === '/architecture/map.json') {
      if (!['GET', 'HEAD'].includes(request.method)) return new Response(null, {status:405, headers:{Allow:'GET, HEAD'}});
      const state = await published(request, ctx, repository, fallback);
      if (docs) return documentation(request, env, state, repository);
      if (map) {
        const body = request.method === 'HEAD' ? null : sitemap(state, url.origin);
        return new Response(body, {headers:{'Content-Type':'application/xml; charset=utf-8','Cache-Control':'no-cache','X-Source-Revision':state.data.commit}});
      }
      return Response.json(graph(state, repository), {headers:{'Cache-Control':'no-cache','X-Source-Revision':state.data.commit,'X-Source-Status':state.current ? 'github' : 'snapshot'}});
    }
    if (url.pathname !== '/api/stars') return env.ASSETS.fetch(request);
    if (request.method !== 'GET') return new Response(null, {status: 405, headers: {Allow: 'GET'}});

    url.search = '';
    const cache = caches.default;
    const hit = await cache.match(url.href);
    if (hit) return hit;

    try {
      const stars = await starCount();
      if (valid(stars)) {
        const response = Response.json({stars}, {headers: {'Cache-Control': 'public, max-age=600'}});
        ctx.waitUntil(cache.put(url.href, response.clone()));
        return response;
      }
    } catch {
      // A timeout must not be reported as a repository with no stars.
    }
    return new Response(null, {status: 503, headers: {'Cache-Control': 'no-store'}});
  },
};
