'use strict';
// Focused release-only graph/identity tests; no image build or external writes.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {spawnSync} = require('node:child_process');
const {inputs, authenticate, latestPolicy, currentLatest, tagManifest} = require('./release-container.cjs');
const root = path.resolve(__dirname, '../..');
const read = name => fs.readFileSync(path.join(root, '.github/workflows', name + '.yml'), 'utf8');
function jobs(text) {
  const result = {};
  const body = text.split(/^jobs:\s*$/m)[1];
  assert(body, 'workflow must define jobs');
  for (const match of body.matchAll(/^  ([a-z][a-z0-9-]*):\n([\s\S]*?)(?=^  [a-z][a-z0-9-]*:|$(?![\s\S]))/gm)) {
    const dependencies = match[2].match(/^    needs: (.+)$/m)?.[1] || '';
    result[match[1]] = {text: match[2], needs: dependencies.replace(/[\[\] ]/g, '').split(',').filter(Boolean)};
  }
  return result;
}
function simulate(graph, failures = []) {
  const state = {};
  for (const [job, {needs}] of Object.entries(graph)) {
    assert(needs.every(dep => dep in state), 'graph must be topological');
    state[job] = needs.every(dep => state[dep] === 'success') ? (failures.includes(job) ? 'failure' : 'success') : 'skipped';
  }
  return state;
}
function checkGraph(prepare, container, acceptance) {
  assert.deepEqual(container.acceptance.needs, ['build']);
  assert.match(container.acceptance.text, /uses: .*accept-container.yml/);
  assert.deepEqual(acceptance.promote.needs, ['accept']);
  assert.deepEqual(prepare.ready.needs, ['package', 'container', 'crate', 'website']);
  assert.deepEqual(prepare.container.needs, ['package']);
  assert.deepEqual(prepare.website.needs, ['container']);
}
const release = jobs(read('publish-release'));
const prepare = jobs(read('prepare-release'));
const container = jobs(read('devcontainer-candidate'));
const acceptance = jobs(read('accept-container'));
checkGraph(prepare, container, acceptance);
const packageCommand = '../ci/target/debug/kio-ci exec package-kio publish';
assert(prepare.crate.text.includes('run: ' + packageCommand + ' --dry-run --locked\n'));
assert(!prepare.crate.text.includes('CARGO_REGISTRY_TOKEN'));
assert(read('publish-crate').includes('run: ' + packageCommand + ' --locked '));
const consumer = acceptance.accept.text;
assert.match(consumer, /selection: js,rust/);
assert.match(consumer, /kio-ci exec cargo build .*--bin accept-container --target-dir ci\/target/);
assert.match(consumer, /run: \.\/ci\/target\/debug\/accept-container --github-hosted/);
assert.match(consumer, /if: always\(\)[\s\S]*kio-container-evidence/);
const cleanup = consumer.indexOf('sudo rm -rf');
assert(cleanup > 0 && consumer.slice(0, cleanup).includes('"$RUNNER_ENVIRONMENT" == github-hosted'));
assert(consumer.slice(0, cleanup).includes('"$RUNNER_OS" == Linux && "$RUNNER_ARCH" == X64'));
// The image activates its owned tools through BASH_ENV, not ambient PATH.
for (const name of ['build-release-site', 'pages']) {
  const build = jobs(read(name)).build.text;
  for (const step of build.split(/^      - /m).filter(step => /^        run:/m.test(step)))
    assert.match(step, /^        shell: bash$/m, `${name}: image commands must activate the Bash environment`);
}
// Check both adapters. Run the native one with the launcher replaced by
// a stand-in, including a failure that the log pipeline must propagate.
const fresh = prepare['fresh-installers'].text;
const installerSteps = fresh.split(/^      - /m).filter(step => /\btoolchain test-install\b/.test(step));
assert.equal(installerSteps.length, 2);
assert.match(fresh, /os: \[ubuntu-latest, macos-latest, windows-latest\]/);
assert.match(fresh, /if: always\(\)[\s\S]*path: \$\{\{ runner.temp \}\}\/installer-receipt/);
for (const windows of [false, true]) {
  const predicate = windows ? "runner.os == 'Windows'" : "runner.os != 'Windows'";
  const step = installerSteps.find(s => s.includes(predicate));
  const bootstrap = windows ? './ci/bootstrap.ps1' : 'sh ci/bootstrap.sh';
  const cli = './ci/target/debug/kio-ci' + (windows ? '.exe' : '');
  assert(step && step.includes(cli + ' toolchain test-install '));
  assert(fresh.indexOf(bootstrap) >= 0 && fresh.indexOf(bootstrap) < fresh.indexOf(step));
  assert.match(step, /KIO_TOOLCHAINS_ROOT: \$\{\{ runner.temp \}\}\/kio-fresh-tools/);
  assert(step.includes(windows ? 'exit $LASTEXITCODE' : 'set -euo pipefail'));
  if (windows !== (process.platform === 'win32')) continue;
  const command = step.split('        run: |\n')[1].replace(/^          /gm, '').replace(cli, 'probe');
  const probe = windows ? `
function probe {
  if ($args.Count -ne 3 -or $args[0] -ne 'toolchain' -or $args[1] -ne 'test-install' -or
      $args[2] -ne (Join-Path $env:RUNNER_TEMP 'installer-receipt') -or
      $env:TEMP -ne (Join-Path $env:RUNNER_TEMP 'kio-fresh-tmp')) { throw 'unexpected arguments' }
  'installer proof'
  $global:LASTEXITCODE = [int]$env:STATUS
}
` : `
probe() {
  test "$#" = 3 && test "$1 $2" = "toolchain test-install" &&
    test "$3" = "$RUNNER_TEMP/installer-receipt" &&
    test "$TMPDIR" = "$RUNNER_TEMP/kio-fresh-tmp" || exit 91
  echo "installer proof"
  return "$STATUS"
}
`;
  for (const status of [0, 43]) {
    const temp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'kio setup '));
    try {
      const out = spawnSync(windows ? 'pwsh' : 'bash',
        windows ? ['-NoProfile', '-NonInteractive', '-Command', probe + command] :
          ['--noprofile', '--norc', '-c', probe + command], {
          env: {...process.env, BASH_ENV: '', RUNNER_TEMP: temp, STATUS: String(status)},
          encoding: 'utf8',
        });
      assert.equal(out.status, status, out.error?.message || out.stderr);
      assert.equal(fs.readFileSync(path.join(temp, 'installer-receipt', 'install.log'), 'utf8').trim(), 'installer proof');
    } finally {
      fs.rmSync(temp, {force: true, recursive: true});
    }
  }
}
for (const failed of ['package', 'container', 'crate', 'website'])
  assert.notEqual(simulate(prepare, [failed]).ready, 'success');
