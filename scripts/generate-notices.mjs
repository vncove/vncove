import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';

const read = path => readFileSync(path, 'utf8');
const inventory = [
  read('LICENSE'),
  'Dependency notices and source locations',
  'Where a package offers a choice of licenses, VNCove uses the MIT license if it is offered, then the Apache License 2.0, then the MIT No Attribution license. Where a package requires several licenses, all of them apply. The Zstandard library is used under its BSD license. Packages under the Mozilla Public License 2.0 are used unmodified, and their source is at the address listed with each.',
];
const notices = new Map();
const missing = [];

// Crates published without a license file. Each text comes from the upstream commit the crate was
// published from (.cargo_vcs_info.json), so a release from a new commit fails until it is checked.
const objc2 = 'scripts/licenses/objc2.txt';
const webview2 = 'scripts/licenses/webview2-rs.txt';
const upstreamLicenses = {
  'b4167b582b2f75f9a1be75495c41b765344fd03c': objc2,
  '8852b424193ca41602281b3d7540d7c8ed51e49a': objc2,
  '7b1abfd750a2cacaea71d6a56ecfb83cb7de560b': objc2,
  '8d214f5477365ffcbcbb7de058c86ed9a518efb7': objc2,
  'cc80e4a0a90d499b677fdf7743699b4b3a43a989': 'scripts/licenses/dlopen2.txt',
  'edc2caf886175ccaebe86078c9cfe1ae2a187328': webview2,
  'dffa41a8a46d3f5565eefbff2de57d38d399f158': webview2,
};
// npm packages that ship only an SPDX summary, which names a license without giving its text.
const packageLicenses = {
  '@tauri-apps/plugin-dialog': 'scripts/licenses/tauri-plugins.txt',
  '@tauri-apps/plugin-opener': 'scripts/licenses/tauri-plugins.txt',
};
// Microsoft's WebView2 loader is linked into the Windows app from webview2-com-sys, under its own license.
const webview2Loaders = {
  '0.39.1': { sdk: '1.0.3800.47', license: 'scripts/licenses/webview2-sdk-1.0.3800.47.txt' },
};

// License files inside a crate that do not apply to what VNCove builds: Zstandard's GPL alternative,
// and the copy of libdbus that is only compiled when asked for (VNCove links the system library).
const unusedLicenses = [/^zstd-sys [^/]*\/zstd\/COPYING$/, /^libdbus-sys [^/]*\/vendor\//];

// Crates also carry other people's code and tables in subfolders, each with its own license file.
function licenseFiles(directory, deep) {
  return readdirSync(directory, { withFileTypes: true }).flatMap(entry => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return deep && !/^(target|tests|benches|examples)$/.test(entry.name) ? licenseFiles(path, deep) : [];
    return /^(licen[cs]e|copying|notice|copyright|unlicense)([._-]|$)/i.test(entry.name) && !entry.name.endsWith('.rs') ? [path] : [];
  }).sort();
}

function addNotice(text, label) {
  const key = text.trim();
  if (!notices.has(key)) notices.set(key, new Set());
  notices.get(key).add(label);
}

function include(label, directory, license, source, fallback, deep = false) {
  inventory.push(`${label} — ${license}\n${source}`);
  const files = licenseFiles(directory, deep)
    .filter(file => !unusedLicenses.some(unused => unused.test(`${label}/${relative(directory, file).replaceAll('\\', '/')}`)));
  const hasText = file => !file.endsWith('.spdx');
  // The fallback stands in for a crate's own license, so a license further down does not replace it.
  if (fallback && !files.some(file => hasText(file) && dirname(file) === directory)) files.push(fallback);
  if (!files.some(hasText)) missing.push(label);
  for (const file of files) addNotice(read(file), label);
}

