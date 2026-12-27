// Kio returns styled strings. Convert just the supported SGR attributes to
// text spans. No command or user input is interpreted as markup or CSS.
export type Run = { text: string, style?: Record<string, string> }
const terminalColors: Record<number, string> = {
  31: '#f18c91', 32: '#98c379', 33: '#e5c07b',
  34: '#61afef', 35: '#c678dd', 36: '#56b6c2'
}

export function runs(source: string): Run[] {
  const result: Run[] = []
  let offset = 0
  let style: Record<string, string> = {}
  function append(end: number) {
    if (end > offset) result.push({ text: source.slice(offset, end), style: { ...style } })
  }
  for (const match of source.matchAll(/\x1b\[(4:3|58:5:[13]|[0-9;]*)m/g)) {
    append(match.index)
    offset = match.index + match[0].length
    if (match[1] === '4:3') {
      style.textDecorationStyle = 'wavy'
      continue
    }
    if (match[1].startsWith('58:5:')) {
      style.textDecorationColor = terminalColors[30 + Number(match[1].slice(5))]
      continue
    }
    const values = match[1].split(';').map(Number)
    for (let i = 0; i < values.length; i++) {
      const value = values[i]
      if (value === 0) style = {}
      else if (value === 1) style.fontWeight = 'bold'
      else if (value === 2) style.color = 'var(--kio-terminal-muted)'
      else if (value === 3) style.fontStyle = 'italic'
      else if (value === 4) style.textDecorationLine = 'underline'
      else if (value === 7) {
        style.backgroundColor = 'var(--kio-terminal-accent)'
        style.color = 'var(--kio-terminal-bg)'
      } else if (value === 38 && values[i + 1] === 2) {
        const rgb = values.slice(i + 2, i + 5)
        if (rgb.length === 3 && rgb.every(n => n <= 255)) style.color = 'rgb(' + rgb.join(',') + ')'
        i += 4
      } else if (terminalColors[value]) style.color = terminalColors[value]
    }
  }
  append(source.length)
  return result
}

// The browser owns the text, including pasted control characters. A stale
// highlight or a literal SGR sequence must never change the editable line.
export function highlightRuns(line: string, painted: string): Run[] {
  const parts = runs(painted)
  return parts.map(run => run.text).join('') === line ? parts : [{ text: line }]
}

// Source edits use UTF-8 byte positions. Textarea offsets count UTF-16 units.
export function replacement(line: string, start: number, end: number) {
  const bytes = new TextEncoder().encode(line)
  if (start < 0 || start > end || end > bytes.length) return
  const decoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true })
  try {
    return [decoder.decode(bytes.subarray(0, start)).length, decoder.decode(bytes.subarray(0, end)).length] as const
  } catch {
    return
  }
}
