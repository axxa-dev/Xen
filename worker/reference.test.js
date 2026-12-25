import test from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {readFileSync} from 'node:fs';
import {zipSync, strToU8} from 'fflate';
import {catalogue} from './catalog.js';
import {graph, published} from './published.js';
import {renderApps, renderGuide, sitemap} from './documents.js';

// Only the tracked names are used. Do not copy the working tree into fixtures.
const tracked = execFileSync('git', ['ls-files', '-z', '--', 'docs', 'Cargo.toml', ':(glob)**/Cargo.toml', ':(glob)**/src/**/*.rs']).toString().split('\0').filter(Boolean);
const files = Object.fromEntries(tracked.map(file => ['tree/' + file,
  file.endsWith('Cargo.toml') || /\.(md|json)$/.test(file) ? readFileSync(file) : new Uint8Array()]));
const data = catalogue(zipSync(files), 'a'.repeat(40));

test('the applications directory follows the same revision and serves local illustrations', () => {
  const profile = revision({
    'docs/apps/sample.md':'# Example\n\n![Artwork](../assets/icon.webp)\n\n[Project](https://example.org/)',
    'docs/assets/icon.webp':'image',
  });
  const state = {data:catalogue(profile, 'd'.repeat(40)), current:true};
  const page = renderApps(state, 'test/repo');
  assert.equal(page.status, 200);
  assert.match(page.html, /<h2 [^>]+>Example<\/h2>/);
  assert(page.html.includes('src="/docs/assets/icon.webp?raw=1"'));
  assert(page.html.includes('href="https://example.org/"'));
  assert(page.html.includes('/commit/' + state.data.commit));
  assert.equal(renderApps({data:catalogue(revision(), 'e'.repeat(40))}, 'test/repo').status, 503);
});

test('the applications stand in the order the site gives them, one it does not name follows, and what is to come is last', () => {
  const names = ['abacus', 'athena', 'attyx', 'heresia', 'minerva', 'peersus', 'zither'];
  const profiles = revision(Object.fromEntries(names.map(name => ['docs/apps/' + name + '.md',
    '# ' + name + '\n\n' + (name === 'attyx' ? '**Upcoming.** Not yet.' : '**In development.** Soon.')])));
  const page = renderApps({data:catalogue(profiles, 'f'.repeat(40)), current:true}, 'test/repo');
  assert.deepEqual([...page.html.matchAll(/<h2 [^>]+>([^<]+)<\/h2>/g)].map(([,name]) => name),
    ['athena', 'minerva', 'heresia', 'peersus', 'abacus', 'zither', 'Upcoming', 'attyx']);
});

test('workspace packages, aliases and target conditions agree with Cargo metadata', () => {
  const expected = JSON.parse(execFileSync('python3', ['-c', "import runpy;print(runpy.run_path('tools/site.py')['snapshot']())"]));
  const actual = data.packages.map(pkg => ({...pkg,features:[...pkg.features].sort()}));
  assert.deepEqual(actual, expected.packages);
});

test('every public document and cross-document anchor opens at the same revision', () => {
  const show = path => renderGuide(path, {data,current:true}, 'test/repo');
  const index = show('/docs');
  for (const {file} of data.documents) {
    assert(index.html.includes('data-file="' + file + '"'), file);
    const page = show('/docs/' + file);
    assert.equal(page.status, 200);
    for (const [,url] of page.html.matchAll(/href="(\/docs[^" ]*#[^" ]+)"/g)) {
      const [path,id] = url.split('#');
      const target = show(path);
      assert.equal(target.status, 200, url);
      assert(target.html.includes('id="' + decodeURIComponent(id) + '"'), file + ': ' + url);
    }
  }
  assert.equal(show('/docs/not-a-document').status, 404);
});

test('the sitemap lists the pages and every published guide, each of which opens', () => {
  const xml = sitemap({data}, 'https://example.test');
  const urls = [...xml.matchAll(/<loc>([^<]+)<\/loc>/g)].map(([,loc]) => new URL(loc).pathname);
  for (const page of ['/', '/apps', '/architecture', '/try', '/docs']) assert(urls.includes(page), page);
  const guides = urls.filter(path => path.startsWith('/docs'));
  assert.equal(guides.length, data.documents.filter(doc => doc.file.endsWith('.md')).length);
  for (const path of guides) assert.equal(renderGuide(decodeURI(path), {data,current:true}, 'test/repo').status, 200, path);
});

