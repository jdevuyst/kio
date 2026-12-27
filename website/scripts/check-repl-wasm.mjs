import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { examples } from '../.vitepress/theme/replExamples.ts'

const checkExamples = process.argv[2] === '--site-examples'
assert.equal(process.argv.length, checkExamples ? 3 : 2, 'usage: node scripts/check-repl-wasm.mjs [--site-examples]')
const bundle = new URL(checkExamples ? '../.vitepress/dist/wasm/' : '../.vitepress/public/wasm/', import.meta.url)
const { default: initialize, Repl, Preview } = await import(new URL('kio_repl_wasm.js', bundle))
await initialize({ module_or_path: readFileSync(new URL('kio_repl_wasm_bg.wasm', bundle)) })

const clean = value => value.replace(/\x1b\[[0-9;]*m/g, '').trim()
const output = turn => {
  assert.deepEqual(Object.keys(turn).sort(), ['is_error', 'keep_running', 'output'])
  assert.equal(turn.keep_running, true)
  assert.equal(turn.is_error, false)
  assert.equal(typeof turn.output, 'string')
  return clean(turn.output)
}

function checkExampleVisits(repl) {
  const first = repl.current_poc()
  for (const id of [first, ...Object.keys(examples).filter(id => id !== first)]) {
    const { module, fn } = examples[id]
    if (id !== first) output(repl.switch_poc(id))
    assert.equal(repl.current_poc(), id)
    const entered = output(repl.eval(`:enter ${module}`))
    assert.equal(entered.split('\n')[0], `entered ${module}`, id)
    const listing = output(repl.eval(':ls -v')).split('\n')
    assert.equal(listing[0], `${module}:`, id)
    const source = output(repl.eval(`:source ${fn}`)).split('\n')
    const signature = output(repl.eval(`:signature ${fn}`))
    assert.ok(listing.some(line => line.trim() === signature), `${id}: ${module} does not list ${fn} (${signature})`)
    const header = `${signature} {`
    const start = source.findIndex(line => line.startsWith(header))
    assert.ok(start >= 0, `${id}: expected ${header} in ${source.join('\n')}`)
    const body = source.slice(start).join('\n').slice(header.length)
    assert.ok(body.endsWith('}') && body.slice(0, -1).trim(), `${id}: expected a body for ${fn}`)
  }
  console.log('All browser examples entered their module, listed its declarations and displayed the selected function.')
}

function checkStartup(repl) {
  assert.equal(repl.current_poc(), 'list')
  const banner = output(repl.init_banner())
  assert.equal(banner, 'Kio REPL\nExample: list')
  assert.match(output(repl.eval(':enter list')), /^entered list\b/)
  const preview = new Preview(structuredClone(repl.preview_scope()))
  const invalid = 'filter(.(x){x}, [1,2])'
  for (const unfinished of ['filter(', 'let saved = ()', ':leave']) {
    assert.equal(preview.check(unfinished), undefined)
  }
  assert.equal(clean(preview.check('()')), 'type  .')
  const trailing = 'filter() foo'
  const syntax = 'unexpected token after the expression'
  let checks = 0
  const progress = { checking() { checks++ } }
  assert.equal(clean(preview.check(trailing, progress) ?? ''), 'error[parse-error]  ' + syntax)
  assert.equal(checks, 0)
  assert.equal(clean(preview.check('()', progress)), 'type  .')
  assert.equal(checks, 1)
  assert.ok(clean(repl.eval(trailing).output).includes(syntax))
  const reason = 'cannot infer type argument `A` for `filter`'
  assert.ok(clean(preview.check(invalid)).includes(reason))
  preview.free()
  const rejected = output(repl.eval(invalid))
  assert.ok(rejected.includes(reason), rejected)
  assert.equal(rejected.split('pub fn filter[A]').length, 2)
  const signatures = output(repl.eval(':ls -v'))
  assert.match(signatures, /pub fn filter\[A\]/)
  assert.ok(!signatures.includes('keep(x)'), 'listing should show the signature only')
  const source = output(repl.eval(':source filter'))
  assert.ok(source.includes('fn filter'), source)
  assert.ok(source.includes('if'), source)
  assert.equal(output(repl.eval(':normalize ()')), '()')
  const invalidDeclaration = output(repl.eval('fn abcde(a: ()) { a }'))
  assert.match(invalidDeclaration, /<repl>:1:13: error\[parse-error\]/)
  assert.ok(invalidDeclaration.includes('write `.` for the unit type'), invalidDeclaration)
  assert.ok(!invalidDeclaration.includes('not a name'), invalidDeclaration)

  for (const prefix of ['', ':t ', ':pure ', ':normalize ']) {
    const diagnostic = output(repl.eval(`${prefix}index(x., 0)`))
    assert.ok(diagnostic.includes('not a name or a Kio expression'), diagnostic)
    assert.ok(diagnostic.includes('<repl>:1:9: error[parse-error]: expected identifier'), diagnostic)
    assert.match(diagnostic, /1 \| index\(x\., 0\)/)
    assert.match(diagnostic, /\| {9}\^/)
    assert.ok(!diagnostic.includes('_expr') && !diagnostic.includes('_repl_parse_check_'), diagnostic)
  }
  assert.equal(output(repl.eval(':t index([1[I32]], 0)')), 'index([1[I32]], 0) : list.I32 | .')

  const macroHead = '\x1b[38;2;86;182;194mif\x1b[0m'
  assert.ok(repl.highlight('if(())', 0).includes(macroHead), 'retained imported macro highlights in browser input')
  assert.ok(!repl.highlight('.(if: . -> .) { if(()) }', 0).includes(macroHead), 'ordinary parameter shadows retained macro')
  assert.ok(repl.highlight('((if))(())', 0).includes(macroHead), 'transparent grouped macro heads retain browser highlighting')
  const completion = repl.complete('fi', 2)
  assert.deepEqual(Object.keys(completion).sort(), ['candidates', 'replaceEnd', 'replaceStart', 'suffix'])
  assert.equal(repl.complete('filt', 4).suffix, 'er')
  assert.equal(repl.complete(':', 1).suffix, '')
  assert.equal(repl.complete('', 0).suffix, undefined)
  assert.equal(repl.complete('filter', 3).suffix, undefined)
  assert.equal(completion.replaceStart, 0)
  assert.equal(completion.replaceEnd, 2)
  assert.ok(completion.candidates.some(candidate => candidate.label === 'filter'))
  for (const command of ['', ':type ', ':pure ']) {
    for (const [argument, offersList] of [['filter[Li', true], ['filter(Li', false]]) {
      const input = command + argument
      const { candidates } = repl.complete(input, input.length)
      assert.equal(candidates.some(item => item.label === 'List'), offersList, input)
    }
  }
  const continuationSource = 'if(.t) { () } el'
  const continuation = repl.complete(continuationSource, continuationSource.length)
  assert.equal(continuation.replaceStart, continuationSource.length - 2)
  assert.equal(continuation.replaceEnd, continuationSource.length)
  assert.deepEqual(continuation.candidates.map(candidate => candidate.label), ['else'])
  assert.equal(continuation.candidates[0].kind, 'keyword')
  const listing = repl.eval(':ls list').output
  for (const keyword of ['op', 'op_var']) {
    assert.ok(listing.includes(`\x1b[38;2;229;192;123mpub\x1b[0m \x1b[38;2;229;192;123m${keyword}\x1b[0m`), listing)
  }
  for (const [input, expected] of [
    [':sig list.(op _ ++', 'pub op _ ++ _ { impl append }'],
    [':sig list.(op_var', 'pub op_var [] { foldr prepend empty }'],
  ]) {
    const result = repl.complete(input, input.length)
    assert.equal(result.replaceStart, 5)
    assert.equal(result.replaceEnd, input.length)
    const selected = result.candidates.find(item => item.kind === 'op' && item.label.startsWith(input.slice(5)))
    assert.ok(selected?.label.endsWith(')'), JSON.stringify(result))
    const inserted = input.slice(0, result.replaceStart) + selected.label + input.slice(result.replaceEnd)
    assert.equal(output(repl.eval(inserted)), expected)
  }
  output(repl.eval(':leave'))
  const empty = new Preview(structuredClone(repl.preview_scope()))
  assert.equal(output(repl.eval('let .(a,b) = ((),())')), '')
  const saved = new Preview(structuredClone(repl.preview_scope()))
  assert.equal(clean(saved.check('a')), 'type  .')
  assert.equal(clean(saved.check('(a,b)')), 'type  . & .')
  assert.equal(output(repl.eval(':t (a,b)')), '(a,b) : . & .')
  assert.match(clean(empty.check('(a,b)')), /^error\[/)
  empty.free()
  output(repl.switch_poc('list'))
  assert.equal(clean(saved.check('a')), 'type  .')
  saved.free()
  const fresh = new Preview(repl.preview_scope())
  assert.equal(fresh.check('a'), undefined)
  fresh.free()
  console.log('Public REPL WASM startup, preview, source, normalization and completion passed.')
}

const repl = new Repl()
try {
  assert.deepEqual(repl.pocs().map(poc => poc.id).sort(), Object.keys(examples).sort())
  if (checkExamples) checkExampleVisits(repl)
  else checkStartup(repl)
} finally {
  repl.free()
}
