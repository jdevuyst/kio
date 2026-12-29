import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import fs from 'node:fs/promises'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { firefox } from 'playwright-core'
import { preview } from 'vite'
import { checkExampleSource } from './repl-example.mjs'

const repoRoot = fileURLToPath(new URL('../..', import.meta.url))
export const defaultDist = fileURLToPath(new URL('../.vitepress/dist', import.meta.url))
export const siteBase = '/kio/'
const timeout = 90_000

async function artifactIdentity(dist) {
  const hash = createHash('sha256')
  let files = 0
  let bytes = 0
  async function walk(directory, relative = '') {
    const entries = (await fs.readdir(directory, { withFileTypes: true })).sort((a, b) => a.name.localeCompare(b.name, 'en'))
    for (const entry of entries) {
      const name = relative + entry.name
      if (entry.isDirectory()) await walk(path.join(directory, entry.name), `${name}/`)
      else if (entry.isFile()) {
        const contents = await fs.readFile(path.join(directory, entry.name))
        hash.update(`${name}\0${contents.length}\0`).update(contents)
        files += 1
        bytes += contents.length
      } else throw new Error(`dist contains a non-regular artifact: ${name}`)
    }
  }
  await walk(dist)
  assert.ok(files > 0, 'dist is empty; build the website first')
  return { sha256: hash.digest('hex'), files, bytes }
}

export function browserToolchain(platform = process.platform, arch = process.arch) {
  if (platform === 'linux' && ['x64', 'arm64'].includes(arch)) return { tool: 'http:kio-firefox', executable: 'firefox' }
  if (platform === 'darwin' && ['x64', 'arm64'].includes(arch)) return { tool: 'http:kio-firefox', executable: 'Nightly.app/Contents/MacOS/firefox' }
  if (platform === 'win32' && arch === 'x64') return { tool: 'http:kio-firefox', executable: 'firefox.exe' }
  throw new Error(`website browser tasks have no managed browser route for ${platform}-${arch}`)
}

export function isCancelledPrefetch(request) {
  return request.failure()?.errorText === 'NS_BINDING_ABORTED' &&
    request.resourceType() === 'other' && !request.isNavigationRequest() &&
    request.headers()['sec-purpose'] === 'prefetch'
}

function managedBrowser() {
  const toolchain = browserToolchain()
  for (const [name, value] of Object.entries(process.env)) {
    if ((/^MOZ_DISABLE_.*SANDBOX$/.test(name) || name === 'MOZ_FORCE_DISABLE_E10S' || name === 'PLAYWRIGHT_FIREFOX_POLICIES_JSON') && value) {
      throw new Error(`refusing sandbox/policy override ${name}; browser tasks require the normal browser sandbox`)
    }
  }
  try {
    const env = { ...process.env }
    if (env.KIO_GENERAL_MISE_DATA_DIR) env.MISE_DATA_DIR = env.KIO_GENERAL_MISE_DATA_DIR
    const install = execFileSync('mise', ['where', toolchain.tool], {
      cwd: repoRoot, env, encoding: 'utf8', timeout, stdio: ['ignore', 'pipe', 'pipe']
    }).trim()
    return { ...toolchain, executablePath: path.join(install, toolchain.executable) }
  } catch (error) {
    throw new Error(`Could not find the pinned Firefox (${toolchain.tool}). Follow INSTALL.md to install and activate the development tools.`, { cause: error })
  }
}

