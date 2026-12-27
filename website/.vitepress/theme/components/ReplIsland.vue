<script setup lang="ts">
import { computed, nextTick, onActivated, onBeforeUnmount, onMounted, ref, shallowRef, useId, watch } from 'vue'
import { withBase } from 'vitepress'
import { highlightRuns, replacement, runs, type Run } from '../replPrompt'
import { examples } from '../replExamples'

type ReplResult = {
  output: string
  keep_running: boolean
  is_error: boolean
}

type PocInfo = {
  id: string
}

type CompletionCandidate = {
  label: string
  kind: string
  detail: string | null
}

type CompletionResult = {
  suffix?: string
  replaceStart: number
  replaceEnd: number
  candidates: CompletionCandidate[]
}

type ReplInitResponse = {
  compiled: WebAssembly.Module
  banner: ReplResult
  pocs: PocInfo[]
  activePoc: string
}

type ReplSwitchResponse = {
  banner: ReplResult
  activePoc: string
}

type WorkerResponse =
  | { id: number, ok: true, payload: unknown }
  | { id: number, ok: false, error: string }

type WorkerPending = {
  resolve: (value: unknown) => void
  reject: (error: Error) => void
  submitted?: () => void
}

const props = withDefaults(defineProps<{
  autofocus?: boolean
  initialInput?: string
}>(), {
  autofocus: false,
  initialInput: ''
})

const terminalEl = ref<HTMLElement | null>(null)
const terminalWrapEl = ref<HTMLElement | null>(null)
const status = ref('loading')
const loadError = ref('')
const pocs = ref<PocInfo[]>([])
const activePoc = ref('')
const listingCommand = ':ls -v'
const showingExample = ref(false)
const switchingPoc = ref('')
const panelEl = ref<HTMLElement | null>(null)
const isExpanded = ref(false)
const expandVisible = ref(false)

const completionId = useId()
const suffix = ref<string>()
const completionOpen = ref(false)
const completionItems = ref<CompletionCandidate[]>([])
const completionIndex = ref(0)
const completionLeft = ref(0)
const completionTop = ref(0)
const completionBottom = ref(0)
const completionFlipUp = ref(false)
const completionListEl = ref<HTMLElement | null>(null)
const completionStyle = computed(() => ({
  left: `${completionLeft.value}px`,
  ...(completionFlipUp.value
    ? { bottom: `${completionBottom.value}px` }
    : { top: `${completionTop.value}px` })
}))

const entry = ref<HTMLTextAreaElement | null>(null)
const mirror = ref<HTMLElement | null>(null)
type Row = { id: number, parts: Run[], error: boolean }
const transcript = shallowRef<Row[]>([])
let rowId = 0
const line = ref('')
const highlighted = shallowRef<Run[]>([])
const composing = ref(false)
const history: string[] = []
let historyIndex = 0
let draft = ''
let resizeObserver: ResizeObserver | undefined
let worker: Worker | undefined
let compiled: WebAssembly.Module | undefined
let workerMessageId = 0
let completionReplace = { start: 0, end: 0 }
let highlightSeq = 0
let highlightPending = false
let completionSeq = 0
let tabLeavesPrompt = false
let cursor = 0
const workerPending = new Map<number, WorkerPending>()
const textEncoder = new TextEncoder()

function append(text: string, error = false) {
  if (!text) return
  const rows = text.replace(/\r\n?/g, '\n').replace(/\n$/, '').split('\n')
  transcript.value = transcript.value.concat(rows.map(row => ({ id: rowId++, parts: runs(row), error }))).slice(-5000)
}

function scrollToEnd() {
  const terminal = terminalEl.value
  if (terminal) terminal.scrollTop = terminal.scrollHeight
}

function writePrompt(input = '') {
  closeCompletion()
  tabLeavesPrompt = false
  cursor = input.length
  line.value = input
  highlighted.value = [{ text: input }]
  void nextTick(() => {
    entry.value?.setSelectionRange(cursor, cursor)
    scrollToEnd()
    requestHighlight()
  })
}

function requestHighlight() {
  highlightSeq++
  if (!highlightPending && canHighlight()) void highlightLine()
}

function canHighlight() {
  return status.value === 'ready' && !composing.value && line.value.length > 0
}

