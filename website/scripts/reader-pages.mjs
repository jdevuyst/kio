import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { anchorHrefs } from '../.vitepress/search-content.mjs'
import { siteUrl } from '../.vitepress/site.mjs'
import { repositoryMarkdown, relativeTarget } from './repository-markdown.mjs'

// Repository maintenance instructions have a separate, agent-facing entry point.
const excluded = new Set(['AGENTS.md'])

function* markdownHrefs(tokens) {
  for (const token of tokens) {
    if (token.type === 'link_open') yield token.attrGet('href')
    if (token.type.startsWith('html_') && /<a\s/i.test(token.content)) {
      yield* anchorHrefs(token.content)
    }
    if (token.children && token.type !== 'image') yield* markdownHrefs(token.children)
  }
}

export async function unreachableReaderPages(root, homeHtml, blogHtml) {
  const git = args => execFileSync('git', args, { cwd: root, encoding: 'utf8' })
  const records = git(['ls-files', '-t', '-z', '--', '*.md']).split('\0').filter(Boolean)
  const files = new Map(records.map(row => [row.slice(2), row[0]]))
  const { tokens } = await repositoryMarkdown(path.join(root, 'website'))
  const home = new URL(siteUrl + '/').href
  const blog = new URL('blog/', home).href
  const seen = new Set(['README.md'])

  function followSiteLink(href, base) {
    let url
    try { url = new URL(href, base) } catch { return }
    url.hash = ''
    url.search = ''
    if (url.href === home || url.href + '/' === home) seen.add(home)
    if (url.href === blog || url.href + '/' === blog) seen.add(blog)
    if (!url.href.startsWith(blog)) return
    const slug = url.href.slice(blog.length).match(/^([^/]+)\.html$/)
    if (slug) {
      let filename
      try { filename = decodeURIComponent(slug[1]) } catch { return }
      const source = `docs/blog/${filename}.md`
      if (files.has(source)) seen.add(source)
    }
  }

  for (const page of seen) {
    if (page === home || page === blog) {
      for (const href of anchorHrefs(page === home ? homeHtml : blogHtml)) followSiteLink(href, page)
      continue
    }
    const source = files.get(page) === 'S'
      ? git(['show', ':' + page])
      : fs.readFileSync(path.join(root, page), 'utf8')
    for (const href of markdownHrefs(tokens(source))) {
      const target = relativeTarget(href, page)?.source
      if (!target) {
        followSiteLink(href)
        continue
      }
      const next = files.has(target) ? target : path.posix.join(target, 'README.md')
      if (files.has(next) && !excluded.has(next)) seen.add(next)
    }
  }
  return [...files.keys()].filter(file =>
    (!file.includes('/') || file.startsWith('docs/') || file.startsWith('specs/')) &&
    !excluded.has(file) && !seen.has(file))
}