// Smoke assertions and change-scoped visual captures share this launch path.
export async function withBuiltSite({ dist = defaultDist, output } = {}, visit) {
  const started = performance.now()
  const toolchain = managedBrowser()
  const artifact = await artifactIdentity(path.resolve(dist))
  const runDir = output ? path.resolve(output) : await fs.mkdtemp(path.join(os.tmpdir(), 'website-browser.'))
  if (output) await fs.mkdir(runDir, { recursive: false })
  const profile = path.join(runDir, 'profile')
  // Firefox also consults the user's application data outside -profile.
  // On macOS give Core Foundation a private home for that bookkeeping.
  const home = process.platform === 'darwin' ? path.join(runDir, 'home') : null
  const diagnostics = []
  const failures = []
  const note = message => {
    diagnostics.push(String(message).slice(0, 2_000))
    if (diagnostics.length > 80) diagnostics.shift()
  }
  const report = { artifact, tool: toolchain.tool, executablePath: toolchain.executablePath, platform: `${process.platform}-${process.arch}` }
  let server
  let context
  let page
  let failed = false
  let phase = 'preview setup'
  try {
    server = await preview({
      configFile: false, base: siteBase, build: { outDir: path.resolve(dist) },
      preview: { host: '127.0.0.1', port: 0, open: false }
    })
    const origin = `http://127.0.0.1:${server.httpServer.address().port}`
    phase = 'normal sandboxed browser launch'
    if (home) {
      // System-created home folders can deny deletion even to the owner.
      // Create the scratch directories ourselves so the run can remove them.
      await fs.mkdir(home, { mode: 0o700 })
      for (const folder of ['Library', 'Library/Caches', 'Library/Application Support', 'Documents', 'Downloads']) {
        await fs.mkdir(path.join(home, folder), { mode: 0o700 })
      }
    }
    context = await firefox.launchPersistentContext(profile, {
      env: home ? { ...process.env, HOME: home, CFFIXED_USER_HOME: home } : undefined,
      executablePath: toolchain.executablePath, headless: true, timeout,
      viewport: { width: 1440, height: 1000 }, reducedMotion: 'reduce'
    })
    const browser = context.browser()
    report.browser = browser.version()
    report.launchMs = Math.round(performance.now() - started)
    phase = 'browser page setup'
    page = context.pages()[0]
    page.setDefaultTimeout(timeout)
    page.setDefaultNavigationTimeout(timeout)
    page.on('console', message => {
      note(`console ${message.type()}: ${message.text()}`)
      if (message.type() === 'error') failures.push(`console: ${message.text()}`)
    })
    page.on('pageerror', error => { note(`pageerror: ${error.message}`); failures.push(error.message) })
    page.on('requestfailed', request => {
      const message = `request failed: ${request.url()} ${request.failure()?.errorText}`
      note(message)
      // Firefox cancels speculative VitePress prefetches when a document leaves.
      if (isCancelledPrefetch(request)) note(`cancelled speculative prefetch: ${request.url()}`)
      else if (request.url().startsWith(origin)) failures.push(message)
    })
    page.on('response', response => {
      if (response.url().startsWith(origin) && response.status() >= 400) {
        const message = `HTTP ${response.status()}: ${response.url()}`
        note(message)
        failures.push(message)
      }
    })
    phase = 'rendered website checks'
    await visit({ browser, context, page, origin, report, runDir })
    assert.deepEqual(failures, [], 'browser reported website errors')
    report.elapsedMs = Math.round(performance.now() - started)
    report.diagnostics = diagnostics
    if (output) await fs.writeFile(path.join(runDir, 'browser-report.json'), JSON.stringify(report, null, 2) + '\n')
    console.log(`website-browser: Firefox ${report.browser}; dist sha256=${artifact.sha256}; ${artifact.files} files/${artifact.bytes} bytes; ${report.elapsedMs}ms`)
    return report
  } catch (error) {
    failed = true
    report.phase = phase
    report.error = error.stack ?? String(error)
    report.elapsedMs = Math.round(performance.now() - started)
    report.diagnostics = diagnostics
    if (page && !page.isClosed()) {
      try {
        report.page = await page.evaluate(() => ({
          url: location.href, status: document.querySelector('.repl-status')?.textContent,
          fallback: document.querySelector('.repl-fallback')?.textContent,
          terminal: [...document.querySelectorAll('.repl-row, .repl-input')].map(row => row.textContent)
        }))
        await page.screenshot({ path: path.join(runDir, 'failure.png') })
      } catch (captureError) { report.captureError = String(captureError) }
    }
    await fs.writeFile(path.join(runDir, 'browser-report.json'), JSON.stringify(report, null, 2) + '\n')
    console.error(`website-browser: ${phase} failed; diagnostics retained in ${runDir}\n${diagnostics.join('\n')}`)
    throw error
  } finally {
    try { await context?.close() } finally {
      try {
        if (server) await new Promise((resolve, reject) => server.httpServer.close(error => error ? reject(error) : resolve()))
      } finally {
        await fs.rm(profile, { recursive: true, force: true })
        if (home) await fs.rm(home, { recursive: true, force: true, maxRetries: 5 })
        if (!output && !failed) await fs.rm(runDir, { recursive: true, force: true })
      }
    }
  }
}

export async function openBuiltPage(page, url) {
  const response = await page.goto(url, { waitUntil: 'domcontentloaded' })
  assert.ok(response?.ok() || response?.status() === 304 || (response === null && page.url() === url),
    `page navigation failed (${response?.status() ?? 'no response'}): ${url}`)
  // SSR contains controls before Vue installs their handlers.
  await page.waitForFunction(() => Boolean(document.querySelector('#app')?.__vue_app__))
}