assert.equal(simulate(acceptance, ['accept']).promote, 'skipped');
assert.equal(simulate(release, ['crate']).vscode, 'success');
const registries = jobs(read('publish-vscode'));
assert.equal(simulate(registries, ['marketplace'])['open-vsx'], 'success');
assert.equal(simulate(registries, ['open-vsx']).marketplace, 'success');
const bad = structuredClone(acceptance); bad.promote.needs = [];
assert.throws(() => checkGraph(prepare, container, bad));
assert(!read('release').includes('custom-publish-crate:'));
assert(!read('release').includes('custom-publish-vscode:'));
assert.equal((read('publish-vscode').match(/sha256sum --check --strict/g) || []).length, 2);
assert.equal((read('publish-vscode').match(/run-id: \$\{\{ github.run_id \}\}/g) || []).length, 2);
assert(!read('publish-vscode').includes('npm run package'));
assert.match(read('accept-container'), /PROMOTION_RECEIPT:/);
const expected = inputs({IMAGE_DIGEST: 'sha256:' + 'a'.repeat(64), SOURCE_SHA: 'b'.repeat(40), VSIX_SHA256: 'c'.repeat(64), VSIX_ARTIFACT_ID: '123'});
const index = {digest: expected.digest, manifests: ['amd64', 'arm64'].map(architecture => ({digest: 'sha256:' + 'd'.repeat(64), platform: {os: 'linux', architecture}}))};
const labels = {'org.opencontainers.image.source': 'https://github.com/jdevuyst/kio', 'org.opencontainers.image.revision': expected.source, 'io.kio.vsix.sha256': expected.vsix, 'io.kio.vsix.artifact-id': expected.artifact};
const configs = {'linux/amd64': {config: {Labels: labels}}, 'linux/arm64': {config: {Labels: {...labels}}}};
authenticate(index, configs, expected);
for (const key of Object.keys(labels)) {
  const corrupt = structuredClone(configs); corrupt['linux/arm64'].config.Labels[key] = 'corrupt';
  assert.throws(() => authenticate(index, corrupt, expected));
}
const history = ['old', 'candidate', 'newer'];
const ancestor = (before, after) => history.includes(before) && history.includes(after) && history.indexOf(before) <= history.indexOf(after);
assert.equal(latestPolicy('candidate', undefined, ancestor), 'advance');
assert.equal(latestPolicy('candidate', 'candidate', ancestor), 'advance');
assert.equal(latestPolicy('candidate', 'old', ancestor), 'advance');
assert.equal(latestPolicy('candidate', 'newer', ancestor), 'retain-newer');
assert.throws(() => latestPolicy('candidate', 'divergent', ancestor));
const missing = Object.assign(new Error('registry manifest missing'), {stderr: 'MANIFEST_UNKNOWN'});
assert.equal(currentLatest(() => {throw missing;}), undefined, 'absent mutable tag permits bootstrap');
const missingLatest = Object.assign(new Error('registry tag missing'), {
  stderr: 'ERROR: ghcr.io/jdevuyst/kio-devcontainer:latest: not found\n'
});
assert.equal(currentLatest(() => {throw missingLatest;}), undefined, 'buildx absent-tag response permits bootstrap');
const sourceTag = 'ghcr.io/jdevuyst/kio-devcontainer:sha-' + expected.source;
assert.equal(tagManifest(sourceTag, () => {throw Object.assign(new Error('missing source tag'), {
  stderr: 'ERROR: ' + sourceTag + ': not found\n'
});}), undefined, 'first promotion records an absent source tag');
assert.equal(tagManifest(sourceTag, () => index).digest, expected.digest);
assert.throws(() => tagManifest(sourceTag, () => ({digest: 'invalid'})));
for (const stderr of [
  'ERROR: ghcr.io/other/image:latest: not found\n',
  'ERROR: ghcr.io/jdevuyst/kio-devcontainer:latest: unauthorized\n',
  'ERROR: ghcr.io/jdevuyst/kio-devcontainer:latest: not found\nconnection failed',
  'ERROR: executable not found\n',
]) assert.throws(() => currentLatest(() => {throw Object.assign(new Error('lookup failed'), {stderr});}));
let lookups = 0;
assert.throws(() => currentLatest(() => {
  if (++lookups === 1) return index;
  throw missing;
}), 'failure reading an existing immutable index/config must not permit bootstrap');
assert.throws(() => currentLatest(() => {throw new Error('network timeout');}));
console.log('release-container graph selftest: binary host, acceptance failure blocking, independent leaves, single VSIX and identity tampering passed');