async function highlightLine() {
  highlightPending = true
  try {
    while (canHighlight()) {
      const seq = highlightSeq
      const input = line.value
      const pos = textEncoder.encode(input.slice(0, cursor)).length
      const painted = await callWorker<string>('highlight', { input, pos })
      if (seq !== highlightSeq || input !== line.value || !canHighlight()) continue
      highlighted.value = highlightRuns(input, painted)
      return
    }
  } catch (error) {
    if (worker) console.error('REPL input highlighting failed', error)
  } finally { highlightPending = false }
}

function recall(delta: -1 | 1) {
  const index = historyIndex + delta
  if (index < 0 || index > history.length) return
  if (historyIndex === history.length) draft = line.value
  historyIndex = index
  writePrompt(history[index] ?? draft)
}

function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message
  if (
    error !== null
    && typeof error === 'object'
    && 'message' in error
    && typeof (error as { message: unknown }).message === 'string'
  ) {
    return (error as { message: string }).message
  }
  return String(error)
}

function disconnectWorker(error: Error) {
  const active = worker
  worker = undefined
  compiled = undefined
  active?.terminate()
  stopChecker()
  closeCompletion()
  for (const pending of workerPending.values()) {
    pending.reject(error)
  }
  workerPending.clear()
}

function sessionUnavailable(error: unknown) {
  if (loadError.value) return
  loadError.value = errorMessage(error) || 'REPL worker failed'
  status.value = 'unavailable'
  disconnectWorker(new Error(loadError.value))
}

// Only startup creates a session. A replacement could not recover the
// previous bindings or tell whether an interrupted submission ran.
function startWorker() {
  const active = new Worker(new URL('../replWorker.ts', import.meta.url), { type: 'module' })
  worker = active
  active.addEventListener('message', (event: MessageEvent<WorkerResponse | { id: number, submitted: true }>) => {
    if (worker !== active) return
    const pending = workerPending.get(event.data.id)
    if (!pending) return
    if ('submitted' in event.data) {
      pending.submitted?.()
      return
    }
    workerPending.delete(event.data.id)

    if (event.data.ok) {
      pending.resolve(event.data.payload)
    } else {
      pending.reject(new Error(event.data.error))
    }
  })
  active.addEventListener('error', (event) => {
    if (worker === active) sessionUnavailable(event.message)
  })
}

function callWorker<T>(type: string, payload: unknown = {}, submitted?: () => void): Promise<T> {
  const active = worker
  if (!active) return Promise.reject(new Error(loadError.value || 'REPL unavailable'))
  const id = ++workerMessageId
  return new Promise((resolve, reject) => {
    workerPending.set(id, {
      resolve: (value) => resolve(value as T),
      reject,
      submitted
    })
    active.postMessage({ id, type, payload })
  })
}

function wasmUrl(file: string) {
  return new URL(withBase('/wasm/' + file), window.location.href).href
}

// Keep checking off the worker that owns the prompt. A slow check must
// never queue a keystroke, a completion or Enter behind it.
const feedback = shallowRef<Run[]>([])
let checker: Worker | undefined
let previewScope: Promise<unknown> | undefined
let installedScope: unknown

function stopChecker() {
  checker?.terminate()
  checker = undefined
  installedScope = undefined
}

