const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');
const { augment, assertFresh, inputs } = require('./release-workflow.cjs');
const root = path.resolve(__dirname, '../..');
const read = file => fs.readFileSync(path.join(root, file), 'utf8');
const actual = read('.github/workflows/release.yml');
// Both credential success and complete preparation are execution witnesses,
// not merely needs-edges that an always() job could bypass after a skip.
const host = actual.match(/^  host:\n([\s\S]*?)(?=^  [\w-]+:)/m)[1];
const condition = host.match(/^    if: (.*)$/m)[1];
function evaluate(condition, overrides = {}, cancelled = false) {
  const values = {'plan.result': 'success', 'plan.outputs.publishing': 'true',
    'custom-release-credentials.result': 'success', 'custom-release-credentials.outputs.verified': 'true',
    'build-local-artifacts.result': 'success', 'build-global-artifacts.result': 'success',
    'custom-prepare-release.result': 'success', 'custom-prepare-release.outputs.ready': 'true', ...overrides};
  const expression = condition.replace(/\$\{\{|\}\}/g, '').replace('always()', 'true')
    .replace('cancelled()', JSON.stringify(cancelled))
    .replace(/needs\.([\w.-]+)/g, (_, key) => {assert(key in values, key); return JSON.stringify(values[key]);});
  return Function('return (' + expression + ')')();
}
assert.equal(evaluate(condition), true);
assert.equal(evaluate(condition, {}, true), false, 'run cancellation must stop hosting even after every prerequisite succeeded');
for (const job of ['plan', 'custom-release-credentials', 'build-local-artifacts', 'build-global-artifacts', 'custom-prepare-release'])
  for (const status of ['failure', 'cancelled', 'skipped'])
    assert.equal(evaluate(condition, {[job + '.result']: status}), false, job + '/' + status);
for (const witness of ['custom-release-credentials.outputs.verified', 'custom-prepare-release.outputs.ready', 'plan.outputs.publishing'])
  for (const output of ['', 'false']) assert.equal(evaluate(condition, {[witness]: output}), false);
assert(host.includes('      - custom-prepare-release\n'));
assert(host.includes('Point of no return'));
assert.equal((actual.match(/uses: \.\/\.github\/actions\/setup-toolchains/g) || []).length, 4);
assert(!/sh\.rustup\.rs|cargo-dist-installer|cargo-dist-cache|matrix\.install_dist\.run/.test(actual));
// Removing the acceptance guard allows hosting after preparation fails.
const before = condition.replace(" && needs.custom-prepare-release.result == 'success' && needs.custom-prepare-release.outputs.ready == 'true'", '');
assert.equal(evaluate(before, {'custom-prepare-release.result': 'failure'}), true);
assert.throws(() => augment(actual), 'already augmented source must fail');
assertFresh(actual, actual);
assert.throws(() => assertFresh(actual, actual.replace('ubuntu-22.04', 'ubuntu-24.04')));
const publisher = actual.match(/^  custom-publish-release:\n([\s\S]*?)(?=^  [\w-]+:)/m)[1];
assert(publisher.includes('      - host\n') && publisher.includes('      - custom-prepare-release\n'));
assert(publisher.includes('artifact-id: ${{ needs.custom-prepare-release.outputs.artifact-id }}'));
assert(publisher.includes('sha256: ${{ needs.custom-prepare-release.outputs.sha256 }}'));
const preflight = read('.github/workflows/release-credentials.yml');
assert(!preflight.includes('pull_request') && !preflight.includes('schedule:'));
assert(preflight.includes("github.event_name == 'push' && github.ref_type == 'tag'"));
assert(preflight.includes('node ci/infra/release-workflow.cjs --check'));
assert(preflight.indexOf('--check') < preflight.indexOf('          CARGO_REGISTRY_TOKEN:'));
assert(preflight.includes('value: ${{ jobs.check.outputs.verified }}') &&
  /node ci\/infra\/release-credentials.cjs\n\s+echo 'verified=true'/.test(preflight));
const exists = file => fs.existsSync(path.join(root, file));
const list = dir => fs.readdirSync(path.join(root, dir));
inputs(read, exists, list);
for (const [file, mutate] of [
  ['dist-workspace.toml', text => text.replace('cargo:kio-rs/dist', 'cargo:new-app')],
  ['dist-workspace.toml', text => text.replace('members =', '# members =') + '\nmembers = ["cargo:new-app"]\n'],
  ['dist-workspace.toml', text => text + '\ninclude = ["missing-input"]\n'],
  ['dist-workspace.toml', text => text + '\ngithub-build-setup = "missing.yml"\n'],
  ['kio-rs/dist/Cargo.toml', text => text.replace('../src/main.rs', '../src/new.rs')],
  ['kio-rs/Cargo.toml', text => text.replace('README.md', 'OTHER.md')],
]) assert.throws(() => inputs(name => name === file ? mutate(read(name)) : read(name), exists, list));
assert.throws(() => inputs(read, file => file === 'kio-rs/dist/tests' || exists(file), list));
assert.throws(() => inputs(read, exists, () => ['kio-prime.rs', 'new.rs']));
console.log('release workflow freshness and failed/cancelled/skipped preparation guards passed');

