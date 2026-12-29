// Exercise the actual PR policy script with in-memory GitHub responses.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const workflow = fs.readFileSync(
  require('node:path').join(__dirname, '../../.github/workflows/pr-policy-check.yml'),
  'utf8'
).replaceAll('\r\n', '\n');
assert.equal((workflow.match(/^      - uses: actions\/github-script@/gm) || []).length, 1);
const starts = [...workflow.matchAll(/^          script: \|\n/gm)];
assert.equal(starts.length, 1, 'expected one literal GitHub policy script');
const lines = workflow.slice(starts[0].index + starts[0][0].length).split('\n');
assert(lines.every(line => line === '' || line.startsWith('            ')),
  'policy script must be the final indented workflow block');
const source = lines.map(line => line.slice(12)).join('\n');
const AsyncFunction = Object.getPrototypeOf(async function () {}).constructor;
const policy = new AsyncFunction('github', 'context', 'core', source);

async function check({ name, dir, followUp, rejected, library = false, stderrGrep,
  entryMode = '100644', ancestorMode = '040000', truncatedAt, missing = false,
  warningFixture = false, sizes = {}, extraSource = '', modulePath = 'src/main.kio', nestedPackage, missingLaw }) {
  const casePath = `test-data/contrib/${dir}`;
  const topLevelFiles = [
    'README.md', library ? 'run.test-only' : 'run.args', 'expected.stdout',
    'expected.exit', stderrGrep === undefined ? 'expected.stderr' : 'expected.stderr.grep'
  ];
  for (const marker of ['KNOWN_FAILING', 'IS_KIO_PRIME', 'input.stdin', 'COMPARE_KIO_PRIME', 'run.build']) {
    if (marker in sizes) topLevelFiles.push(marker);
  }
  if (warningFixture) topLevelFiles.push('expected.warnings.json');
  const added = [], removed = [], failures = [], comments = [];
  const context = {
    repo: { owner: 'upstream', repo: 'project' },
    serverUrl: 'https://example.invalid',
    payload: {
      action: 'opened',
      pull_request: {
        number: 99, draft: false, user: { login: 'Alice' },
        head: { sha: 'head' }, base: { sha: 'base' }
      }
    }
  };
  const request = args => {
    assert.equal(args.owner, 'upstream');
    assert.equal(args.repo, 'project');
  };
  const listFiles = Symbol('listFiles'), listComments = Symbol('listComments');
  const github = {
    async graphql(_query, args) {
      request(args);
      assert.equal(args.number, 99);
      return { repository: { pullRequest: { closingIssuesReferences: {
        nodes: followUp ? [] : [{
          number: 42, state: 'OPEN', labels: { nodes: [{ name: 'contrib case' }] }
        }]
      } } } };
    },
    async paginate(method, args) {
      request(args);
      if (method === listFiles) {
        assert.equal(args.pull_number, 99);
        const files = [`${casePath}/workdir/${modulePath}`];
        if (warningFixture) files.push(`${casePath}/expected.warnings.json`);
        return files.map(filename => ({ filename }));
      }
      assert.equal(method, listComments, 'unexpected paginated API');
      assert.equal(args.issue_number, 99);
      return [];
    },
    rest: {
      pulls: { listFiles },
      issues: {
        listComments,
        async addLabels(args) {
          request(args); assert.equal(args.issue_number, 99);
          added.push(...args.labels);
        },
        async removeLabel(args) {
          request(args); assert.equal(args.issue_number, 99);
          removed.push(args.name);
        },
        async createComment(args) {
          request(args); assert.equal(args.issue_number, 99);
          comments.push(args.body);
        }
      },
      repos: {
        async getContent(args) {
          request(args);
          if (args.ref === 'base' && args.path === casePath) {
            if (followUp) return { data: [] };
            throw Object.assign(new Error('new case'), { status: 404 });
          }
          assert.equal(args.ref, 'head');
          if (args.path === casePath) return { data: [
            ...topLevelFiles
              .map(name => ({ name, type: 'file', ...(name === 'README.md' && entryMode === '160000'
                ? { submodule_git_url: 'https://example.invalid/module.git' } : {}) })),
            { name: 'workdir', type: 'dir', sha: 'tree' }
          ] };
          assert([`${casePath}/expected.exit`, `${casePath}/expected.stdout`].includes(args.path), 'unexpected content request');
          return { data: { type: 'file', content: Buffer.from(args.path.endsWith('expected.exit') ? '0\n' : '').toString('base64') } };
        }
      },
      git: {
        async getCommit(args) {
          request(args); assert.equal(args.commit_sha, 'head');
          return { data: { tree: { sha: 'root' } } };
        },
        async getTree(args) {
          request(args);
          if (args.tree_sha !== 'tree') {
            assert.equal(args.recursive, undefined);
            if (missing) throw Object.assign(new Error('missing tree'), { status: 404 });
            const ancestry = { root: ['test-data', 'test-data'], 'test-data': ['contrib', 'contrib'], contrib: [dir, 'case'] };
            const child = ancestry[args.tree_sha];
            const tree = child ? [{ path: child[0], sha: child[1],
              type: args.tree_sha === 'contrib' && ancestorMode !== '040000' ? 'blob' : 'tree',
              mode: args.tree_sha === 'contrib' ? ancestorMode : '040000' }]
              : topLevelFiles
                .map(path => ({ path, type: path === 'README.md' && entryMode === '160000' ? 'commit' : 'blob',
                  size: sizes[path] ?? 0,
                  mode: path === 'README.md' ? entryMode : '100644', sha: path }))
                .concat({ path: 'workdir', type: 'tree', mode: '040000', sha: 'tree' });
            assert(child || args.tree_sha === 'case', 'unexpected tree request');
            return { data: { truncated: truncatedAt === args.tree_sha, tree } };
          }
          assert.equal(args.recursive, 'true');
          const tree = [
            { path: 'app.pkg.kio', type: 'blob', mode: '100644', sha: 'package' },
            { path: modulePath, type: 'blob', mode: '100644', sha: 'module' }
          ];
          if (nestedPackage) tree.push({ path: nestedPackage, type: 'blob', mode: '100644', sha: 'nested' });
          return { data: { truncated: truncatedAt === 'tree', tree } };
        },
        async getBlob(args) {
          request(args);
          if (args.file_sha === 'expected.stderr.grep' && stderrGrep !== undefined) {
            return { data: { encoding: 'base64', content: Buffer.from(stderrGrep).toString('base64') } };
          }
          assert(['package', 'module'].includes(args.file_sha), 'unexpected blob request');
          const text = args.file_sha === 'package' ? 'pkg app;\n' : `mod main;\n${extraSource}\n${library ? 'equiv unit() { (); (); }\n' : ''}`;
          return { data: { encoding: 'base64', content: Buffer.from(text).toString('base64') } };
        }
      }
    }
  };
  await policy(github, context, {
    info() {},
    warning(message) { throw new Error(message); },
    setFailed(message) { failures.push(message); }
  });
  assert.equal(failures.length, rejected ? 1 : 0, `${name}: policy verdict`);
  if (stderrGrep !== undefined && rejected) {
    assert.match(comments[0], /at least one pattern.*expected\.stderr\.grep/, name);
  }
  if (missingLaw) {
    assert.match(comments[0], /must declare at least one `equiv` law/, name);
  }
  assert.deepEqual(added, rejected ? [] : ['contrib case'], `${name}: added labels`);
  assert.deepEqual(removed, rejected ? ['contrib case'] : [], `${name}: removed labels`);
  assert.equal(comments.length, rejected || 'KNOWN_FAILING' in sizes ? 1 : 0, `${name}: feedback comments`);
}