watch([line, status, composing], ([input, state, ime], _, invalidate) => {
  feedback.value = []
  if (state !== 'ready') {
    previewScope = undefined
    installedScope = undefined
  }
  if (state !== 'ready' || ime || !input.trim() || input.trimStart().startsWith(':')) return

  let current = true
  let checking = false
  let progress: ReturnType<typeof setTimeout> | undefined
  function display(message: string) {
    if (!current) return
    const el = terminalEl.value
    const atEnd = el && el.scrollTop + el.clientHeight >= el.scrollHeight - 2
    feedback.value = runs(message)
    void nextTick(() => {
      if (current && atEnd) {
        scrollToEnd()
        if (document.activeElement === entry.value) revealCursor()
      }
    })
  }
  const start = setTimeout(async () => {
    try {
      const scope = await (previewScope ??= callWorker('scope'))
      if (!current || !scope) return
      checker ??= new Worker(new URL('../replWorker.ts', import.meta.url), { type: 'module' })
      const active = checker
      const id = ++workerMessageId
      checking = true
      active.onmessage = ({ data }: MessageEvent<WorkerResponse | { id: number, checking: true }>) => {
        if (!current || !checking || checker !== active || data.id !== id) return
        if ('checking' in data) {
          progress = setTimeout(() => display('Checking…'), 500)
          return
        }
        checking = false
        clearTimeout(progress)
        display(data.ok && typeof data.payload === 'string' ? data.payload : '')
        if (!data.ok) {
          console.error('REPL preview failed', data.error)
          stopChecker()
        }
      }
      active.onerror = (event) => {
        if (checker !== active) return
        stopChecker()
        checking = false
        clearTimeout(progress)
        display('')
        console.error('REPL preview worker failed', event.message)
      }
      // A busy worker is replaced on edit. Its replacement needs a full
      // copy even when the prompt itself still has the same frozen scope.
      const payload = installedScope === scope ? { input } : { wasmJs: wasmUrl('kio_repl_wasm.js'), compiled, scope, input }
      active.postMessage({ id, type: 'preview', payload })
      installedScope = scope
    } catch (error) {
      if (!current) return
      previewScope = undefined
      clearTimeout(progress)
      stopChecker()
      display('')
      console.error('REPL preview failed', error)
    }
  }, 300)
  invalidate(() => {
    current = false
    clearTimeout(start)
    clearTimeout(progress)
    if (checking) stopChecker()
  })
}, { flush: 'sync' })

function echoLine(input: string) {
  const echo = highlighted.value.map(run => run.text).join('') === input
    ? highlighted.value : [{ text: input }]
  const parts: Run[] = [{ text: 'kio> ' }, ...echo]
  transcript.value = [...transcript.value, { id: rowId++, parts, error: false }].slice(-5000)
  line.value = ''
  highlighted.value = []
  cursor = 0
  highlightSeq++
  void nextTick(scrollToEnd)
}

async function executeLine(input: string, interactive = false) {
  const result = await callWorker<ReplResult | null>('eval', { input, interactive }, () => {
    if (interactive) {
      rememberLine(input)
      showingExample.value = false
    }
    echoLine(input)
  })
  if (!result) return null
  if (result.output.trim()) append(result.output, result.is_error)
  return result.keep_running
}

async function submitLine() {
  closeCompletion()
  const editor = entry.value
  if (!editor) return
  const input = line.value
  const { selectionStart, selectionEnd } = editor
  status.value = 'running'
  try {
    const keepRunning = await executeLine(input, true)
    if (keepRunning === null) {
      status.value = 'ready'
      await nextTick()
      if (entry.value !== editor || line.value !== input || composing.value) return
      editor.setSelectionRange(selectionStart, selectionEnd)
      insert('\n')
      return
    }
    if (!keepRunning) {
      status.value = 'closed'
      void nextTick(scrollToEnd)
      return
    }
  } catch (error) {
    if (!worker) return
    append(errorMessage(error), true)
  }
  status.value = 'ready'
  writePrompt()
}

async function openExample(result: ReplInitResponse | ReplSwitchResponse) {
  if (!terminalEl.value || !worker) return
  closeCompletion()
  showingExample.value = false
  activePoc.value = result.activePoc
  transcript.value = []
  writePrompt()
  append(result.banner.output, result.banner.is_error)
  const { module, fn } = examples[result.activePoc]
  const animate = !window.matchMedia('(prefers-reduced-motion: reduce)').matches
  for (const command of [':enter ' + module, listingCommand, ':source ' + fn]) {
    if (animate && !document.hidden) {
      for (const char of command) {
        writePrompt(line.value + char)
        await new Promise(resolve => setTimeout(resolve, 42))
        if (!terminalEl.value || !worker) return
      }
    }
    if (!await executeLine(command)) {
      status.value = 'closed'
      return
    }
    if (!terminalEl.value || !worker) return
    rememberLine(command)
    if (animate && !document.hidden && command === listingCommand) {
      await nextTick()
      scrollToEnd()
      await new Promise(resolve => setTimeout(resolve, 450))
      if (!terminalEl.value || !worker) return
    }
  }
  showingExample.value = true
  status.value = 'ready'
  writePrompt(props.initialInput)
}

