import assert from 'node:assert/strict'
import test from 'node:test'
import { highlightRuns, replacement, runs } from '../.vitepress/theme/replPrompt.ts'

test('the mirror preserves wide characters, tabs, combining marks and empty lines', () => {
  const text = 'e\u0301😀\t字 = ()\n\nx\n'
  const painted = text.replace('字', '\x1b[38;2;97;175;239m字\x1b[0m')
  const parts = highlightRuns(text, painted)
  assert.equal(parts.map(p => p.text).join(''), text)
  assert.equal(parts[1].style.color, 'rgb(97,175,239)')
  assert.deepEqual(highlightRuns(text, 'unrelated'), [{ text }])
  assert.deepEqual(highlightRuns(painted, painted), [{ text: painted }])
})

test('preserve the original words while styling diagnostic labels and the active pair', () => {
  const [label, rest, pair] = runs('\x1b[1;31merror[type-error]\x1b[0m  found \x1b[1;7m()\x1b[0m')
  assert.equal(label.text, 'error[type-error]')
  assert.equal(label.style.fontWeight, 'bold')
  assert.equal(label.style.color, '#f18c91')
  assert.deepEqual(rest.style, {})
  assert.ok(pair.style.backgroundColor)
  assert.equal(runs('<a href="bad">')[0].text, '<a href="bad">')
})

test('completion ranges respect UTF-8 boundaries without dropping a BOM', () => {
  const text = '\uFEFFx😀字'
  assert.deepEqual(replacement(text, 4, 8), [2, 4])
  assert.deepEqual(replacement(text, 8, 11), [4, 5])
  for (const [start, end] of [[4, 7], [5, 8], [-1, 0], [0, 12], [8, 4]]) {
    assert.equal(replacement(text, start, end), undefined)
  }
})
