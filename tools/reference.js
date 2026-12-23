// Build an offline fallback from a committed tree, never the local docs folder.
import {execFileSync} from 'node:child_process';
import {mkdirSync, writeFileSync} from 'node:fs';
import {catalogue} from '../worker/catalog.js';

const git = (...args) => execFileSync('git', args, {maxBuffer: 32 * 1024 * 1024});
const ref = git('branch', '--remote', '--list', 'origin/main').length ? 'origin/main' : 'HEAD';
const commit = git('rev-parse', '--verify', ref + '^{commit}').toString().trim();
const archive = git('archive', '--format=zip', '--prefix=source/', commit, '--',
  'docs', 'Cargo.toml', ':(glob)**/Cargo.toml', ':(glob)**/src/**/*.rs');
const data = catalogue(archive, commit);
mkdirSync('target', {recursive:true});
writeFileSync('target/site-reference.json', JSON.stringify(data));
console.log('Reference:', commit.slice(0, 10), data.documents.length, 'documents and assets,', data.packages.length, 'packages');
