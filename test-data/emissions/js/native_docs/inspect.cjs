const assert = require('assert').strict;
const fs = require('node:fs');
const path = require('node:path');

if (['--strip-source', '--edit-source'].includes(process.argv[2])) {
  function strip(directory) {
    for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
      const file = path.join(directory, entry.name);
      if (entry.isDirectory() && entry.name !== 'out') strip(file);
      else if (entry.isFile() && entry.name.endsWith('.kio')) {
        const text = fs.readFileSync(file, 'utf8');
        fs.writeFileSync(file, process.argv[2] === '--edit-source' ? text.replace(/EXPORT-DOC/g, 'EXPORT-EDIT-DOC') : text.split('\n').filter(line => !line.trimStart().startsWith('///')).join('\n'));
      }
    }
  }
  strip(process.argv[3]);
  process.exit(0);
}
const file = path.resolve(process.argv[2]);
const compiler = fs.realpathSync(process.argv[3]);
const ts = require('node:module').createRequire(compiler)('typescript');
const source = fs.readFileSync(file, 'utf8');
const exportMarker = process.argv[4] === '--edited' ? 'EXPORT-EDIT-DOC' : 'EXPORT-DOC';
const markers = ['HOST-FN-DOC', exportMarker, 'FIRST-SAME-DOC', 'SECOND-SAME-DOC', 'NEWTYPE-DOC', 'OPAQUE-DOC', 'GENERIC-DOC', 'EXISTENTIAL-DOC'];
const has = (text, marker) => new RegExp('(^|[^A-Z-])' + marker + '([^A-Z-]|$)').test(text);
const syntax = text => ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, file.endsWith('.js') ? ts.ScriptKind.JS : ts.ScriptKind.TS);
if (process.argv[5] === '--absent') {
  for (const marker of [...markers, 'EXPORT-EDIT-DOC']) assert(!has(source, marker), 'cached stale documentation: ' + marker);
  function declarationTree(node, root) {
    const children = [];
    ts.forEachChild(node, child => {
      children.push(declarationTree(child, root));
    });
    return [node.kind, children.length ? children : node.getText(root)];
  }
  const current = syntax(source), previous = syntax(fs.readFileSync(process.argv[4], 'utf8'));
  assert.equal(current.parseDiagnostics.length, 0);
  assert.equal(previous.parseDiagnostics.length, 0);
  assert.deepEqual(declarationTree(current, current), declarationTree(previous, previous), 'documentation changed executable declarations');
  process.exit(0);
}
const program = ts.createProgram([file], { allowJs: true, noEmit: true, target: ts.ScriptTarget.ES2020 });
assert.equal(program.getSyntacticDiagnostics().length, 0);
const checker = program.getTypeChecker();
const root = program.getSourceFile(file);
const docs = symbol => ts.displayPartsToString(symbol.getDocumentationComment(checker));
function property(type, name) {
  const symbol = type.getProperty(name);
  assert(symbol, 'missing public property ' + name);
  return [symbol, checker.getTypeOfSymbolAtLocation(symbol, symbol.valueDeclaration || symbol.declarations[0])];
}
const moduleSymbol = checker.getSymbolAtLocation(root);
const factory = checker.getExportsOfModule(moduleSymbol).find(symbol => symbol.name === 'create');
assert(factory, 'missing public factory');
const factoryType = checker.getTypeOfSymbolAtLocation(factory, factory.valueDeclaration);
const surface = factoryType.getCallSignatures()[0].getReturnType();
function member(names) {
  let type = surface, symbol;
  for (const name of names) [symbol, type] = property(type, name);
  return symbol;
}
for (const [names, yes, no] of [
  [['testapi', 'main', 'same'], 'FIRST-SAME-DOC', 'SECOND-SAME-DOC'],
  [['testapi', 'other', 'same'], 'SECOND-SAME-DOC', 'FIRST-SAME-DOC'],
  [['testapi', 'main', 'main'], exportMarker, 'PRIVATE-DOC'],
]) {
  const symbol = member(names);
  assert(has(docs(symbol), yes), names.join('.') + ': missing ' + yes);
  assert(!has(docs(symbol), no), names.join('.') + ': wrong identity ' + no);
  assert.deepEqual(symbol.getJsDocTags(checker), [], 'authored prose became native metadata');
}
const mainDoc = docs(member(['testapi', 'main', 'main']));
for (const [name, marker] of [['Token', 'NEWTYPE-DOC'], ['Opaque', 'OPAQUE-DOC'], ['Wrapper', 'GENERIC-DOC'], ['Packed', 'EXISTENTIAL-DOC']]) {
  const symbol = member(['testapi', name]);
  assert(has(docs(symbol), marker), name + ': documentation attached to wrong nominal namespace');
  assert.deepEqual(symbol.getJsDocTags(checker), []);
}
assert(!has(mainDoc, exportMarker === 'EXPORT-DOC' ? 'EXPORT-EDIT-DOC' : 'EXPORT-DOC'), 'stale edited documentation');
assert(mainDoc.includes('**bold**') && mainDoc.includes('*emphasis*') && mainDoc.includes('[guide](https://example.invalid/guide)'));
const tick = String.fromCharCode(96);
assert(mainDoc.includes('[' + tick + 'literal_code' + tick + ']') && mainDoc.includes('[' + tick + 'tilde_code' + tick + ']'), 'literal code shielding');
for (const marker of markers) assert(has(source, marker), 'missing ' + marker);
for (const marker of ['PRIVATE-DOC', 'MODULE-DOC', 'UNBRIDGED-DOC']) assert(!has(source, marker), 'leaked ' + marker);
const factoryDoc = docs(factory);
assert(has(factoryDoc, 'HOST-FN-DOC') && factoryDoc.includes(tick + 'host.testapi.io.print' + tick));
assert(factoryDoc.includes('host.testapi.io.sendNow(message)'));
assert(factoryDoc.includes('fromTuple3(fields)'));
assert(factoryDoc.includes('Documented package exports'));
assert.deepEqual(factory.getJsDocTags(checker), []);
const labels = member(['testapi', 'main', 'labels']);
const signature = checker.getTypeOfSymbolAtLocation(labels, labels.valueDeclaration).getCallSignatures()[0];
assert.deepEqual(signature.getParameters().map(p => p.name), ['firstValue', 'p1_', 'p1', 'default_']);
assert(docs(labels).includes('asTuple3(result)'));
const make = member(['testapi', 'Wrapper', 'mk']);
const get = member(['testapi', 'Wrapper', 'get']);
for (const [operation, label] of [[make, 'payload'], [get, 'value']]) {
  const type = checker.getTypeOfSymbolAtLocation(operation, operation.valueDeclaration);
  assert.deepEqual(type.getCallSignatures()[0].getParameters().map(p => p.name), [label]);
}