export async function smokeRepl(page, origin) {
  let wasmRequests = 0
  page.on('request', request => {
    if (new URL(request.url()).pathname === siteBase + 'wasm/kio_repl_wasm_bg.wasm') wasmRequests++
  })
  await openBuiltPage(page, origin + siteBase)
  const viewport = page.viewportSize()
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 720 })
    const clearance = await page.evaluate(async () => {
      await document.fonts.ready
      const cards = [...document.querySelectorAll('.home-band .capability')]
      const cue = document.querySelector('.home-scroll-cue')
      if (!cards.length || !cue) return null
      return cue.getBoundingClientRect().top - Math.max(...cards.map(card => card.getBoundingClientRect().bottom))
    })
    assert.ok(clearance !== null && clearance >= 0, `scroll button must clear the feature cards at ${width}px`)
  }
  await page.setViewportSize(viewport)
  // Scrolling near the lazy REPL replaces its launch button; this link stays mounted.
  await page.locator('a.secondary-link[href="#repl"]').click()
  await page.waitForFunction(() => document.querySelector('.repl-fallback') || document.querySelector('.repl-status[data-state="ready"]'))
  assert.equal(await page.locator('.repl-fallback').count(), 0, 'worker/WASM startup showed the REPL fallback')
  await checkExampleTranscript(page, 'list', 'filter')
  await checkNativeEditing(page)
  for (const _ of ':help') await page.keyboard.press('Backspace')
  await page.keyboard.type(':normalize ()')
  await page.keyboard.press('Enter')
  await page.waitForFunction(() => {
    const rows = [...document.querySelectorAll('.repl-row, .repl-input')].map(row => row.textContent.trim()).filter(Boolean)
    return document.querySelector('.repl-status').dataset.state === 'ready' && rows.includes('kio> :normalize ()') && rows.at(-1) === 'kio>'
  })
  const rows = (await page.locator('.repl-row, .repl-input').allTextContents()).map(row => row.trim()).filter(Boolean)
  const echo = rows.indexOf('kio> :normalize ()')
  assert.deepEqual(rows.slice(echo + 1), ['()', 'kio>'], 'normalization must render its standalone result and return the prompt')
  assert.equal(await page.locator('.repl-status[data-state="ready"]').count(), 1, 'REPL did not return to ready')
  await page.keyboard.press('Tab')
  const options = page.getByRole('option')
  await options.first().waitFor({ timeout: 5000 })
  await page.keyboard.press('ArrowDown')
  assert.ok(await page.locator('.repl-input textarea').evaluate(input => {
    const current = document.getElementById(input.getAttribute('aria-activedescendant'))
    return current?.parentNode.id === input.getAttribute('aria-controls')
      && current.getAttribute('aria-selected') === 'true'
  }))
  const commands = await options.allTextContents()
  for (const name of [':enter', ':normalize']) assert.ok(commands.some(label => label.startsWith(name)), commands)
  await page.locator('.repl-terminal').evaluate(el => { el.scrollTop = 0 })
  await page.getByRole('listbox').waitFor({ state: 'hidden', timeout: 5000 })
  await page.keyboard.press('Tab')
  await options.first().waitFor()
  await page.keyboard.press('Escape')
  const editor = page.getByRole('textbox', { name: 'Kio input' })
  assert.equal(await editor.inputValue(), '')
  await holdCompletions(page)
  await page.keyboard.type(':')
  await page.keyboard.press('Backspace')
  await page.keyboard.insertText('  ')
  await editor.fill('')
  assert.deepEqual(await page.evaluate(() => window.releaseCompletions()), [{ input: ':', pos: 1 }])
  assert.equal(await options.count(), 0, 'deleting the last symbol must close automatic suggestions')
  await checkEnterContinuation(page, editor)
  await checkHighlightDuringComposition(page, editor)
  await previewBeforeEnter(page, editor)
  await page.keyboard.press('Escape')
  await page.keyboard.press('Tab')
  assert.ok(await editor.evaluate(el => document.activeElement !== el))
  await editor.focus()
  await editor.evaluate(el => {
    el.addEventListener('keydown', event => { window.lastEditorKey = event }, { once: true })
  })
  await page.keyboard.press('Control+k')
  assert.ok(await editor.evaluate(el => !window.lastEditorKey.defaultPrevented && document.activeElement === el))
  await page.keyboard.press('Escape')
  await page.keyboard.press('Tab')
  assert.ok(await editor.evaluate(el => document.activeElement !== el))
  await editor.focus()
  await page.getByRole('button', { name: 'Expand to full viewport' }).click()
  await editor.evaluate(el => {
    el.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true }))
    el.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true }))
  })
  assert.equal(await options.count(), 0)
  await page.keyboard.press('Tab')
  await options.first().waitFor()
  for (const key of ['Escape', 'Enter']) {
    const accepted = await editor.evaluate((el, key) => {
      const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })
      Object.defineProperty(event, 'keyCode', { value: 229 })
      return el.dispatchEvent(event)
    }, key)
    assert.ok(accepted, 'the prompt intercepted ' + key + ' from the input method')
  }
  assert.equal(await page.locator('.repl-panel.visible').count(), 1)
  assert.ok(await options.first().isVisible())
  await page.keyboard.press('Escape')
  await page.keyboard.press('Escape')
  await page.keyboard.press('Tab')
  await page.locator('.repl-panel.expanded').waitFor({ state: 'detached' })
  await editor.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))))
  assert.ok(await editor.evaluate(el => document.activeElement !== el), 'collapse moved focus back to the prompt')
  await editor.focus()
  const macroInput = 'if(())'
  await page.keyboard.type(macroInput)
  await page.waitForFunction(() => {
    const row = [...document.querySelectorAll('.repl-row, .repl-input')].findLast(row => row.textContent.trim() === 'kio> if(())')
    return row && [...row.querySelectorAll('span')].some(span => span.textContent === 'if' && getComputedStyle(span).color === 'rgb(86, 182, 194)')
  })
  for (const _ of macroInput) await page.keyboard.press('Backspace')
  const shadowedInput = '.(if: . -> .) { if(()) }'
  await page.keyboard.type(shadowedInput)
  await page.waitForFunction(input => {
    const row = [...document.querySelectorAll('.repl-row, .repl-input')].findLast(row => row.textContent.trim() === `kio> ${input}`)
    return row && [...row.querySelectorAll('span')].some(span => span.textContent === 'if' && span.style.color) && ![...row.querySelectorAll('span')].some(span => span.textContent.includes('if') && getComputedStyle(span).color === 'rgb(86, 182, 194)')
  }, shadowedInput)
  for (const _ of shadowedInput) await page.keyboard.press('Backspace')
  await page.keyboard.type(macroInput)
  await page.waitForFunction(() => {
    const row = [...document.querySelectorAll('.repl-row, .repl-input')].findLast(row => row.textContent.trim() === 'kio> if(())')
    return row && [...row.querySelectorAll('span')].some(span => span.textContent === 'if' && getComputedStyle(span).color === 'rgb(86, 182, 194)')
  })
  for (const _ of macroInput) await page.keyboard.press('Backspace')
  await page.keyboard.type(':')
  await page.locator('.repl-mirror[data-suffix=""]').waitFor({ timeout: 5000 })
  assert.equal(await options.count(), 0)
  await page.keyboard.press('Backspace')
  await page.keyboard.type('filt')
  const hint = page.locator('.repl-mirror[data-suffix="er"]')
  await hint.waitFor({ timeout: 5000 })
  assert.equal(await editor.inputValue(), 'filt')
  assert.equal(await options.count(), 0)
  assert.ok(await hint.evaluate(el => getComputedStyle(el, '::after').content.includes('Tab')))
  await page.keyboard.press('ArrowRight')
  assert.equal(await editor.inputValue(), 'filter')
  for (const _ of 'er') await page.keyboard.press('Backspace')
  await page.keyboard.press('Tab')
  await page.waitForFunction(() => document.querySelector('.repl-input textarea').value === 'filter')
  assert.equal(await options.count(), 0)
  await editor.fill('flt')
  await page.keyboard.press('Tab')
  const candidate = page.locator('.repl-completion-item').filter({ has: page.locator('.repl-completion-label', { hasText: 'filter' }) }).first()
  await candidate.waitFor({ state: 'visible' })
  assert.match(await candidate.locator('.repl-completion-detail').innerText(), /fn filter/)
  await holdCompletions(page)
  await page.keyboard.type('r')
  assert.equal(await candidate.count(), 0, 'editing must immediately hide the old range')
  await page.keyboard.press('Tab')
  await page.keyboard.press('Escape')
  assert.equal((await page.evaluate(() => window.releaseCompletions())).length, 2)
  assert.equal(await candidate.count(), 0, 'dismissed worker replies reopened the menu')
  await editor.blur()
  await editor.focus()
  await page.keyboard.press('Tab')
  await candidate.waitFor({ state: 'visible', timeout: 5000 })
  await candidate.click()
  await page.waitForFunction(() => [...document.querySelectorAll('.repl-row, .repl-input')]
    .some(row => row.textContent.trim() === 'kio> filter'))
  for (const _ of 'filter') await page.keyboard.press('Backspace')

  // Move across a surrogate pair in each direction. The worker receives
  // the complete line and the byte offset of the cursor in UTF-8.
  await holdCompletions(page)
  await page.keyboard.insertText('a😀😀z')
  for (const key of ['ArrowLeft', 'ArrowLeft', 'Delete', 'Tab', process.platform === 'darwin' ? 'Meta+ArrowLeft' : 'Home', 'ArrowRight', 'ArrowRight', 'Backspace', 'Tab', 'Escape']) {
    await page.keyboard.press(key)
  }
  const edits = await page.evaluate(() => window.releaseCompletions())
  assert.deepEqual(edits.slice(-2), [{ input: 'a😀z', pos: 5 }, { input: 'az', pos: 1 }])

  await page.keyboard.press('Backspace')
  await page.keyboard.press('Delete')
  await page.keyboard.type(':leave')
  await page.keyboard.press('Enter')
  await waitForPrompt(page, 'kio> :leave')
  await checkPreviewScope(page, editor)
  assert.equal(wasmRequests, 1, 'replacing the preview worker must reuse the initial WebAssembly download')
  for (const [key, name] of [['Shift+Enter', 'first'], ['Control+j', 'second']]) {
    await page.keyboard.type(`let ${name} =`)
    await page.keyboard.press(key)
    await page.keyboard.type('()')
    await page.waitForFunction(name => {
      const line = 'let ' + name + ' =\n()'
      return document.querySelector('.repl-input textarea').value === line
        && document.querySelector('.repl-mirror').textContent === line
    }, name)
    await page.keyboard.press('Enter')
    await waitForPrompt(page, 'kio> let ' + name + ' =\n()')
    const input = page.locator('.repl-input textarea')
    await page.keyboard.type('pending')
    await input.press('Escape')
    await input.press('ArrowUp')
    assert.equal(await input.inputValue(), 'let ' + name + ' =\n()')
    await input.press('ArrowDown')
    assert.equal(await input.inputValue(), 'pending')
    await input.press(process.platform === 'darwin' ? 'Meta+a' : 'Control+a')
    // The newly entered binding must be visible to the background checker.
    await holdPreview(page, input, name)
    await input.fill(`:normalize ${name}`)
    await page.keyboard.press('Enter')
    await waitForPrompt(page, `kio> :normalize ${name}`)
    await page.evaluate(() => window.releasePreview())
    assert.equal(await page.locator('.repl-preview').textContent(), '')
    const lines = (await page.locator('.repl-row, .repl-input').allTextContents()).map(row => row.trim()).filter(Boolean)
    assert.deepEqual(lines.slice(-3), [`kio> :normalize ${name}`, '()', 'kio>'])
  }
  await holdPreview(page, editor, '(first, second)')
  await page.getByRole('button', { name: 'result', exact: true }).click()
  await checkExampleTranscript(page, 'result', 'fold')
  await page.evaluate(() => window.releasePreview())
  assert.equal(await page.locator('.repl-preview').textContent(), '')
  await checkSessionFailure(page, editor)
}

