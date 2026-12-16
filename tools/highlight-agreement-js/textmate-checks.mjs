import assert from "node:assert/strict";
import fs from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import * as onigurumaMod from "vscode-oniguruma";
import * as vsctmMod from "vscode-textmate";

const oniguruma = onigurumaMod.default ?? onigurumaMod;
const vsctm = vsctmMod.default ?? vsctmMod;
const positive = /^(?:keyword|entity\.name|variable|constant|support|punctuation)\./;
const keyword = "keyword.declaration.kio";
const identifier = "variable.other.kio";
const functionName = "entity.name.function.kio";
const fixtures = [];

fixture("ordinary imported nominal and alias keep type roles", "import provider {type Field} type Alias = provider.Field;", [
  ["type Field", "Field", identifier],
  ["Alias =", "Alias", "entity.name.type.kio"],
  ["provider.Field", "Field", identifier],
]);

for (const ending of ["]", "\n]", " // closing\n]"]) {
  fixture(`ambiguous square bang marker ${JSON.stringify(ending)}`, `mod m; fn run() { [!x!${ending} }`, [["x!", "x!", null]]);
  fixture(`ambiguous bare square bang ${JSON.stringify(ending)}`, `mod m; fn run() { [x!${ending} }`, [["x!", "x!", null]]);
}
fixture("square bang fallback preserves ordinary interior and outside calls", "mod m; fn run() { [!helper(arg)!]; helper(arg); outside\n{ arg } }", [
  ["[!helper(arg)", "helper", functionName],
  ["; helper(arg)", "helper", functionName],
  ["outside\n", "outside", identifier],
]);

function fixture(name, source, targets) {
  assert.ok(!fixtures.some((fixture) => fixture.name === name), `${name}: unique fixture name`);
  const spans = new Set();
  fixtures.push({ name, source, targets: targets.map(([needle, word, scope]) => {
    const index = source.indexOf(needle);
    assert.ok(index >= 0 && source.indexOf(needle, index + 1) < 0, `${name}: unique ${needle}`);
    assert.ok(word.length > 0 && needle.includes(word), `${name}: target must be inside its needle`);
    const start = index + needle.indexOf(word);
    const end = start + word.length;
    assert.ok(start >= 0 && end <= source.length && !word.includes("\n"), `${name}: single-line target span`);
    assert.equal(source.slice(start, end), word, `${name}: target source bytes`);
    assert.ok(!spans.has(`${start}:${end}`), `${name}: unique target span`);
    spans.add(`${start}:${end}`);
    return { start, end, text: word, scope };
  }) });
}

fixture("marked blocks use generic heads and labels", "mod controls; fn f() { outer (value) { a() } fallback inner (next) { b() } otherwise { c() } }", [
  ["outer (value)", "outer", functionName],
  ["fallback inner", "fallback", "keyword.control.kio"],
  ["inner (next)", "inner", functionName],
  ["otherwise {", "otherwise", "keyword.control.kio"],
]);
fixture("marked blocks preserve prefix and ordinary names", "mod controls; fn f(if: ., do: ., fallback: .) { outer (convert(if)) { do; fallback } else { if } }", [
  ["if: .", "if", identifier], ["do: .", "do", identifier],
  ["(convert(if))", "convert", functionName],
  ["{ do;", "do", identifier], ["; fallback }", "fallback", identifier],
  ["else {", "else", "keyword.control.kio"], ["{ if }", "if", identifier],
]);
fixture("marked blocks preserve grouped child ownership", "mod controls; fn f() { outer(inner (value) { a() } fallback { b() }) { c() } cleanup { d() } }", [
  ["inner (value)", "inner", functionName],
  ["fallback {", "fallback", "keyword.control.kio"],
  ["cleanup {", "cleanup", "keyword.control.kio"],
]);
fixture("marked blocks multiline and comments", "mod controls; fn f() { outer\n (value)\n { a() } // edge\n fallback // label\n { b() } }", [
  ["outer\n", "outer", identifier],
  ["fallback //", "fallback", identifier],
]);
fixture("block descriptors are declaration local", "mod controls; macro form: . -> . { block thunk; impl helper; block product fallback; block sequence cleanup } fn f(block: ., trailing: ., sequence: .) { block; trailing; sequence }", [
  ["block thunk", "block", keyword], ["thunk;", "thunk", keyword],
  ["block product", "product", keyword], ["fallback;", "fallback", "keyword.control.kio"],
  ["block sequence", "sequence", keyword], ["cleanup }", "cleanup", "keyword.control.kio"],
  ["block: .", "block", identifier], ["trailing: .", "trailing", identifier], ["sequence: .", "sequence", identifier],
  ["{ block;", "block", identifier], ["; trailing;", "trailing", identifier], ["; sequence }", "sequence", identifier],
]);
fixture("unmarked control spellings are ordinary", "mod controls; fn f() { if(value); do(value); else(value) }", [
  ["if(value)", "if", functionName], ["do(value)", "do", functionName],
  ["else(value)", "else", functionName],
]);

