import {catalogue} from './catalog.js';
import {findDocument} from './documents.js';

const headers = {'User-Agent': 'XEN-website'};
const revision = /^[0-9a-f]{40}$/;
const checkInterval = 120_000;

async function latest(repo) {
  // The public repository page also identifies main when the anonymous REST
  // quota at the edge is exhausted. Never infer the revision from README text.
  try {
    const response = await fetch('https://api.github.com/repos/' + repo + '/commits/main', {
      headers: {...headers, Accept: 'application/vnd.github.sha'}, signal: AbortSignal.timeout(3000),
    });
    if (response.ok) {
      const sha = (await response.text()).trim();
      if (revision.test(sha)) return sha;
    }
  } catch { /* try the public page */ }
  const page = await fetch('https://github.com/' + repo, {headers, signal: AbortSignal.timeout(4000)});
  if (!page.ok) throw Error('Cannot read public revision');
  const match = (await page.text()).match(/<script\b[^>]*data-target="react-app\.embeddedData"[^>]*>([^<]+)<\/script>/);
  const ref = match && JSON.parse(match[1]).payload?.codeViewRepoRoute?.refInfo;
  if (ref?.name !== 'main' || !revision.test(ref.currentOid)) throw Error('Missing main revision');
  return ref.currentOid;
}

async function download(repo, commit) {
  const url = 'https://codeload.github.com/' + repo + '/zip/' + commit;
  const response = await fetch(url, {headers, signal: AbortSignal.timeout(12000)});
  const limit = 32 * 1024 * 1024;
  if (!response.ok || Number(response.headers.get('content-length')) > limit) throw Error('Archive unavailable');
  const archive = new Uint8Array(await response.arrayBuffer());
  if (archive.length > limit) throw Error('Archive too large');
  return catalogue(archive, commit);
}

// Keep the last complete revision for a week. Refresh the pointer rather than
// downloading the whole tree per view. A failed refresh never replaces good data.
export async function published(request, ctx, repo, fallback) {
  const key = new URL('/_cache/reference/' + repo + '/' + fallback.commit, request.url).href;
  const cache = caches.default;
  const saved = await cache.match(key);
  const prior = saved ? await saved.json() : null;
  const now = Date.now();
  if (prior && now - prior.checked < checkInterval) return prior;
  // Don't hold navigation hostage to a cold GitHub edge or an archive fetch.
  // Serve a known revision while the refresh completes, but wait for an
  // unknown guide so a newly published URL doesn't get a spurious 404.
  const data = prior?.data ?? fallback;
  const path = new URL(request.url).pathname;
  const pending = refresh(cache, key, repo, data, now);
  if (path.startsWith('/docs/') && !findDocument(path, data.documents)) return pending;
  ctx.waitUntil(pending);
  let timer;
  try {
    return await Promise.race([pending, new Promise(resolve => {
      timer = setTimeout(() => resolve({data, current:false, checked:prior?.checked ?? null}), 120);
    })]);
  } finally {
    clearTimeout(timer);
  }
}

async function refresh(cache, key, repo, data, now) {
  let current = false;
  try {
    const sha = await latest(repo);
    if (sha !== data.commit) data = await download(repo, sha);
    current = true;
  } catch {
    // Expose an explicit snapshot label instead of calling stale data live.
  }
  const result = {data, checked: now, current};
  try {
    await cache.put(key, Response.json(result, {headers: {'Cache-Control':'public, max-age=604800'}}));
  } catch {
    // The verified revision is still usable even if an edge cache cannot store it.
  }
  return result;
}

// Walkthroughs are authored documentation, not inferred dependencies. Their
// file names and section headings are the public route and step identifiers.
export function graph({data, current, checked}, repository) {
  const flows = [];
  for (const {file, title, body} of data.documents) {
    if (!/^flows\/[\w-]+\.md$/.test(file)) continue;
    const steps = body.split(/^## /m).slice(1).map(block => {
      const [name, label = '', ...text] = block.trim().split(/\n\s*\n/);
      const [group, ...symbols] = label.split(' · ');
      return {name, group, api: symbols.join(' · ').replaceAll(String.fromCharCode(96), ''), text: text.join('\n\n')};
    });
    if (steps.length) flows.push({id:file.slice(6, -3), title, steps});
  }
  return {schema:'xen/architecture@1', source:{repository, commit:data.commit, current, checked}, packages:data.packages, flows};
}