async function checkSessionFailure(page, editor) {
  // Let the worker acknowledge Enter. Hold its actual result until the
  // session has failed, when the command must not be replayed.
  await page.evaluate(() => {
    const send = Worker.prototype.postMessage
    const submissions = []
    Worker.prototype.postMessage = function (message, ...options) {
      if (message.type === 'eval') {
        submissions.push(message.payload.input)
        const hold = event => {
          if (event.data.id !== message.id || event.data.submitted) return
          this.removeEventListener('message', hold, true)
          event.stopImmediatePropagation()
          window.failSession = () => {
            this.dispatchEvent(new ErrorEvent('error', { message: 'session stopped' }))
            this.dispatchEvent(new MessageEvent('message', { data: event.data }))
            this.dispatchEvent(new ErrorEvent('error', { message: 'stale error' }))
            return event.data.ok
          }
        }
        this.addEventListener('message', hold, true)
      }
      return send.call(this, message, ...options)
    }
    window.finishSessionProbe = () => {
      Worker.prototype.postMessage = send
      return submissions
    }
  })
  await editor.fill('()')
  await editor.press('Enter')
  await page.waitForFunction(() => typeof window.failSession === 'function')
  const rows = page.locator('.repl-row')
  const accepted = await rows.allTextContents()
  assert.equal(accepted.at(-1), 'kio> ()')
  assert.ok(await page.evaluate(() => window.failSession()))
  await page.waitForFunction(() => document.querySelector('.repl-status').dataset.state !== 'running')
  assert.equal(await page.locator('.repl-status').getAttribute('data-state'), 'unavailable')
  assert.equal(await page.locator('.repl-fallback code').textContent(), 'session stopped')
  assert.equal(await editor.count(), 0)
  assert.deepEqual(await rows.allTextContents(), accepted)
  assert.deepEqual(await page.evaluate(() => window.finishSessionProbe()), ['()'])
}