// The Rust standard library is linked into the app. The toolchain ships its notices as one HTML page.
function includeRustStandardLibrary() {
  const rustc = (...args) => execFileSync('rustc', args, { encoding: 'utf8' }).trim();
  const file = join(rustc('--print', 'sysroot'), 'share/doc/rust/COPYRIGHT-library.html');
  if (!existsSync(file)) {
    missing.push('Rust standard library');
    return;
  }
  const [inTree, outOfTree = ''] = read(file).split('<h2 id="out-of-tree-dependencies">');
  const entities = { amp: '&', lt: '<', gt: '>', quot: '"' };
  const unescape = text => text.replace(/&(#\d+|amp|lt|gt|quot);/g, (_, name) => entities[name] ?? String.fromCodePoint(Number(name.slice(1))));
  const plain = html => unescape(html.replace(/<[^>]*>/g, '')).split('\n').map(line => line.trim()).filter(Boolean).join('\n');
  const version = rustc('-V');
  inventory.push(`Rust standard library (${version}) — Apache-2.0 OR MIT, with parts under other licenses\nhttps://github.com/rust-lang/rust`);
  addNotice(plain(inTree.slice(inTree.indexOf('<h2 id="in-tree-files">'))), 'Rust standard library');
  const crates = outOfTree.split('<h3>').slice(1);
  for (const crate of crates) {
    const name = plain(crate.slice(0, crate.indexOf('</h3>'))).replace(/^\P{L}+/u, '');
    const license = plain(crate.match(/<b>License:<\/b>([^<]*)/)?.[1] ?? '');
    const label = `${name} (in the Rust standard library)`;
    inventory.push(`${label} — ${license}\nhttps://crates.io/crates/${name.replace(/-(\d+\.\d+\.\d+.*)$/, '/$1')}`);
    for (const [, text] of crate.matchAll(/<pre>([\s\S]*?)<\/pre>/g)) addNotice(unescape(text), label);
  }
  // The standard texts for the files listed above, and for crates that ship no file of their own.
  const licenses = join(dirname(file), 'licenses');
  for (const name of ['Apache-2.0', 'MIT', 'BSD-2-Clause', 'LLVM-exception', 'Unicode-3.0']) addNotice(read(join(licenses, `${name}.txt`)), 'Rust standard library');
  if (!crates.length) missing.push('Rust standard library dependencies');
}

// Icon paths copied into src/components/Icons.tsx rather than installed as a package.
inventory.push('Interface icons (Feather and Lucide) — MIT and ISC\nhttps://github.com/feathericons/feather\nhttps://github.com/lucide-icons/lucide');
addNotice(read('scripts/licenses/icons.txt'), 'Interface icons (Feather and Lucide)');

for (const [directory, entry] of Object.entries(JSON.parse(read('package-lock.json')).packages)) {
  if (!directory || entry.dev) continue;
  const name = directory.split('node_modules/').at(-1);
  include(`${name} ${entry.version}`, directory, entry.license, `https://www.npmjs.com/package/${name}/v/${entry.version}`, packageLicenses[name]);
}

if (process.argv.includes('--desktop')) {
  const target = process.env.TAURI_ENV_TARGET_TRIPLE || execFileSync('rustc', ['-vV'], { encoding: 'utf8' }).match(/^host: (.+)$/m)[1].trim();
  const cargo = (...args) => execFileSync('cargo', [...args, '--locked', '--manifest-path', 'src-tauri/Cargo.toml'], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  const graph = JSON.parse(cargo('metadata', '--format-version', '1', '--filter-platform', target));
  const licenseFrom = (name, version) => {
    const sibling = graph.packages.find(item => item.name === name && item.version === version);
    return sibling && join(dirname(sibling.manifest_path), 'LICENSE');
  };
  const sharedLicenses = new Map([
    ['alloc-stdlib 0.3.0', licenseFrom('alloc-no-stdlib', '3.0.0')],
    ['selectors 0.41.0', licenseFrom('cssparser', '0.38.0')],
  ]);
  const runtime = new Set(cargo('tree', '--target', target, '--edges', 'normal', '--prefix', 'none').split(/\r?\n/).map(line => line.split(' ').slice(0, 2).join(' ')));
  inventory.push(`Desktop dependencies (${target}). For unmodified registry sources, download the corresponding version at each source URL below.`);
  for (const item of graph.packages) {
    if (!item.source || !runtime.has(`${item.name} v${item.version}`)) continue;
    const label = `${item.name} ${item.version}`;
    const directory = dirname(item.manifest_path);
    let source = `https://crates.io/api/v1/crates/${item.name}/${item.version}/download`;
    const published = join(directory, '.cargo_vcs_info.json');
    const commit = existsSync(published) && JSON.parse(read(published)).git.sha1;
    const upstream = upstreamLicenses[commit];
    if (upstream) source += `\n${item.repository}/tree/${commit}`;
    include(label, directory, item.license, source, upstream || sharedLicenses.get(label), true);

    if (item.name === 'webview2-com-sys') {
      const loader = webview2Loaders[item.version];
      const name = `Microsoft WebView2 loader, in ${label}`;
      if (!loader) {
        missing.push(name);
        continue;
      }
      inventory.push(`${name} — Microsoft WebView2 SDK ${loader.sdk} license\nhttps://www.nuget.org/packages/Microsoft.Web.WebView2/${loader.sdk}`);
      addNotice(read(loader.license), name);
    }
  }
  includeRustStandardLibrary();
  if (target.includes('windows')) {
    inventory.push('Windows installer (NSIS and nsis-tauri-utils)\nhttps://nsis.sourceforge.io\nhttps://github.com/tauri-apps/nsis-tauri-utils');
    addNotice(read('scripts/licenses/windows-installer.txt'), 'Windows installer');
  }
}

if (missing.length) {
  console.error('Check upstream license files before distribution:', missing.join(', '));
  process.exit(1);
}
for (const [text, labels] of notices) inventory.push(`${[...labels].join(', ')}\n\n${text}`);
writeFileSync('dist/THIRD-PARTY-NOTICES.txt', inventory.join('\n\n') + '\n');