function waitForPaint(): Promise<void> {
  return new Promise((resolve) => {
    requestAnimationFrame(() => requestAnimationFrame(resolve))
  })
}

async function focusTerminal() {
  if (!props.autofocus) return
  await nextTick()
  await waitForPaint()
  entry.value?.focus({ preventScroll: true })
}

let collapseTimer: ReturnType<typeof setTimeout> | undefined

function setExpanded(next: boolean) {
  closeCompletion()
  if (collapseTimer !== undefined) {
    clearTimeout(collapseTimer)
    collapseTimer = undefined
  }
  if (next) {
    isExpanded.value = true
    document.body.style.overflow = 'hidden'
    void nextTick().then(() => {
      // Commit the collapsed (opacity 0) state with a forced reflow before fading in,
      // so the enter transition runs for the same duration as the exit — without it the
      // browser can collapse the two style changes and the expand feels instant.
      void panelEl.value?.offsetHeight
      expandVisible.value = true
      revealCursor()
      entry.value?.focus({ preventScroll: true })
    })
  } else {
    expandVisible.value = false
    if (document.activeElement === panelEl.value?.querySelector('.repl-expand')) {
      entry.value?.focus({ preventScroll: true })
    }
    collapseTimer = setTimeout(() => {
      collapseTimer = undefined
      isExpanded.value = false
      document.body.style.overflow = ''
      void waitForPaint().then(() => {
        if (document.activeElement === entry.value) revealCursor()
      })
    }, 180)
  }
}

function toggleExpanded() {
  setExpanded(!isExpanded.value)
}

function inputMethodKey(event: KeyboardEvent) {
  // A conversion key can arrive just before compositionstart or just after compositionend.
  return event.isComposing || composing.value || event.keyCode === 229
}

function onExpandKeydown(event: KeyboardEvent) {
  if (inputMethodKey(event)) return
  if (event.key !== 'Escape') return
  const wasOpen = completionOpen.value || suffix.value !== undefined
  closeCompletion()
  tabLeavesPrompt = event.target === entry.value
  if (wasOpen) {
    event.preventDefault()
    event.stopPropagation()
    return
  }
  if (isExpanded.value) {
    setExpanded(false)
  }
}

onMounted(() => {
  window.addEventListener('keydown', onExpandKeydown, true)
})

onBeforeUnmount(() => {
  window.removeEventListener('keydown', onExpandKeydown, true)
  if (collapseTimer !== undefined) clearTimeout(collapseTimer)
  document.body.style.overflow = ''
})

async function selectPoc(id: string) {
  if (!terminalEl.value || status.value !== 'ready' || id === activePoc.value || switchingPoc.value) return
  closeCompletion()
  switchingPoc.value = id
  status.value = 'loading'
  await nextTick()
  await waitForPaint()
  try {
    const result = await callWorker<ReplSwitchResponse>('switchPoc', { id })
    await openExample(result)
  } catch (error) {
    if (!worker) return
    append(errorMessage(error), true)
    writePrompt()
    status.value = 'ready'
  } finally {
    switchingPoc.value = ''
  }
}

function closeCompletion() {
  completionSeq++
  suffix.value = undefined
  completionOpen.value = false
  completionItems.value = []
  completionIndex.value = 0
}

function moveCompletion(delta: number) {
  const count = completionItems.value.length
  if (count === 0) return
  completionIndex.value = (completionIndex.value + delta + count) % count
  void nextTick(() => {
    completionListEl.value?.querySelector('.repl-completion-item.active')?.scrollIntoView({ block: 'nearest' })
  })
}

// Place the dropdown at the terminal cursor, flipping above when it would
// not fit below. Offsets are relative to the terminal wrapper.
// Use the mirror's actual line boxes, including soft wraps and wide text.
function caretRect() {
  const node = mirror.value
  if (!node) return
  const walker = document.createTreeWalker(node, NodeFilter.SHOW_TEXT)
  let offset = cursor
  for (let part = walker.nextNode(); part; part = walker.nextNode()) {
    const length = part.nodeValue?.length ?? 0
    if (offset < length || (offset === length && cursor === line.value.length)) {
      const range = document.createRange()
      range.setStart(part, offset)
      range.collapse(true)
      const rect = range.getBoundingClientRect()
      if (rect.height && !line.value.slice(0, cursor).endsWith('\n')) return rect
      if (rect.height && offset < length) return rect
      break
    }
    offset -= length
  }
  const box = node.getBoundingClientRect()
  const height = parseFloat(getComputedStyle(node).lineHeight)
  return new DOMRect(box.left, box.bottom - height, 0, height)
}

