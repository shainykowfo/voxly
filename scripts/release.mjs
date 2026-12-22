// CI helper. collect: copy this system's installers to out/release under stable names.
// publish: write latest.json for the updater and create the GitHub release.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const conf = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));
const { version, productName } = conf;
const name = `${productName.replace(/ /g, '-')}-${version}`;
const out = 'out/release';
const files = {
  exe: `${name}-windows-x64-setup.exe`,
  dmg: `${name}-macos-universal.dmg`,
  mac: `${name}-macos-universal.app.tar.gz`
};

if (process.argv[2] === 'collect') {
  mkdirSync(out, { recursive: true });
  const mac = process.platform === 'darwin';
  const bundle = mac ? 'src-tauri/target/universal-apple-darwin/release/bundle' : 'src-tauri/target/release/bundle';
  const take = (dir, end, to) => {
    const hit = readdirSync(join(bundle, dir)).find((f) => f.endsWith(end));
    if (!hit) throw new Error(`no ${end} in ${dir}`);
    copyFileSync(join(bundle, dir, hit), join(out, to));
  };
  if (mac) {
    take('dmg', '.dmg', files.dmg);
    take('macos', '.app.tar.gz', files.mac);
    take('macos', '.app.tar.gz.sig', `${files.mac}.sig`);
  } else {
    take('nsis', '-setup.exe', files.exe);
    take('nsis', '-setup.exe.sig', `${files.exe}.sig`);
  }
  console.log(readdirSync(out).join('\n'));
} else {
  const repo = process.env.GITHUB_REPOSITORY;
  const tag = process.env.GITHUB_REF_NAME;
  if (tag !== `v${version}`) throw new Error(`tag ${tag} does not match version ${version}`);
  const section = readFileSync('CHANGELOG.md', 'utf8').split(/^## /m).find((s) => s.startsWith(version)) || '';
  const notes = section.split('\n').slice(1).join('\n').trim() || `Version ${version}`;
  const entry = (file) => ({
    signature: readFileSync(join(out, `${file}.sig`), 'utf8').trim(),
    url: `https://github.com/${repo}/releases/download/${tag}/${file}`
  });
  const platforms = { 'windows-x86_64': entry(files.exe), 'darwin-aarch64': entry(files.mac), 'darwin-x86_64': entry(files.mac) };
  writeFileSync(join(out, 'latest.json'), JSON.stringify({ version, notes, pub_date: new Date().toISOString(), platforms }, null, 2));
  writeFileSync('out/notes.md', notes);
  const assets = [...Object.values(files), 'latest.json'].map((f) => join(out, f));
  execFileSync('gh', ['release', 'create', tag, ...assets, '--repo', repo, '--title', `${productName} ${version}`, '--notes-file', 'out/notes.md'], { stdio: 'inherit' });
}
