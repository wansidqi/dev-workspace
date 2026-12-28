import { useMemo, useRef } from 'react'
import type { ReactNode } from 'react'
import { Platform } from 'nitro-ui-core'
import {
  Image, ScrollView, ScrollViewContent, TapGestureRecognizer, Text, TextInput, View, useSafeAreaInsets,
} from 'nitro-ui-renderer'
import type { ComponentProps } from 'react'
import type { StyleProps } from 'nitro-ui-renderer'
type LayoutProps = ComponentProps<typeof View>['layout']
import {
  FS, LINE_HEIGHT, RADIUS_LG, RADIUS_MD, RADIUS_SM, SPACE, labelColor, opacity, useTheme,
} from './theme'
import type { TaskStatus } from './domain'

// Shared primitives mirroring the desktop ui.rs: flat rows on hairlines, cards
// for forms and reading surfaces, one accent for selection and primary actions.
// NitroUI has no Button/Pressable component: a tap is a TapGestureRecognizer
// attached to a View, kept stable with useMemo.

export function useTap(onTap: () => void, enabled = true) {
  const ref = useRef(onTap)
  ref.current = onTap
  const enabledRef = useRef(enabled)
  enabledRef.current = enabled
  return useMemo(() => {
    const gesture = new TapGestureRecognizer()
    gesture.onTap = () => { if (enabledRef.current) ref.current() }
    return [gesture]
  }, [])
}

interface PressableProps {
  onPress: () => void
  children: ReactNode
  layout?: LayoutProps
  style?: StyleProps
  disabled?: boolean
}

export function Pressable({ onPress, children, layout, style, disabled = false }: PressableProps) {
  const tap = useTap(onPress, !disabled)
  return (
    <View layout={layout} style={disabled ? { ...style, opacity: 0.45 } : style} gestureRecognizers={tap}>
      {children}
    </View>
  )
}

export type TypeStep = 'micro' | 'small' | 'body' | 'prose' | 'heading' | 'title' | 'display'
export type TypeWeight = 'regular' | 'medium' | 'semibold' | 'bold'

/** Semantic text matching the desktop TypeScale (theme.rs), no raw sizes in views. */
export function T({ step = 'body', weight, color, lines, align, children }: {
  step?: TypeStep
  weight?: TypeWeight
  color?: string
  lines?: number
  align?: 'start' | 'center' | 'end'
  children: string
}) {
  const t = useTheme()
  const defaultWeight: TypeWeight = step === 'heading' || step === 'title' || step === 'display' ? 'semibold' : 'regular'
  return (
    <Text
      fontSize={FS[step]}
      fontWeight={weight ?? defaultWeight}
      color={color ?? t.textPrimary}
      lineHeight={Math.round(FS[step] * LINE_HEIGHT)}
      numberOfLines={lines ?? 0}
      textAlign={align}
    >
      {children}
    </Text>
  )
}

/** Uppercase micro label (11px, muted) that titles a section or input group. */
export function Label({ title, color }: { title: string; color?: string }) {
  const t = useTheme()
  return <T step="micro" weight="semibold" color={color ?? t.textMuted} lines={1}>{title.toUpperCase()}</T>
}

export type IconName =
  | 'folder' | 'checklist' | 'search' | 'lock' | 'settings'
  | 'chevron_right' | 'chevron_down' | 'check' | 'alert' | 'info'
  | 'status_todo' | 'status_in_progress' | 'status_done' | 'status_blocked'
  | 'subtask' | 'edit' | 'plus' | 'delete' | 'shield'

/** One line-icon set: SF Symbols on iOS, Material Symbols on Android. Literal
 * sources are required so the bundler plugin packages only the icons used. */
