import path from 'node:path'
import { createMarkdownRenderer } from 'vitepress'

// Parse repository text without VitePress file includes or Vue compilation.
export async function repositoryMarkdown(websiteDir) {
  const headings = await createMarkdownRenderer(websiteDir, {}, '/kio/')
  const md = new headings.constructor({ html: true, linkify: true })
  function tokens(source) {
    const withoutFrontmatter = source.replace(/^\uFEFF?---[^\n]*\r?\n[\s\S]*?\r?\n(?:---|\.\.\.)[^\n]*(?:\r?\n|$)/, '')
    return md.parse(withoutFrontmatter, {})
  }
  return { md, tokens, headings }
}

export function relativeTarget(href, source) {
  if (/^(?:[a-z][a-z0-9+.-]*:|\/\/|#)/i.test(href)) return null
  const match = href.match(/^([^?#]*)([?#].*)?$/)
  if (!match?.[1]) return null
  let decoded
  try { decoded = decodeURIComponent(match[1]) } catch { return null }
  if (/[\\\u0000-\u001f]/.test(decoded)) return null
  const target = decoded.startsWith('/') ? decoded.slice(1) : path.posix.join(path.posix.dirname(source), decoded)
  if (target.startsWith('../')) return null
  return { source: target, suffix: match[2] ?? '' }
}