fixture("signature nominal members", "sig example v(1); v(1) { with { mod api { pub rec type { Cell: . | Cell { pub mk; pub get; }; }; } }; breaking { remove { api.old; } } }", [
  ["rec type", "rec", keyword], ["type {", "type", keyword],
  ["Cell:", "Cell", "entity.name.type.kio"],
  ["pub mk;", "mk", functionName], ["pub get;", "get", functionName],
]);
fixture("nominal members and names", "mod members;\ntype { Cell: . { mk; pub get; }; }", [
  ["type {", "type", keyword], ["Cell:", "Cell", "entity.name.type.kio"],
  ["mk;", "mk", functionName], ["get;", "get", functionName],
]);
fixture("multiline scoped members", "mod members;\nrec type { Cell: . | Cell {\n pub(api)\n get // member\n ;\n mk;\n}; }", [
  ["pub(api)", "pub", keyword], ["get //", "get", functionName], ["mk;", "mk", functionName],
]);
fixture("same-line declaration owners", "mod source; import helper as h; host type Text; op _ + _ { impl add; }; fn keep(owned: .) -> . { (owned) }", [
  ["import helper", "import", keyword], ["op _", "op", keyword], ["impl add", "impl", keyword],
  ["owned:", "owned", identifier], ["(owned)", "owned", identifier],
]);
for (const sourceName of ["as", "op", "varop"]) {
  for (const localName of ["as", "op", "varop"]) {
    fixture(`selective alias same-line contextual names ${sourceName} ${localName}`,
      `mod source; import m {fn ${sourceName} as ${localName}}`, [
        [`fn ${sourceName} as`, sourceName, identifier],
        [`as ${localName}}`, "as", keyword],
        [`${localName}}`, localName, identifier],
      ]);
    fixture(`selective alias contextual names ${sourceName} ${localName}`,
      `mod source; import m {fn ${sourceName} // selector\n as // separator\n ${localName}}`, [
        [`fn ${sourceName} // selector`, sourceName, identifier],
        ["as // separator", "as", keyword],
        [`${localName}}`, localName, identifier],
      ]);
  }
}
fixture("selective separator runs and outer suffix", "mod source; import m { ; fn value;; type Entry; ; }; fn after() { value() }", [
  ["fn value", "fn", keyword], ["type Entry", "type", keyword],
  ["fn after", "fn", keyword], ["after()", "after", functionName],
]);
for (const name of ["fn", "type", "lit"]) {
  fixture(`selective named kind keeps multiline ${name} ordinary`, `mod m; import p {fn // keep\n ${name}}`, [
    ["{fn //", "fn", keyword], [` ${name}}`, name, identifier],
  ]);
}
fixture("selective contextual names without aliases", "mod source; import m {fn as; fn op; fn varop}", [
  ["fn as;", "as", identifier], ["fn op;", "op", identifier], ["fn varop}", "varop", identifier],
]);
fixture("selective ambiguous fixed tag continues into pattern", "mod source; import m {op // selector\n _ + _ as _ ++ _}", [
  ["{op // selector", "op", null], ["as _ ++", "as", keyword],
]);
fixture("selective ambiguous variadic tag continues into pattern", "mod source; import m {op_var // selector\n [* *] as [% %]}", [
  ["op_var // selector", "op_var", null], ["as [%", "as", keyword],
]);
fixture("selective operator aliases across trivia", "mod source; import m {op _ + _ // fixed\n as _ ++ _; op_var [* *] // variadic\n as [% %]}", [
  ["op _", "op", keyword], ["as _", "as", keyword],
  ["op_var [*", "op_var", keyword], ["as [%", "as", keyword],
]);
fixture("same-line signature import", "sig app v(1); v(1) { with { mod imports { import helper as h }; mod empty {} }; breaking { remove { api.old } } }", [
  ["import helper", "import", keyword], ["helper as", "helper", "entity.name.module.kio"],
]);
fixture("host role and role name", "mod roles;\nhost type Number\n role // annotation\n (i32);\nfn role(role: .) -> . { role }", [
  ["role //", "role", keyword], ["fn role", "role", functionName],
  ["role:", "role", identifier], ["{ role }", "role", identifier],
]);
fixture("incomplete role retained", "mod roles;\nhost type Number role(\nfn after(role: .) -> . { role }", [
  ["role(", "role", keyword], ["role:", "role", identifier], ["{ role }", "role", identifier],
]);
fixture("incomplete member recovery", "mod members;\ntype { Cell: . { mk\nfn after(get: .) -> . { get }", [
  ["mk\n", "mk", functionName], ["get:", "get", identifier], ["{ get }", "get", identifier],
]);
fixture("nominal member words in ordinary parents", "mod members;\nfn mk(get: .) -> . { role(get); mk }", [
  ["fn mk", "mk", functionName], ["get:", "get", identifier],
  ["role(", "role", functionName], ["; mk", "mk", identifier],
]);
fixture("named configuration choices and optional Unit scalars", 'pkg modes;\nbuild { docs { md_src "docs"; md_out ((())); html_out (()) }; target rust { out "out/rust"; baseline ((latest)); thread_safety ((send_sync)) } }', [
  ["md_out ((()))", "md_out", keyword], ["md_out ((()))", "(", "punctuation.bracket.kio"],
  ["html_out (())", "html_out", keyword], ["baseline ((latest))", "baseline", identifier],
  ["baseline ((latest))", "(", "punctuation.bracket.kio"], ["((send_sync))", "send_sync", identifier],
  ["((send_sync))", "(", "punctuation.bracket.kio"],
]);
fixture("grouped package configuration scalars", 'pkg app;\nbuild { cache ((())); docs { md_src (("guide.md")); support ("support"); md_out ("out/md"); html_out (("out/html")) }; target (rust, (("r" "s"))) { out (("out/rust")); thread_safety (((local))) } }', [
  ["cache ((()))", "cache", keyword], ["cache ((()))", "(", "punctuation.bracket.kio"],
  ["md_src ((\"guide.md\"))", "md_src", keyword], ['"guide.md"', "guide.md", "string.quoted.double.kio"],
  ["support (", "support", keyword], ["md_out (", "md_out", keyword], ["html_out ((", "html_out", keyword],
  ["target (rust", "target", keyword], ['"r" "s"', "r", "string.quoted.double.kio"],
  ['"s")))', "s", "string.quoted.double.kio"], ["{ out ((", "out", identifier],
  ["thread_safety (((local)))", "thread_safety", identifier],
]);
fixture("grouped dependency configuration scalars", 'dep helper;\nsource { git (("https://example.com/libraries.git")); ref ((("main"))); path ( // lookup\n (())\n) }', [
  ["source {", "source", keyword], ["git ((", "git", keyword], ["ref (((", "ref", keyword],
  ["path (", "path", keyword], ["path (", "(", "punctuation.bracket.kio"],
  ['"main"', "main", "string.quoted.double.kio"],
  [" (())", "(", "punctuation.bracket.kio"],
]);
fixture("grouped lock configuration scalars", 'lock helper;\nresolved { git (("https://example.com/libraries.git")); ref ("main"); commit (("abc")); sig ((("digest"))); path ((())) }', [
  ["resolved {", "resolved", keyword], ["git ((", "git", keyword], ["ref (", "ref", keyword],
  ["commit ((", "commit", keyword], ["sig (((", "sig", keyword], ["path ((", "path", keyword],
  ['"digest"', "digest", "string.quoted.double.kio"], ["path ((", "(", "punctuation.bracket.kio"],
]);
fixture("grouped callable reference fields", 'mod m;\nop _ + _ { impl ((ops.add)) }\nop_var [* *] { foldl ((ops.join)) (ops.empty); finalize ((())) }\nmacro form: . -> . { captures ((helper), ((Type))); impl ((helpers.run)) }\nrec ((host.drive)) fn again(value: .) -> . { value.>((helpers.keep)) }', [
  ["impl ((ops", "impl", keyword], ["ops.add", "add", identifier],
  ["foldl ((", "foldl", keyword], ["foldl ((", "(", "punctuation.bracket.kio"],
  ["ops.join", "join", identifier], ["ops.empty", "empty", identifier],
  ["finalize ((()))", "finalize", keyword], ["finalize ((()))", "(", "punctuation.bracket.kio"],
  ["captures ((", "captures", keyword], ["((Type))", "Type", identifier],
  ["helpers.run", "run", identifier], ["host.drive", "drive", identifier],
  ["(host.drive))", "(", "punctuation.bracket.kio"], [") fn", ")", "punctuation.bracket.kio"],
  ["helpers.keep", "keep", identifier],
]);
fixture("standalone grouped fills is a callable", 'mod m;\nmacro form: . -> . { impl (fills) }', [["(fills)", "fills", identifier]]);
fixture("nested grouped fills is a callable", 'mod m;\nmacro form: . -> . { impl ((fills)) }', [["((fills))", "fills", identifier]]);
fixture("fills marker precedes grouped callable", 'mod m;\nmacro form: . -> . { impl (fills) ((helpers.run)) }', [
  ["(fills)", "fills", keyword], ["helpers.run", "run", identifier],
]);
for (const comment of ["", " // shared"]) {
  const prefix = `mod m;\nmacro form: . -> . { impl (fills)${comment}`;
  fixture(`fills later-line marker${comment}`, `${prefix}\n helpers.run }`, [[`(fills)${comment}`, "fills", null]]);
  fixture(`fills later-line callable${comment}`, `${prefix}\n }`, [[`(fills)${comment}`, "fills", null]]);
}
fixture("package fields", 'pkg cache;\nbuild { cache (); docs { md_src "a.md"; } target js { target "out"; docs "d"; cache "c"; } }\nbridge { cache/docs/target; }', [
  ["pkg cache", "cache", identifier], ["cache ()", "cache", keyword], ["docs {", "docs", keyword],
  ["target js", "target", keyword], ['target "out"', "target", identifier],
  ['docs "d"', "docs", identifier], ['cache "c"', "cache", identifier],
  ["cache/docs", "cache", identifier], ["/docs/", "docs", identifier], ["/target;", "target", identifier],
]);
fixture("config field owner and value roles", 'pkg palette; build { docs { md_src html; support md_src; md_out "guide"; html_out "html"; }; target js { md_src "data"; path "data"; } }', [
  ['md_src html', 'md_src', keyword], ['md_src html', 'html', identifier],
  ['support md_src', 'support', keyword], ['support md_src', 'md_src', identifier],
  ['md_out "guide"', 'md_out', keyword], ['html_out "html"', 'html_out', keyword],
  ['md_src "data"', 'md_src', identifier], ['path "data"', 'path', identifier],
]);
fixture("resolved field owner and value roles", 'lock helper; resolved { ;; git ref; ref git; path ref; commit sig; sig commit;; };', [
  ['git ref', 'git', keyword], ['git ref', 'ref', identifier],
  ['ref git', 'ref', keyword], ['ref git', 'git', identifier],
  ['path ref', 'path', keyword], ['path ref', 'ref', identifier],
  ['commit sig', 'commit', keyword], ['commit sig', 'sig', identifier],
  ['sig commit', 'sig', keyword], ['sig commit', 'commit', identifier],
]);
fixture("resolved names outside lock owner", 'mod source; fn resolved(git: ., ref: ., path: ., commit: ., sig: .) -> . { (git, ref, path, commit, sig) }', [
  ['fn resolved', 'resolved', functionName],
  ...['git', 'ref', 'path', 'commit', 'sig'].map(name => [name+':', name, identifier]),
]);
fixture("multiline lock field owner", 'lock // header\nhelper; resolved { git "url"; ref "main"; commit "abc"; sig "digest"; }', [
  ['lock //', 'lock', null], ['helper;', 'helper', identifier],
  ...['git', 'ref', 'commit', 'sig'].map(name => [name+' "', name, keyword]),
]);
fixture("package multiline and incomplete", 'pkg docs;\nbuild\n{\n cache // value\n "cache";\n docs // body\n { md_src "index.md"; }\n target // id\n js { output "out"; }\n target rust {\n', [
  ["cache //", "cache", keyword], ["docs //", "docs", keyword], ["target //", "target", keyword], ["target rust", "target", keyword],
]);
fixture("malformed package neighbor recovery", 'pkg p;\nbuild { cache ; docs { md_src "index.md"; } target js { output "out"; } }\nbridge { target; }', [
  ["cache ;", "cache", keyword], ["docs {", "docs", keyword], ["target js", "target", keyword], ["{ target;", "target", identifier],
]);
fixture("package field wrong parent", "mod source;\nfn build(cache: ., docs: ., target: .) -> . { cache; docs; target }", [
  ["fn build", "build", functionName], ["cache:", "cache", identifier], ["docs:", "docs", identifier],
  ["target:", "target", identifier], ["{ cache;", "cache", identifier], ["; docs;", "docs", identifier], ["; target }", "target", identifier],
]);
fixture("named package targets", 'pkg app;\nbuild {\n target (js, "web") { out "out/web"; }\n target (\n rust,\n "worker"\n ) { naming { crate "app" }; out "out/worker"; }\n}', [
  ["target (js", "target", keyword], ["(js,", "js", identifier],
  ["target (js", "(", "punctuation.bracket.kio"],
  ["js,", ",", "punctuation.separator.kio"],
  ["target (\n", "target", keyword], ["rust,", "rust", identifier],
  ['out "out/web"', 'out', identifier], ['naming {', 'naming', keyword],
  ['crate "app"', 'crate', identifier], ['out "out/worker"', 'out', identifier],
]);
fixture("named target recovery after incomplete body", 'pkg app;\nbuild {\n target js { out "out/js";\n target (rust, "worker") { out "out/worker"; }\n}', [
  ["target js", "target", keyword], ["target (rust", "target", keyword],
  ["(rust,", "rust", identifier], ['out "out/worker"', 'out', identifier],
]);

