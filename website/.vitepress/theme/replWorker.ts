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

type ReplInstance = {
  preview_scope(): unknown
  init_banner(): ReplResult
  input_is_complete(input: string): boolean
  eval(input: string): ReplResult
  current_poc(): string
  pocs(): PocInfo[]
  switch_poc(id: string): ReplResult
  complete(input: string, pos: number): CompletionResult
  highlight(input: string, pos: number): string
}

type PreviewInstance = {
  check(input: string, progress: { checking(): void }): string | undefined
  free(): void
}

type WasmModule = {
  default(input: { module_or_path: WebAssembly.Module }): Promise<unknown>
  Preview: new (scope: unknown) => PreviewInstance
  Repl: new () => ReplInstance
}

type WorkerRequest = {
  id: number
  type: 'init' | 'eval' | 'switchPoc' | 'complete' | 'highlight' | 'scope' | 'preview'
  payload: Record<string, unknown>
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

let repl: ReplInstance | undefined
let preview: PreviewInstance | undefined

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

function copyResult(result: ReplResult): ReplResult {
  return {
    output: result.output,
    keep_running: result.keep_running,
    is_error: result.is_error
  }
}

function copyPocs(pocs: PocInfo[]): PocInfo[] {
  return pocs.map((poc) => ({ id: poc.id }))
}

function stringPayload(payload: Record<string, unknown>, key: string): string {
  const value = payload[key]
  if (typeof value !== 'string') {
    throw new Error(`missing ${key}`)
  }
  return value
}

function numberPayload(payload: Record<string, unknown>, key: string): number {
  const value = payload[key]
  if (typeof value !== 'number') {
    throw new Error(`missing ${key}`)
  }
  return value
}

async function compileWasm(url: string): Promise<WebAssembly.Module> {
  const response = await fetch(url)
  if (!response.ok) throw new Error(`REPL download failed (HTTP ${response.status})`)
  if (WebAssembly.compileStreaming && response.headers.get('content-type') === 'application/wasm') {
    return WebAssembly.compileStreaming(response)
  }
  return WebAssembly.compile(await response.arrayBuffer())
}

// Share compiled code across workers. Each worker instantiates it with its
// own memory, so cancelling a check leaves the REPL and its binary intact.
async function loadWasm(payload: Record<string, unknown>, compiled: WebAssembly.Module): Promise<WasmModule> {
  const wasmJs = stringPayload(payload, 'wasmJs')
  const wasm = await import(/* @vite-ignore */ wasmJs) as WasmModule
  await wasm.default({ module_or_path: compiled })
  return wasm
}

async function initRepl(payload: Record<string, unknown>): Promise<ReplInitResponse> {
  const compiled = await compileWasm(stringPayload(payload, 'wasmBin'))
  const wasm = await loadWasm(payload, compiled)
  repl = new wasm.Repl()
  return {
    compiled,
    banner: copyResult(repl.init_banner()),
    pocs: copyPocs(repl.pocs()),
    activePoc: repl.current_poc()
  }
}

function requireRepl(): ReplInstance {
  if (!repl) {
    throw new Error('REPL is not initialized')
  }
  return repl
}

function evalLine(id: number, payload: Record<string, unknown>): ReplResult | null {
  const instance = requireRepl()
  const input = stringPayload(payload, 'input')
  if (payload.interactive && !instance.input_is_complete(input)) return null
  // Echo accepted input before evaluation can occupy this worker.
  self.postMessage({ id, submitted: true })
  return copyResult(instance.eval(input))
}

function completeLine(payload: Record<string, unknown>): CompletionResult {
  const result = requireRepl().complete(stringPayload(payload, 'input'), numberPayload(payload, 'pos'))
  return {
    suffix: result.suffix,
    replaceStart: result.replaceStart,
    replaceEnd: result.replaceEnd,
    candidates: result.candidates.map((candidate) => ({
      label: candidate.label,
      kind: candidate.kind,
      detail: candidate.detail
    }))
  }
}

function switchPoc(payload: Record<string, unknown>): ReplSwitchResponse {
  const instance = requireRepl()
  const banner = copyResult(instance.switch_poc(stringPayload(payload, 'id')))
  return {
    banner,
    activePoc: instance.current_poc()
  }
}

self.addEventListener('message', (event: MessageEvent<WorkerRequest>) => {
  const { id, type, payload } = event.data

  void (async () => {
    try {
      let response: unknown
      if (type === 'init') {
        response = await initRepl(payload)
      } else if (type === 'scope') {
        response = requireRepl().preview_scope()
      } else if (type === 'preview') {
        // Runs in a separate worker, with no access to the interactive REPL.
        if ('scope' in payload) {
          if (!(payload.compiled instanceof WebAssembly.Module)) throw new Error('missing compiled REPL module')
          const wasm = await loadWasm(payload, payload.compiled)
          const next = new wasm.Preview(payload.scope)
          preview?.free()
          preview = next
        }
        if (!preview) throw new Error('missing preview scope')
        response = preview.check(stringPayload(payload, 'input'), {
          checking() { self.postMessage({ id, checking: true }) }
        })
      } else if (type === 'eval') {
        response = evalLine(id, payload)
      } else if (type === 'switchPoc') {
        response = switchPoc(payload)
      } else if (type === 'highlight') {
        response = requireRepl().highlight(stringPayload(payload, 'input'), numberPayload(payload, 'pos'))
      } else if (type === 'complete') {
        response = completeLine(payload)
      } else {
        throw new Error(`unknown REPL worker request: ${type}`)
      }

      self.postMessage({ id, ok: true, payload: response })
    } catch (error) {
      self.postMessage({ id, ok: false, error: errorMessage(error) })
    }
  })()
})

export {}
