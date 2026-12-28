import { createContext, useContext } from 'react'
import { useColorScheme } from 'nitro-ui-renderer'

// Mobile mirror of crates/app/src/theme.rs (GlassTheme): same graphite +
// phosphor-lime identity, same radii/spacing scale. Colors are the desktop
// HSL tokens converted to hex (#RRGGBBAA).
export interface Theme {
  isLight: boolean
  windowTint: string
  surface: string
  surfaceRaised: string
  surfaceSolid: string
  surfaceSunken: string
  borderLight: string
  borderSubtle: string
  textPrimary: string
  textSecondary: string
  textMuted: string
  accent: string
  accentFg: string
  success: string
  warning: string
  danger: string
}

export type ThemeMode = 'dark' | 'light' | 'system'

const DARK: Theme = {
  isLight: false,
  windowTint: '#0b0c0fd1',
  surface: '#101115d9',
  surfaceRaised: '#1c1e24f0',
  surfaceSolid: '#15161aff',
  surfaceSunken: '#0e0f13ff',
  borderLight: '#ffffff1c',
  borderSubtle: '#ffffff11',
  textPrimary: '#ebecefff',
  textSecondary: '#a2a5aeff',
  textMuted: '#7d808cff',
  accent: '#c5eb47ff',
  accentFg: '#181f0aff',
  success: '#4abf98ff',
  warning: '#f3b13fff',
  danger: '#e86a64ff',
}

const LIGHT: Theme = {
  isLight: true,
  windowTint: '#eef0f4b8',
  surface: '#f1f2f6d9',
  surfaceRaised: '#ffffffe6',
  surfaceSolid: '#fcfdfeff',
  surfaceSunken: '#f0f2f5ff',
  borderLight: '#39415e26',
  borderSubtle: '#39415e15',
  textPrimary: '#151923ff',
  textSecondary: '#555a68ff',
  textMuted: '#7b808eff',
  accent: '#52760aff',
  accentFg: '#fafcf3ff',
  success: '#1f7a5cff',
  warning: '#bd6705ff',
  danger: '#c32822ff',
}

/** Opaque (alpha FF) copy for reduced-transparency mode, like GlassTheme::solid. */
function solid(theme: Theme): Theme {
  const opaque = (c: string) => `${c.slice(0, 7)}ff`
  return {
    ...theme,
    windowTint: opaque(theme.windowTint),
    surface: opaque(theme.surface),
    surfaceRaised: opaque(theme.surfaceRaised),
  }
}

export function resolveTheme(mode: ThemeMode, systemDark: boolean, reduceTransparency: boolean): Theme {
  const dark = mode === 'system' ? systemDark : mode === 'dark'
  const theme = dark ? DARK : LIGHT
  return reduceTransparency ? solid(theme) : theme
}

export const ThemeContext = createContext<Theme>(DARK)

export function useTheme(): Theme {
  return useContext(ThemeContext)
}

/** System scheme hook for screens that need to know light vs dark directly. */
export function useSystemDark(): boolean {
  return useColorScheme() !== 'light'
}

export const RADIUS_SM = 6
export const RADIUS_MD = 8
export const RADIUS_LG = 12

/** 4px spacing grid, matching GlassTheme::space_1..space_8. */
export const SPACE = { 1: 4, 2: 8, 3: 12, 4: 16, 5: 20, 6: 24, 8: 32 } as const

/** Type scale in points, matching theme.rs (11, 12, 13, 14, 15, 20, 28). */
export const FS = {
  micro: 11,
  small: 12,
  body: 13,
  prose: 14,
  heading: 15,
  title: 20,
  display: 28,
} as const

export const LINE_HEIGHT = 1.45

/** Read-only markdown checkbox fill, matching desktop `checkbox_fill`. */
export function checkboxFill(isLight: boolean): string {
  return isLight ? '#1479efff' : '#4d9bf5ff'
}

/** Returns `#RRGGBB` at `alpha`, for faint tinted chips and active washes. */
export function opacity(color: string, alpha: number): string {
  const hex = Math.round(Math.max(0, Math.min(1, alpha)) * 255).toString(16).padStart(2, '0')
  return `${color.slice(0, 7)}${hex}`
}

/** Stable colour for a tag or label, matching desktop `label_color` (FNV-1a). */
export function labelColor(label: string, isLight: boolean): string {
  let hash = 0x811c_9dc5
  for (const byte of label.toLowerCase()) {
    hash ^= byte.charCodeAt(0)
    hash = Math.imul(hash, 0x0100_0193) >>> 0
  }
  const h = hash % 360
  const s = 0.62
  const l = isLight ? 0.36 : 0.68
  const c = (1 - Math.abs(2 * l - 1)) * s
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1))
  const m = l - c / 2
  const [r, g, b] = h < 60 ? [c, x, 0] : h < 120 ? [x, c, 0] : h < 180 ? [0, c, x]
    : h < 240 ? [0, x, c] : h < 300 ? [x, 0, c] : [c, 0, x]
  const byte = (v: number) => Math.round((v + m) * 255).toString(16).padStart(2, '0')
  return `#${byte(r)}${byte(g)}${byte(b)}ff`
}