const recursive = (body) => `mod recursive;\nrec(loop) fn again(value: .) -> . {\n  ${body}\n}`;
fixture("monomorphic recursive call", recursive("recur again(value)"), [["recur again", "recur", keyword]]);
fixture("marked recursive callee", recursive("recur _again(value)"), [["recur _again", "recur", keyword]]);
fixture("recursive argument opener on next line", recursive("recur again\n  (value)"), [["recur again", "recur", keyword]]);
fixture("incomplete recursive call", recursive("recur again("), [["recur again", "recur", keyword]]);
fixture("recursive spelling parameter", "mod source;\nfn again(\n rec // parameter\n : .\n) -> . { other.rec }", [
  ["rec //", "rec", identifier], ["other.rec", "rec", identifier],
]);
fixture("recursive declaration name and ordinary call", "mod source;\nfn rec(value: .) -> . { value }\nfn caller(value: .) -> . { rec(value) }", [
  ["fn rec", "rec", functionName], ["{ rec(value)", "rec", functionName],
]);
fixture("recursive call word declaration name and ordinary call", "mod source;\nfn recur(value: .) -> . { value }\nfn caller(value: .) -> . { recur(value) }", [
  ["fn recur", "recur", functionName], ["{ recur(value)", "recur", functionName],
]);
fixture("recursive call word parameter and value", "mod source;\nfn caller(recur: .) { recur; other.recur }", [
  ["recur:", "recur", identifier], ["{ recur;", "recur", identifier], ["other.recur", "recur", identifier],
]);
fixture("recursive call word annotation-shaped arguments", "mod source;\nfn caller(poly: ., cont: ., escape: .) { recur(poly, cont, escape) }", [
  ["recur(poly", "recur", functionName], ["poly, cont", "poly", identifier],
  ["cont, escape", "cont", identifier], ["escape) }", "escape", identifier],
]);
fixture("escaping recursive call annotations", recursive("recur(poly, cont, escape) again(value)"), [
  ["recur(poly", "recur", keyword], ["poly,", "poly", "keyword.control.kio"],
  ["cont,", "cont", "keyword.control.kio"], ["escape)", "escape", "keyword.control.kio"],
]);
fixture("annotated recursive call", recursive("recur(poly, cont) again(value)"), [
  ["recur(poly", "recur", keyword], ["poly,", "poly", "keyword.control.kio"], ["cont)", "cont", "keyword.control.kio"],
]);
fixture("incomplete recursive sibling", recursive("recur again(") + "\nfn sibling(\n rec\n : .\n) -> . { other.rec }", [
  ["recur again", "recur", keyword], ["\n rec\n", "rec", identifier], ["other.rec", "rec", identifier],
]);
fixture("qualified recursive callee rejected", recursive("recur other.again(value)"), [["recur other", "recur", keyword]]);
for (const comment of ["", " // shared trivia"]) {
  const prefix = recursive(`recur${comment}`).slice(0, -2);
  fixture(`recursive later-line keyword${comment}`, `${prefix}\n  again(value)\n}`, [[`recur${comment}\n  again`, "recur", null]]);
  fixture(`recursive later-line ordinary${comment}`, `${prefix}\n}`, [[`recur${comment}\n}`, "recur", null]]);
}
fixture("multiline recursive annotations", recursive("recur(\n poly, // annotation\n cont,\n) again(value)"), [
  ["recur(\n", "recur", null], ["poly,", "poly", null], ["cont,", "cont", null], ["again(value)", "again", functionName],
]);
for (const body of ["rec", "rec; rec", "(rec)", "rec.field", "other.rec", "(other.rec)"]) {
  fixture(`ordinary recursive spelling value ${body}`, `mod m; fn f(rec: .) { ${body} }`, [
    ["rec:", "rec", identifier], [`${body} }`, "rec", identifier],
  ]);
}
for (const args of ["()", "(())", "(poly, cont)", '("rec(poly)")', "(other.rec)"]) {
  fixture(`ordinary recursive spelling call ${args}`, `mod m; fn f() { rec${args}; () }`, [[`rec${args};`, "rec", functionName]]);
}
fixture("ordinary recursive annotation names are arguments", "mod m; fn f(poly: ., cont: ., escape: .) { rec(poly, cont, escape) }", [
  ["rec(poly", "rec", functionName], ["poly, cont, escape)", "poly", identifier],
  ["cont, escape)", "cont", identifier], ["escape) }", "escape", identifier],
]);
for (const fragment of ["recur(", "recur(poly)", "recur( // shared\n poly", "recur(\n poly,", "recur(value, poly)", "recur(value, poly"] ) {
  const prefix = `mod m; fn f(poly: ., cont: .) {\n ${fragment}`;
  const close = fragment.endsWith(")") ? "" : fragment.endsWith(",") ? " cont)" : ")";
  const target = fragment.includes("poly") ? "poly" : "recur";
  const needle = fragment;
  fixture(`recursive annotation later-line owner ${fragment}`, `${prefix}\n ${close} again(()) }`, [[needle, target, null]]);
  fixture(`recursive annotation later-line ordinary ${fragment}`, `${prefix}\n ${close}; () }`, [[needle, target, null]]);
}
fixture("recursive annotation closer proves local modes", "mod m; fn f() { recur(\n poly, cont) again(()) }", [
  ["recur(\n", "recur", null], ["poly,", "poly", "keyword.control.kio"], ["cont)", "cont", "keyword.control.kio"],
]);
fixture("ordinary recursive annotation closer proves arguments", "mod m; fn f() { rec(\n poly, cont); () }", [
  ["rec(\n", "rec", functionName], ["poly,", "poly", identifier], ["cont)", "cont", identifier],
]);
fixture("ordinary recursive spelling chained call", "mod m; fn f() { rec(\n poly)(cont); () }", [
  ["rec(\n", "rec", functionName], ["poly)", "poly", identifier], ["cont)", "cont", identifier],
]);
fixture("ordinary recursive spelling later chained call", "mod m; fn f() { rec(\n poly)\n (cont); () }", [
  ["rec(\n", "rec", functionName], ["poly)", "poly", identifier], ["cont)", "cont", identifier],
]);
fixture("ordinary recursive call word annotation closer proves arguments", "mod m; fn f() { recur(\n poly, cont); () }", [
  ["recur(\n", "recur", null], ["poly,", "poly", identifier], ["cont)", "cont", identifier],
]);
fixture("ordinary recursive call word chained call", "mod m; fn f() { recur(\n poly)(cont); () }", [
  ["recur(\n", "recur", null], ["poly)", "poly", identifier], ["cont)", "cont", identifier],
]);
fixture("ordinary recursive call word later chained call", "mod m; fn f() { recur(\n poly)\n (cont); () }", [
  ["recur(\n", "recur", null], ["poly)", "poly", null], ["cont)", "cont", identifier],
]);
fixture("recursive callee after split annotation group", "mod m; fn f() { recur // annotation\n (poly) again\n (()) }", [
  ["recur //", "recur", null], ["poly)", "poly", "keyword.control.kio"], ["again\n", "again", functionName],
]);
for (const lead of ["", "\n "]) {
  for (const tail of [") again() }", "\n ) again() }", ""]) {
    fixture(`invalid recursive annotation name ${JSON.stringify([lead, tail])}`, `mod m; fn f() { recur(${lead}value, poly${tail}`, [
      ["value,", "value", identifier], ["poly", "poly", tail.startsWith(")") ? "keyword.control.kio" : null],
      ...(tail ? [["again()", "again", functionName]] : []),
    ]);
  }
  fixture(`valid recursive mode before invalid name ${JSON.stringify(lead)}`, `mod m; fn f() { recur(${lead}poly, value, cont) again() }`, [
    ["poly,", "poly", "keyword.control.kio"], ["value,", "value", identifier], ["cont)", "cont", "keyword.control.kio"], ["again()", "again", functionName],
  ]);
  fixture(`ordinary call with annotation-shaped names ${JSON.stringify(lead)}`, `mod m; fn f() { rec(${lead}poly, value, cont); () }`, [
    ["poly,", "poly", identifier], ["value,", "value", identifier], ["cont)", "cont", identifier],
  ]);
  fixture(`invalid recursive annotation nested tail ${JSON.stringify(lead)}`, `mod m; fn f() { recur(${lead}value(poly, (cont)), escape) again() }`, [
    [`recur(${lead}`, "recur", lead ? null : keyword],
  ]);
}
fixture("invalid recursive annotation comment continuation", "mod m; fn f() { recur(\n value, // invalid mode\n poly, cont) again() }", [
  ["value,", "value", identifier], ["poly,", "poly", "keyword.control.kio"], ["cont)", "cont", "keyword.control.kio"],
]);
fixture("invalid recursive annotation unfinished parent", "mod m; fn f() { recur(value, poly\nfn sibling(cont: .) { cont }", [
  ["value,", "value", identifier], ["poly\n", "poly", null], ["cont:", "cont", identifier],
]);
for (const lead of ["", "\n "]) {
  fixture(`ordinary recursive call unknown mode name ${JSON.stringify(lead)}`, `mod m; fn f() { rec(${lead}value, poly); () }`, [
    ["value,", "value", identifier], ["poly)", "poly", identifier],
  ]);
  fixture(`recursive duplicate mode keeps syntactic roles ${JSON.stringify(lead)}`, `mod m; fn f() { recur(${lead}poly, poly) again() }`, [
    ["poly,", "poly", "keyword.control.kio"], ["poly)", "poly", "keyword.control.kio"], ["again()", "again", functionName],
  ]);
  fixture(`ordinary recursive call duplicate mode names ${JSON.stringify(lead)}`, `mod m; fn f() { rec(${lead}poly, poly); () }`, [
    ["poly,", "poly", identifier], ["poly)", "poly", identifier],
  ]);
}
fixture("ordinary recursive call nested argument callee", "mod m; fn f() { rec(\n value(poly), escape); () }", [
  ["value(", "value", functionName], ["poly)", "poly", identifier], ["escape)", "escape", identifier],
]);
for (const lead of ["", "\n "]) {
  for (const content of ["", "(poly)", "poly, 123", "poly, (cont), escape", 'poly, "cont", escape', "poly, {cont}, escape", "poly, [cont], escape"]) {
    const targets = [["again()", "again", functionName]];
    if (content.includes("poly")) targets.push(["poly", "poly", content.startsWith("(") ? identifier : "keyword.control.kio"]);
    if (content.includes("cont") && !content.includes('"')) targets.push(["cont", "cont", identifier]);
    if (content.includes("escape")) targets.push(["escape", "escape", "keyword.control.kio"]);
    fixture(`recursive balanced non-identifier annotation ${JSON.stringify([lead, content])}`, `mod m; fn f() { recur(${lead}${content}) again() }`, targets);
  }
}
for (const lead of ["", "\n "]) {
  fixture(`recursive annotation returns to parent slot ${JSON.stringify(lead)}`, `mod m; fn f() { recur(${lead}(poly), cont) again() }`, [
    ["poly", "poly", identifier], ["cont)", "cont", "keyword.control.kio"], ["again()", "again", functionName],
  ]);
  fixture(`ordinary recursive call parent slot inverse ${JSON.stringify(lead)}`, `mod m; fn f() { rec(${lead}(poly), cont); () }`, [
    ["poly", "poly", identifier], ["cont)", "cont", identifier],
  ]);
  fixture(`ordinary recursive call nested group callee ${JSON.stringify(lead)}`, `mod m; fn f() { rec(${lead}(value(poly)), cont); () }`, [
    ["value(", "value", functionName], ["poly)", "poly", identifier], ["cont)", "cont", identifier],
  ]);
  fixture(`recursive annotation comma runs ${JSON.stringify(lead)}`, `mod m; fn f() { recur(${lead},,poly,, cont,,) again() }`, [
    ["poly,", "poly", "keyword.control.kio"], ["cont,", "cont", "keyword.control.kio"], ["again()", "again", functionName],
  ]);
  fixture(`ordinary recursive call comma runs ${JSON.stringify(lead)}`, `mod m; fn f() { rec(${lead},,poly,, cont,,); () }`, [
    ["poly,", "poly", identifier], ["cont,", "cont", identifier],
  ]);
  fixture(`recursive comma-only annotation envelope ${JSON.stringify(lead)}`, `mod m; fn f() { recur(${lead},,,) again() }`, [
    ["again()", "again", functionName],
  ]);
  fixture(`recursive missing comma retains item boundary ${JSON.stringify(lead)}`, `mod m; fn f() { recur(${lead}value poly, cont) again() }`, [
    ["value poly", "value", identifier], ["poly,", "poly", identifier], ["cont)", "cont", "keyword.control.kio"], ["again()", "again", functionName],
  ]);
}
for (const word of ["poly", "cont"]) {
  for (const tail of [") again() }", "); () }"]) {
    fixture(`recursive comma runs later-line ${word} ${tail}`, `mod m; fn f() { recur(\n ,,poly,, cont,, // shared\n ${tail}`, [
      [`${word},`, word, null],
    ]);
  }
}
fixture("recursive item boundary survives comment newline", "mod m; fn f() { recur(\n value // same item\n poly, cont) again() }", [
  ["value //", "value", identifier], ["poly,", "poly", identifier], ["cont)", "cont", "keyword.control.kio"], ["again()", "again", functionName],
]);
for (const lead of ["", "\n "]) {
  fixture(`recursive annotation variadic item ${JSON.stringify(lead)}`, `mod m; fn f() { recur(${lead}[* poly, poly *], cont) again() }`, [
    ["poly,", "poly", identifier], ["poly *]", "poly", identifier], ["cont)", "cont", "keyword.control.kio"], ["again()", "again", functionName],
  ]);
  fixture(`recursive annotation nested variadic item ${JSON.stringify(lead)}`, `mod m; fn f() { recur(${lead}[* [% poly, cont %], escape *], poly) again() }`, [
    ["poly,", "poly", identifier], ["cont %]", "cont", identifier], ["escape *]", "escape", identifier], ["poly)", "poly", "keyword.control.kio"], ["again()", "again", functionName],
  ]);
  fixture(`recursive annotation unclosed variadic item ${JSON.stringify(lead)}`, `mod m; fn f() { recur(${lead}[* poly, poly, cont) again() }`, [
    ["[* poly,", "poly", identifier], ["poly, cont", "poly", identifier], ["cont)", "cont", identifier], ["again()", "again", functionName],
  ]);
  fixture(`recursive annotation mismatched variadic item ${JSON.stringify(lead)}`, `mod m; fn f() { recur(${lead}[* poly, poly +], cont) again() }`, [
    ["poly,", "poly", identifier], ["poly +]", "poly", identifier], ["again()", "again", functionName],
  ]);
  fixture(`recursive annotation non-ASCII item boundary ${JSON.stringify(lead)}`, `mod m; fn f() { recur(${lead}\u00a0poly, cont) again() }`, [
    ["poly,", "poly", identifier], ["cont)", "cont", "keyword.control.kio"],
  ]);
}
fixture("raw ordinary recursive spelling closed value", "rec;", [["rec;", "rec", identifier]]);
fixture("raw ordinary recursive spelling closed call", "rec(poly);", [["rec(poly)", "rec", functionName], ["poly)", "poly", identifier]]);
fixture("raw annotated recursive call", "recur(poly) again()", [["recur(poly)", "recur", keyword], ["poly)", "poly", "keyword.control.kio"]]);
fixture("raw recursive declaration callable mode name", "rec(poly) fn again() { () }", [["rec(poly)", "rec", keyword], ["poly)", "poly", identifier], ["fn again", "fn", keyword]]);
fixture("raw recursive declaration split callable", "rec(\n poly) fn again() { () }", [["rec(\n", "rec", null], ["poly)", "poly", identifier], ["fn again", "fn", keyword]]);
fixture("raw ordinary recursive call terminator retains expression root", "rec(\n poly);\nfn later() { () }", [["rec(\n", "rec", null], ["poly)", "poly", identifier], ["fn later", "fn", identifier]]);
fixture("raw split recursive keyword callee remains a name", "recur\n fn(())", [["recur\n", "recur", null], ["fn(())", "fn", functionName]]);
fixture("raw split recursive type group", "rec\n { type A = B; type B = A; }", [["rec\n", "rec", null], ["type A", "type", keyword], ["type B", "type", keyword]]);
for (const name of ["newtype", "labels"]) {
  fixture(`raw split annotated recursive callee ${name}`, `recur(poly)\n ${name}(())`, [["poly)", "poly", null], [`${name}(())`, name, functionName]]);
  fixture(`raw multiline annotated recursive callee ${name}`, `recur(\n poly) ${name}(())`, [["poly)", "poly", "keyword.control.kio"], [`${name}(())`, name, functionName]]);
}
fixture("raw split recursive data declaration", "rec\n type { N: . { mk; get; }; }", [["type {", "type", keyword], ["mk;", "mk", functionName]]);
for (const source of ["recur(value, poly) again()", "recur(\n value, poly) again()", "recur(value,\n poly"]) {
  fixture(`raw invalid recursive annotation name ${source}`, source, [["value,", "value", identifier], ["poly", "poly", source.endsWith("poly") ? null : "keyword.control.kio"]]);
}
for (const prefix of ["rec", "rec(poly)", "rec(\n poly"]) {
  const suffix = prefix.endsWith("poly") ? ")" : "";
  const target = prefix.includes("poly") ? "poly" : "rec";
  const declaration = prefix === "rec" ? "type { N: . { mk; get; }; }" : "fn again() { () }";
  const scope = target === "rec" ? null : identifier;
  fixture(`raw recursion later-line declaration ${prefix}`, `${prefix}\n ${suffix} ${declaration}`, [[prefix, target, scope]]);
  fixture(`raw recursion later-line ordinary ${prefix}`, `${prefix}\n ${suffix};`, [[prefix, target, scope]]);
}
for (const prefix of ["recur", "recur(poly)", "recur(\n poly"]) {
  const suffix = prefix.endsWith("poly") ? ")" : "";
  const target = prefix.includes("poly") ? "poly" : "recur";
  fixture(`raw recursive call later-line owner ${prefix}`, `${prefix}\n ${suffix} again(())`, [[prefix, target, null]]);
  fixture(`raw recursive call later-line ordinary ${prefix}`, `${prefix}\n ${suffix};`, [[prefix, target, null]]);
}
fixture("annotation inverse", "mod m;\nfn f(poly: ., cont: .) -> . { poly(cont) }", [
  ["poly:", "poly", identifier], ["cont:", "cont", identifier], ["poly(cont)", "poly", functionName], ["(cont)", "cont", identifier],
]);
fixture("recursive group callable", "mod m;\nrec(\n loop\n) fn f(loop: .) -> . { loop }", [
  ["rec(\n", "rec", keyword], ["\n loop\n", "loop", identifier], ["loop:", "loop", identifier], ["{ loop }", "loop", identifier],
]);
fixture("recursive group qualified callable", "mod m;\nrec(helper.rec) fn f() -> . { () }", [["helper.rec", "rec", identifier]]);
fixture("multiline declaration-word parameter", "mod m;\nfn f(\n fn\n : .,\n newtype\n : .,\n host\n : .\n) -> . { fn; newtype; host }", [
  ["\n fn\n", "fn", identifier], ["\n newtype\n", "newtype", identifier], ["\n host\n", "host", identifier],
  ["{ fn;", "fn", identifier], ["; newtype;", "newtype", identifier], ["; host }", "host", identifier],
]);

