import { unzipSync, strFromU8 } from 'fflate';
import { parse } from 'smol-toml';

// Only names are needed for source files. Never unpack the repository to disk.
const visible = path => !path.split('/').some(part => !part || part.startsWith('.') || part.includes('\\'));
const isDocument = path => path.startsWith('docs/') && !/^docs\/(?:todo\/|user\/README\.md$|[^/]*-log\.|assets\/(?:xen-|index\.html))/.test(path);
const textDocument = path => /\.(?:md|json|txt)$/i.test(path);
const manifest = path => /(^|\/)Cargo\.toml$/.test(path);

export function unpack(bytes) {
  const paths = [];
  let total = 0;
  const files = unzipSync(bytes, {
    filter({name, originalSize}) {
      const path = name.slice(name.indexOf('/') + 1);
      if (!visible(path)) return false;
      if (isDocument(path) || path.endsWith('.rs') || manifest(path)) paths.push(path);
      if (!manifest(path) && !(isDocument(path) && textDocument(path))) return false;
      total += originalSize;
      if (originalSize > 2_000_000 || total > 8_000_000) throw Error('Reference source exceeds budget');
      return true;
    },
  });
  const texts = new Map();
  for (const [name, data] of Object.entries(files)) {
    texts.set(name.slice(name.indexOf('/') + 1), strFromU8(data));
  }
  return {paths: paths.sort(), texts};
}

function normalize(base, path) {
  const parts = [];
  for (const part of (base + '/' + path).split('/')) {
    if (!part || part === '.') continue;
    if (part === '..') {
      if (!parts.length) throw Error('Path outside workspace');
      parts.pop();
    } else parts.push(part);
  }
  return parts.join('/');
}

function matches(directory, pattern) {
  const parts = normalize('', pattern).split('/');
  const segments = directory.split('/');
  return parts.length === segments.length && parts.every((part, i) => {
    const escaped = part.replace(/[.+^$(){}|[\]\\]/g, '\\$&').replaceAll('*', '.*').replaceAll('?', '.');
    return new RegExp('^' + escaped + '$').test(segments[i]);
  });
}

// Read normal dependencies, including renamed, inherited and target-specific
// paths. A registry dependency does not become an edge just by sharing a name.
function dependencies(cargo, directory, workspace) {
  const groups = [[null, cargo.dependencies], ...Object.entries(cargo.target ?? {}).map(([target, cfg]) => [target, cfg.dependencies])];
  const edges = [];
  for (const [target, group] of groups) {
    for (const [alias, spec] of Object.entries(group ?? {})) {
      const dep = spec.workspace ? workspace.dependencies?.[alias] : spec;
      if (!dep?.path) continue;
      edges.push({path: normalize(spec.workspace ? '' : directory, dep.path), target, alias});
    }
  }
  return edges;
}

export function workspaceGraph({texts, paths}) {
  const root = parse(texts.get('Cargo.toml'));
  const workspace = root.workspace ?? {};
  const members = new Set(root.package ? [''] : []);
  for (const path of texts.keys()) {
    if (!manifest(path) || path === 'Cargo.toml') continue;
    const dir = path.slice(0, -'/Cargo.toml'.length);
    if (workspace.members?.some(pattern => matches(dir, pattern))) members.add(dir);
  }
  const crates = new Map();
  for (const dir of members) {
    if (workspace.exclude?.some(pattern => matches(dir, pattern))) continue;
    const manifestPath = normalize(dir, 'Cargo.toml');
    const data = dir ? parse(texts.get(manifestPath)) : root;
    const pkg = data.package;
    if (!pkg?.name) throw Error('Missing package name');
    const field = name => pkg[name]?.workspace ? workspace.package?.[name] : pkg[name];
    const edges = dependencies(data, dir, workspace);
    for (const edge of edges) members.add(edge.path);
    const prefix = dir ? dir + '/src/' : 'src/';
    const files = paths.filter(p => p.startsWith(prefix) && p.endsWith('.rs'));
    crates.set(dir, {
      name: pkg.name, version: field('version') ?? '0.0.0', description: field('description') ?? '',
      manifest: manifestPath, files, features: Object.keys(data.features ?? {}), edges,
    });
  }
  const packages = [];
  for (const {edges, ...pkg} of crates.values()) {
    const targets = new Map();
    const aliases = {};
    for (const {path, target, alias} of edges) {
      if (!crates.has(path)) continue;
      const name = crates.get(path).name;
      if (!targets.has(name)) targets.set(name, new Set());
      targets.get(name).add(target);
      if (alias !== name) aliases[name] = alias;
    }
    const conditions = {};
    for (const [name, rules] of targets) if (!rules.has(null)) conditions[name] = [...rules].sort().join(' or ');
    packages.push({...pkg, dependencies: [...targets.keys()].sort(), conditions, aliases});
  }
  if (!packages.length || new Set(packages.map(p => p.name)).size !== packages.length) throw Error('Invalid workspace');
  return packages.sort((a, b) => a.name.localeCompare(b.name));
}

export function catalogue(archive, commit) {
  const source = unpack(archive);
  const documents = source.paths.filter(isDocument).map(path => {
    const body = source.texts.get(path);
    const file = path.slice(5);
    const title = body?.match(/^#\s+(.+)$/m)?.[1]?.replaceAll('`', '') ?? file.split('/').pop();
    return {file, title, body};
  });
  if (!documents.some(doc => doc.file === 'README.md')) throw Error('Documentation index missing');
  return {commit, documents, packages: workspaceGraph(source)};
}