async function checkNativeEditing(page) {
  const input = page.getByRole('textbox', { name: 'Kio input' })
  const history = await page.locator('.repl-row').allTextContents()
  const viewport = page.viewportSize()
  const shortcut = process.platform === 'darwin' ? 'Meta' : 'Control'
  assert.equal(await input.inputValue(), ':help')
  await input.fill(':')
  await input.press('Tab')
  await page.waitForFunction(() => {
    const option = document.querySelector('.repl-completion-item.active')
    if (!option) return false
    const { top, bottom } = option.getBoundingClientRect()
    const panel = document.querySelector('.repl-terminal-wrap').getBoundingClientRect()
    return top >= panel.top && bottom <= panel.bottom
  }, null, { timeout: 5000 })
  await input.press('Escape')
  await input.press(shortcut + '+a')
  await page.keyboard.type('let sample = ()')
  await input.press('Shift+ArrowLeft')
  await input.press('Shift+ArrowLeft')
  await page.keyboard.insertText('字')
  assert.equal(await input.inputValue(), 'let sample = 字')
  await input.press(shortcut + '+z')
  assert.equal(await input.inputValue(), 'let sample = ()')
  await input.press(shortcut + '+Shift+z')
  assert.equal(await input.inputValue(), 'let sample = 字')
  await input.press(shortcut + '+a')
  const long = 'let sample =\n' + '字👋 abc'.repeat(40) + '\n  ()\n'.repeat(18)
  await page.keyboard.insertText(long)
  await input.press('Escape')
  await input.evaluate(el => el.setSelectionRange(0, 0))
  await input.press('ArrowDown')
  assert.ok(await input.evaluate(el => el.selectionStart > 0 && el.selectionStart < el.value.length))
  for (const width of [390, viewport.width]) {
    await page.setViewportSize({ width, height: viewport.height })
    await page.waitForFunction(text => {
      const mirror = document.querySelector('.repl-mirror')
      const edit = document.querySelector('.repl-input textarea')
      return mirror.textContent === text && edit.value === text
        && Math.abs(edit.scrollHeight - mirror.getBoundingClientRect().height) < 2
    }, long)
    assert.deepEqual(await page.locator('.repl-row').allTextContents(), history)
  }
  await input.press(shortcut + '+a')
  await page.keyboard.insertText(':help')
  await input.press('Escape')
  assert.equal(await input.inputValue(), ':help')
}