fixture("split varop declaration", "mod ops;\nop_var [* *] { foldl join empty; finalize finish; };", [
  ["op_var [", "op_var", keyword], ["foldl join", "foldl", keyword], ["finalize finish", "finalize", keyword],
]);
fixture("split varop import", "mod ops;\nimport collect {op_var [* *]; fn varop}", [
  ["op_var [", "op_var", keyword], ["varop}", "varop", identifier],
]);
fixture("varop multiline head", "mod ops;\nop_var [+\n +] { foldr join empty; };", [
  ["op_var [+", "op_var", keyword], ["foldr join", "foldr", keyword],
]);
fixture("varop inverse", "mod ops;\nfn varop(varop: .) -> . { varop }", [
  ["fn varop", "varop", functionName], ["varop:", "varop", identifier], ["{ varop }", "varop", identifier],
]);
fixture("maximal bracket runs and rejected marker", "mod ops;\nfn apply() -> . { #[* #1, #2 *]; .+[+ 1, 2 +] }", [
  ["#[*", "#", "keyword.operator.user.kio"], ["#[*", "[", "punctuation.bracket.kio"], ["#[*", "*", "keyword.operator.user.kio"], [".+[+", ".", "punctuation.separator.kio"], [".+[+", "+", "keyword.operator.user.kio"], [".+[+", "[", "punctuation.bracket.kio"], ["[+ 1", "+", "keyword.operator.user.kio"],
]);
fixture("multiline target keys", 'pkg p;\nbuild { target js {\n target "a";\n docs "b";\n cache "c";\n} }', [
  ['target "a"', "target", identifier], ['docs "b"', "docs", identifier], ['cache "c"', "cache", identifier],
]);
fixture("wrong host role parent", "mod h;\nhost type N { role };\nfn next(role: .) -> . { role }", [
  ["{ role };", "role", identifier], ["role:", "role", identifier], ["-> . { role }", "role", identifier],
]);
fixture("member missing terminator", "mod m;\ntype { N: . { mk get; }; }", [["mk get", "get", identifier]]);
fixture("multiline function name", "mod m;\nfn // declaration\n again(value: .) -> . { recur again(value) }", [
  ["again(value:", "again", functionName], ["recur again", "recur", keyword],
]);
fixture("multiline host head", "mod m;\nhost // declaration\n type Number role(i32);", [["role(i32)", "role", keyword]]);
fixture("recursive name in member path", "mod m;\nfn f() -> . { other.rec again(); other.\n rec again() }", [
  ["other.rec", "rec", identifier], ["\n rec again", "rec", identifier],
]);
fixture("recursive call word in member path", "mod m;\nfn f() -> . { other.recur again(); other.\n recur again() }", [
  ["other.recur", "recur", identifier], ["\n recur again", "recur", identifier],
]);
fixture("nominal missing payload", "mod m;\ntype { N { mk; }; }", [["mk;", "mk", identifier]]);
fixture("nominal empty payload", "mod m;\ntype { N: { get; }; }", [["get;", "get", identifier]]);
fixture("nominal polymorphic payload", "mod m;\ntype { Cell[A]<B>: Pair[A][B] { mk; get; }; }", [
  ["mk;", "mk", functionName], ["get;", "get", functionName],
]);
for (const payload of ["{field}", "Box[{field}]", "T | {field}", "T -> {field}", "{\n field\n}"]) {
  fixture(`rejected nominal braced payload ${payload}`, `mod m;\ntype { N: ${payload} { mk; get; }; }\nfn after(projector: .) -> . { projector }`, [
    ["mk;", "mk", identifier], ["get;", "get", identifier],
    ["fn after", "after", functionName], ["projector:", "projector", identifier], ["{ projector }", "projector", identifier],
  ]);
}
for (const payload of ["Box", "Box[.]", "(T & U)", "[A] A -> A", "T | U", "T -> U", "(\n T\n)", "!"]) {
  fixture(`admitted nominal payload ${payload}`, `mod m;\ntype { N: ${payload} { mk; get; }; }`, [
    ["mk;", "mk", functionName], ["get;", "get", functionName],
  ]);
}
for (const [sibling, targets] of [
  ["type Next = .;", [["type Next", "type", keyword]]],
  ["lit unit = .t;", [["lit unit", "lit", keyword]]],
  ["type { Tag: .; };", [["type { Tag", "type", keyword]]],
  ["macro macro : . -> . { impl handler; };", [["macro macro", "macro", keyword], ["impl handler", "impl", keyword]]],
  ["op_var [* *] { foldl join empty; };", [["op_var [*", "op_var", keyword], ["foldl join", "foldl", keyword]]],
  ["op _ + _ { impl add; };", [["op _", "op", keyword], ["impl add", "impl", keyword]]],
  ["import app as local;", [["import app", "import", keyword]]],
  ["equiv same() { (); () }", [["equiv same", "equiv", keyword], ["same()", "same", functionName]]],
  ["rec(loop) fn again() { recur again() }", [["rec(loop)", "rec", keyword], ["recur again", "recur", keyword]]],
]) {
  fixture(`invalid nominal sibling ${sibling}`, `mod m;\ntype { N: Box[{field}] { mk; }; }\n${sibling}`, [
    ["mk;", "mk", identifier], ...targets,
  ]);
  for (const head of ["varop(())", "varop", "op_var [+"]) {
    fixture(`invalid varop sibling ${head} ${sibling}`, `mod m;\n${head}\n${sibling}`, targets);
  }
}
fixture("comment keywords", "// rec again() constructor projector role cache docs target", [["// rec again() constructor projector role cache docs target", "// rec again() constructor projector role cache docs target", "comment.line.double-slash.kio"]]);
fixture("invalid nominal nested-group recovery", "mod m;\ntype { N: Box[{field(} { mk; }; }\ntype Next = .;", [
  ["mk;", "mk", identifier], ["type Next", "type", keyword],
]);
fixture("string keywords", '"rec again() constructor projector role cache docs target"', [
  ['"rec', '"', "string.quoted.double.kio"],
  ["rec again() constructor projector role cache docs target", "rec again() constructor projector role cache docs target", "string.quoted.double.kio"],
  ['target"', '"', "string.quoted.double.kio"],
]);
fixture("marker before comment", "mod m;\nfn f() -> . { .+// trailing\n () }", [
  [".+//", ".", "punctuation.separator.kio"], [".+//", "+", "keyword.operator.user.kio"], ["// trailing", "// trailing", "comment.line.double-slash.kio"],
]);
fixture("marker second slash", "mod m;\nfn f() -> . { .+/+/ }", [[".+/+/", ".", "punctuation.separator.kio"], [".+/+/", "+/+", "keyword.operator.user.kio"]]);
for (const word of ["if", "do"]) {
  fixture(`${word} ordinary body value`, `mod m;\nfn f(${word}: .) -> . { ${word} }`, [
    [`${word}:`, word, identifier], [`{ ${word} }`, word, identifier],
  ]);
  fixture(`${word} ordinary call`, `mod m;\nfn f() -> . { ${word}(()) }`, [[`${word}(()`, word, functionName]]);
  fixture(`${word} parenthesized control`, `mod m;\nfn f() -> . { ${word}(pred(())) { () }${word === "if" ? " else { () }" : ""} }`, [[`${word}(pred`, `${word}`, functionName]]);
  fixture(`${word} multiline receiver`, `mod m;\nfn f() -> . { ${word}(pred(()))\n { () }${word === "if" ? " else { () }" : ""}\n}`, [[`${word}(pred`, `${word}`, functionName]]);
  for (const suffix of ["", " // shared trivia", "(pred())"]) {
    const prefix = `mod m;\nfn f() -> . {\n ${word}${suffix}`;
    fixture(`${word} later-line construct ${suffix}`, `${prefix}\n ${suffix.startsWith("(") ? "" : "(pred(())) "}{ () }${word === "if" ? " else { () }" : ""}\n}`, [[`${word}${suffix}\n`, `${word}`, suffix.startsWith("(") ? functionName : identifier]]);
    fixture(`${word} later-line ordinary ${suffix}`, `${prefix}\n}`, [[`${word}${suffix}\n`, `${word}`, suffix.startsWith("(") ? functionName : identifier]]);
  }
}
fixture("conditional else owner", "mod m;\nfn f(else: .) -> . { if (.t) { else } else { else } }", [
  ["else:", "else", identifier], ["{ else } else", "else", identifier],
  ["else { else", "else", "keyword.control.kio"], ["{ else } }", "else", identifier],
]);
fixture("else multiline owner", "mod m;\nfn f() -> . {\n if (.t) { () }\n // branch\n else\n { () }\n}", [["else\n", "else", "keyword.control.kio"]]);
fixture("else identifier condition", "mod m;\nfn f(else: .) -> . { if (else) { () } else { () } }", [
  ["if (else)", "else", identifier], ["} else", "else", "keyword.control.kio"],
]);
fixture("else outside conditional", "mod m;\nfn f(else: .) -> . { scope { () }; else(else); else }", [
  ["else(else", "else", functionName], ["(else)", "else", identifier], ["; else }", "else", identifier],
]);
fixture("nested if condition", "mod m;\nfn f() -> . { if(if (.t) { .t } else { .f }) { () } else { () } }", [
  ["if(if", "if", functionName], ["if (.t)", "if", functionName],
  ["else { .f", "else", "keyword.control.kio"], ["else { ()", "else", "keyword.control.kio"],
]);
fixture("conditional grouped condition", "mod m;\nfn f() -> . { if((flag)) { () } else { () } }", [["else {", "else", "keyword.control.kio"]]);
fixture("conditional do condition", "mod m;\nfn f() -> . { if(scope { .t }) { () } else { () } }", [
  ["scope {", "scope", functionName], ["else {", "else", "keyword.control.kio"],
]);
fixture("else if chain", "mod m;\nfn f() -> . { if (.t) { () } else if (.f) { () } else { () } }", [
  ["else if", "else", "keyword.control.kio"], ["if (.f)", "if", functionName], ["else {", "else", "keyword.control.kio"],
]);
fixture("conditional lambda condition", "mod m;\nfn f() -> . { if(.(if: .) { if }) { () } else { () } }", [
  ["if:", "if", identifier], ["{ if }", "if", identifier], ["else {", "else", "keyword.control.kio"],
]);
fixture("recursive conditional condition", "mod m;\nfn f() -> . { if (recur again()) { () } else { () } }", [
  ["(recur again", "recur", keyword], ["else {", "else", "keyword.control.kio"],
]);
fixture("macro conditional condition", "mod m;\nfn f() -> . { if (pred()) { () } else { () } }", [
  ["(pred", "pred", functionName], ["else {", "else", "keyword.control.kio"],
]);
for (const [open, close] of [["[*", "*]"], ["*[", "]*"]]) {
  fixture(`varop conditional condition ${open}`, `mod m;\nfn f() -> . { if(${open} flag, .t ${close}) { () } else { () } }`, [["else {", "else", "keyword.control.kio"]]);
  fixture(`varop contextual element ${open}`, `mod m;\nfn f() -> . { ${open} if, do ${close} }`, [["if,", "if", identifier], [`do ${close}`, "do", identifier]]);
}
fixture("local binding keyword", "mod m;\nfn f(let: .) -> . { let x = let; x }", [
  ["let:", "let", identifier], ["let x", "let", keyword], ["= let;", "let", identifier],
]);
fixture("binding is statement only", "mod m;\nfn f() -> . { call(let x = ()); let y = call(let z = ()); y }", [
  ["let x", "let", identifier], ["let y", "let", keyword], ["let z", "let", identifier],
]);
fixture("binding contextual names", "mod m;\nfn f() -> . { let .(if: .) = (); let .(do: ., else: .) = pair; let .(<Type> rec) = packed; rec }", [
  ["let .(if", "let", keyword], ["if:", "if", identifier], ["let .(do", "let", keyword],
  ["do:", "do", identifier], ["else:", "else", identifier], ["let .(<", "let", keyword], ["rec)", "rec", identifier],
]);
fixture("ordinary let calls and operators", "mod m;\nfn f() -> . { let(value); let(value) == other; let x == other }", [
  ["let(value);", "let", functionName], ["let(value) ==", "let", functionName], ["let x", "let", keyword],
]);
for (const suffix of ["", " // shared trivia", " ."]) {
  const prefix = `mod m;\nfn f() -> . {\n let${suffix}`;
  fixture(`binding later-line keyword ${suffix}`, `${prefix}\n ${suffix === " ." ? "(x)" : "x"} = (); x\n}`, [[`let${suffix}\n`, "let", null]]);
  fixture(`binding later-line identifier ${suffix}`, `${prefix}\n}`, [[`let${suffix}\n`, "let", null]]);
}
fixture("do statement siblings", "mod m;\nfn f() -> . { do (receiver) { let if <- action(); let do = if; do }; let else = (); else }", [
  ["do (receiver)", "do", functionName], ["let if", "let", keyword], ["if <-", "if", identifier],
  ["let do", "let", keyword], ["do =", "do", identifier], ["if;", "if", identifier], ["do };", "do", identifier],
  ["let else", "let", keyword], ["else =", "else", identifier], ["else }", "else", identifier],
]);
fixture("conditional statement siblings", "mod m;\nfn f() -> . { if (.t) { let else = (); else } else { let if = (); if }; let do = (); do }", [
  ["let else", "let", keyword], ["else =", "else", identifier], ["else } else", "else", identifier],
  ["} else", "else", "keyword.control.kio"], ["let if", "let", keyword], ["if =", "if", identifier],
  ["if };", "if", identifier], ["let do", "let", keyword], ["do }", "do", identifier],
]);
fixture("incomplete control sibling", "mod m;\nfn broken() -> . { if value(\nfn after(if: ., do: ., else: .) -> . { if; do; else }", [
  ["if value", "if", identifier], ["if:", "if", identifier], ["do:", "do", identifier], ["else:", "else", identifier],
  ["{ if;", "if", identifier], ["; do;", "do", identifier], ["; else }", "else", identifier],
]);
fixture("declaration payload parents", "mod m;\nlit if = .t;\ntype T = if.T;\ntype { Do: else.T; Let: rec.T; };\nmacro let: if.T { captures do.else; impl(fills) if.let; };\nequiv do() -> . { if(()) }", [
  ["lit if", "if", identifier], ["= if.T", "if", identifier], ["{ Do:", "Do", "entity.name.type.kio"], ["Do: else", "else", identifier],
  ["macro let", "let", "entity.name.macro.kio"], ["let: if", "if", identifier], ["captures do", "captures", keyword], ["do.else", "do", identifier],
  ["impl(fills)", "impl", keyword], ["fills)", "fills", keyword], ["if.let", "if", identifier],
  ["equiv do", "do", functionName], ["{ if(())", "if", functionName],
]);
for (const name of ["pkg", "sig", "mod", "lit"]) {
  fixture(`bare header word ${name} is ambiguous`, name, [[name, name, null]]);
  fixture(`header word ${name} remains an ordinary raw call`, `${name}(())`, [
    [`${name}(())`, name, functionName],
  ]);
  fixture(`header word ${name} remains an ordinary typed call`, `${name}[.](())`, [
    [`${name}[.]`, name, functionName],
  ]);
  fixture(`header word ${name} remains an ordinary member path`, `${name}.value`, [
    [`${name}.value`, name, identifier],
  ]);
}
fixture("split package head retains later body", "pkg // header\n demo; build { cache (); }", [
  ["pkg //", "pkg", null], ["build {", "build", keyword], ["cache ();", "cache", keyword],
]);
fixture("split module head retains later declaration", "mod // header\n demo; fn next() { () }", [
  ["mod //", "mod", null], ["fn next", "fn", keyword], ["next()", "next", functionName],
]);
fixture("split literal head retains later declaration", "lit // header\n value = 1; fn next() { () }", [
  ["lit //", "lit", null], ["fn next", "fn", keyword], ["next()", "next", functionName],
]);
for (const [name, declaration] of [
  ["pkg", "pkg demo;"],
  ["dep", "dep demo; source { path \"demo\"; }"],
  ["sig", "sig demo v(1);"],
  ["mod", "mod demo;"],
  ["lit", "lit one = 1;"],
  ["op_macro", "op_macro _ ? _ { impl choose; }"],
  ["op_var", "op_var [* *] { foldl choose empty; }"],
]) {
  fixture(`root vocabulary ${name} declaration`, declaration, [[name, name, keyword]]);
  fixture(`root vocabulary ${name} call`, `${name}(())`, [[name, name, functionName]]);
  fixture(`root vocabulary ${name} type application`, `${name}[.](())`, [[name, name, functionName]]);
  fixture(`root vocabulary ${name} member`, `${name}.value`, [[name, name, identifier]]);
  fixture(`root vocabulary ${name} split head`, `${name} // pending\n`, [[name, name, null]]);
}
fixture("split macro operator head retains later body", "op_macro // pending\n _ ? _ { impl choose; }\nfn next() { () }", [
  ["op_macro //", "op_macro", null], [" impl choose", " impl choose", null], ["fn next", "fn", keyword],
]);
fixture("split macro operator word with ordinary block call", "op_macro\n(()) { impl(()) }", [
  ["op_macro\n", "op_macro", null], [" impl(())", " impl", null],
]);
fixture("headerless macro operator declaration", "op_macro _ ? _ { impl choose; }", [
  ["op_macro _", "op_macro", keyword], ["impl choose", "impl", keyword],
]);
fixture("headerless quoted macro operator declaration", "op_macro (+) _ { impl choose; }", [
  ["op_macro (+)", "op_macro", keyword], ["impl choose", "impl", keyword],
]);
fixture("headerless macro operator word remains callable", "op_macro(())", [
  ["op_macro(())", "op_macro", functionName],
]);
fixture("macro operator declarations and imports", "mod m; import ops {op_macro _ && .__ as _ %% .__}\nop_macro _ && .__ { impl controls.and; }\nfn after(macro: .) -> . { macro }", [
  ["{op_macro _", "op_macro", keyword], ["as _", "as", keyword],
  ["&& .__ as", ".", "punctuation.separator.kio"], ["&& .__ as", "__", "variable.parameter.slot.kio"],
  ["impl controls", "impl", keyword], ["macro:", "macro", identifier], ["{ macro }", "macro", identifier],
]);
fixture("malformed dot pair keeps punctuation and neighbor", "mod source;\nimport ops {op_var ..[ ]..}\nfn run() { id(..[ let(x) ]..) }\nfn after() { let(x) }", [
  [".[ let(x)", ".", "punctuation.separator.kio"], ["fn after", "fn", keyword], ["after()", "after", functionName],
]);
fixture("incomplete macro operator recovers at next declaration", "mod m;\nop_macro _ && .\nfn after(value: .) -> . { value }", [
  ["fn after", "fn", keyword], ["after(", "after", functionName], ["{ value }", "value", identifier],
]);
fixture("fixed operator body parents", "mod m;\nop _ + _ { impl if.let; };", [
  ["op _", "op", keyword], ["impl if", "impl", keyword], ["if.let", "if", identifier], ["let;", "let", identifier],
]);
for (const head of ["[* *]", "[+ +]", "[]", "[/ /]", "[**]", "[****]", "[!? ?!]", "[+ + ]"]) {
  fixture(`varop delimiter ${head}`, `mod ops;\nop_var ${head} { foldl join empty; };`, [
    [`op_var ${head}`, "op_var", keyword], ["foldl join", "foldl", keyword],
  ]);
}
for (const head of ["[ _ ]", "[[ ]]", "/[ ]/", "*[ ]*", "[***]"]) {
  fixture(`invalid varop head ${head}`, `mod ops;\nop_var ${head} { foldl join empty; };`, [
    [`op_var ${head}`, "op_var", keyword], ["foldl join", "foldl", null],
  ]);
}
for (const head of ["[+ *]", "[+< >+]", "[+\n *]", "[+ +] extra"]) {
  fixture(`mismatched varop head ${head}`, `mod ops;\nop_var ${head} { foldl join empty; };\nfn after(foldl: .) -> . { foldl }`, [
    ["foldl join", "foldl", null], ["foldl:", "foldl", identifier], ["{ foldl }", "foldl", identifier],
  ]);
}
for (const head of ["[+< <+]", "[+<\n <+]", "[** **]", "[\n ]", "[+ // split\n +]", "[+ +// split\n ]"]) {
  fixture(`mirrored varop head ${head}`, `mod ops;\nop_var ${head} { foldl join empty; };`, [["foldl join", "foldl", keyword]]);
}
for (const width of [32, 128, 512]) {
  const marker = "+!?".repeat(width);
  const close = [...marker].reverse().join("");
  for (const gap of ["", " ", "\n"]) {
    fixture(`long mirrored head ${width} ${JSON.stringify(gap)}`,
      `mod ops;\nop_var [${marker}${gap}${close}] { foldl join empty; };`,
      [["foldl join", "foldl", gap === "" ? null : keyword]]);
  }
  fixture(`long mismatched head ${width}`,
    `mod ops;\nop_var [${marker} ${close.slice(0, -1)}%] { foldl join empty; };\nfn after() { () }`,
    [["foldl join", "foldl", null], ["fn after", "fn", keyword]]);
}

