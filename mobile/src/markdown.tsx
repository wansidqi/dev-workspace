import { Text, View } from 'nitro-ui-renderer'
import { useTheme } from './theme'
import { RADIUS_MD } from './theme'

// Small markdown renderer for note previews: headings, paragraphs with
// **bold** / `code` / links, bullets, square-checkbox checklists (matching
// desktop), numbered lists, quotes, rules, fenced code and tables (last two
// as preformatted blocks). Editing always shows the source, like desktop.

type Segment = { text: string; bold: boolean; code: boolean }

function inlineSegments(text: string): Segment[] {
  const segments: Segment[] = []
  const pattern = /(\*\*[^*]+\*\*|`[^`]+`|\[[^\]]+\]\([^)]+\))/g
  let last = 0
  let match: RegExpExecArray | null
  const push = (raw: string, bold: boolean, code: boolean) => {
    if (raw !== '') segments.push({ text: raw, bold, code })
  }
  while ((match = pattern.exec(text)) !== null) {
    push(text.slice(last, match.index), false, false)
    const token = match[0]
    if (token.startsWith('**')) push(token.slice(2, -2), true, false)
    else if (token.startsWith('`')) push(token.slice(1, -1), false, true)
    else {
      const label = /\[([^\]]+)\]/.exec(token)
      push(label !== null ? label[1] : token, false, false)
    }
    last = match.index + token.length
  }
  push(text.slice(last), false, false)
  return segments.length > 0 ? segments : [{ text: '', bold: false, code: false }]
}

function Inline({ text, fontSize = 15, color }: { text: string; fontSize?: number; color?: string }) {
  const t = useTheme()
  return (
    <View layout={{ flexDirection: 'row', flexWrap: 'wrap', alignItems: 'baseline' }}>
      {inlineSegments(text).map((seg, i) => (
        <Text
          key={i}
          fontSize={fontSize}
          fontWeight={seg.bold ? 'semibold' : 'regular'}
          color={seg.code ? t.accent : (color ?? t.textPrimary)}
          style={seg.code ? { background: t.surfaceSunken, cornerRadius: 4 } : undefined}
          layout={seg.code ? { paddingHorizontal: 4 } : undefined}
        >
          {seg.text}
        </Text>
      ))}
    </View>
  )
}

function CodeBlock({ lines }: { lines: string[] }) {
  const t = useTheme()
  return (
    <View
      layout={{ padding: 12, borderWidth: 1 }}
      style={{ background: t.surfaceSunken, borderColor: t.borderSubtle, cornerRadius: RADIUS_MD }}
    >
      <Text fontSize={13} color={t.textPrimary}>{lines.join('\n')}</Text>
    </View>
  )
}

export function MarkdownPreview({ body }: { body: string }) {
  const t = useTheme()
  const lines = body.replace(/\r\n/g, '\n').split('\n')
  const blocks: React.ReactNode[] = []
  let i = 0
  let key = 0

  const flushParagraph = (start: number, end: number) => {
    const text = lines.slice(start, end).join(' ').trim()
    if (text !== '') {
      blocks.push(<Inline key={key++} text={text} />)
    }
  }

  while (i < lines.length) {
    const line = lines[i]
    const trimmed = line.trim()

    if (trimmed.startsWith('```')) {
      const code: string[] = []
      i++
      while (i < lines.length && !lines[i].trim().startsWith('```')) {
        code.push(lines[i])
        i++
      }
      i++
      blocks.push(<CodeBlock key={key++} lines={code} />)
      continue
    }

    if (trimmed === '') { i++; continue }

    const heading = /^(#{1,6})\s+(.*)$/.exec(trimmed)
    if (heading !== null) {
      const level = heading[1].length
      const size = level === 1 ? 24 : level === 2 ? 20 : level === 3 ? 17 : 15
      blocks.push(
        <View key={key++} layout={{ gap: 6, marginTop: 6 }}>
          <Text fontSize={size} fontWeight="semibold" color={t.textPrimary}>{heading[2]}</Text>
          {level <= 2 && <View layout={{ height: 1 }} style={{ background: t.borderLight }} />}
        </View>,
      )
      i++
      continue
    }

    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      blocks.push(<View key={key++} layout={{ height: 1, marginVertical: 4 }} style={{ background: t.borderLight }} />)
      i++
      continue
    }

    if (trimmed.startsWith('|')) {
      const rows: string[] = []
      while (i < lines.length && lines[i].trim().startsWith('|')) {
        const cells = lines[i].trim().replace(/^\||\|$/g, '').split('|').map((c) => c.trim())
        if (!cells.every((c) => /^:?-{2,}:?$/.test(c))) rows.push(cells.join('   '))
        i++
      }
      blocks.push(<CodeBlock key={key++} lines={rows} />)
      continue
    }

    if (trimmed.startsWith('>')) {
      const quote: string[] = []
      while (i < lines.length && lines[i].trim().startsWith('>')) {
        quote.push(lines[i].trim().replace(/^>\s?/, ''))
        i++
      }
      blocks.push(
        <View key={key++} layout={{ flexDirection: 'row', gap: 12 }}>
          <View layout={{ width: 3 }} style={{ background: t.accent }} />
          <View layout={{ flex: 1 }}>
            <Inline text={quote.join(' ')} color={t.textSecondary} />
          </View>
        </View>,
      )
      continue
    }

    const checklist = /^[-*]\s+\[([ xX])\]\s+(.*)$/.exec(trimmed)
    const bullet = /^[-*+]\s+(.*)$/.exec(trimmed)
    const numbered = /^\d+[.)]\s+(.*)$/.exec(trimmed)
    if (checklist !== null || bullet !== null || numbered !== null) {
      const items: { marker: string; text: string; done: boolean }[] = []
      while (i < lines.length) {
        const l = lines[i].trim()
        const c = /^[-*]\s+\[([ xX])\]\s+(.*)$/.exec(l)
        const b = /^[-*+]\s+(.*)$/.exec(l)
        const n = /^(\d+[.)])\s+(.*)$/.exec(l)
        if (c !== null) items.push({ marker: c[1] === ' ' ? '☐' : '☑', text: c[2], done: c[1] !== ' ' })
        else if (b !== null) items.push({ marker: '•', text: b[1], done: false })
        else if (n !== null) items.push({ marker: n[1], text: n[2], done: false })
        else break
        i++
      }
      blocks.push(
        <View key={key++} layout={{ gap: 5 }}>
          {items.map((item, idx) => (
            <View key={idx} layout={{ flexDirection: 'row', gap: 8, alignItems: 'flex-start' }}>
              <Text fontSize={15} color={item.done ? t.success : t.textSecondary}>{item.marker}</Text>
              <View layout={{ flex: 1 }}>
                <Inline text={item.text} color={item.done ? t.textSecondary : t.textPrimary} />
              </View>
            </View>
          ))}
        </View>,
      )
      continue
    }

    const start = i
    while (i < lines.length && lines[i].trim() !== '' && !/^(#{1,6}\s|```|[-*+]\s|\d+[.)]\s|>\s?|\|)/.test(lines[i].trim())) {
      i++
    }
    flushParagraph(start, i)
  }

  if (blocks.length === 0) {
    return <Text fontSize={15} color={t.textMuted}>Nothing here yet. Switch to Edit and write something.</Text>
  }
  return <View layout={{ gap: 10 }}>{blocks}</View>
}