async function checkExampleTranscript(page, name, fn) {
  await page.getByRole('button', { name, exact: true, pressed: true }).waitFor()
  await page.waitForFunction(fn => {
    const lines = [...document.querySelectorAll('.repl-row, .repl-input')].map(row => row.textContent.trim()).filter(Boolean)
    return lines.includes('kio> :source ' + fn) && lines.at(-1) === 'kio> :help'
  }, fn)
  const lines = (await page.locator('.repl-row, .repl-input').allTextContents()).map(row => row.trim()).filter(Boolean)
  const enter = lines.indexOf('kio> :enter ' + name)
  const listing = lines.indexOf('kio> :ls -v')
  const source = lines.indexOf('kio> :source ' + fn)
  assert.ok(enter >= 0 && listing > enter && source > listing + 2, `unexpected command order for ${name}`)
  assert.equal(lines[enter + 1], 'entered ' + name)
  assert.equal(lines[listing + 1], name + ':')
  const signature = checkExampleSource(name, fn, lines.slice(listing + 2, source), lines.slice(source + 1, -1))
  assert.match(signature, /^pub /)
  assert.doesNotMatch(await page.locator('.repl-panel-head').innerText(), /:ls\b/)
  const terminal = page.locator('.repl-terminal')
  await page.waitForFunction(() => {
    const panel = document.querySelector('.repl-terminal').getBoundingClientRect()
    const prompt = document.querySelector('.repl-input').getBoundingClientRect()
    return prompt.top >= panel.top && prompt.bottom <= panel.bottom + 1
  })
  await terminal.evaluate(el => { el.scrollTop = 0 })
  assert.ok(await terminal.evaluate(el => {
    const listing = [...el.querySelectorAll('.repl-row')].find(row => row.textContent.trim() === 'kio> :ls -v')
    const panel = el.getBoundingClientRect()
    const command = listing.getBoundingClientRect()
    return command.top >= panel.top && command.bottom <= panel.bottom
  }), 'Scrollback should show the listing command')
  await terminal.evaluate(el => { el.scrollTop = el.scrollHeight })
  await page.locator('.repl-input textarea').focus()
}

async function waitForPrompt(page, submitted) {
  await page.waitForFunction(text => {
    const rows = [...document.querySelectorAll('.repl-row, .repl-input')].map(row => row.textContent.trim()).filter(Boolean)
    return document.querySelector('.repl-status').dataset.state === 'ready' && rows.includes(text) && rows.at(-1) === 'kio>'
  }, submitted)
}