fixture("slots in type and scalar binding positions", "mod m;\ntype { Field: _; };\nfn run() -> . { let _ = (); let scalar = (); scalar }", [
  ["Field: _", "_", "variable.parameter.slot.kio"], ["let _", "_", "variable.parameter.slot.kio"],
  ["let scalar", "scalar", identifier], ["; scalar }", "scalar", identifier],
]);
fixture("monadic binding arrow taxonomy", "mod m;\nfn run() -> . { do (bind) { let scalar <- value; scalar } }", [
  ["scalar <-", "<-", "keyword.operator.user.kio"], ["let scalar", "scalar", identifier],
]);
fixture("placeholder lambda owns executable body", "mod m;\nfn run() -> . { .x. { print(x1) } }", [["print(x1)", "print", functionName]]);
fixture("placeholder lambda missing reference buffer", "mod m;\nfn run() -> . { .x. // stem\n { let item = (); print(item) } }", [
  ["let item", "let", keyword], ["print(item)", "print", functionName],
]);
fixture("multiline placeholder lambda body", "mod m;\nfn run() -> . { .x. // stem\n { let item = x1; print(item) } }", [
  ["let item", "let", keyword], ["print(item)", "print", functionName],
]);
fixture("placeholder lambda in do receiver", "mod m;\nfn run() -> . { do(.x. { bind(x1) }) { let item <- value; item } }", [
  ["do(.x.", "do", functionName], ["bind(x1)", "bind", functionName], ["let item", "let", keyword],
]);
for (const stem of ["x", "t", "f", "_arg", "x1_y"]) {
  fixture(`placeholder stem and ordinary references ${stem}`, `mod m;\nfn run() { .${stem}. { (${stem}1, ${stem}2()) } }`, [
    [`.${stem}.`, stem, "variable.parameter.kio"],
    [`${stem}1,`, `${stem}1`, identifier], [`${stem}2()`, `${stem}2`, functionName],
  ]);
}
fixture("booleans retain their ordinary role", "mod m;\nfn run() { (.t, .f) }", [
  [".t,", ".t", "constant.language.boolean.kio"], [".f)", ".f", "constant.language.boolean.kio"],
]);
fixture("existential let pattern", "mod m;\nfn run() { let .(<A> packed) = value; packed }", [
  ["let .(<", "let", keyword], ["packed)", "packed", identifier],
]);
fixture("ordinary contextual let call before binding arrow", "mod m;\nfn run() { let(f) <- x }", [
  ["let(f)", "let", functionName], ["<-", "<-", "keyword.operator.user.kio"],
]);
fixture("reserved names keep ordinary roles", "mod m;\nfn run(value: __Type__) { (__term__, __call__()) }", [
  ["__term__,", "__term__", identifier], ["__call__()", "__call__", functionName],
]);
fixture("qualified members are not placeholder stems", "mod m;\nfn run() { provider.item.call(value) }", [
  ["provider.item", "provider", identifier], [".item.", "item", identifier], [".call(", "call", identifier],
]);
fixture("callable references follow identifier word grammar", "mod m;\nfn run() { (__helper2_name__(), helper2_name(), bad1word!()) }", [
  ["__helper2_name__", "__helper2_name__", functionName],
  [" helper2_name", "helper2_name", functionName],
  ["bad1word!", "bad1word", identifier],
]);
fixture("forall argument compact unit body", "mod m;\nfn run() -> . { consume[[A].](value) }", [
  ["[A]", "[", "punctuation.bracket.kio"], ["[A]", "]", "punctuation.bracket.kio"],
  ["].]", ".", "punctuation.separator.kio"],
]);
for (const head of ["[_A]", "[ // binder\n A]", "[\n A]", "[* F]", "[ * F]", "[ * // kind\n F]"]) {
  fixture(`forall binder domain ${head}`, `mod m;\nfn run() -> . { consume[${head}.](value) }`, [
    [head, "[", "punctuation.bracket.kio"], [head, "]", "punctuation.bracket.kio"],
    [`${head}.`, ".", "punctuation.separator.kio"],
  ]);
  fixture(`lambda binder domain ${head}`, `mod m;\nfn run() -> . { .${head}(x: .) { let item = x; item } }`, [
    [head, "[", "punctuation.bracket.kio"], [head, "]", "punctuation.bracket.kio"], ["let item", "let", keyword],
  ]);
}
for (const head of ["[,A]", "[*F,]", "[* F,,G,]"]) {
  fixture(`rejected forall comma binder recovery ${head}`, `mod m;\nfn run() -> . { consume[${head}.](value) }`, [
    [head, "[", "punctuation.bracket.kio"], [head, "]", "punctuation.bracket.kio"],
    [`${head}.`, ".", "punctuation.separator.kio"],
  ]);
  fixture(`rejected lambda comma binder recovery ${head}`, `mod m;\nfn run() -> . { .${head}(x: .) { let item = x; item } }`, [
    [head, "[", "punctuation.bracket.kio"], [head, "]", "punctuation.bracket.kio"], ["let item", "let", keyword],
  ]);
}
const starPrefix = "mod m;\nop_var [* *] { foldl join empty; };\nfn f() { consume";
fixture("star argument later-line forall", `${starPrefix}[[* // shared\n F] F[.]](value) }`, [
  ["consume[[* // shared", "[", "punctuation.bracket.kio"], ["consume[[* // shared", "*", "keyword.operator.user.kio"], [" F] F", "]", "punctuation.bracket.kio"],
]);
fixture("star argument later-line varop", `${starPrefix}([* // shared\n F.make() *], value) }`, [
  ["consume([* // shared", "[", "punctuation.bracket.kio"], ["consume([* // shared", "*", "keyword.operator.user.kio"], ["*], value", "*", "keyword.operator.user.kio"], ["*], value", "]", "punctuation.bracket.kio"],
]);
for (const [partial, binderTail, valueTail] of [
  [" F", " ] F[.]", " .make() *]"],
  ["F // shared", " ] F[.]", " .make() *]"],
  [" _F // shared", " ] _F[.]", " .make() *]"],
  [" F, G // shared", " ] F[.]", " .make() *]"],
  [" F, // shared", " G] F[.]", " G.make() *]"],
  [" F, , G // shared", " ] F[.]", " .make() *]"],
  [" F, * G // shared", " ] F[.]", " .make() *]"],
  [" F, ** // shared", " G] F[.]", " G.make() *]"],
]) {
  const prefix = `mod m;\nop_var [* *] { foldl join empty; };\nop * _ { impl star; };\nop ** _ { impl double_star; };\nfn f() { consume`;
  fixture(`star partial binder ${partial.includes(",") ? "invalid-comma recovery" : "later-line forall"} ${partial}`, `${prefix}[[*${partial}\n${binderTail}](value) }`, [
    [`consume[[*${partial}`, "[", "punctuation.bracket.kio"], [`consume[[*${partial}`, "*", "keyword.operator.user.kio"], [`${binderTail}](value`, "]", "punctuation.bracket.kio"],
  ]);
  fixture(`star partial binder later-line varop ${partial}`, `${prefix}([*${partial}\n${valueTail}, value) }`, [
    [`consume([*${partial}`, "[", "punctuation.bracket.kio"], [`consume([*${partial}`, "*", "keyword.operator.user.kio"], [`${valueTail}, value`, "*", "keyword.operator.user.kio"], [`${valueTail}, value`, "]", "punctuation.bracket.kio"],
  ]);
}
fixture("rejected star binder spaced commas retain bracket recovery", "mod m;\nfn f() { consume[[* F, , * G, ].](value) }", [
  ["consume[[*", "[", "punctuation.bracket.kio"], ["G, ].", "]", "punctuation.bracket.kio"],
]);
fixture("star literal written callable resolves before later line", "mod m;\nop_var [* *] { foldl join empty; };\nfn f() { consume([* F.make() // value\n *], value) }", [
  ["consume([*", "[", "punctuation.bracket.kio"], ["consume([*", "*", "keyword.operator.user.kio"], ["*], value", "*", "keyword.operator.user.kio"], ["*], value", "]", "punctuation.bracket.kio"],
]);
for (const name of ["value", "value1", "_value", "_1foo"]) {
  for (const prefix of [name, `F, ${name}`]) {
    fixture(`star value name fixes literal owner ${prefix}`, `mod m;\nop_var [* *] { foldl join empty; };\nfn f(value: .) { consume([* ${prefix} // value\n *], value) }`, [
      ["consume([*", "[", "punctuation.bracket.kio"], ["consume([*", "*", "keyword.operator.user.kio"], ["*], value", "*", "keyword.operator.user.kio"], ["*], value", "]", "punctuation.bracket.kio"],
      [`${prefix} // value`, name, identifier],
    ]);
  }
}
for (const names of ["value", "F, value"]) {
  fixture(`rejected value shaped star binder ${names}`, `mod m;\nfn f() { consume[[* ${names}].](value) }`, [
    ["consume[[*", "[", "punctuation.bracket.kio"], ["consume[[*", "*", "keyword.operator.user.kio"], ["].](value", "]", "punctuation.bracket.kio"], ["].](value", ".", "punctuation.separator.kio"],
  ]);
}
fixture("star binder lambda keeps its unambiguous owner", "mod m;\nfn f() { .[* // kind\n F](x: .) { let item = x; item } }", [
  [".[*", "[", "punctuation.bracket.kio"], ["let item", "let", keyword],
]);
fixture("pending dot preserves star varop runs", "mod m;\nfn run() { . // dot\n [* value *] }\nfn after() { () }", [
  ["[* value", "[", "punctuation.bracket.kio"], ["[* value", "*", "keyword.operator.user.kio"], ["*] }", "*", "keyword.operator.user.kio"], ["*] }", "]", "punctuation.bracket.kio"],
  ["fn after", "fn", keyword],
]);
fixture("pending dot preserves double-star varop runs", "mod m;\nfn run() { . // dot\n [** value **] }\nfn after() { () }", [
  ["[** value", "[", "punctuation.bracket.kio"], ["[** value", "**", "keyword.operator.user.kio"], ["**] }", "**", "keyword.operator.user.kio"], ["**] }", "]", "punctuation.bracket.kio"],
  ["fn after", "fn", keyword],
]);
fixture("pending dot star continuation later-line varop", "mod m;\nfn run() { . // dot\n [* // shared\n F.make() *] }\nfn after() { () }", [
  ["[* // shared", "[", "punctuation.bracket.kio"], ["[* // shared", "*", "keyword.operator.user.kio"], ["*] }", "*", "keyword.operator.user.kio"], ["*] }", "]", "punctuation.bracket.kio"],
  ["fn after", "fn", keyword],
]);
fixture("pending dot star continuation later-line binder", "mod m;\nfn run() { . // dot\n [* // shared\n F] -> F[.] -> F[.] { .(x: F[.]) { let item = x; item } } }", [
  ["[* // shared", "[", "punctuation.bracket.kio"], ["[* // shared", "*", "keyword.operator.user.kio"], [" F] ->", "]", "punctuation.bracket.kio"],
  ["let item", "let", keyword],
]);
fixture("pending dot complete higher-kind binder", "mod m;\nfn run() { . // dot\n [**F] -> F[.][.] -> F[.][.] { .(x: F[.][.]) { let item = x; item } } }", [
  ["[**F]", "[", "punctuation.bracket.kio"], ["[**F]", "]", "punctuation.bracket.kio"],
  ["let item", "let", keyword],
]);
fixture("star literal with uppercase callable is not a binder", "mod m;\nop_var [* *] { foldl join empty; };\nfn f() { consume([* F.make() *], value) }", [
  ["consume([* F", "[", "punctuation.bracket.kio"], ["consume([* F", "*", "keyword.operator.user.kio"], ["*], value", "*", "keyword.operator.user.kio"], ["*], value", "]", "punctuation.bracket.kio"],
]);
fixture("signature version tag ownership", "sig app v(2);\nv(1) { with { mod app { pub fn v() -> .; } } }\nv(2) { nonbreaking { remove { app.v; } } }", [
  ["app v(2)", "v", keyword], ["v(1)", "v", keyword], ["\nv(2)", "v", keyword],
  ["fn v()", "v", functionName], ["app.v;", "v", identifier],
]);
fixture("signature mixed tail has no new document owner", "sig app v(1);\nv(1) { with { mod app { pub fn run() -> .; } } }\ndep lib;\nsource { path \"lib\"; }\nlock lib;\nresolved { ref \"v\"; }\nv(2)", [
  ["fn run", "fn", keyword], ["dep lib", "dep", identifier], ["source {", "source", identifier],
  ["lock lib", "lock", identifier], ["resolved {", "resolved", identifier], ["v(2)", "v", identifier],
]);
fixture("signature name is not the version tag", "sig v(1);", [["v(1)", "v", identifier]]);
fixture("signature path leaf is not the version tag", "sig app/v(1);", [["/v(1)", "v", identifier]]);
fixture("signature multiline path and version", "sig // header\n app/ // path\n v // name\n v // version\n (1);\nv(1) {}", [
  ["v // name", "v", identifier], ["v // version", "v", keyword], ["v(1) {}", "v", keyword],
]);
fixture("raw expression does not own later declaration words", "if else match do\nfn newtype rec with", [["fn newtype", "fn", identifier], ["rec with", "rec", identifier]]);
fixture("headerless declaration retains owned fn", "fn run() -> . { () }", [["fn run", "fn", keyword]]);
fixture("raw bracket runs retain lexical operator role", "] [! ][*\n.[!/+ /\n[ ]", [
  ["] [!", "]", "punctuation.bracket.kio"], ["] [!", "[", "punctuation.bracket.kio"], ["] [!", "!", "keyword.operator.kio"],
  ["][*", "]", "punctuation.bracket.kio"], ["][*", "[", "punctuation.bracket.kio"], ["][*", "*", "keyword.operator.user.kio"], [".[!/+", ".", "punctuation.separator.kio"], [".[!/+", "[", "punctuation.bracket.kio"], [".[!/+", "!/+", "keyword.operator.user.kio"],
  ["[ ]", "[", "punctuation.bracket.kio"], ["[ ]", "]", "punctuation.bracket.kio"],
]);
fixture("module varop head begins on later line", "mod m;\nop_var // declaration\n[-\n-]\n{ foldr join empty; finalize finish; };", [
  ["op_var //", "op_var", keyword], ["foldr join", "foldr", keyword], ["finalize finish", "finalize", keyword],
]);
fixture("multiline varop callable remains an expression", "mod m;\nfn run() -> . { varop\n (()) }", [["varop\n", "varop", identifier]]);
for (const comment of ["", " // trivia"]) {
  fixture(`headerless varop later-line declaration${comment}`, `op_var${comment}\n[* *] { foldl join empty; };\nfn next() -> . { () }`, [
    [`op_var${comment}\n`, "op_var", null], ["foldl join", "foldl", keyword], ["fn next", "fn", keyword],
  ]);
  fixture(`headerless varop later-line call${comment}`, `op_var${comment}\n(())`, [[`op_var${comment}\n`, "op_var", null]]);
}
fixture("headerless varop same-line call", "varop(())", [["varop(())", "varop", functionName]]);
fixture("headerless incomplete varop sibling recovery", "op_var\ntype Next = .;", [
  ["op_var\n", "op_var", null], ["type Next", "type", keyword],
]);
fixture("module varop commits before malformed parenthesized head", "mod m;\nop_var(())\nfn after() -> . { () }", [
  ["op_var(())", "op_var", keyword], ["fn after", "fn", keyword],
]);
fixture("missing varop head does not own fold body", "mod m;\nop_var { foldl join empty; };", [
  ["op_var {", "op_var", keyword], ["foldl join", "foldl", null],
]);
for (const prefix of ["", "mod m;\n"]) {
  fixture(`incomplete import retains sibling declaration ${prefix.length}`, `${prefix}import app\nfn neighbor() -> . { () }`, [["fn neighbor", "fn", keyword]]);
}