const prepare = read('.github/workflows/prepare-release.yml');
const crate = prepare.split('\n  crate:\n')[1].split('\n  website:\n')[0];
const ready = prepare.split('\n  ready:\n')[1];
assert(prepare.includes('value: ${{ jobs.ready.outputs.ready }}'));
assert(ready.includes('needs: [package, container, crate, website]'));
assert(ready.includes("if: needs.crate.outputs.verified == 'true'"));
assert(crate.includes('verified: ${{ steps.binary.outputs.verified }}'));
assert(crate.includes('name: artifacts-build-local-x86_64-unknown-linux-musl'));
assert(crate.includes('path: ${{ runner.temp }}/release-archive'));
assert(crate.includes('test run builtin-docs --no-history'));
assert(crate.includes('selection: js,rust'));
assert(crate.includes('exec cargo metadata --locked --format-version=1'));
assert(crate.includes('--manifest-path kio-rs/dist/Cargo.toml --filter-platform x86_64-unknown-linux-musl'));
assert(crate.includes('compilers/debug/kio-ci-build.json'));
assert.match(crate, /if: always\(\)[\s\S]*name: release-binary-check-[\s\S]*if-no-files-found: error/);
const step = crate.split('\n      - ').find(s => s.includes('id: binary\n'));
assert(step && step.includes('shell: bash') && !step.includes('continue-on-error') && !step.includes('if:'));
assert(crate.indexOf('test run builtin-docs') < crate.indexOf(step));
assert(crate.indexOf(step) < crate.indexOf('exec package-kio publish --dry-run --locked'));

// Exercise the Ubuntu step on a real tarball. Missing execution, a bad
// archive or a nonzero verifier status must leave no publication witness.
if (process.platform !== 'win32') {
  const {spawnSync, execFileSync} = require('node:child_process');
  const script = step.split('        run: |\n')[1].replace(/^          /gm, '');
  const stem = 'kio-x86_64-unknown-linux-musl';
  const temp = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'kio binary '));
  const archive = path.join(temp, 'release-archive', stem + '.tar.xz');
  const output = path.join(temp, 'output');
  try {
    fs.mkdirSync(path.dirname(archive));
    fs.mkdirSync(path.join(temp, 'binary-check'));
    fs.writeFileSync(path.join(temp, 'binary-check/kio-ci-build.json'), JSON.stringify({release: ['cli', 'surface']}));
    fs.mkdirSync(path.join(temp, stem));
    fs.writeFileSync(path.join(temp, stem, 'kio'), 'from archive');
    execFileSync('tar', ['-cJf', archive, stem], {cwd: temp});
    const digest = require('node:crypto').createHash('sha256').update(fs.readFileSync(archive)).digest('hex');
    fs.mkdirSync(path.join(temp, 'ci/target/debug'), {recursive: true});
    fs.writeFileSync(path.join(temp, 'ci/target/debug/kio-ci'), `#!/bin/sh
set -eu
if [ "$1 $2 $3" = 'exec cargo metadata' ]; then
  cat "$RUNNER_TEMP/metadata"
  exit 0
fi
test "$#" = 3
test "$1" = verify-release-binary
test "$2" = "$RUNNER_TEMP/release-archive/${stem}/kio"
test "$(cat "$2")" = 'from archive'
test "$3" = --expected-version=1.2.3
if [ "$MODE" = missing ]; then exit 0; fi
echo 'PASS verify-release-binary (sample)'
if [ "$MODE" = failure ]; then exit 43; fi
`, {mode: 0o755});
    const cases = {success: 0, failure: 43, missing: 1, corrupt: 1, drift: 1, absent: 1, duplicate: 1, unresolved: 1};
    for (const [mode, status] of Object.entries(cases)) {
      const pkg = {id: 'lib', name: 'kio-lang'};
      const features = mode === 'drift' ? ['surface', 'cli', 'prime'] : ['surface', 'cli'];
      fs.writeFileSync(path.join(temp, 'metadata'), JSON.stringify({
        packages: mode === 'absent' ? [] : mode === 'duplicate' ? [pkg, pkg] : [pkg],
        resolve: {nodes: mode === 'unresolved' ? [] : [{id: pkg.id, features}]},
      }));
      fs.writeFileSync(output, '');
      fs.writeFileSync(archive + '.sha256', (mode === 'corrupt' ? '0'.repeat(64) : digest) + ' *' + path.basename(archive));
      const result = spawnSync('bash', ['--noprofile', '--norc', '-c', script], {
        cwd: temp, encoding: 'utf8', env: {...process.env, BASH_ENV: '', MODE: mode,
          RUNNER_TEMP: temp, RUNNER_OS: 'Linux', RUNNER_ARCH: 'X64', GITHUB_OUTPUT: output,
          GITHUB_REF_NAME: 'releases/v1.2.3', GITHUB_SHA: 'a'.repeat(40)},
      });
      assert.equal(result.status, status, mode + ': ' + result.stderr);
      assert.equal(fs.readFileSync(output, 'utf8'), mode === 'success' ? 'verified=true\n' : '');
      const log = fs.readFileSync(path.join(temp, 'binary-check/verify.log'), 'utf8');
      assert(log.includes(digest));
      if (mode === 'corrupt') assert(log.includes('Archive SHA-256 mismatch'));
      if (mode === 'drift') assert(log.includes('prime'));
      if (['absent', 'duplicate', 'unresolved'].includes(mode)) assert(log.includes('expected one'));
      assert.equal(log.includes('PASS verify-release-binary'), ['success','failure'].includes(mode));
    }
  } finally {
    fs.rmSync(temp, {recursive: true, force: true});
  }
}
console.log('native release archive, verification output and preparation gate passed');
