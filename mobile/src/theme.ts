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
