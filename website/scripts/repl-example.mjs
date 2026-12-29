import assert from 'node:assert/strict'

export function checkExampleSource(id, fn, listing, source) {
  const signature = listing.map(line => line.trim()).find(line =>
    line.match(/^(?:pub )?(?:pure )?fn ([^\s[(]+)(?=\[|\s*\()/)?.[1] === fn)
  assert.ok(signature, `${id}: missing function ${fn} in :ls -v`)
  const header = `${signature} {`
  const start = source.findIndex(line => line.startsWith(header))
  assert.ok(start >= 0, `${id}: expected ${header} in ${source.join('\n')}`)
  const body = source.slice(start).join('\n').slice(header.length)
  assert.ok(body.endsWith('}') && body.slice(0, -1).trim(), `${id}: expected a body for ${fn}`)
  return signature
}