// Deliver a real worker result only after a newer edit, submission or
// module switch. A fast machine should exercise the same race as a slow one.
async function holdPreview(page, editor, input) {
  await page.evaluate(() => {
    const send = Worker.prototype.postMessage
    Worker.prototype.postMessage = function (message, ...options) {
      if (message.type === 'preview') {
        Worker.prototype.postMessage = send
        const receive = this.onmessage
        this.onmessage = event => {
          if (event.data.checking) return receive.call(this, event)
          window.releasePreview = () => {
            delete window.releasePreview
            if (!event.data.ok || !event.data.payload?.startsWith('type')) throw new Error('expected a type preview')
            receive.call(this, event)
          }
        }
      }
      return send.call(this, message, ...options)
    }
  })
  await editor.fill(input)
  await page.waitForFunction(() => typeof window.releasePreview === 'function')
}

async function checkPreviewScope(page, editor) {
  await page.evaluate(() => {
    const send = Worker.prototype.postMessage
    const copies = []
    let reads = 0
    let checker
    Worker.prototype.postMessage = function (message, ...options) {
      if (message.type === 'scope') reads++
      if (message.type === 'preview' && !message.payload.input.startsWith('let ')) {
        copies.push('scope' in message.payload)
        checker = this
      }
      return send.call(this, message, ...options)
    }
    window.stopCountingScopes = () => {
      Worker.prototype.postMessage = send
      delete window.failChecker
      delete window.stopCountingScopes
      return { reads, copies }
    }
    window.failChecker = () => {
      // Capture and assert all logging from this synchronous error event.
      const errors = []
      const log = console.error
      console.error = (...args) => errors.push(args)
      try {
        checker.dispatchEvent(new ErrorEvent('error', { message: 'test failure' }))
      } finally {
        checker.terminate()
        console.error = log
      }
      return errors
    }
  })
  const waitForType = expected => page.waitForFunction(
    text => document.querySelector('.repl-preview').textContent === text, expected)
  const failChecker = async () => {
    assert.deepEqual(await page.evaluate(() => window.failChecker()), [
      ['REPL preview worker failed', 'test failure']
    ])
  }
  await editor.fill('()')
  await waitForType('type  .')
  await holdPreview(page, editor, '((), ())')
  // Replacing a busy worker needs the same snapshot again. Its delayed
  // answer must not overwrite the result from the replacement.
  await editor.fill('()')
  await waitForType('type  .')
  await page.evaluate(() => window.releasePreview())
  assert.equal(await page.locator('.repl-preview').textContent(), 'type  .')
  // A failed idle worker no longer has an installed snapshot.
  await editor.fill('')
  await failChecker()
  await editor.fill('((), ())')
  await waitForType('type  . & .')
  // A queued reply can outlive a worker error even without another edit.
  await holdPreview(page, editor, '()')
  await failChecker()
  await page.evaluate(() => window.releasePreview())
  assert.equal(await page.locator('.repl-preview').textContent(), '', 'failed worker revived its old answer')
  await editor.fill('let sample = ((), ())')
  await editor.press('Enter')
  await waitForPrompt(page, 'kio> let sample = ((), ())')
  await editor.fill('sample')
  await waitForType('type  . & .')
  await editor.fill('')
  assert.deepEqual(await page.evaluate(() => window.stopCountingScopes()), {
    reads: 2, copies: [true, false, true, true, false, true]
  })
}

async function checkEnterContinuation(page, editor) {
  const rows = page.locator('.repl-row')
  const before = await rows.allTextContents()
  for (const input of ['filter(', ':normalize (', ':normalize "abc']) {
    await editor.fill(input)
    await editor.press('Enter')
    await page.waitForFunction(({ input, count }) =>
      document.querySelector('.repl-input textarea').value === input + '\n'
        || document.querySelectorAll('.repl-row').length !== count,
    { input, count: before.length })
    assert.equal(await editor.inputValue(), input + '\n')
    assert.equal(await editor.evaluate(el => el.selectionStart), input.length + 1)
    assert.deepEqual(await rows.allTextContents(), before)
  }
  await editor.fill('')
}

async function checkHighlightDuringComposition(page, editor) {
  // Move the cursor between bracket pairs after the initial edit settles.
  // Hold only that repaint until the input method owns the same text.
  const mirror = page.locator('.repl-mirror')
  await editor.fill('((), ())')
  await page.waitForFunction(() => {
    const el = document.querySelector('.repl-mirror')
    return el.textContent === '((), ())' && el.children.length > 1
  })
  const initial = await mirror.innerHTML()
  await page.evaluate(() => {
    const send = Worker.prototype.postMessage
    Worker.prototype.postMessage = function (message, ...options) {
      if (message.type !== 'highlight' || message.payload.pos !== 2) {
        return send.call(this, message, ...options)
      }
      Worker.prototype.postMessage = send
      window.releaseHighlight = () => new Promise(resolve => {
        const received = event => {
          if (event.data.id !== message.id) return
          this.removeEventListener('message', received)
          resolve(event.data.ok)
        }
        this.addEventListener('message', received)
        send.call(this, message, ...options)
      })
    }
  })
  await editor.evaluate(el => {
    el.setSelectionRange(2, 2)
    el.dispatchEvent(new Event('select', { bubbles: true }))
  })
  await page.waitForFunction(() => typeof window.releaseHighlight === 'function')
  await editor.evaluate(el => el.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true })))
  assert.ok(await page.evaluate(() => window.releaseHighlight()))
  assert.equal(await mirror.innerHTML(), initial, 'a stale highlight replaced the input method text')
  await editor.evaluate(el => el.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true })))
  await page.waitForFunction(initial => {
    const el = document.querySelector('.repl-mirror')
    return el.children.length > 1 && el.innerHTML !== initial
  }, initial)
  await editor.fill('')
}