function revision(extra = {}) {
  const source = {
    'Cargo.toml': '[workspace]\nmembers=["crates/*"]\n[workspace.package]\nversion="1.0.0"\n[workspace.dependencies]\napi={path="crates/core",package="core"}',
    'crates/core/Cargo.toml': '[package]\nname="core"\nversion.workspace=true',
    'docs/README.md': '# Guide',
    ...extra,
  };
  return zipSync(Object.fromEntries(Object.entries(source).map(([name,value]) => ['source/' + name, strToU8(value)])));
}

test('a push adds a guide, a flow and a conditional crate; an outage retains the complete revision', async t => {
  let sha = 'b'.repeat(40);
  let next = revision({
    'crates/mobile/Cargo.toml':'[package]\nname="mobile"\nversion.workspace=true\n[target.android.dependencies]\napi.workspace=true',
    'docs/mobile.md':'# Mobile\n\n<script>alert(1)</script>\n\n[bad](javascript:alert(1))',
    'docs/flows/mobile.md':'# Mobile\n\n## Touch\n\nHost · Input\n\nDispatch.',
    'docs/todo/local.md':'private', 'docs/user/README.md':'private', 'docs/dev-log.md':'private',
  });
  const cache = new Map();
  const saved = globalThis.caches;
  globalThis.caches = {default:{match:key=>cache.get(key)?.clone(),put:(key,res)=>cache.set(key,res)}};
  t.after(() => {globalThis.caches = saved;});
  let online = true;
  const fetcher = t.mock.method(globalThis, 'fetch', async url => {
    if (!online) throw Error('unavailable');
    if (url.endsWith('commits/main')) return new Response(sha);
    assert(url.endsWith('/zip/' + sha));
    return new Response(next);
  });
  let now = Date.now();
  t.mock.method(Date, 'now', () => now);
  const backup = catalogue(revision(), 'a'.repeat(40));
  const get = () => published(new Request('https://example.test/docs'), {waitUntil(){}}, 'test/repo', backup);
  const fresh = await get();
  assert.equal(fresh.data.commit, sha);
  assert(fresh.current);
  assert.deepEqual(fresh.data.documents.map(d => d.file), ['README.md','flows/mobile.md','mobile.md']);
  const map = graph(fresh, 'test/repo');
  const mobile = map.packages.find(pkg => pkg.name === 'mobile');
  assert.equal(mobile.version, '1.0.0');
  assert.deepEqual(mobile.dependencies, ['core']);
  assert.deepEqual(mobile.aliases, {core:'api'});
  assert.deepEqual(mobile.conditions, {core:'android'});
  assert.equal(map.flows[0].steps[0].name, 'Touch');
  const page = renderGuide('/docs/mobile', fresh, 'test/repo');
  assert(!page.html.includes('<script>') && !page.html.includes('href="javascript:'));
  assert.deepEqual((await get()).data, fresh.data);
  assert.equal(fetcher.mock.callCount(), 2);
  online = false;
  now += 121000;
  const last = await get();
  assert.equal(last.current, false);
  assert.deepEqual(last.data, fresh.data);
  online = true;
  now += 121000;
  sha = 'c'.repeat(40);
  next = revision({'docs/recovered.md':'# Current release'});
  const recovered = await get();
  assert(recovered.current);
  assert.equal(recovered.data.commit, sha);
  assert.equal(renderGuide('/docs/recovered', recovered, 'test/repo').status, 200);
  assert.equal(renderGuide('/docs/mobile', recovered, 'test/repo').status, 404);
});

test('slow revision check does not block a known page or lose the new snapshot', async t => {
  const saved = globalThis.caches;
  const cache = new Map();
  globalThis.caches = {default:{match:key=>cache.get(key)?.clone(),put:(key,res)=>cache.set(key,res)}};
  t.after(() => {globalThis.caches = saved;});
  let release;
  const blocked = new Promise(resolve => { release = resolve; });
  const sha = 'e'.repeat(40);
  t.mock.method(globalThis, 'fetch', async url => {
    if (url.endsWith('commits/main')) { await blocked; return new Response(sha); }
    return new Response(revision({'docs/update.md':'# New page'}));
  });
  const background = [];
  const ctx = {waitUntil(task) { background.push(task); }};
  const bundled = catalogue(revision(), 'a'.repeat(40));
  const get = () => published(new Request('https://example.test/docs'), ctx, 'test/repo', bundled);
  const first = await get();
  assert.equal(first.current, false);
  assert.equal(first.data.commit, bundled.commit);
  release();
  await Promise.all(background);
  const next = await get();
  assert(next.current);
  assert.equal(next.data.commit, sha);
  assert.equal(renderGuide('/docs/update', next, 'test/repo').status, 200);
});
