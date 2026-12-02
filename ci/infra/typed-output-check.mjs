import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

const [mode, scratch, planFile, backend, checker, ...checkerArgs] = process.argv.slice(2);
const label = backend === 'ts' ? 'tsc-strict' : 'pyright-strict';
const pyrightConfig = path.join(path.dirname(planFile ?? '.'), 'pyrightconfig.json');

function fail(message) {
  throw new Error(message);
}

function descendant(root, candidate) {
  const relative = path.relative(root, candidate);
  return relative !== '' && relative !== '..' && !relative.startsWith(`..${path.sep}`) && !path.isAbsolute(relative);
}

// Resolve existing ancestors without requiring the planned output to exist.
function physical(candidate) {
  try {
    return fs.realpathSync.native(candidate);
  } catch (error) {
    if (error.code !== 'ENOENT') throw error;
    try {
      if (fs.lstatSync(candidate).isSymbolicLink()) {
        const target = fs.readlinkSync(candidate);
        return physical(path.isAbsolute(target) ? target : `${path.dirname(candidate)}${path.sep}${target}`);
      }
    } catch (statError) {
      if (statError.code !== 'ENOENT') throw statError;
    }
    const parent = path.dirname(candidate);
    if (parent === candidate) throw error;
    return path.join(physical(parent), path.basename(candidate));
  }
}

function owned(root, candidate) {
  const parent = physical(path.dirname(candidate));
  if (!path.isAbsolute(candidate) || !descendant(root, path.resolve(candidate)) ||
      !descendant(root, physical(candidate)) || (parent !== root && !descendant(root, parent))) {
    fail(`planned output is not strictly inside the private workdir: ${JSON.stringify(candidate)}`);
  }
}

function regular(file) {
  try {
    return fs.lstatSync(file).isFile();
  } catch (error) {
    if (error.code === 'ENOENT') return false;
    throw error;
  }
}

// The npm CLI's V8 default can overflow on deeply nested TypedDicts.
// Use the JavaScript entry only when the selected executable belongs to that
// npm package. Other launchers keep their own interpreter and arguments.
function npmPyrightEntry(command) {
  if (process.platform === 'win32' || !path.isAbsolute(command)) return null;
  try {
    const entry = fs.realpathSync(command);
    if (entry.endsWith('/node_modules/pyright/index.js')) return entry;
    if (!entry.endsWith('/node_modules/.bin/pyright') || !regular(entry)) return null;
    // Aube installs a shell launcher. Accept its target only if the adjacent
    // npm package independently declares that same executable.
    const match = /^#!\/bin\/sh\r?\n# aube-bin-shim v2 target=([^\r\n]+)\r?\n/.exec(fs.readFileSync(entry, 'utf8'));
    if (!match || path.isAbsolute(match[1])) return null;
    const binDir = path.dirname(entry);
    const packageDir = path.join(path.dirname(binDir), 'pyright');
    const manifest = JSON.parse(fs.readFileSync(path.join(packageDir, 'package.json'), 'utf8'));
    if (manifest.name !== 'pyright' || typeof manifest.bin?.pyright !== 'string') return null;
    const declared = fs.realpathSync(path.join(packageDir, manifest.bin.pyright));
    const target = fs.realpathSync(path.join(binDir, match[1]));
    return target === declared && target.endsWith('/node_modules/pyright/index.js') ? target : null;
  } catch {
    return null;
  }
}