function positionCompletion() {
  if (!completionOpen.value || !terminalWrapEl.value || !completionListEl.value) return
  const rect = caretRect()
  if (!rect) return
  const bounds = terminalWrapEl.value.getBoundingClientRect()
  if (rect.bottom <= bounds.top || rect.top >= bounds.bottom) {
    closeCompletion()
    return
  }
  const list = completionListEl.value
  completionLeft.value = Math.max(0, Math.min(rect.left - bounds.left, bounds.width - list.offsetWidth))
  completionFlipUp.value = bounds.bottom - rect.bottom < list.offsetHeight && rect.top - bounds.top > bounds.bottom - rect.bottom
  completionTop.value = rect.bottom - bounds.top
  completionBottom.value = bounds.bottom - rect.top
}

function revealCursor() {
  const root = terminalEl.value
  const rect = caretRect()
  if (!root || !rect) return
  const bounds = root.getBoundingClientRect()
  if (rect.bottom > bounds.bottom - 8) root.scrollTop += rect.bottom - bounds.bottom + 8
  else if (rect.top < bounds.top + 8) root.scrollTop += rect.top - bounds.top - 8
  positionCompletion()
}

async function requestCompletion(mode: 'hint' | 'menu') {
  const input = entry.value
  if (status.value !== 'ready' || composing.value || !input || input.selectionStart !== input.selectionEnd) return
  const forLine = input.value
  const forCursor = input.selectionStart
  const pos = textEncoder.encode(forLine.slice(0, forCursor)).length
  closeCompletion()
  const seq = completionSeq
  try {
    const result = await callWorker<CompletionResult>('complete', { input: forLine, pos })
    if (seq !== completionSeq || input.value !== forLine ||
        input.selectionStart !== forCursor || input.selectionEnd !== forCursor ||
        document.activeElement !== input || !result.candidates.length) return
    const edit = replacement(forLine, result.replaceStart, result.replaceEnd)
    if (!edit) return
    if (mode === 'hint') {
      if (forCursor === forLine.length) suffix.value = result.suffix
      return
    }
    // Tab may arrive before the hint reply. Decide against the same
    // input and cursor even when the first worker reply became stale.
    if (result.suffix && forCursor === forLine.length) {
      insert(result.suffix)
      return
    }
    completionItems.value = result.candidates
    completionReplace = { start: edit[0], end: edit[1] }
    completionIndex.value = 0
    completionOpen.value = true
    void nextTick(positionCompletion)
  } catch {
    if (seq === completionSeq) closeCompletion()
  }
}

function trackSelection() {
  const input = entry.value
  if (!input || document.activeElement !== input || status.value !== 'ready') return
  const next = input.selectionDirection === 'backward' ? input.selectionStart : input.selectionEnd
  if (input.selectionStart !== input.selectionEnd) closeCompletion()
  if (cursor === next) return
  closeCompletion()
  cursor = next
  requestHighlight()
  void nextTick(revealCursor)
}

function onEdit() {
  tabLeavesPrompt = false
  const input = entry.value
  if (!input) return
  closeCompletion()
  line.value = input.value
  cursor = input.selectionEnd
  highlighted.value = [{ text: line.value }]
  requestHighlight()
  if (!composing.value && line.value.trim() && input.selectionEnd === line.value.length) {
    void requestCompletion('hint')
  }
  void nextTick(revealCursor)
}

// Keep completions and Ctrl+J in the native undo history where supported.
function insert(text: string) {
  const input = entry.value
  if (!input) return
  if (document.activeElement !== input || !document.execCommand('insertText', false, text)) {
    input.setRangeText(text, input.selectionStart, input.selectionEnd, 'end')
    onEdit()
  }
  closeCompletion()
}