export function AppIcon({ name, size = 18, color }: { name: IconName; size?: number; color?: string }) {
  const t = useTheme()
  const tint = color ?? t.textSecondary
  const source: ComponentProps<typeof Image>['image'] = (() => {
    switch (name) {
      case 'folder': return Platform.select({ ios: { sfSymbol: 'folder' }, android: { materialSymbol: 'folder' } })
      case 'checklist': return Platform.select({ ios: { sfSymbol: 'checklist' }, android: { materialSymbol: 'checklist' } })
      case 'search': return Platform.select({ ios: { sfSymbol: 'magnifyingglass' }, android: { materialSymbol: 'search' } })
      case 'lock': return Platform.select({ ios: { sfSymbol: 'lock' }, android: { materialSymbol: 'lock' } })
      case 'settings': return Platform.select({ ios: { sfSymbol: 'gearshape' }, android: { materialSymbol: 'settings' } })
      case 'chevron_right': return Platform.select({ ios: { sfSymbol: 'chevron.right' }, android: { materialSymbol: 'chevron_right' } })
      case 'chevron_down': return Platform.select({ ios: { sfSymbol: 'chevron.down' }, android: { materialSymbol: 'keyboard_arrow_down' } })
      case 'check': return Platform.select({ ios: { sfSymbol: 'checkmark' }, android: { materialSymbol: 'check' } })
      case 'alert': return Platform.select({ ios: { sfSymbol: 'exclamationmark.triangle' }, android: { materialSymbol: 'warning' } })
      case 'info': return Platform.select({ ios: { sfSymbol: 'info.circle' }, android: { materialSymbol: 'info' } })
      case 'status_todo': return Platform.select({ ios: { sfSymbol: 'circle.dashed' }, android: { materialSymbol: 'radio_button_unchecked' } })
      case 'status_in_progress': return Platform.select({ ios: { sfSymbol: 'clock' }, android: { materialSymbol: 'pending' } })
      case 'status_done': return Platform.select({ ios: { sfSymbol: 'checkmark.circle' }, android: { materialSymbol: 'check_circle' } })
      case 'status_blocked': return Platform.select({ ios: { sfSymbol: 'exclamationmark.triangle' }, android: { materialSymbol: 'warning' } })
      case 'subtask': return Platform.select({ ios: { sfSymbol: 'arrow.turn.down.right' }, android: { materialSymbol: 'subdirectory_arrow_right' } })
      case 'edit': return Platform.select({ ios: { sfSymbol: 'pencil' }, android: { materialSymbol: 'edit' } })
      case 'plus': return Platform.select({ ios: { sfSymbol: 'plus' }, android: { materialSymbol: 'add' } })
      case 'delete': return Platform.select({ ios: { sfSymbol: 'trash' }, android: { materialSymbol: 'delete' } })
      case 'shield': return Platform.select({ ios: { sfSymbol: 'lock.shield' }, android: { materialSymbol: 'shield' } })
    }
  })()
  return (
    <Image image={source} resizeMode="contain" layout={{ width: size, height: size }} style={{ tintColor: tint }} />
  )
}

export function Button({ title, onPress, variant = 'primary', disabled = false, layout }: {
  title: string
  onPress: () => void
  variant?: 'primary' | 'secondary' | 'ghost' | 'danger'
  disabled?: boolean
  layout?: LayoutProps
}) {
  const t = useTheme()
  const bg = variant === 'primary' ? t.accent : variant === 'secondary' ? t.surfaceRaised : 'transparent'
  const fg = variant === 'primary' ? t.accentFg : variant === 'danger' ? t.danger
    : variant === 'secondary' ? t.textPrimary : t.textSecondary
  const border = variant === 'secondary' ? t.borderLight : 'transparent'
  return (
    <Pressable
      onPress={onPress}
      disabled={disabled}
      layout={{ paddingHorizontal: SPACE[4], paddingVertical: SPACE[3], minHeight: 44, alignItems: 'center', justifyContent: 'center', borderWidth: variant === 'secondary' ? 1 : 0, ...layout }}
      style={{ background: bg, borderColor: border, cornerRadius: RADIUS_SM }}
    >
      <T step="prose" weight="semibold" color={fg} lines={1}>{title}</T>
    </Pressable>
  )
}

