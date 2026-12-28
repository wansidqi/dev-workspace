import { Text, View } from 'nitro-ui-renderer'
import { FS, LINE_HEIGHT, RADIUS_MD, RADIUS_SM, SPACE, checkboxFill, useTheme } from './theme'
import { AppIcon, T } from './ui'

// Small markdown renderer for note previews: headings, paragraphs with
// **bold** / `code` / links, bullets, read-only square checkboxes (matching
// desktop markdown_view.rs), numbered lists, quotes, rules, fenced code and
// tables (last two as preformatted blocks). Editing always shows the source.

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

function Inline({ text, size = FS.prose, color }: { text?: string; size?: number; color?: string }) {
  const t = useTheme()
  return (
    <View layout={{ flexDirection: 'row', flexWrap: 'wrap', alignItems: 'baseline' }}>
      {inlineSegments(text ?? '').map((seg, i) => (
        <Text
          key={i}
          fontSize={size}
          lineHeight={Math.round(size * LINE_HEIGHT)}
          fontWeight={seg.bold ? 'semibold' : 'regular'}
          color={seg.code ? t.accent : (color ?? t.textPrimary)}
          style={seg.code ? { background: t.surfaceSunken, cornerRadius: RADIUS_SM } : undefined}
          layout={seg.code ? { paddingHorizontal: SPACE[1] } : undefined}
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
      layout={{ padding: SPACE[3], borderWidth: 1 }}
      style={{ background: t.surfaceSunken, borderColor: t.borderSubtle, cornerRadius: RADIUS_MD }}
    >
      <T step="small" color={t.textPrimary}>{lines.join('\n')}</T>
    </View>
  )
}

function Checkbox({ done }: { done: boolean }) {
  const t = useTheme()
  const fill = checkboxFill(t.isLight)
  return (
    <View
      layout={{ width: 15, height: 15, alignItems: 'center', justifyContent: 'center', borderWidth: 1 }}
      style={{ background: done ? fill : t.surfaceSunken, borderColor: done ? fill : t.borderLight, cornerRadius: 4 }}
    >
      {done && <AppIcon name="check" size={11} color="#ffffffff" />}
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
      const text = heading[2]
      blocks.push(
        <View key={key++} layout={{ gap: SPACE[2], marginTop: SPACE[2] }}>
          {level === 1 ? <T step="title" weight="semibold" color={t.textPrimary}>{text}</T>
            : level === 2 ? <T step="heading" weight="semibold" color={t.textPrimary}>{text}</T>
            : <T step="prose" weight="semibold" color={t.textPrimary}>{text}</T>}
          {level <= 2 && <View layout={{ height: 1 }} style={{ background: t.borderLight }} />}
        </View>,
      )
      i++
      continue
    }

    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      blocks.push(<View key={key++} layout={{ height: 1, marginVertical: SPACE[1] }} style={{ background: t.borderLight }} />)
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
        <View key={key++} layout={{ flexDirection: 'row', gap: SPACE[3] }}>
          <View layout={{ width: 2 }} style={{ background: t.accent }} />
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
      const items: { marker: string; text: string; done: boolean; kind: 'check' | 'bullet' | 'number' }[] = []
      while (i < lines.length) {
        const l = lines[i].trim()
        const c = /^[-*]\s+\[([ xX])\]\s+(.*)$/.exec(l)
        const b = /^[-*+]\s+(.*)$/.exec(l)
        const n = /^(\d+[.)])\s+(.*)$/.exec(l)
        if (c !== null) items.push({ marker: '', text: c[2], done: c[1] !== ' ', kind: 'check' })
        else if (b !== null) items.push({ marker: '', text: b[1], done: false, kind: 'bullet' })
        else if (n !== null) items.push({ marker: n[1], text: n[2], done: false, kind: 'number' })
        else break
        i++
      }
      blocks.push(
        <View key={key++} layout={{ gap: SPACE[2] }}>
          {items.map((item, idx) => (
            <View key={idx} layout={{ flexDirection: 'row', gap: SPACE[2], alignItems: 'flex-start' }}>
              {item.kind === 'check' ? <Checkbox done={item.done} />
                : item.kind === 'bullet' ? (
                  <View layout={{ width: 15, height: 15, alignItems: 'center', justifyContent: 'center' }}>
                    <View layout={{ width: 5, height: 5 }} style={{ background: t.textSecondary, cornerRadius: 3 }} />
                  </View>
                ) : <T step="prose" color={t.textSecondary}>{item.marker}</T>}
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
    return <T step="prose" color={t.textMuted}>Nothing here yet. Switch to Edit and write something.</T>
  }
  return <View layout={{ gap: SPACE[3] }}>{blocks}</View>
}