function acceptCompletion(index: number) {
  const item = completionItems.value[index]
  const input = entry.value
  if (!input || !item) return
  input.focus({ preventScroll: true })
  input.setSelectionRange(completionReplace.start, completionReplace.end)
  insert(item.label)
}

function onKey(event: KeyboardEvent) {
  if (inputMethodKey(event)) return
  // Keep the site's search shortcut from intercepting native editing.
  if ((event.ctrlKey || event.metaKey) && event.key === 'k') event.stopPropagation()
  if (tabLeavesPrompt && event.key !== 'Escape') {
    tabLeavesPrompt = false
    if (event.key === 'Tab') return
  }
  if (status.value !== 'ready' || event.altKey || event.metaKey) return
  const input = entry.value
  if (!input || event.shiftKey) return
  if (event.ctrlKey) {
    if (event.key === 'j') {
      event.preventDefault()
      insert('\n')
    }
    return
  }
  if (event.key === 'Enter') {
    event.preventDefault()
    if (completionOpen.value) acceptCompletion(completionIndex.value)
    else void submitLine()
  } else if (event.key === 'Tab') {
    if (input.selectionStart !== input.selectionEnd) return
    event.preventDefault()
    revealCursor()
    if (completionOpen.value) moveCompletion(1)
    else if (suffix.value && input.selectionStart === input.value.length) insert(suffix.value)
    else void requestCompletion('menu')
  } else if (event.key === 'ArrowRight' && suffix.value &&
      input.selectionStart === input.value.length) {
    event.preventDefault()
    insert(suffix.value)
  } else if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
    if (input.selectionStart !== input.selectionEnd) return
    const delta = event.key === 'ArrowUp' ? -1 : 1
    if (completionOpen.value) {
      event.preventDefault()
      moveCompletion(delta)
    } else {
      const rect = caretRect()
      const box = mirror.value?.getBoundingClientRect()
      if (!rect || !box || (delta < 0 ? rect.top - box.top : box.bottom - rect.bottom) > rect.height / 2) return
      event.preventDefault()
      recall(delta)
    }
  } else if (['ArrowLeft','ArrowRight','Home','End'].includes(event.key)) {
    closeCompletion()
  }
}

function clickTerminal(event: MouseEvent) {
  if (status.value !== 'ready' || event.target === entry.value || !window.getSelection()?.isCollapsed) return
  entry.value?.focus({ preventScroll: true })
  revealCursor()
}

function rememberLine(current: string) {
  if (current.trim().length > 0 && current !== history[history.length - 1]) {
    history.push(current)
  }
  historyIndex = history.length
  draft = ''
}

onMounted(async () => {
  try {
    document.addEventListener('selectionchange', trackSelection)
    if (!terminalEl.value) return
    startWorker()
    const init = await callWorker<ReplInitResponse>('init', {
      wasmJs: wasmUrl('kio_repl_wasm.js'),
      wasmBin: wasmUrl('kio_repl_wasm_bg.wasm')
    })
    compiled = init.compiled
    pocs.value = init.pocs
    await openExample(init)
    void focusTerminal()

    resizeObserver = new ResizeObserver(() => {
      if (document.activeElement === entry.value) revealCursor()
      else if (showingExample.value) scrollToEnd()
    })
    resizeObserver.observe(terminalEl.value)
  } catch (error) {
    sessionUnavailable(error)
  }
})

onActivated(() => {
  void focusTerminal()
})

onBeforeUnmount(() => {
  resizeObserver?.disconnect()
  disconnectWorker(new Error('REPL unmounted'))
  document.removeEventListener('selectionchange', trackSelection)
  highlightSeq++
})
</script>