export function Chip({ title, selected = false, onPress, tone = 'neutral', color }: {
  title: string
  selected?: boolean
  onPress?: () => void
  tone?: 'neutral' | 'accent' | 'success' | 'warning' | 'danger' | 'tag'
  /** Explicit tint for tag chips, matching desktop `label_color`. */
  color?: string
}) {
  const t = useTheme()
  const tint = color ?? (tone === 'tag' ? labelColor(title.replace(/^#/, ''), t.isLight)
    : tone === 'accent' ? t.accent
    : tone === 'success' ? t.success
    : tone === 'warning' ? t.warning
    : tone === 'danger' ? t.danger
    : t.textSecondary)
  const inner = (
    <View
      layout={{ paddingHorizontal: SPACE[2], paddingVertical: 5, minHeight: 30, justifyContent: 'center' }}
      style={{
        background: selected ? t.accent : opacity(tint, 0.14),
        cornerRadius: RADIUS_SM,
      }}
    >
      <T step="small" weight={selected || tone !== 'neutral' ? 'semibold' : 'medium'} color={selected ? t.accentFg : tint} lines={1}>{title}</T>
    </View>
  )
  if (onPress === undefined) return inner
  return <Pressable onPress={onPress}>{inner}</Pressable>
}

export function Segmented<T extends string>({ options, value, onChange }: {
  options: readonly { value: T; label: string }[]
  value: T
  onChange: (value: T) => void
}) {
  const t = useTheme()
  return (
    <View
      layout={{ flexDirection: 'row', gap: SPACE[1], padding: SPACE[1], borderWidth: 1 }}
      style={{ background: t.surfaceSunken, borderColor: t.borderSubtle, cornerRadius: RADIUS_MD }}
    >
      {options.map((o) => (
        <Pressable
          key={o.value}
          onPress={() => onChange(o.value)}
          layout={{ flex: 1, minHeight: 40, paddingHorizontal: SPACE[2], alignItems: 'center', justifyContent: 'center' }}
          style={{ background: o.value === value ? t.surfaceRaised : 'transparent', cornerRadius: RADIUS_SM }}
        >
          <T step="small" weight={o.value === value ? 'semibold' : 'medium'} color={o.value === value ? t.textPrimary : t.textSecondary} lines={1}>{o.label}</T>
        </Pressable>
      ))}
    </View>
  )
}

/** Cards are for grouped forms, notices and reading surfaces — not list rows. */
export function Card({ children, layout, style, variant = 'raised' }: {
  children: ReactNode
  layout?: LayoutProps
  style?: StyleProps
  variant?: 'raised' | 'solid' | 'sunken'
}) {
  const t = useTheme()
  const bg = variant === 'solid' ? t.surfaceSolid : variant === 'sunken' ? t.surfaceSunken : t.surfaceRaised
  return (
    <View
      layout={{ padding: SPACE[4], borderWidth: 1, ...layout }}
      style={{
        background: bg,
        borderColor: t.borderLight,
        cornerRadius: RADIUS_LG,
        ...style,
      }}
    >
      {children}
    </View>
  )
}

/** A flat container for repeated rows on hairlines (desktop: lists are flat rows). */
export function ListGroup({ children, solid = false, layout }: {
  children: ReactNode
  solid?: boolean
  layout?: LayoutProps
}) {
  const t = useTheme()
  return (
    <View
      layout={{ borderWidth: 1, overflow: 'hidden', ...layout }}
      style={{
        background: solid ? t.surfaceSolid : t.surfaceRaised,
        borderColor: t.borderSubtle,
        cornerRadius: RADIUS_LG,
      }}
    >
      {children}
    </View>
  )
}

export function ListRow({ children, onPress, last = false, indent = 0 }: {
  children: ReactNode
  onPress?: () => void
  last?: boolean
  indent?: number
}) {
  const t = useTheme()
  const inner = (
    <View layout={{ paddingHorizontal: SPACE[4], paddingVertical: SPACE[3], minHeight: 46, justifyContent: 'center', marginLeft: indent }}>
      {children}
    </View>
  )
  return (
    <View>
      {onPress !== undefined ? <Pressable onPress={onPress}>{inner}</Pressable> : inner}
      {!last && <View layout={{ height: 1, marginLeft: indent + SPACE[4] }} style={{ background: t.borderSubtle }} />}
    </View>
  )
}

export function Screen({ children, padded = true, opaque = false, gap = SPACE[3] }: {
  children: ReactNode
  padded?: boolean
  /** Reading and secret screens use an opaque canvas, like desktop content areas. */
  opaque?: boolean
  gap?: number
}) {
  const t = useTheme()
  const insets = useSafeAreaInsets()
  return (
    <View layout={{ flex: 1 }} style={{ background: opaque ? t.surfaceSolid : t.windowTint }}>
      <ScrollView layout={{ flex: 1 }} contentInsetAdjustmentBehavior="never" showsVerticalScrollIndicator={false}>
        <ScrollViewContent
          layout={{
            paddingHorizontal: Math.max(SPACE[4], insets.left + SPACE[2]),
            paddingRight: Math.max(SPACE[4], insets.right + SPACE[2]),
            paddingTop: padded ? SPACE[3] : 0,
            paddingBottom: insets.bottom + SPACE[6],
            gap,
          }}
        >
          {children}
        </ScrollViewContent>
      </ScrollView>
    </View>
  )
}

/** Desktop-style view header: title, optional subtitle and actions over a hairline. */
export function PageHeader({ title, subtitle, subtitleColor, actions, bare = false }: {
  title: string
  subtitle?: string
  subtitleColor?: string
  actions?: ReactNode
  /** Use inside a Screen: adds top breathing room instead of the in-app bar. */
  bare?: boolean
}) {
  const t = useTheme()
  return (
    <View>
      <View layout={{ flexDirection: 'row', alignItems: 'center', gap: SPACE[3], paddingTop: bare ? SPACE[2] : 0, paddingBottom: SPACE[3] }}>
        <View layout={{ flex: 1, gap: SPACE[1] }}>
          <T step="title" color={t.textPrimary} lines={2}>{title}</T>
          {subtitle !== undefined && <T step="small" color={subtitleColor ?? t.textSecondary} lines={2}>{subtitle}</T>}
        </View>
        {actions}
      </View>
      <View layout={{ height: 1 }} style={{ background: t.borderSubtle }} />
    </View>
  )
}

export function SectionTitle({ title, action, first = false }: { title: string; action?: ReactNode; first?: boolean }) {
  return (
    <View layout={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center', marginTop: first ? 0 : SPACE[4], marginBottom: SPACE[2] }}>
      <Label title={title} />
      {action}
    </View>
  )
}

/** Proximity before containers: a micro label and its content as one rhythm unit. */
export function Section({ title, action, children, first = false }: {
  title: string
  action?: ReactNode
  children: ReactNode
  first?: boolean
}) {
  return (
    <View layout={{ marginTop: first ? 0 : SPACE[4], gap: SPACE[2] }}>
      <View layout={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
        <Label title={title} />
        {action}
      </View>
      {children}
    </View>
  )
}

export function EmptyState({ title, body, action, icon = 'folder' }: {
  title: string
  body?: string
  action?: ReactNode
  icon?: IconName
}) {
  const t = useTheme()
  return (
    <View layout={{ alignItems: 'center', paddingVertical: SPACE[8], paddingHorizontal: SPACE[4], gap: SPACE[2] }}>
      <View
        layout={{ width: 40, height: 40, alignItems: 'center', justifyContent: 'center', borderWidth: 1, marginBottom: SPACE[1] }}
        style={{ background: t.surfaceSunken, borderColor: t.borderSubtle, cornerRadius: RADIUS_MD }}
      >
        <AppIcon name={icon} size={20} color={t.textSecondary} />
      </View>
      <T step="heading" align="center">{title}</T>
      {body !== undefined && body !== '' && <T step="body" color={t.textSecondary} align="center">{body}</T>}
      {action !== undefined && <View layout={{ marginTop: SPACE[2] }}>{action}</View>}
    </View>
  )
}

export function Notice({ message, tone = 'info' }: {
  message: string
  tone?: 'info' | 'success' | 'warning' | 'danger'
}) {
  const t = useTheme()
  const color = tone === 'danger' ? t.danger : tone === 'warning' ? t.warning
    : tone === 'success' ? t.success : t.textSecondary
  const icon: IconName = tone === 'danger' || tone === 'warning' ? 'alert' : tone === 'success' ? 'check' : 'info'
  return (
    <View layout={{ flexDirection: 'row', alignItems: 'flex-start', gap: SPACE[2] }}>
      <View layout={{ paddingTop: 2 }}>
        <AppIcon name={icon} size={15} color={color} />
      </View>
      <View layout={{ flex: 1 }}>
        <T step="small" color={color}>{message}</T>
      </View>
    </View>
  )
}

export function TextField({ label, placeholder, defaultValue, multiline = false, onChanged, minHeight }: {
  label: string
  placeholder?: string
  defaultValue?: string
  multiline?: boolean
  onChanged: (text: string) => void
  minHeight?: number
}) {
  const t = useTheme()
  return (
    <View layout={{ gap: SPACE[2] }}>
      <Label title={label} />
      <TextInput
        key={`${multiline ? 'm' : 's'}-${defaultValue ?? ''}`}
        defaultValue={defaultValue ?? ''}
        placeholder={placeholder ?? ''}
        multiline={multiline}
        onTextChanged={(change) => onChanged(change.text)}
        layout={{ padding: SPACE[3], borderWidth: 1, minHeight: minHeight ?? (multiline ? 140 : 44) }}
        style={{ background: t.surfaceSunken, borderColor: t.borderLight, cornerRadius: RADIUS_MD }}
      />
    </View>
  )
}

/** Desktop-style on/off switch; keeps a 44pt touch target around the track. */
export function Switch({ on, onPress }: { on: boolean; onPress: () => void }) {
  const t = useTheme()
  return (
    <Pressable onPress={onPress} layout={{ minWidth: 48, minHeight: 44, alignItems: 'flex-end', justifyContent: 'center' }}>
      <View
        layout={{ width: 38, height: 22, padding: 2, justifyContent: 'center', borderWidth: 1 }}
        style={{
          background: on ? t.accent : t.surfaceSunken,
          borderColor: on ? t.accent : t.borderLight,
          cornerRadius: 999,
        }}
      >
        <View
          layout={{ width: 16, height: 16, marginLeft: on ? 18 : 0 }}
          style={{ background: on ? t.accentFg : t.textSecondary, cornerRadius: 999 }}
        />
      </View>
    </Pressable>
  )
}

export function statusColor(status: TaskStatus): string {
  const t = useTheme()
  switch (status) {
    case 'todo': return t.textMuted
    case 'in_progress': return t.accent
    case 'blocked': return t.warning
    case 'done': return t.success
  }
}

export function statusIcon(status: TaskStatus): IconName {
  switch (status) {
    case 'todo': return 'status_todo'
    case 'in_progress': return 'status_in_progress'
    case 'blocked': return 'status_blocked'
    case 'done': return 'status_done'
  }
}

/** Status is always a shape as well as a colour (desktop status_style). */
export function StatusDot({ status }: { status: TaskStatus }) {
  return <AppIcon name={statusIcon(status)} size={17} color={statusColor(status)} />
}

/** A ≥44pt status toggle around the 17px status icon. */
export function StatusButton({ status, onCycle }: { status: TaskStatus; onCycle: () => void }) {
  return (
    <Pressable onPress={onCycle} layout={{ width: 36, height: 36, alignItems: 'center', justifyContent: 'center' }}>
      <StatusDot status={status} />
    </Pressable>
  )
}

export function RowDivider({ indent = 0 }: { indent?: number }) {
  const t = useTheme()
  return <View layout={{ height: 1, marginLeft: indent + SPACE[4] }} style={{ background: t.borderSubtle }} />
}
