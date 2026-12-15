import { execFileSync, spawnSync } from 'node:child_process'
import path from 'node:path'

// An Intel wasm-pack under Rosetta must use the native SDK and clang.
if (process.platform === 'darwin' && process.arch === 'arm64') {
  const xcrun = (...args) => execFileSync('xcrun', args, { encoding: 'utf8' }).trim()
  process.env.SDKROOT ||= xcrun('--sdk', 'macosx', '--show-sdk-path')
  const bin = path.dirname(xcrun('--find', 'clang'))
  process.env.PATH = [bin, process.env.PATH].join(path.delimiter)
}

const result = spawnSync('wasm-pack', process.argv.slice(2), { stdio: 'inherit' })
if (result.error) throw result.error
process.exitCode = result.status ?? 1
