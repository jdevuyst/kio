import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import test from 'node:test'
import { siteUrl } from '../.vitepress/site.mjs'
import { unreachableReaderPages } from './reader-pages.mjs'

test('reader pages need a path from the README through visible links', async t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'reader-pages.'))
  t.after(() => fs.rmSync(root, { recursive: true, force: true }))
  const sources = {
    'README.md': `[Start][docs]\n\n[docs]: docs/\n\n[Website](${siteUrl}/)\n\n\`[Notes](NOTES.md)\``,
    'docs/README.md': '<a href="../specs/rules.md#calls">Rules</a>',
    'specs/rules.md': '# Rules',
    'docs/blog/one.md': '# First post',
    'NOTES.md': '[Other](docs/other.md)',
    'docs/other.md': '[Notes](../NOTES.md)',
    'AGENTS.md': '# Maintainers',
  }
  for (const [file, content] of Object.entries(sources)) {
    fs.mkdirSync(path.join(root, path.dirname(file)), { recursive: true })
    fs.writeFileSync(path.join(root, file), content)
  }
  execFileSync('git', ['init', '-q', root])
  execFileSync('git', ['-C', root, 'add', '-f', '.'])
  const home = '<a href="./blog/">Blog</a>'
  const blog = '<a href="one.html">First post</a>'
  assert.deepEqual(await unreachableReaderPages(root, home, blog), ['NOTES.md', 'docs/other.md'])
  fs.appendFileSync(path.join(root, 'README.md'), '\n\n[Notes](NOTES.md)')
  assert.deepEqual(await unreachableReaderPages(root, home, ''), ['docs/blog/one.md'])
  assert.deepEqual(await unreachableReaderPages(root, '', blog), ['docs/blog/one.md'])
})
