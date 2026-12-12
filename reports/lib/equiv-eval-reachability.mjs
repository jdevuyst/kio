#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import { tmpdir } from "node:os";
const LOGICAL = "kio-rs/src/normalization.rs";
const REMAPPED = "src/normalization.rs";
const PARITY = "00_success/repl_normalize_discharges_macros";
const SAFE = /^[A-Za-z0-9][A-Za-z0-9._-]*$/;
const bad = (message) => { throw new Error(message); };
const need = (condition, message) => { if (!condition) bad(message); };
const text = (file) => fs.readFileSync(file, "utf8");
const write = (file, value) => {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, value);
};
const json = (file, value) => write(file, `${JSON.stringify(value, null, 2)}\n`);
const integer = (value, label, positive = false) => {
  need(Number.isSafeInteger(value) && value >= (positive ? 1 : 0), `${label} is not a safe ${positive ? "positive" : "nonnegative"} integer`);
  return value;
};
const executionCount = (value, label, token) => {
  need(typeof value === "number" && Number.isInteger(value) && value >= 0 && value <= Number(0xffffffffffffffffn), `${label} is not a uint64 execution count`);
  if (token !== undefined) need(/^[0-9]+$/.test(token) && BigInt(token) <= 0xffffffffffffffffn, `${label} is not an exact uint64 counter token`);
  // LLVM counter expressions can wrap or saturate; oversized counts are unknown.
  return Number.isSafeInteger(value) ? value : null;
};
function parseCoverageJson(input) {
  const countTokens = new WeakMap();
  const raw = JSON.parse(input, function (key, value, context) {
    if (Array.isArray(this) && key === "4" && typeof value === "number" && (!Number.isSafeInteger(value) || /[.eE]/.test(context.source))) countTokens.set(this, context.source);
    return value;
  });
  return { raw, countTokens };
}
const regular = (file, label) => {
  const stat = fs.lstatSync(file);
  need(stat.isFile() && !stat.isSymbolicLink(), `${label} is not a regular file: ${file}`);
  return stat;
};
const directory = (dir, label) => {
  const stat = fs.lstatSync(dir);
  need(stat.isDirectory() && !stat.isSymbolicLink(), `${label} is not a directory: ${dir}`);
};
const dirNames = (dir, label) => {
  directory(dir, label);
  return fs.readdirSync(dir, { withFileTypes: true }).map((entry) => {
    need(!entry.isSymbolicLink(), `${label} contains a symlink: ${entry.name}`);
    return entry;
  }).filter((entry) => entry.isDirectory()).map((entry) => entry.name).sort();
};

function containsEquiv(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.isSymbolicLink() || entry.name === "out" || entry.name === ".kio-cache") continue;
    const file = path.join(dir, entry.name);
    if (entry.isDirectory() && containsEquiv(file)) return true;
    if (entry.isFile() && entry.name.endsWith(".kio")) {
      const source = text(file).replace(/\/\/.*$/gm, "");
      if (/^[ \t]*equiv(?:[^A-Za-z0-9_]|$)/m.test(source)) return true;
    }
  }
  return false;
}

function caseFile(root, relative) {
  const parts = relative.split("/");
  need(parts.length === 2 && parts.every((part) => SAFE.test(part)), `unsafe golden path: ${relative}`);
  const dir = path.join(root, ...parts);
  directory(dir, `golden ${relative}`);
  regular(path.join(dir, "expected.exit"), `${relative}/expected.exit`);
  return dir;
}

function discoverGoldens(goldens) {
  const selected = [];
  for (const bucket of dirNames(goldens, "golden corpus")) {
    need(SAFE.test(bucket), `unsafe golden bucket: ${bucket}`);
    for (const name of dirNames(path.join(goldens, bucket), `golden bucket ${bucket}`)) {
      need(SAFE.test(name), `unsafe golden case: ${bucket}/${name}`);
      const relative = `${bucket}/${name}`;
      const dir = path.join(goldens, bucket, name);
      if (name.includes("equiv") || containsEquiv(dir) || relative === PARITY) {
        caseFile(goldens, relative);
        selected.push(relative);
      }
    }
  }
  need(selected.includes(PARITY), `missing REPL normalization case: ${PARITY}`);
  return selected.sort();
}

function inventory([goldens, pocs, out]) {
  need(out, "inventory requires GOLDENS POCS OUT");
  const selected = discoverGoldens(goldens);
  const pocNames = dirNames(pocs, "POC corpus");
  need(pocNames.length > 0, "POC inventory is empty");
  for (const name of pocNames) {
    need(SAFE.test(name), `unsafe POC name: ${name}`);
    const dir = path.join(pocs, name);
    need(fs.readdirSync(dir).some((entry) => entry !== "expected.exit"), `POC is empty: ${name}`);
    const exitFile = path.join(dir, "expected.exit");
    regular(exitFile, `${name}/expected.exit`);
    need(text(exitFile).replace(/\s/g, "") === "0", `POC expected.exit is not 0: ${name}`);
  }
  process.stdout.write(`${selected.length} ${pocNames.length}\n`);
  const selectors = (entries) => entries.map((entry) => `^${entry.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}$`).join("\n") + "\n";
  write(path.join(out, "selected-goldens.txt"), selected.join("\n") + "\n");
  write(path.join(out, "selected-pocs.txt"), pocNames.join("\n") + "\n");
  write(path.join(out, "golden-selectors.txt"), selectors(selected));
  write(path.join(out, "poc-selectors.txt"), selectors(pocNames));
}

