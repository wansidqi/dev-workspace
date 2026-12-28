import { Text, View } from 'nitro-ui-renderer'
import { GoogleSignIn } from 'nitro-google-signin'
import { useStore } from '../store'
import { useTheme } from '../theme'
import type { ThemeMode } from '../theme'
import { Button, Card, Chip, Screen, SectionTitle, Segmented } from '../ui'

export function SettingsScreen() {
  const { state, actions } = useStore()
  const t = useTheme()
  const { settings } = state

  const signOut = () => {
    // Forget the account in the system picker too (best effort; unsupported
    // platforms simply skip this).
    GoogleSignIn.signOut().catch(() => undefined)
    void actions.signOut()
  }

  return (
    <Screen>
      <Text fontSize={28} fontWeight="bold" color={t.textPrimary}>Settings</Text>

      <SectionTitle title="Server & sign-in" />
      <Card>
        <View layout={{ gap: 12 }}>
          <Text fontSize={13} color={t.textSecondary}>
            {`Signed in at ${settings.baseUrl}. Changes are sent to the server and the workspace is cached for offline reading.`}
          </Text>
          <Text fontSize={13} color={t.success}>This device has its own revocable session.</Text>
          <View layout={{ flexDirection: 'row', gap: 8 }}>
            <Button title="Sign out" variant="ghost" onPress={signOut} />
          </View>
          {state.syncError !== null && <Text fontSize={13} color={t.danger}>{state.syncError}</Text>}
        </View>
      </Card>

      <SectionTitle title="Appearance" />
      <Card>
        <View layout={{ gap: 14 }}>
          <View layout={{ gap: 6 }}>
            <Text fontSize={12} fontWeight="semibold" color={t.textSecondary} numberOfLines={1} iosRenderer="core-text">THEME</Text>
            <Segmented
              options={[
                { value: 'dark' as ThemeMode, label: 'Dark' },
                { value: 'light' as ThemeMode, label: 'Light' },
                { value: 'system' as ThemeMode, label: 'System' },
              ]}
              value={settings.themeMode}
              onChange={actions.setThemeMode}
            />
          </View>
          <View layout={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
            <Text fontSize={14} color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">Reduce transparency</Text>
            <Chip
              title={settings.reduceTransparency ? 'On' : 'Off'}
              selected={settings.reduceTransparency}
              onPress={() => actions.setReduceTransparency(!settings.reduceTransparency)}
            />
          </View>
          <Text fontSize={12} color={t.textMuted}>Same graphite + phosphor-lime tokens as the desktop app.</Text>
        </View>
      </Card>

      <SectionTitle title="Data on this device" />
      <Card>
        <View layout={{ gap: 10 }}>
          <Text fontSize={13} color={t.textSecondary}>
            {`Showing server data from ${settings.baseUrl}, cached on this device for offline reading. Signing out clears the cache.`}
          </Text>
        </View>
      </Card>

      <SectionTitle title="About" />
      <Card>
        <View layout={{ gap: 6 }}>
          <Text fontSize={14} fontWeight="semibold" color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">DevSpace Mobile 0.1.0</Text>
          <Text fontSize={13} color={t.textSecondary}>
            Built with NitroUI (React + TypeScript rendering native iOS/Android views). The desktop app
            remains the full workspace: git operations, terminal, run commands, IDE launch and credential
            editing need your machine's repos and tools, so they stay there by design.
          </Text>
        </View>
      </Card>
    </Screen>
  )
}
