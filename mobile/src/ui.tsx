import { useMemo, useRef } from 'react'
import type { ReactNode } from 'react'
import {
  ScrollView, ScrollViewContent, TapGestureRecognizer, Text, TextInput, View, useSafeAreaInsets,
} from 'nitro-ui-renderer'
import type { ComponentProps } from 'react'
import type { StyleProps } from 'nitro-ui-renderer'
type LayoutProps = ComponentProps<typeof View>['layout']
import { RADIUS_LG, RADIUS_MD, RADIUS_SM, useTheme } from './theme'
import type { TaskStatus } from './domain'

// Shared primitives (desktop CLAUDE.md: screens compose primitives instead of
// styling raw views). NitroUI has no Button/Pressable component: a tap is a
// TapGestureRecognizer attached to a View, kept stable with useMemo.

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

export function Button({ title, onPress, variant = 'primary', disabled = false }: {
  title: string
  onPress: () => void
  variant?: 'primary' | 'ghost' | 'danger'
  disabled?: boolean
}) {
  const t = useTheme()
  const bg = variant === 'primary' ? t.accent : variant === 'danger' ? t.danger : 'transparent'
  const fg = variant === 'primary' ? t.accentFg : variant === 'danger' ? '#ffffffff' : t.textPrimary
  return (
    <Pressable
      onPress={onPress}
      disabled={disabled}
      layout={{ paddingHorizontal: 16, paddingVertical: 11, alignItems: 'center', borderWidth: variant === 'ghost' ? 1 : 0 }}
      style={{ background: bg, borderColor: variant === 'ghost' ? t.borderLight : 'transparent', cornerRadius: RADIUS_MD }}
    >
      <Text fontSize={15} fontWeight="semibold" color={fg} numberOfLines={1} iosRenderer="core-text">{title}</Text>
    </Pressable>
  )
}

export function Chip({ title, selected = false, onPress }: {
  title: string
  selected?: boolean
  onPress?: () => void
}) {
  const t = useTheme()
  const inner = (
    <View
      layout={{ paddingHorizontal: 10, paddingVertical: 5, borderWidth: 1 }}
      style={{
        background: selected ? t.accent : t.surfaceRaised,
        borderColor: selected ? t.accent : t.borderLight,
        cornerRadius: 999,
      }}
    >
      <Text fontSize={12} fontWeight={selected ? 'semibold' : 'medium'} color={selected ? t.accentFg : t.textSecondary} numberOfLines={1} iosRenderer="core-text">{title}</Text>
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
      layout={{ flexDirection: 'row', gap: 4, padding: 4, borderWidth: 1 }}
      style={{ background: t.surfaceSunken, borderColor: t.borderSubtle, cornerRadius: RADIUS_MD }}
    >
      {options.map((o) => (
        <Pressable
          key={o.value}
          onPress={() => onChange(o.value)}
          layout={{ flex: 1, paddingVertical: 7, alignItems: 'center' }}
          style={{ background: o.value === value ? t.surfaceRaised : 'transparent', cornerRadius: RADIUS_SM }}
        >
          <Text fontSize={13} fontWeight={o.value === value ? 'semibold' : 'regular'} color={o.value === value ? t.textPrimary : t.textSecondary} numberOfLines={1} iosRenderer="core-text">{o.label}</Text>
        </Pressable>
      ))}
    </View>
  )
}

export function Card({ children, layout, style }: { children: ReactNode; layout?: LayoutProps; style?: StyleProps }) {
  const t = useTheme()
  return (
    <View
      layout={{ padding: 14, borderWidth: 1, ...layout }}
      style={{
        background: t.surfaceRaised,
        borderColor: t.borderLight,
        cornerRadius: RADIUS_LG,
        ...style,
      }}
    >
      {children}
    </View>
  )
}

export function Screen({ children, padded = true }: { children: ReactNode; padded?: boolean }) {
  const t = useTheme()
  const insets = useSafeAreaInsets()
  return (
    <View layout={{ flex: 1 }} style={{ background: t.windowTint }}>
      <ScrollView layout={{ flex: 1 }} contentInsetAdjustmentBehavior="never" showsVerticalScrollIndicator={false}>
        <ScrollViewContent
          layout={{
            paddingHorizontal: Math.max(16, insets.left + 8),
            paddingTop: padded ? 12 : 0,
            paddingBottom: insets.bottom + 24,
            gap: 12,
          }}
        >
          {children}
        </ScrollViewContent>
      </ScrollView>
    </View>
  )
}

export function SectionTitle({ title, action }: { title: string; action?: ReactNode }) {
  const t = useTheme()
  return (
    <View layout={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center', marginTop: 8 }}>
      <Text fontSize={13} fontWeight="semibold" color={t.textSecondary} numberOfLines={1} iosRenderer="core-text">{title.toUpperCase()}</Text>
      {action}
    </View>
  )
}

export function EmptyState({ title, body, action }: { title: string; body?: string; action?: ReactNode }) {
  const t = useTheme()
  return (
    <Card>
      <View layout={{ alignItems: 'center', paddingVertical: 12, gap: 6 }}>
        <Text fontSize={16} fontWeight="semibold" color={t.textPrimary} textAlign="center">{title}</Text>
        {body !== undefined && body !== '' && (
          <Text fontSize={14} color={t.textSecondary} textAlign="center">{body}</Text>
        )}
        {action}
      </View>
    </Card>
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
    <View layout={{ gap: 6 }}>
      <Text fontSize={12} fontWeight="semibold" color={t.textSecondary} numberOfLines={1} iosRenderer="core-text">{label.toUpperCase()}</Text>
      <TextInput
        key={`${multiline ? 'm' : 's'}-${defaultValue ?? ''}`}
        defaultValue={defaultValue ?? ''}
        placeholder={placeholder ?? ''}
        multiline={multiline}
        onTextChanged={(change) => onChanged(change.text)}
        layout={{ padding: 12, borderWidth: 1, minHeight: minHeight ?? (multiline ? 120 : 44) }}
        style={{ background: t.surfaceSunken, borderColor: t.borderLight, cornerRadius: RADIUS_MD }}
      />
    </View>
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

export function StatusDot({ status }: { status: TaskStatus }) {
  const t = useTheme()
  return (
    <View
      layout={{ width: 11, height: 11, borderWidth: 1 }}
      style={{ background: status === 'todo' ? 'transparent' : statusColor(status), borderColor: t.borderLight, cornerRadius: 6 }}
    />
  )
}

export function RowDivider() {
  const t = useTheme()
  return <View layout={{ height: 1, marginHorizontal: 14 }} style={{ background: t.borderSubtle }} />
}