function summary([file, expectedText, label, selection]) {
  const expected = Number(expectedText);
  integer(expected, "expected summary count", true);
  const log = text(file).replace(/\r/g, "");
  // The harness assigns each body to either the JS runner or the compiler
  // alone. Warning checks and invariants do not execute another case body.
  const pending = new Set(text(selection).trimEnd().split(/\r?\n/));
  need(pending.size === expected, `${label}: expected ${expected} distinct cases`);
  const counts = new Map([["kio@js", 0], ["check@kio", 0]]);
  const lines = log.split("\n");
  for (const line of lines) {
    need(!/^(?:warn|FAIL) \[/.test(line), `${label}: ${line}`);
    const match = /^pass \[(kio@js|check@kio)\] (.+)$/.exec(line);
    if (!match) continue;
    const [, lane, name] = match;
    need(pending.delete(name), `${label}: unexpected or repeated case: ${name}`);
    counts.set(lane, counts.get(lane) + 1);
  }
  need(!pending.size, `${label}: missing case results: ${[...pending].join(", ")}`);
  for (const [lane, count] of counts) {
    const rows = lines.filter((line) => line.startsWith(`  ${lane}:`));
    if (lane === "check@kio" && !count && !rows.length) continue;
    const wanted = `  ${lane}: ${count} passed, 0 failed`;
    need(rows.length === 1 && rows[0] === wanted, `${label}: expected one summary:${wanted}`);
  }
}

// Cargo can put test binaries under build/<crate>/<hash>/out. The pinned
// cargo-llvm-cov ignores every out directory when discovering objects.
function stageUnit([messages, target]) {
  const artifacts = text(messages).trim().split("\n").map((line) => JSON.parse(line)).filter((m) =>
    m.reason === "compiler-artifact" && m.profile?.test && m.target?.kind?.includes("lib") && m.executable);
  need(artifacts.length === 1, "expected exactly one library test executable from Cargo");
  const binary = artifacts[0].executable;
  regular(binary, "library test executable");
  const debug = path.join(target, "debug");
  const relative = path.relative(fs.realpathSync(debug), fs.realpathSync(binary));
  const parts = relative.split(path.sep);
  need(!path.isAbsolute(relative) && parts[0] !== "..", "library test executable escaped the coverage target");
  if (parts.includes("out")) {
    fs.copyFileSync(binary, path.join(debug, path.basename(binary)), fs.constants.COPYFILE_EXCL);
  }
}

function profiles([dir, phase]) {
  directory(dir, "coverage target");
  const found = { unit: 0, golden: 0, poc: 0 };
  for (const name of fs.readdirSync(dir).filter((entry) => entry.endsWith(".profraw"))) {
    const match = /^(unit|golden|poc)-.+\.profraw$/.exec(name);
    need(match, `stray raw profile: ${name}`);
    need(regular(path.join(dir, name), `raw profile ${name}`).size > 0, `empty raw profile: ${name}`);
    found[match[1]] += 1;
  }
  if (phase === "empty") need(Object.values(found).every((count) => count === 0), "coverage clean left raw profiles");
  else {
    need(phase === "complete", `unknown profile phase: ${phase}`);
    for (const [prefix, count] of Object.entries(found)) need(count > 0, `missing ${prefix} raw profile`);
    process.stdout.write(Object.entries(found).map(([name, count]) => `${name} ${count}`).join("\n") + "\n");
  }
}

function normalize(input) {
  need(typeof input === "string" && input && !input.includes("\0"), "empty coverage path");
  let value = input.replace(/\\/g, "/");
  let prefix = value.startsWith("//") ? "//" : value.startsWith("/") ? "/" : "";
  if (/^[A-Za-z]:\//.test(value)) { prefix = `${value[0].toLowerCase()}:/`; value = value.slice(3); }
  else if (prefix === "//") value = value.slice(2);
  else if (prefix) value = value.slice(1);
  const parts = value.split("/").filter((part) => part && part !== ".");
  need(parts.length && !parts.includes(".."), `invalid coverage path: ${input}`);
  return prefix + parts.join("/");
}

function sourceInfo(source, requireTerminalTests = true) {
  const lines = source.replace(/\r/g, "").split("\n");
  const fnPattern = /^\s*(?:pub(?:\([^)]*\))?\s+)?(?:(?:async|const|unsafe)\s+)*(?:extern(?:\s+"[^"]*")?\s+)?fn\s+(\$?[A-Za-z_][A-Za-z0-9_]*)\b/;
  const markers = [];
  for (let i = 0; i + 1 < lines.length; i++) if (lines[i] === "#[cfg(test)]" && lines[i + 1] === "mod tests {") markers.push(i + 1);
  const last = lines.findLastIndex((line) => line.trim());
  if (requireTerminalTests) need(markers.length === 1 && lines[last] === "}" && lines.slice(markers[0] + 1, last).every((line) => !line.trim() || /^\s/.test(line)), "missing or non-terminal #[cfg(test)] mod tests");
  const cutoff = requireTerminalTests ? markers[0] : lines.length + 1;
  const exclusions = [], declarations = new Map();
  const functionEnd = (start) => {
    let depth = 0, opened = false;
    for (let i = start - 1; i < cutoff - 1; i++) {
      const code = lines[i].replace(/"(?:\\.|[^"\\])*"/g, (match) => " ".repeat(match.length)).replace(/\/\/.*$/, "");
      for (let column = 0; column < code.length; column++) {
        const char = code[column]; if (char === "{") { depth++; opened = true; }
        else if (char === "}") { depth--; if (opened && depth === 0) return { endLine: i + 1, endColumn: column + 2 }; }
      }
    }
    bad(`cannot bound source function at line ${start}`);
  };
  const cfgConstructEnd = (start) => {
    let depth = 0, opened = false;
    for (let i = start - 1; i < cutoff - 1; i++) {
      const code = lines[i].replace(/"(?:\\.|[^"\\])*"/g, (match) => " ".repeat(match.length)).replace(/\/\/.*$/, "");
      for (let column = 0; column < code.length; column++) {
        const char = code[column];
        if (char === "{") { depth++; opened = true; }
        else if (char === "}") { depth--; if (opened && depth === 0) return i + 1; }
      }
      if (!opened && /[;,]\s*$/.test(code)) return i + 1;
    }
    bad(`cannot bound cfg(test) construct at line ${start}`);
  };
  lines.slice(0, cutoff - 1).forEach((line, index) => {
    const match = fnPattern.exec(line); if (!match) return;
    let brace = index; while (brace < cutoff && !lines[brace].includes("{")) brace++;
    const declaration = { name: match[1], startLine: index + 1, ...functionEnd(index + 1) };
    if (match[1].startsWith("$")) declaration.templateColumn = Buffer.byteLength(/^\s*/.exec(line)[0]) + 1;
    for (let signature = index; signature <= brace; signature++) declarations.set(signature + 1, declaration);
  });
  let replCfg = 0;
  for (let i = 0; i < cutoff - 1; i++) {
    const line = lines[i].trim();
    if (!/^#\[cfg\(.*\btest\b/.test(line)) continue;
    if (line === '#[cfg(any(feature = "repl-core", test))]') { replCfg++; continue; }
    if (line === '#[cfg(any(all(feature = "surface", feature = "cli"), test))]') continue;
    const any = /^#\[cfg\(any\((.*)\)\)\]$/.exec(line);
    const alternatives = any?.[1].split(",").map((atom) => atom.trim());
    if (alternatives?.includes("test") && alternatives.some((atom) => /^feature\s*=/.test(atom)) &&
        alternatives.every((atom) => atom === "test" || /^feature\s*=\s*"[^",]*"$/.test(atom))) continue;
    const all = /^#\[cfg\(all\((.*)\)\)\]$/.exec(line);
    const atoms = all?.[1].split(",").map((atom) => atom.trim());
    const testOnly = line === "#[cfg(test)]" || atoms?.includes("test") && atoms.every((atom) =>
      /^[A-Za-z_][A-Za-z0-9_]*(?:\s*=\s*"[^",]*")?$/.test(atom));
    need(testOnly, `unrecognized pre-terminal test cfg at line ${i + 1}`);
    let next = i + 1; while (next < cutoff - 1 && !lines[next].trim()) next++;
    const end = fnPattern.test(lines[next]) ? functionEnd(next + 1).endLine : cfgConstructEnd(next + 1);
    need(end < cutoff, `cannot bound cfg(test) construct at line ${i + 1}`);
    exclusions.push({ startLine: i + 1, endLine: end });
  }
  if (requireTerminalTests) exclusions.push({ startLine: cutoff, endLine: lines.length });
  return { lines, cutoff, exclusions, declarations, replCfg };
}

const excluded = (line, info) => info.exclusions.some((range) => line >= range.startLine && line <= range.endLine);
function acceptedPath(filename, aliases, label, suffix) {
  need(typeof filename === "string" && filename && !filename.includes("\0"), `${label}: invalid coverage path`);
  const portablePath = filename.replace(/\\/g, "/");
  if (!portablePath.endsWith(`/${suffix}`) && portablePath !== suffix) return false;
  const value = normalize(filename);
  if (aliases.has(value)) return true;
  bad(`${label}: ambiguous target-like path ${filename}`);
}

function lcovLines(lcov, aliases, info, unknownRegions, suffix) {
  need(lcov.trim().endsWith("end_of_record"), "malformed or empty LCOV export");
  let targets = 0, unitHit = false; const hits = new Map();
  for (const block of lcov.split("end_of_record")) {
    if (!block.trim()) continue;
    const rows = block.replace(/\r/g, "").trim().split("\n");
    const sf = rows.filter((line) => line.startsWith("SF:"));
    need(sf.length === 1, "LCOV record does not have exactly one SF entry");
    if (!acceptedPath(sf[0].slice(3), aliases, "LCOV", suffix)) continue;
    targets++;
    for (const row of rows.filter((line) => line.startsWith("DA:"))) {
      const match = /^DA:([0-9]+),([0-9]+)(?:,.*)?$/.exec(row);
      need(match, `malformed LCOV line record: ${row}`);
      need(BigInt(match[2]) <= 0xffffffffffffffffn, "LCOV count exceeds uint64");
      const line = Number(match[1]), count = executionCount(Number(match[2]), "LCOV count"); integer(line, "LCOV line", true);
      need(line <= info.lines.length, `LCOV line ${line} exceeds source length`);
      if (line > info.cutoff && count !== null && count > 0) unitHit = true;
      if (!excluded(line, info)) {
        const unknown = count === null || hits.get(line) === null || unknownRegions.some((region) => line >= region.startLine && line <= region.endLine);
        hits.set(line, unknown ? null : (hits.get(line) || false) || count > 0);
      }
    }
  }
  need(info.cutoff > info.lines.length || unitHit, "LCOV lacks executed library tests in the terminal test module");
  need(targets > 0 && hits.size > 0, `expected a nonempty target LCOV record, got ${targets}`);
  const ranges = (state) => {
    const result = [];
    for (const line of [...hits].filter(([, hit]) => hit === state).map(([line]) => line).sort((a, b) => a - b)) {
      const last = result.at(-1);
      if (last && line === last.endLine + 1) { last.endLine = line; last.lineCount++; }
      else result.push({ startLine: line, endLine: line, lineCount: 1 });
    }
    return result;
  };
  return { zeroRanges: ranges(false), unknownRanges: ranges(null) };
}

function jsonFunctions(raw, aliases, info, countTokens, suffix) {
  need(raw?.type === "llvm.coverage.json.export" && typeof raw.version === "string" && /^(?:2|3)\.[0-9]+\.[0-9]+$/.test(raw.version) && Array.isArray(raw.data) && raw.data.length, "empty or unsupported LLVM JSON export");
  let unitHit = false;
  const groups = new Map(), mappedSpans = [], unmapped = [], unknownRegions = [];
  for (const [di, data] of raw.data.entries()) {
    need(Array.isArray(data?.functions), `data[${di}].functions is missing`);
    for (const [fi, fn] of data.functions.entries()) {
      need(typeof fn?.name === "string" && Array.isArray(fn.filenames) && Array.isArray(fn.regions), `malformed function data[${di}][${fi}]`);
      const ids = new Set();
      fn.filenames.forEach((name, id) => { if (acceptedPath(name, aliases, `function ${fn.name}`, suffix)) ids.add(id); });
      if (!ids.size) continue;
      const targetCode = [];
      for (const [ri, tuple] of fn.regions.entries()) {
        need(Array.isArray(tuple) && tuple.length === 8, `function ${fn.name} region ${ri} is malformed (${JSON.stringify(tuple)})`);
        tuple.forEach((value, index) => { if (index !== 4) integer(value, `function ${fn.name} region ${ri}[${index}]`); });
        const [sl, sc, el, ec, exportedCount, fileId, expanded, kind] = tuple;
        const count = executionCount(exportedCount, `function ${fn.name} region ${ri} count`, countTokens?.get(tuple));
        need(fileId < fn.filenames.length && expanded < fn.filenames.length && sl > 0 && sc > 0 && el > 0 && ec > 0 && (sl < el || sl === el && sc <= ec), `function ${fn.name} region ${ri} has invalid bounds`);
        if (!ids.has(fileId)) continue;
        need(el <= info.lines.length && sc <= Buffer.byteLength(info.lines[sl - 1]) + 1 && ec <= Buffer.byteLength(info.lines[el - 1]) + 1, `function ${fn.name} region ${ri} exceeds target source bounds`);
        if (count === null && !info.exclusions.some((range) => sl >= range.startLine && el <= range.endLine)) unknownRegions.push({
          llvmFunction: fn.name, dataIndex: di, functionIndex: fi, regionIndex: ri, kind,
          startLine: sl, startColumn: sc, endLine: el, endColumn: ec,
        });
        if (kind === 0 && sl > info.cutoff && count !== null && count > 0) unitHit = true;
        if (kind === 0) targetCode.push({ sl, sc, el, ec, count });
      }
      if (!targetCode.length) continue;
      const code = targetCode.filter(({ sl, el }) => !info.exclusions.some((range) => sl >= range.startLine && el <= range.endLine));
      if (!code.length) continue;
      const roots = code.filter((region) => {
        const declaration = info.declarations.get(region.sl);
        return declaration && (!declaration.templateColumn ||
          region.sl === declaration.startLine && region.sc === declaration.templateColumn);
      }).sort((a, b) => a.sl - b.sl || a.sc - b.sc || b.el - a.el || b.ec - a.ec);
      if (!roots.length) { unmapped.push({ name: fn.name, code }); continue; }
      const root = roots[0], declaration = info.declarations.get(root.sl);
      // LLVM can give several expansions the same source declaration. Only
      // identical full symbols can share one template execution record.
      const template = declaration.templateColumn && { llvmFunction: fn.name, templateLine: declaration.startLine, ownership: "declaration" };
      const key = template ? JSON.stringify([declaration.startLine, fn.name, template.ownership]) : `${declaration.startLine}:${declaration.name}`;
      need(code.every((region) => region.sl > root.sl || region.sl === root.sl && region.sc >= root.sc), `mapped function ${fn.name} has code before its declaration region`);
      need(code.every((region) => region.el < declaration.endLine || region.el === declaration.endLine && region.ec <= declaration.endColumn), `mapped function ${fn.name} has code beyond its source function`);
      const end = code.reduce((best, region) => region.el > best.el || region.el === best.el && region.ec > best.ec ? region : best, root);
      const span = { ...root, el: end.el, ec: end.ec };
      const group = groups.get(key) || { name: declaration.name, startLine: declaration.startLine, endLine: root.el, ...template, llvmRecords: 0, hit: false, unknown: false };
      mappedSpans.push({ ...span, key });
      group.endLine = Math.max(group.endLine, span.el); group.llvmRecords++; group.hit ||= code.some((region) => region.count !== null && region.count > 0); group.unknown ||= code.some((region) => region.count === null); groups.set(key, group);
    }
  }
  need(groups.size > 0, "no link-present production function mapped to the target");
  const contains = (outer, inner) => (outer.sl < inner.sl || outer.sl === inner.sl && outer.sc < inner.sc)
    && (inner.el < outer.el || inner.el === outer.el && inner.ec < outer.ec);
  for (const record of unmapped) {
    const owners = mappedSpans.filter((span) => record.code.every((inner) => contains(span, inner)));
    need(owners.length, `unmapped target function ${record.name} is not strictly nested in a mapped production function`);
    const declaration = owners.map((owner) => groups.get(owner.key)).find((group) => group.templateLine);
    if (!declaration) {
      owners.forEach((owner) => { groups.get(owner.key).unknown ||= record.code.some((region) => region.count === null); });
      continue;
    }
    need(owners.every((owner) => groups.get(owner.key).templateLine === declaration.templateLine),
      `unmapped target function ${record.name} has ambiguous source templates`);
    // Source containment identifies the template, while several emitted
    // expansions may have these coordinates. Keep the nested record independent.
    const key = JSON.stringify([declaration.templateLine, record.name, "unresolved"]);
    const startLine = Math.min(...record.code.map(({ sl }) => sl));
    const endLine = Math.max(...record.code.map(({ el }) => el));
    const group = groups.get(key) || { name: declaration.name, startLine, endLine, llvmFunction: record.name,
      templateLine: declaration.templateLine, ownership: "unresolved", llvmRecords: 0, hit: false, unknown: false };
    group.startLine = Math.min(group.startLine, startLine);
    group.endLine = Math.max(group.endLine, endLine);
    group.llvmRecords++;
    group.hit ||= record.code.some(({ count }) => count !== null && count > 0);
    group.unknown ||= record.code.some(({ count }) => count === null);
    groups.set(key, group);
  }
  need(info.cutoff > info.lines.length || unitHit, "LLVM JSON lacks executed library tests in the terminal test module");
  return { functions: [...groups.values()].sort((a, b) => a.startLine - b.startLine), unknownRegions };
}

function analyzeValues(lcov, raw, source, aliases, countTokens, logical = LOGICAL) {
  const suffix = logical.slice("kio-rs/src/".length);
  const info = sourceInfo(source, logical === LOGICAL);
  const { functions, unknownRegions } = jsonFunctions(raw, aliases, info, countTokens, suffix);
  const lines = lcovLines(lcov, aliases, info, unknownRegions, suffix);
  functions.forEach((fn) => { fn.unknown ||= lines.unknownRanges.some((range) => fn.startLine <= range.endLine && fn.endLine >= range.startLine); });
  const templateRecords = functions.filter((fn) => fn.templateLine)
    .map(({ hit, unknown, ...fn }) => ({ ...fn, execution: hit ? "hit" : unknown ? "unknown" : "zero" }));
  const zeroFunctions = functions.filter((fn) => !fn.hit && !fn.unknown).map(({ hit, unknown, ...fn }) => fn);
  const unknownFunctions = functions.filter((fn) => !fn.hit && fn.unknown).map(({ hit, unknown, ...fn }) => fn);
  const annotate = (ranges) => ranges.map((range) => ({
    ...range,
    functions: functions.filter((fn) => fn.startLine <= range.endLine && fn.endLine >= range.startLine).map((fn) => fn.name).filter((name, index, names) => names.indexOf(name) === index),
  }));
  const zeroRanges = annotate(lines.zeroRanges), unknownRanges = annotate(lines.unknownRanges);
  const displayRanges = zeroRanges.filter((range) => range.lineCount >= 5 && !zeroFunctions.some((fn) => fn.startLine <= range.startLine && fn.endLine >= range.endLine));
  return { schemaVersion: 2, target: logical, cohorts: ["all-feature-lib-unit", "focused-equiv-goldens", "all-pocs"], claim: "informational union reachability locator; not a confidence gate", evidenceStatus: unknownRegions.length || unknownRanges.length ? "incomplete" : "complete", retainedReplCoreCfgSites: info.replCfg, zeroExecutedFunctions: zeroFunctions, zeroExecutableLineRanges: zeroRanges, displayedLargeRanges: displayRanges, unknownExecutionRegions: unknownRegions, unknownExecutionFunctions: unknownFunctions, unknownExecutableLineRanges: unknownRanges, ...(templateRecords.length ? { templateRecords } : {}) };
}

function analyze([lcovFile, jsonFile, sourceFile, nativeSource, out]) {
  need(out, "analyze requires LCOV JSON SOURCE NATIVE_SOURCE OUT");
  const aliases = new Set([sourceFile, nativeSource, LOGICAL, REMAPPED].map(normalize));
  const { raw, countTokens } = parseCoverageJson(text(jsonFile));
  const result = analyzeValues(text(lcovFile), raw, text(sourceFile), aliases, countTokens);
  json(out, result);
  process.stdout.write("equiv-eval production reachability locator (not a confidence gate)\n");
  process.stdout.write(`evidence status: ${result.evidenceStatus}\n`);
  process.stdout.write(`functions with no executed code region: ${result.zeroExecutedFunctions.length}\n`);
  result.zeroExecutedFunctions.forEach((fn) => process.stdout.write(`  ${fn.name} (${fn.startLine}-${fn.endLine})\n`));
  process.stdout.write(`zero-hit executable source-line ranges: ${result.zeroExecutableLineRanges.length}; showing ${result.displayedLargeRanges.length} non-whole-function ranges of at least 5 lines\n`);
  result.displayedLargeRanges.forEach((range) => process.stdout.write(`  ${range.startLine}-${range.endLine} [${range.functions.join(", ") || "module"}]\n`));
  process.stdout.write(`unknown execution regions: ${result.unknownExecutionRegions.length}; unknown-only functions: ${result.unknownExecutionFunctions.length}; unknown source-line ranges: ${result.unknownExecutableLineRanges.length}\n`);
  result.unknownExecutionRegions.forEach((region) => process.stdout.write(`  ${region.startLine}:${region.startColumn}-${region.endLine}:${region.endColumn} [${region.llvmFunction}]\n`));
  result.unknownExecutionFunctions.forEach((fn) => process.stdout.write(`  unknown function ${fn.name} (${fn.startLine}-${fn.endLine})\n`));
  result.unknownExecutableLineRanges.forEach((range) => process.stdout.write(`  unknown lines ${range.startLine}-${range.endLine} [${range.functions.join(", ") || "module"}]\n`));
  if (result.evidenceStatus === "incomplete") process.exitCode = 2;
}

function semanticModules(manifest) {
  const files = text(manifest).replace(/\r/g, "").trimEnd().split("\n");
  need(files.length && files.every((file) => /^src\/normalization\/(?:[a-z_]+\/)*[a-z_]+\.rs$/.test(file)), "invalid semantic normalizer source path");
  need(new Set(files).size === files.length && files.join("\n") === [...files].sort().join("\n"), "semantic normalizer sources must be sorted and unique");
  return files;
}

function analyzeModules([lcovFile, jsonFile, crateRoot, nativeCrateRoot, manifest, out]) {
  need(out, "analyze-modules requires LCOV JSON CRATE NATIVE_CRATE MANIFEST OUT");
  const files = semanticModules(manifest);
  const lcov = text(lcovFile), { raw, countTokens } = parseCoverageJson(text(jsonFile));
  const results = files.map((file) => {
    const sourceFile = path.join(crateRoot, file), logical = `kio-rs/${file}`;
    regular(sourceFile, logical);
    const aliases = new Set([sourceFile, `${nativeCrateRoot}/${file}`, logical, file].map(normalize));
    try { return analyzeValues(lcov, raw, text(sourceFile), aliases, countTokens, logical); }
    catch (error) { bad(`${logical}: ${error.message}`); }
  });
  json(out, results);
  for (const result of results) {
    process.stdout.write(`${result.target}: ${result.evidenceStatus}, ${result.zeroExecutedFunctions.length} zero-hit functions, ${result.zeroExecutableLineRanges.length} zero-hit ranges\n`);
    if (result.templateRecords) {
      const unresolved = result.templateRecords.filter((record) => record.ownership === "unresolved").length;
      process.stdout.write(`  ${result.templateRecords.length} template execution records; ${unresolved} nested with unresolved expansion ownership\n`);
    }
  }
  if (results.some((result) => result.evidenceStatus === "incomplete")) process.exitCode = 2;
}

function testGoldenSelection() {
  const cases = fs.mkdtempSync(path.join(tmpdir(), "kio-report-selection-"));
  try {
    for (const name of [PARITY, "00_success/equiv_example", "00_success/ordinary", "00_success/unrelated"]) {
      write(path.join(cases, name, "expected.exit"), "0\n");
    }
    write(path.join(cases, "00_success/ordinary/workdir/laws.kio"), "mod laws;\n  equiv check() { f(); g() }\n");
    write(path.join(cases, "00_success/unrelated/workdir/comments.kio"), "// equiv check() {}\n");
    write(path.join(cases, "00_success/unrelated/out/generated.kio"), "equiv generated() {}\n");
    const expected = ["00_success/equiv_example", "00_success/ordinary", PARITY];
    need(discoverGoldens(cases).join("\n") === expected.join("\n"), "incorrect reachability golden selection");
    const selection = path.join(cases, "selected.txt");
    const file = path.join(cases, "results.log");
    write(selection, expected.join("\n") + "\n");
    const check = (log) => {
      write(file, log);
      summary([file, "3", "fixture", selection]);
    };
    const mixed = [
      `pass [kio@js] ${PARITY}`,
      "pass [check@kio] 00_success/equiv_example",
      "PASS [warnings@kio] 00_success/equiv_example",
      "pass [kio@js] 00_success/ordinary",
      "  kio@js: 2 passed, 0 failed",
      "  check@kio: 1 passed, 0 failed",
    ].join("\n");
    check(mixed);
    for (const invalid of [
      mixed.replace("00_success/ordinary", PARITY),
      mixed.replace("1 passed", "2 passed"),
      mixed.replace("0 failed", "1 failed"),
      mixed.replace("pass [check@", "warn [check@"),
    ]) {
      let rejected = false;
      try { check(invalid); } catch { rejected = true; }
      need(rejected, "accepted inconsistent coverage execution evidence");
    }
  } finally {
    fs.rmSync(cases, { recursive: true, force: true });
  }
}

function testUnitDiscovery() {
  const target = fs.mkdtempSync(path.join(tmpdir(), "kio-report-target-"));
  try {
    const messages = path.join(target, "build.jsonl");
    for (const dir of ["deps", "build/kio-lang/hash/out"]) {
      const executable = path.join(target, "debug", dir, "kio_lang-1234");
      const staged = path.join(target, "debug", path.basename(executable));
      write(executable, "library test");
      const artifact = { reason: "compiler-artifact", profile: { test: true }, target: { kind: ["lib"] }, executable };
      write(messages, JSON.stringify(artifact) + "\n");
      stageUnit([messages, target]);
      if (dir === "deps") need(!fs.existsSync(staged), "duplicated visible unit binary");
      else need(text(staged) === text(executable), "hidden library test binary missing from report");
    }
  } finally {
    fs.rmSync(target, { recursive: true, force: true });
  }
}

function selfTest([productionSource, manifest]) {
  testUnitDiscovery();
  testGoldenSelection();
  const source = ["fn hit() {", "  work();", "}", "fn cold() {", "  a();", "  b();", "  c();", "  d();", "  e();", "} // padding", "#[cfg(test)]", "fn helper() {", "  test();", "}", '#[cfg(any(feature = "repl-core", test))]', "fn repl() {", "  work();", "}", "#[cfg(test)]", "mod tests {", "  fn ignored() {}", "}", ""].join("\n");
  const sf = "/repo/kio-rs/src/normalization.rs", aliases = new Set([normalize(sf), LOGICAL, REMAPPED]);
  const make = (cold) => ({ type: "llvm.coverage.json.export", version: "2.0.1", data: [{ functions: [
    { name: "crate::hit", filenames: [sf], regions: [[1,1,3,2,1,0,0,0]] },
    { name: "crate::cold", filenames: [sf], regions: [[4,1,10,2,cold,0,0,0]] },
    { name: "_RNCNvCs1234_3kio13normalization4cold0B3_", filenames: [sf], regions: [[5,3,9,4,cold,0,0,0]] },
    { name: "crate::helper", filenames: [sf], regions: [[12,1,14,2,0,0,0,0]] },
    { name: "crate::repl", filenames: [sf], regions: [[16,1,18,2,1,0,0,0]] },
    { name: "crate::tests::hit", filenames: [sf], regions: [[21,3,21,16,1,0,0,0]] },
  ] }] });
  const lcov = (cold) => `TN:\nSF:${sf}\nDA:1,1\nDA:2,1\nDA:3,1\n${[4,5,6,7,8,9,10].map((line) => `DA:${line},${cold}`).join("\n")}\nDA:12,0\nDA:13,0\nDA:14,0\nDA:16,1\nDA:17,1\nDA:18,1\nDA:21,1\nend_of_record\n`;
  const uncovered = analyzeValues(lcov(0), make(0), source, aliases);
  need(uncovered.zeroExecutedFunctions.length === 1 && uncovered.zeroExecutedFunctions[0].name === "cold" && uncovered.zeroExecutableLineRanges[0].lineCount === 7 && uncovered.retainedReplCoreCfgSites === 1, "uncovered/test-exclusion fixture failed");
  const clear = analyzeValues(lcov(1), make(1), source, aliases);
  need(!clear.zeroExecutedFunctions.length && !clear.zeroExecutableLineRanges.length, "no-findings fixture failed");
  const mixedSource = source.replace('#[cfg(any(feature = "repl-core", test))]', '#[cfg(any(all(feature = "surface", feature = "cli"), test))]').replace("fn repl()", "fn surface_cli()");
  const mixedCoverage = make(0);
  mixedCoverage.data[0].functions[4].name = "crate::surface_cli";
  mixedCoverage.data[0].functions[4].regions[0][4] = 0;
  const mixedLcov = lcov(0).replace("DA:16,1\nDA:17,1\nDA:18,1", "DA:16,0\nDA:17,0\nDA:18,0");
  const mixed = analyzeValues(mixedLcov, mixedCoverage, mixedSource, aliases);
  need(mixed.zeroExecutedFunctions.some((fn) => fn.name === "surface_cli") && mixed.zeroExecutableLineRanges.some((range) => range.startLine === 16 && range.endLine === 18), "production surface/CLI-or-test function was excluded");
  const oversized = Number(0x7fffffffffffffffn);
  const unsafeOnly = analyzeValues(lcov(0), make(oversized), source, aliases);
  need(unsafeOnly.evidenceStatus === "incomplete" && unsafeOnly.unknownExecutionFunctions.some((fn) => fn.name === "cold") && !unsafeOnly.zeroExecutedFunctions.some((fn) => fn.name === "cold"), "unknown-only function was classified as zero or reached");
  need(!unsafeOnly.zeroExecutableLineRanges.some((range) => range.startLine <= 10 && range.endLine >= 4) && unsafeOnly.unknownExecutableLineRanges.some((range) => range.startLine === 4 && range.endLine === 10), "unknown JSON region did not taint wrapped-zero LCOV lines");
  const safeAndUnknown = make(oversized);
  safeAndUnknown.data[0].functions[1].regions.push([5,3,5,7,1,0,0,0]);
  const reachedUnknown = analyzeValues(lcov(0), safeAndUnknown, source, aliases);
  need(reachedUnknown.evidenceStatus === "incomplete" && !reachedUnknown.unknownExecutionFunctions.some((fn) => fn.name === "cold") && !reachedUnknown.zeroExecutedFunctions.some((fn) => fn.name === "cold"), "valid positive region did not independently prove function reachability");
  const nestedUnknown = make(0);
  nestedUnknown.data[0].functions[2].regions[0][4] = oversized;
  need(analyzeValues(lcov(0), nestedUnknown, source, aliases).unknownExecutionFunctions.some((fn) => fn.name === "cold"), "nested unknown region left its mapped owner classified as zero");
  const gapUnknown = make(0);
  gapUnknown.data[0].functions[1].regions.push([5,3,9,4,oversized,0,0,3]);
  need(analyzeValues(lcov(0), gapUnknown, source, aliases).unknownExecutableLineRanges.some((range) => range.startLine === 5 && range.endLine === 9), "unknown gap region did not taint wrapped-zero LCOV lines");
  const largeLcov = analyzeValues(lcov(0).replace("DA:5,0", "DA:5,18446744073709551615"), make(0), source, aliases);
  need(largeLcov.evidenceStatus === "incomplete" && largeLcov.unknownExecutableLineRanges.some((range) => range.startLine === 5 && range.endLine === 5) && largeLcov.unknownExecutionFunctions.some((fn) => fn.name === "cold"), "oversized LCOV count was classified as zero or hit");
  const largeLcovHit = analyzeValues(lcov(1).replace("DA:5,1", "DA:5,18446744073709551615"), make(1), source, aliases);
  need(!largeLcovHit.unknownExecutionFunctions.some((fn) => fn.name === "cold") && !largeLcovHit.zeroExecutedFunctions.some((fn) => fn.name === "cold"), "independent safe-positive function evidence was lost to LCOV ambiguity");
  const v3 = make(0); v3.version = "3.1.0"; v3.data[0].functions[1].regions = [[4,1,4,10,0,0,0,0], [5,3,10,2,0,0,0,0]]; need(analyzeValues(lcov(0), v3, source, aliases).zeroExecutedFunctions.length === 1, "LLVM JSON v3 fixture failed");
  const at = (file) => { const raw = make(0); raw.data[0].functions.forEach((fn) => { fn.filenames = [file]; }); return raw; };
  const windows = "C:\\repo\\kio-rs\\src\\normalization.rs"; aliases.add(normalize(windows)); need(analyzeValues(lcov(0).replace(sf, windows), at(windows), source, aliases).zeroExecutedFunctions.length === 1, "Windows path fixture failed");
  need(analyzeValues(lcov(0).replace(sf, REMAPPED), at(REMAPPED), source, aliases).zeroExecutedFunctions.length === 1, "remapped path fixture failed");
  const fails = (action) => { try { action(); } catch { return true; } return false; };
  const noLibraryTests = make(0);
  noLibraryTests.data[0].functions = noLibraryTests.data[0].functions.filter((fn) => fn.name !== "crate::tests::hit");
  need(fails(() => analyzeValues(lcov(0), noLibraryTests, source, aliases)), "JSON without unit coverage was accepted");
  need(fails(() => analyzeValues(lcov(0).replace("DA:21,1", "DA:21,0"), make(0), source, aliases)), "LCOV without unit coverage was accepted");
  for (const invalid of [-1, 0.5, Infinity, NaN, "1", null, 1e20]) {
    const invalidCount = make(0); invalidCount.data[0].functions[1].regions[0][4] = invalid;
    need(fails(() => analyzeValues(lcov(0), invalidCount, source, aliases)), "malformed execution count was accepted as unknown");
  }
  for (const index of [0,1,2,3,5,6,7]) {
    const invalidPosition = make(0); invalidPosition.data[0].functions[1].regions[0][index] = oversized;
    need(fails(() => analyzeValues(lcov(0), invalidPosition, source, aliases)), "oversized non-count region field was accepted");
  }
  for (const invalid of ["-1", "0.5", "bad", "18446744073709551616"]) need(fails(() => analyzeValues(lcov(0).replace("DA:5,0", `DA:5,${invalid}`), make(0), source, aliases)), "malformed LCOV counter was accepted");
  for (const invalid of ["9223372036854775807.5", "8000000000000000.1", "18446744073709551616"]) {
    const encoded = JSON.stringify(make(0)).replace('[4,1,10,2,0,0,0,0]', `[4,1,10,2,${invalid},0,0,0]`);
    const parsed = parseCoverageJson(encoded);
    need(fails(() => analyzeValues(lcov(0), parsed.raw, source, aliases, parsed.countTokens)), "rounded fractional or overflowing JSON counter was accepted");
  }
  const cfgSource = ["fn live() {}", '#[cfg(all(feature = "surface", test))]', "thread_local! {", "  static ONE: usize = 1;", "  static TWO: usize = 2;", "}", "fn after_macro() {}", '#[cfg(all(test, target_os = "linux"))]', "#[derive(Clone, Copy)]", "struct Helper {", "  field: usize,", "}", "fn after_struct() {}", "#[cfg(test)]", "mod tests {", "  fn ignored() {}", "}", ""].join("\n");
  const cfgInfo = sourceInfo(cfgSource);
  need([1,7,13].every((line) => !excluded(line, cfgInfo)) && [2,3,4,5,6,8,9,10,11,12].every((line) => excluded(line, cfgInfo)), "test-only cfg conjunction exclusion failed");
  for (const cfg of ['any(feature = "surface", test)', 'any(test, feature = "surface")']) {
    const productionInfo = sourceInfo(cfgSource.replace('all(feature = "surface", test)', cfg));
    need(!excluded(3, productionInfo) && !excluded(4, productionInfo), "production-capable cfg was excluded");
    const productionSource = mixedSource.replace('any(all(feature = "surface", feature = "cli"), test)', cfg);
    const production = analyzeValues(mixedLcov, mixedCoverage, productionSource, aliases);
    need(production.zeroExecutedFunctions.some((fn) => fn.name === "surface_cli"), "production cfg function vanished from reachability");
  }
  need(fails(() => sourceInfo(cfgSource.replace('all(feature = "surface", test)', 'not(test)'))), "unknown test cfg was silently accepted");
  const cfgFieldSource = ["fn live() {}", "struct Mixed {", "  #[cfg(test)]", "  test_only: usize,", "  live: usize,", "}", "#[cfg(test)]", "mod tests {", "}", ""].join("\n");
  const cfgFieldInfo = sourceInfo(cfgFieldSource);
  need(excluded(3, cfgFieldInfo) && excluded(4, cfgFieldInfo) && !excluded(5, cfgFieldInfo) && !excluded(6, cfgFieldInfo), "cfg(test) field exclusion escaped its comma terminator");
  const cfgFnSource = ["#[cfg(test)]", "fn helper(", "  left: usize,", "  right: usize,", ") -> usize {", "  left + right", "}", "fn live() {}", "#[cfg(test)]", "mod tests {", "}", ""].join("\n");
  const cfgFnInfo = sourceInfo(cfgFnSource);
  need([1,2,3,4,5,6,7].every((line) => excluded(line, cfgFnInfo)) && !excluded(8, cfgFnInfo), "cfg(test) multiline function exclusion stopped at a signature comma");
  const unknown = make(0); unknown.version = "4.0.0"; need(fails(() => analyzeValues(lcov(0), unknown, source, aliases)), "unknown LLVM JSON version did not fail");
  const coerced = make(0); coerced.version = ["3.1.0"]; need(fails(() => analyzeValues(lcov(0), coerced, source, aliases)), "non-string LLVM JSON version did not fail");
  need(fails(() => sourceInfo(`${source}fn escaped() {\n}\n`)), "top-level item after test module did not fail");
  need(fails(() => analyzeValues("", make(0), source, aliases)), "empty LCOV did not fail");
  need(fails(() => analyzeValues(lcov(0), { type: "llvm.coverage.json.export", version: "2.0.1", data: [] }, source, aliases)), "empty JSON did not fail");
  const ambiguous = make(0); ambiguous.data[0].functions[0].filenames.push("/other/kio-rs/src/normalization.rs"); need(fails(() => analyzeValues(lcov(0), ambiguous, source, aliases)), "ambiguous target did not fail");
  const unrelated = make(0); unrelated.data[0].functions[0].filenames.push("/dep/src/backends/../util_libc.rs"); need(analyzeValues(lcov(0), unrelated, source, aliases).zeroExecutedFunctions.length === 1, "unrelated traversal fixture failed");
  const traversing = make(0); traversing.data[0].functions[0].filenames.push("/repo/kio-rs/src/other/../normalization.rs"); need(fails(() => analyzeValues(lcov(0), traversing, source, aliases)), "target traversal path did not fail");
  const bridge = make(0); bridge.data[0].functions[1].regions.push([16,1,18,2,1,0,0,0]); need(fails(() => analyzeValues(lcov(0), bridge, source, aliases)), "mapped record bridging beyond its source function did not fail");
  const before = make(0); before.data[0].functions[1].regions.push([3,1,3,2,1,0,0,0]); need(fails(() => analyzeValues(lcov(0), before, source, aliases)), "mapped record before its declaration did not fail");
  const sameLine = make(0); sameLine.data[0].functions[1].regions.push([10,3,10,8,1,0,0,0]); need(fails(() => analyzeValues(lcov(0), sameLine, source, aliases)), "mapped record beyond its same-line closing brace did not fail");
  const unmapped = make(0); unmapped.data[0].functions.push({ name: "_RNCNvCs5678_3kio13normalization7escaped0B3_", filenames: [sf], regions: [[15,1,15,2,0,0,0,0]] }); need(fails(() => analyzeValues(lcov(0), unmapped, source, aliases)), "uncontained raw-v0 target function did not fail");
  const moduleSource = ["fn hot() {}", "#[cfg(test)]", "mod tests {", "  fn ignored() {}", "}", "fn cold() {}", ""].join("\n");
  const modulePath = "src/normalization/nominal.rs", moduleLogical = `kio-rs/${modulePath}`;
  const moduleAliases = new Set([modulePath, moduleLogical]);
  const moduleCoverage = make(0);
  moduleCoverage.data[0].functions = [
    { name: "crate::hot", filenames: [modulePath], regions: [[1,1,1,12,1,0,0,0]] },
    { name: "crate::tests::ignored", filenames: [modulePath], regions: [[4,3,4,18,0,0,0,0]] },
    { name: "crate::cold", filenames: [modulePath], regions: [[6,1,6,13,0,0,0,0]] },
    { name: "unrelated::cold", filenames: ["/other/nominal.rs"], regions: [[6,1,6,13,9,0,0,0]] },
  ];
  const moduleLcov = `SF:${modulePath}\nDA:1,1\nDA:4,0\nDA:6,0\nend_of_record\n`;
  const submodule = analyzeValues(moduleLcov, moduleCoverage, moduleSource, moduleAliases, undefined, moduleLogical);
  need(submodule.target === moduleLogical && submodule.zeroExecutedFunctions.length === 1 && submodule.zeroExecutedFunctions[0].name === "cold" && submodule.zeroExecutableLineRanges[0].startLine === 6, "semantic submodule coverage did not isolate its production lines");
  need(fails(() => analyzeValues(moduleLcov.replace(modulePath, `/other/${modulePath}`), moduleCoverage, moduleSource, moduleAliases, undefined, moduleLogical)), "foreign semantic-submodule profile was accepted");
  const templateSource = [
    "macro_rules! remake {",
    "  ($target:ident ; $item:ty) => {",
    "    pub(super) fn $target(",
    "      item: $item,",
    "    ) {",
    "      let closure = || item;",
    "      closure();",
    "    }",
    "  };",
    "}",
    "remake!(expand_one; usize);",
    "remake!(expand_two; bool);",
    "fn live() {}",
  ].join("\n");
  const templateCoverage = make(0);
  templateCoverage.data[0].functions = [
    { name: "expand.one.full", filenames: [modulePath], regions: [[3,5,8,6,1,0,0,0]] },
    { name: "expand.two.full", filenames: [modulePath], regions: [[3,5,8,6,0,0,0,0]] },
    { name: "closure.with.opaque.identity", filenames: [modulePath], regions: [[6,21,6,28,2,0,0,0]] },
    { name: "live", filenames: [modulePath], regions: [[13,1,13,13,1,0,0,0]] },
  ];
  const templateLcov = `SF:${modulePath}\nDA:3,1\nDA:6,2\nDA:13,1\nend_of_record\n`;
  const analyzeTemplate = () => analyzeValues(templateLcov, templateCoverage, templateSource, moduleAliases, undefined, moduleLogical);
  const template = analyzeTemplate();
  const bySymbol = new Map(template.templateRecords.map((record) => [record.llvmFunction, record]));
  const nested = bySymbol.get("closure.with.opaque.identity");
  need(bySymbol.size === 3 && bySymbol.get("expand.one.full").execution === "hit" &&
       bySymbol.get("expand.two.full").execution === "zero" && nested.execution === "hit" &&
       nested.ownership === "unresolved" && nested.name === "$target" && nested.templateLine === 3 &&
       template.zeroExecutedFunctions.map((fn) => fn.llvmFunction).join() === "expand.two.full",
    "template bounds merged distinct symbol counts or claimed expansion ownership");
  templateCoverage.data[0].functions[2].regions[0][4] = oversized;
  need(analyzeTemplate().templateRecords.find((record) => record.ownership === "unresolved").execution === "unknown",
    "template nesting hid an unknown execution count");
  templateCoverage.data[0].functions[2].regions[0] = [9,1,9,4,0,0,0,0];
  need(fails(analyzeTemplate), "template record escaped all mapped source bounds");
  if (productionSource) sourceInfo(text(productionSource));
  if (manifest) {
    const root = path.dirname(path.dirname(productionSource));
    for (const file of semanticModules(manifest)) sourceInfo(text(path.join(root, file)), false);
  }
  process.stdout.write("equiv-eval-reachability synthetic self-test: OK\n");
}

try {
  const [command, ...args] = process.argv.slice(2);
  if (command === "inventory") inventory(args);
  else if (command === "summary") summary(args);
  else if (command === "stage-unit") stageUnit(args);
  else if (command === "profiles") profiles(args);
  else if (command === "analyze") analyze(args);
  else if (command === "analyze-modules") analyzeModules(args);
  else if (command === "self-test") selfTest(args);
  else bad("usage: equiv-eval-reachability.mjs inventory|summary|stage-unit|profiles|analyze|analyze-modules|self-test ...");
} catch (error) {
  process.stderr.write(`error: equiv-eval-reachability: ${error.message}\n`);
  process.exitCode = 1;
}
