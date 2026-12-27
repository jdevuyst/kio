const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

if (['--strip-source', '--edit-source'].includes(process.argv[2])) {
  function strip(directory) {
    for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
      const file = path.join(directory, entry.name);
      if (entry.isDirectory() && entry.name !== 'out') strip(file);
      else if (entry.isFile() && entry.name.endsWith('.kio')) {
        const text = fs.readFileSync(file, 'utf8');
        fs.writeFileSync(file, process.argv[2] === '--edit-source' ? text.replaceAll('EXPORT-DOC', 'EXPORT-EDIT-DOC') : text.split('\n').filter(line => !line.trimStart().startsWith('///')).join('\n'));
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
markers.push('STRUCTURAL-DOC');
const has = (text, marker) => new RegExp('(^|[^A-Z-])' + marker + '([^A-Z-]|$)').test(text);
const syntax = text => ts.createSourceFile(file, text, ts.ScriptTarget.Latest, true, file.endsWith('.js') ? ts.ScriptKind.JS : ts.ScriptKind.TS);
if (process.argv[5] === '--absent') {
  for (const marker of [...markers, 'EXPORT-EDIT-DOC']) assert(!has(source, marker), 'cached stale documentation: ' + marker);
  function declarationTree(node, root) {
    const children = [];
    ts.forEachChild(node, child => { children.push(declarationTree(child, root)); });
    return [node.kind, children.length ? children : node.getText(root)];
  }
  const current = syntax(source), previous = syntax(fs.readFileSync(process.argv[4], 'utf8'));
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
const candidates = [];
function walk(node) {
  if ((file.endsWith('.js') && ts.isObjectLiteralExpression(node)) || (!file.endsWith('.js') && ts.isInterfaceDeclaration(node))) {
    const type = checker.getTypeAtLocation(node), api = type.getProperty('testapi');
    if (api) {
      const nested = checker.getTypeOfSymbolAtLocation(api, api.valueDeclaration || api.declarations[0]);
      if (nested.getProperty('main') && nested.getProperty('other')) candidates.push(type);
    }
  }
  ts.forEachChild(node, walk);
}
walk(root);
const recursive = root.statements.filter(node => ts.isInterfaceDeclaration(node) && checker.getTypeAtLocation(node).getProperty('Root'));
assert.equal(recursive.length, 1, 'one actual recursive structural interface');
assert(has(docs(checker.getSymbolAtLocation(recursive[0].name)), 'STRUCTURAL-DOC'), 'recursive interface lost its declaration documentation');
assert.equal(candidates.length, 1, 'one actual public facade record');
function member(names) {
  let type = candidates[0], symbol;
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
const moduleSymbol = checker.getSymbolAtLocation(root);
const apiExports = checker.getExportsOfModule(moduleSymbol);
const exportedNames = new Set(apiExports.map(symbol => symbol.name));
for (const declaration of root.statements.filter(ts.isClassDeclaration)) {
  assert(!exportedNames.has(declaration.name.text), 'opaque class is importable: ' + declaration.name.text);
}
for (const statement of root.statements) {
  if (!statement.name || statement.modifiers?.some(modifier => modifier.kind === ts.SyntaxKind.ExportKeyword)) continue;
  assert(!exportedNames.has(statement.name.text), 'private declaration is importable: ' + statement.name.text);
}
const values = apiExports.filter(symbol => symbol.flags & ts.SymbolFlags.Value).map(symbol => symbol.name).sort();
const runtime = require('node:url').pathToFileURL(file.replace(/\.d\.ts$/, '.js'));
import(runtime.href).then(actual => {
  assert.deepEqual(values, Object.keys(actual).sort(), 'declared value exports disagree with the JavaScript module');
}).catch(error => {
  console.error(error);
  process.exitCode = 1;
});
const factory = apiExports.find(symbol => symbol.name === 'create');
assert(factory, 'missing public factory');
assert(docs(factory).includes('NativeDocsHost<B>') && docs(factory).includes('NativeDocsHostTypes'));
assert.deepEqual(factory.getJsDocTags(checker), []);
const hostMethods = [];
function findHostMethod(node) {
  if (ts.isPropertySignature(node) && node.name.getText(root) === 'sendNow') {
    hostMethods.push(checker.getSymbolAtLocation(node.name));
  }
  ts.forEachChild(node, findHostMethod);
}
findHostMethod(root);
assert.equal(hostMethods.length, 1);
assert(docs(hostMethods[0]).includes('fromTuple3(fields)'));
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