const unorderedFixtures = JSON.parse(fs.readFileSync(new URL("../tree-sitter-kio/test/structural.json", import.meta.url), "utf8"));
fixture("dep source and mapping keyword owners", 'dep dep;\nsource { ref "main"; git "repo"; }\nrehost old to fresh;\nretype old.T to fresh.T;', [
  ['ref "main"', "ref", keyword], ['git "repo"', "git", keyword],
  ["old to fresh;", "to", keyword], ["old.T to fresh.T;", "to", keyword],
]);
fixture("dependency mapping ordinary names", 'dep rehost; source { path "lib"; } rehost to to source; retype retype.T to source.T;', [
  ["dep rehost", "rehost", identifier], ['path "lib"', "path", keyword],
  ["rehost to", "to", identifier], [" to source;", "to", keyword], ["to source;", "source", identifier],
  ["retype retype", "retype", keyword], ["retype.T", "retype", identifier],
  ["T to source.T", "to", keyword], ["source.T", "source", identifier],
]);
fixture("dependency multiline mapping paths", 'dep dep; source { path "lib"; }\nrehost // head\n old / // path\n to\n to // separator\n fresh;\nretype old // path\n . // type\n T\n to fresh.T;', [
  ["rehost //", "rehost", keyword], ["\n to\n", "to", identifier], ["to // separator", "to", keyword],
  ["retype old", "retype", keyword], ["to fresh.T", "to", keyword],
]);
fixture("dependency words in ordinary module body", "mod m; fn rehost(retype: ., source: .) { rehost(retype); source }", [
  ["fn rehost", "rehost", functionName], ["retype:", "retype", identifier], ["source:", "source", identifier],
  ["rehost(retype)", "rehost", functionName], ["; source", "source", identifier],
]);
fixture("dependency bad mapping value does not own separator", 'dep dep; source { path "lib"; } rehost Upper to fresh;', [["to fresh", "to", identifier]]);
for (const path of ["__private__", "_1", "old / Upper", "old / __private__", "old.T"]) {
  fixture(`dependency invalid module path ${path}`, `dep dep; source { path "lib"; } rehost ${path} to fresh;`, [["to fresh", "to", identifier]]);
}
fixture("dependency bad retype suffix does not own separator", 'dep dep; source { path "lib"; } retype old.lower to fresh.T;', [["to fresh", "to", identifier]]);
fixture("dependency field value is not a new field head", 'dep dep; source { path git; }', [["path git", "path", keyword], ["git;", "git", identifier]]);
for (const header of ["Upper", "_1", "__private__", "dep extra", "dep()", "dep / extra", "\n Upper", "dep\n extra"]) {
  fixture(`dependency rejected header ${header}`, `dep ${header}; source { path "lib"; } rehost old to fresh;`, [
    ["source {", "source", identifier], ['path "lib"', "path", identifier],
    ["rehost old", "rehost", identifier], ["to fresh", "to", identifier],
  ]);
}
fixture("dependency keyword name and header trivia", 'dep source // header\n ; source { path "lib"; } rehost old to fresh;', [
  ["dep source", "source", identifier], ["; source", "source", keyword],
  ['path "lib"', "path", keyword], ["rehost old", "rehost", keyword], ["to fresh", "to", keyword],
]);
fixture("dependency module-wide retype", 'dep dep; source { path "lib"; } retype old to fresh;', [["retype old", "retype", keyword], ["to fresh", "to", keyword]]);
fixture("dependency ordinary raw call", "dependency(value)", [["dependency(value)", "dependency", functionName]]);
for (const trivia of ["", " // shared"]) {
  const prefix = `dep${trivia}`;
  fixture(`dependency later-line document${trivia}`, `${prefix}\n dep; source { path "lib"; } rehost old to fresh;`, [
    [`${prefix}\n`, "dep", null], ["rehost old", "rehost", keyword],
  ]);
  fixture(`dependency later-line call${trivia}`, `${prefix}\n (value)`, [[prefix, "dep", null]]);
}
for (const [owner, count] of [
  ["varop", 8], ["macro", 2], ["package", 2], ["build", 7], ["dependency", 6],
  ["signature_sections", 6], ["signature_buckets", 6],
]) {
  const cases = unorderedFixtures.filter((item) => item.name.startsWith(`order_${owner}_`) && !item.error);
  assert.equal(cases.length, count, `${owner}: all shared positive order cases execute`);
  for (const item of cases) {
    assert.ok(item.targets.length > 0, `${item.name}: nonempty order targets`);
    fixture(`unordered ${item.name}`, item.source, item.targets.map((target) => {
      assert.equal(target.kind, "keyword.declaration", `${item.name}: owned clause target`);
      assert.equal(item.source.slice(target.start, target.end), target.text, `${item.name}: shared target span`);
      const needle = item.source.slice(Math.max(0, target.start - 1), target.end + 1);
      return [needle, target.text, keyword];
    }));
  }
}