<template>
  <section ref="panelEl" class="repl-panel" :class="{ expanded: isExpanded, visible: expandVisible }" aria-label="Kio browser REPL">
    <div class="repl-panel-head">
      <span class="repl-title">Kio REPL</span>
      <div class="repl-head-right">
        <span class="repl-status" :data-state="status">{{ status }}</span>
        <button
          class="repl-expand"
          type="button"
          :aria-label="isExpanded ? 'Exit full viewport' : 'Expand to full viewport'"
          @click="toggleExpanded"
        >
          <svg v-if="isExpanded" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="M5 16h3v3h2v-5H5v2zm3-8H5v2h5V5H8v3zm6 11h2v-3h3v-2h-5v5zm2-11V5h-2v5h5V8h-3z" /></svg>
          <svg v-else viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="M7 14H5v5h5v-2H7v-3zm-2-4h2V7h3V5H5v5zm12 7h-3v2h5v-5h-2v3zM14 5v2h3v3h2V5h-5z" /></svg>
        </button>
      </div>
    </div>
    <div v-if="loadError" class="repl-fallback">
      <p>Browser REPL unavailable.</p>
      <code>{{ loadError }}</code>
    </div>
    <div ref="terminalWrapEl" class="repl-terminal-wrap">
      <div ref="terminalEl" class="repl-terminal" @click="clickTerminal" @scroll="positionCompletion">
        <div role="log" aria-label="REPL transcript" aria-relevant="additions">
          <div v-for="row in transcript" :key="row.id" class="repl-row" :class="{ 'repl-error': row.error }"><span
            v-for="(part, i) in row.parts" :key="i" :style="part.style"
          >{{ part.text }}</span></div>
        </div>
        <div v-if="status !== 'closed' && !loadError" class="repl-input" :class="{ composing }">
          <span v-if="status !== 'running'" aria-hidden="true" class="repl-lead">kio&gt; </span>
          <div class="repl-edit">
            <div ref="mirror" aria-hidden="true" class="repl-mirror" :data-suffix="suffix"><span
              v-for="(part, i) in highlighted" :key="i" :style="part.style"
            >{{ part.text }}</span></div>
            <textarea
              ref="entry"
              aria-label="Kio input"
              aria-description="Tab for completions. Press Escape, then Tab to move out of the input."
              aria-autocomplete="list"
              :aria-controls="completionOpen ? completionId : undefined"
              :aria-activedescendant="completionOpen ? completionId + '-' + completionIndex : undefined"
              rows="1"
              :value="line"
              :readonly="status !== 'ready'"
              spellcheck="false"
              autocapitalize="off"
              autocomplete="off"
              autocorrect="off"
              @input="onEdit"
              @keydown="onKey"
              @select="trackSelection"
              @keyup="trackSelection"
              @click="trackSelection"
              @blur="tabLeavesPrompt = false; closeCompletion()"
              @compositionstart="composing = true; closeCompletion()"
              @compositionend="composing = false; onEdit()"
            />
          </div>
        </div>
        <div role="status" class="repl-preview"><span
          v-for="(part, i) in feedback" :key="i" :style="part.style"
        >{{ part.text }}</span></div>
      </div>
      <ul
        v-if="completionOpen"
        :id="completionId"
        ref="completionListEl"
        class="repl-completion"
        role="listbox"
        aria-label="Completions"
        :style="completionStyle"
      >
        <li
          v-for="(item, index) in completionItems"
          :key="index"
          class="repl-completion-item"
          :class="{ active: index === completionIndex }"
          :id="completionId + '-' + index"
          role="option"
          :aria-selected="index === completionIndex"
          @mousedown.prevent="acceptCompletion(index)"
        >
          <span class="repl-completion-label">{{ item.label }}</span>
          <span class="repl-completion-kind">{{ item.kind === 'newtype' ? 'type' : item.kind }}</span>
          <span v-if="item.detail" class="repl-completion-detail" :title="item.detail">{{ item.detail }}</span>
        </li>
      </ul>
    </div>
    <div v-if="pocs.length > 1" class="repl-poc-list" aria-label="REPL examples">
      <span class="repl-poc-label">Examples:</span>
      <button
        v-for="poc in pocs"
        :key="poc.id"
        class="repl-poc-button"
        :class="{ active: !switchingPoc && poc.id === activePoc, pending: poc.id === switchingPoc }"
        :aria-pressed="poc.id === activePoc"
        :aria-busy="poc.id === switchingPoc"
        :disabled="status !== 'ready' || Boolean(switchingPoc)"
        type="button"
        @click="selectPoc(poc.id)"
      >
        <span v-if="poc.id === switchingPoc" class="repl-poc-spinner" aria-hidden="true" />
        <span>{{ poc.id }}</span>
      </button>
    </div>
  </section>
</template>