(async () => {
  let failed = 0;
  for (const fixture of [
    { name: 'lowercase new case / mixed-case login', dir: 'alice-42', followUp: false, rejected: false },
    { name: 'empty stderr patterns', dir: 'alice-42', stderrGrep: '', rejected: true },
    { name: 'comment-only stderr patterns', dir: 'alice-42', stderrGrep: ' \t# note\r\n \r\n', rejected: true },
    { name: 'stderr pattern after a comment', dir: 'alice-42', stderrGrep: ' # note\r\n^warning: #1\r\n', rejected: false },
    { name: 'uppercase new case', dir: 'Alice-42', followUp: false, rejected: true },
    { name: 'uppercase follow-up', dir: 'Alice-42', followUp: true, rejected: true },
    { name: 'lowercase follow-up / no linked issue', dir: 'alice-42', followUp: true, rejected: false },
    { name: 'wrong-owner follow-up', dir: 'bob-42', followUp: true, rejected: true },
    { name: 'regular executable file', dir: 'alice-42', entryMode: '100755', rejected: false },
    { name: 'marked reproducer', dir: 'alice-42', sizes: { KNOWN_FAILING: 0 }, rejected: false },
    { name: 'nonempty marker', dir: 'alice-42', sizes: { KNOWN_FAILING: 1 }, rejected: true },
    { name: 'Prime marker', dir: 'alice-42', sizes: { IS_KIO_PRIME: 0 }, rejected: false },
    { name: 'nonempty Prime marker', dir: 'alice-42', sizes: { IS_KIO_PRIME: 1 }, rejected: true },
    { name: 'nonempty library marker', dir: 'alice-42', library: true, sizes: { 'run.test-only': 1 }, rejected: true },
    { name: 'mentions of the reader', dir: 'alice-42', rejected: false,
      extraSource: '// read_ascii_line()\nfn label() { "read_ascii_line()" }\nfn try_read_ascii_line() {}' },
    { name: 'reader after string with slashes', dir: 'alice-42', rejected: true,
      extraSource: 'fn get() { log("// "); io.read_ascii_line() }' },
    { name: 'reader across lines', dir: 'alice-42', rejected: true,
      extraSource: 'host fn read_ascii_line\n  () -> String;' },
    { name: 'compiler marker', dir: 'alice-42', sizes: { COMPARE_KIO_PRIME: 0 }, rejected: true },
    { name: 'library reader', dir: 'alice-42', library: true, extraSource: 'host fn read_ascii_line();', rejected: false },
    { name: 'library stdin', dir: 'alice-42', library: true, sizes: { 'input.stdin': 0 }, rejected: true },
    { name: 'library without laws', dir: 'alice-42', library: true, modulePath: 'main.kio', rejected: true, missingLaw: true },
    { name: 'Prime library', dir: 'alice-42', library: true, sizes: { IS_KIO_PRIME: 0 }, rejected: true },
    { name: 'unsupported build marker', dir: 'alice-42', sizes: { 'run.build': 0 }, rejected: true },
    { name: 'regular library', dir: 'alice-42', library: true, rejected: false },
    { name: 'law outside src', dir: 'alice-42', library: true, modulePath: 'main.kio', rejected: true, missingLaw: true },
    { name: 'law in a nested package', dir: 'alice-42', library: true, rejected: true,
      modulePath: 'src/other/src/main.kio', nestedPackage: 'src/other/other.pkg.kio', missingLaw: true },
    { name: 'regular warning fixture', dir: 'alice-42', warningFixture: true, rejected: false },
    { name: 'top-level gitlink new case', dir: 'alice-42', entryMode: '160000', rejected: true },
    { name: 'top-level gitlink follow-up', dir: 'alice-42', followUp: true, entryMode: '160000', rejected: true },
    { name: 'top-level symlink', dir: 'alice-42', entryMode: '120000', rejected: true },
    { name: 'unknown blob mode', dir: 'alice-42', entryMode: '100600', rejected: true },
    { name: 'symlink case ancestor', dir: 'alice-42', ancestorMode: '120000', rejected: true },
    { name: 'truncated ancestry tree', dir: 'alice-42', truncatedAt: 'root', rejected: true },
    { name: 'truncated case tree', dir: 'alice-42', truncatedAt: 'case', rejected: true },
    { name: 'truncated workdir tree', dir: 'alice-42', truncatedAt: 'tree', rejected: true },
    { name: 'missing ancestry tree', dir: 'alice-42', missing: true, rejected: true }
  ]) {
    try {
      await check(fixture);
      console.log(`pass: ${fixture.name}`);
    } catch (error) {
      failed++;
      console.error(`FAIL: ${fixture.name}: ${error.message}`);
    }
  }
  assert.equal(failed, 0, 'PR policy self-test failures');
})().catch(error => { console.error(error); process.exitCode = 1; });