function checkOutput(row, checkerCommand, prefix) {
  let valid = true;
  const report = message => {
    console.error(`${label}: ${message}`);
    valid = false;
  };
  // Resolve the built directory before host tools normalize their input paths.
  const output = physical(row.output_dir);
  const runtime = backend === 'ts' ? path.join(output, `${row.namespace}.js`) : path.join(output, 'src', row.namespace, '__init__.py');
  if (!regular(runtime)) report(`missing generated runtime ${JSON.stringify(runtime)}`);
  let input;
  let checkerInputs;
  if (backend === 'ts') {
    input = path.join(output, `${row.namespace}.d.ts`);
    if (!regular(input)) {
      report(`no declaration sidecar at ${JSON.stringify(input)}`);
      return false;
    }
  } else {
    input = path.join(output, 'src', row.namespace);
    const entrypoint = path.join(input, '__init__.pyi');
    if (!regular(entrypoint)) {
      report(`\`${runtime}\` has no generated stub package`);
      return false;
    }
    const exports = fs.readFileSync(entrypoint, 'utf8').split('\n');
    const shards = fs.readdirSync(input).filter(name => /^_kio_stub_.*\.pyi$/.test(name) && regular(path.join(input, name)));
    if (shards.length === 0) report(`\`${input}\` has no generated declaration shard`);
    for (const shard of shards) {
      if (!exports.includes(`from .${shard.slice(0, -4)} import *`)) {
        report(`\`${entrypoint}\` does not re-export \`${shard}\``);
      }
    }
    checkerInputs = [entrypoint, ...shards.sort().map(name => path.join(input, name))];
  }
  const inputs = backend === 'python' ? ['--project', pyrightConfig, ...checkerInputs] : [input];
  const result = spawnSync(checkerCommand, [...prefix, ...checkerArgs, ...inputs], { encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 });
  if (result.error || result.status !== 0) {
    report(`\`${input}\` failed strict type-check:`);
    const diagnostic = result.error?.message ?? `${result.stdout ?? ''}${result.stderr ?? ''}`;
    console.error(diagnostic.split('\n').map(line => `    ${line}`).join('\n'));
  }
  return valid;
}

try {
  if (!['prepare', 'check'].includes(mode) || !['ts', 'python'].includes(backend)) fail('invalid helper arguments');
  const root = fs.realpathSync.native(scratch);
  const rows = JSON.parse(fs.readFileSync(planFile, 'utf8'));
  if (!Array.isArray(rows) || rows.length === 0) fail('successful output-plan query returned no selected targets');
  for (const row of rows) {
    if (!row || typeof row.package_root !== 'string' || !path.isAbsolute(row.package_root) ||
        typeof row.target !== 'string' || typeof row.backend !== 'string' || typeof row.output_dir !== 'string' ||
        !(row.namespace === null || typeof row.namespace === 'string')) fail('invalid output-plan row');
    owned(root, row.output_dir);
    if (row.backend === backend && (typeof row.namespace !== 'string' || row.namespace === '' ||
        row.namespace === '.' || row.namespace === '..' || /[\/\\\0]/.test(row.namespace))) fail('invalid output-plan namespace');
  }
  const applicable = rows.filter(row => row.backend === backend);
  if (mode === 'prepare') {
    // Validate the whole inventory before removing any exact selected output.
    for (const row of applicable) {
      const leaf = row.output_dir.replace(process.platform === 'win32' ? /[\/\\]+$/ : /\/+$/, '');
      try {
        if (fs.lstatSync(leaf).isSymbolicLink()) {
          fs.unlinkSync(leaf);
          continue;
        }
      } catch (error) {
        if (error.code !== 'ENOENT') throw error;
      }
      fs.rmSync(row.output_dir, { recursive: true, force: true });
    }
  } else {
    if (!checker) fail('checker executable is missing');
    if (backend === 'python') {
      fs.writeFileSync(pyrightConfig, JSON.stringify({ typeCheckingMode: 'strict', pythonVersion: '3.10', extraPaths: applicable.map(row => path.join(row.output_dir, 'src')) }));
    }
    const entry = backend === 'python' ? npmPyrightEntry(checker) : null;
    const command = entry ? process.execPath : checker;
    const prefix = entry ? ['--stack-size=4096', entry] : [];
    let valid = true;
    for (const row of applicable) if (!checkOutput(row, command, prefix)) valid = false;
    if (!valid) process.exitCode = 1;
  }
} catch (error) {
  console.error(`${label}: ${error.message}`);
  process.exitCode = 1;
}