async function previewBeforeEnter(page, editor) {
  const log = page.getByRole('log', { name: 'REPL transcript' })
  const before = await log.innerText()
  const preview = page.locator('.repl-preview')
  const marked = page.locator('.repl-mirror span').filter({ hasText: /^edge__Xyz$/ })
  for (const text of ['edge__Xyz', 'filter(edge__Xyz, ', 'let x = filter(edge__Xyz, ']) {
    await editor.fill(text)
    await marked.waitFor()
    assert.deepEqual(await marked.evaluate(el => {
      const style = getComputedStyle(el)
      return [style.textDecorationLine, style.textDecorationStyle, style.textDecorationColor]
    }), ['underline', 'wavy', 'rgb(241, 140, 145)'])
    await preview.getByText('must separate internal words', { exact: false }).waitFor()
  }
  await editor.fill('filter(edge_xyz, ')
  await marked.waitFor({ state: 'detached' })
  assert.equal(await preview.textContent(), '')
  await editor.fill('filter(.(x){x}, [1,2])')
  await preview.getByText('cannot infer type argument', { exact: false }).waitFor()
  assert.ok((await preview.textContent()).includes('for `filter`'))
  assert.ok(await preview.evaluate(el => {
    const bounds = el.getBoundingClientRect()
    const terminal = el.closest('.repl-terminal').getBoundingClientRect()
    const input = document.querySelector('.repl-input textarea').getBoundingClientRect()
    return input.bottom > terminal.top && input.bottom <= terminal.bottom
      && bounds.top >= terminal.top && bounds.bottom <= terminal.bottom
  }), 'the error and the end of the input should be in view')
  await editor.fill('filter() foo')
  await preview.getByText('unexpected token after the expression', { exact: false }).waitFor()
  await holdPreview(page, editor, '((), ())')
  await editor.fill('filter(')
  assert.equal(await preview.textContent(), '')
  await editor.fill('()')
  await preview.getByText('type', { exact: false }).waitFor()
  await page.evaluate(() => window.releasePreview())
  assert.equal(await preview.textContent(), 'type  .')
  assert.equal(await editor.inputValue(), '()')
  assert.deepEqual(await editor.evaluate(el => [el.selectionStart, el.selectionEnd]), [2, 2])
  assert.equal(await log.innerText(), before)
  await editor.fill('')
  assert.equal(await preview.textContent(), '')
}

async function holdCompletions(page) {
  // Hold real completion requests at the worker boundary so keyboard timing
  // cannot decide whether this test exercises the old or the current range.
  await page.evaluate(() => {
    const send = Worker.prototype.postMessage
    const held = []
    Worker.prototype.postMessage = function (message, ...options) {
      if (message.type !== 'complete') return send.call(this, message, ...options)
      held.push({ worker: this, message, options })
    }
    window.releaseCompletions = async () => {
      Worker.prototype.postMessage = send
      const replies = held.map(({ worker, message, options }) => new Promise(resolve => {
        const received = event => {
          if (event.data.id !== message.id) return
          worker.removeEventListener('message', received)
          resolve()
        }
        worker.addEventListener('message', received)
        send.call(worker, message, ...options)
      }))
      await Promise.all(replies)
      return held.map(({ message }) => message.payload)
    }
  })
}

export async function capturePage(page, url, directory, { fullPage = false } = {}) {
  for (const [name, viewport] of Object.entries({ desktop: { width: 1440, height: 1000 }, narrow: { width: 390, height: 844 } })) {
    await page.setViewportSize(viewport)
    await openBuiltPage(page, url)
    await page.waitForFunction(() => document.fonts.status === 'loaded')
    await page.waitForFunction(() => [...document.images].every(image => image.complete))
    const broken = await page.evaluate(() => [...document.images].filter(image => !image.naturalWidth).map(image => image.src))
    assert.deepEqual(broken, [], 'page contains broken rendered images')
    await page.screenshot({ path: path.join(directory, `${name}.png`), fullPage })
  }
}