export function checkTextMateHighlighting(grammar, observe, fixtureNames) {
  const selected = fixtureNames ? fixtures.filter((fixture) => fixtureNames.includes(fixture.name)) : fixtures;
  if (fixtureNames) assert.equal(selected.length, fixtureNames.length, "every selected fixture exists");
  const failures = [];
  const ambiguous = [];
  let targets = 0;
  for (const fixture of selected) {
    const visited = new Set();
    let state = vsctm.INITIAL;
    let offset = 0;
    for (const line of fixture.source.split("\n")) {
      const priorState = state.toString();
      const result = grammar.tokenizeLine(line, state);
      assert.ok(!result.stoppedEarly, fixture.name);
      for (const target of fixture.targets.filter((target) => target.start >= offset && target.start < offset + line.length)) {
        assert.ok(!visited.has(target), `${fixture.name}: target executes once`);
        visited.add(target);
        targets++;
        const actual = result.tokens.filter((token) => token.startIndex + offset < target.end && target.start < token.endIndex + offset)
          .map((token) => ({ start: token.startIndex + offset, end: token.endIndex + offset, scopes: token.scopes }));
        const passed = actual.length === 1 && actual[0].start === target.start && actual[0].end === target.end &&
          (target.scope === null ? actual[0].scopes.every((scope) => !positive.test(scope)) :
            actual[0].scopes.filter((scope) => positive.test(scope)).every((scope) => scope === target.scope) && actual[0].scopes.includes(target.scope));
        const row = { fixture: fixture.name, source: fixture.source, target, actual, passed, priorState, finalState: result.ruleStack.toString() };
        observe?.(row);
        if (!passed) failures.push(row);
        if (target.scope === null && fixture.name.includes("later-line")) ambiguous.push({ prefix: fixture.source.slice(0, offset + line.length), line, priorState, finalState: row.finalState, actual });
      }
      state = result.ruleStack;
      offset += line.length + 1;
    }
    assert.equal(visited.size, fixture.targets.length, `${fixture.name}: every authored target executes`);
  }
  assert.equal(targets, selected.reduce((count, fixture) => count + fixture.targets.length, 0), "all selected targets execute");
  assert.equal(ambiguous.length % 2, 0, "paired ambiguous continuations");
  for (let index = 0; index < ambiguous.length; index += 2) {
    assert.deepEqual(ambiguous[index], ambiguous[index + 1], `same-prefix continuations ${index / 2}`);
  }
  console.log(`textmate-highlighting: ${selected.length} fixtures, ${targets} exact targets, ${failures.length} failures`);
  assert.deepEqual(failures, [], JSON.stringify(failures, null, 2));
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const require = createRequire(import.meta.url);
  await oniguruma.loadWASM(fs.readFileSync(require.resolve("vscode-oniguruma/release/onig.wasm")));
  const grammarPath = process.argv[2] ?? fileURLToPath(new URL("../textmate-kio/kio.tmLanguage.json", import.meta.url));
  const registry = new vsctm.Registry({
    onigLib: Promise.resolve({ createOnigScanner: (patterns) => new oniguruma.OnigScanner(patterns), createOnigString: (source) => new oniguruma.OnigString(source) }),
    loadGrammar: async () => vsctm.parseRawGrammar(fs.readFileSync(grammarPath, "utf8"), grammarPath),
  });
  try {
    const grammar = await registry.loadGrammar("source.kio");
    assert.ok(grammar);
    checkTextMateHighlighting(grammar, process.env.KIO_DEBUG_TEXTMATE_ACTUALS ? (row) => console.log(JSON.stringify(row)) : undefined);
  } finally {
    registry.dispose();
  }
}
