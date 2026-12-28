import { View } from 'nitro-ui-renderer'
import { GoogleSignIn } from 'nitro-google-signin'
import { useStore } from '../store'
import { SPACE, useTheme } from '../theme'
import type { ThemeMode } from '../theme'
import { Button, Card, Notice, PageHeader, Screen, Section, Segmented, Switch, T } from '../ui'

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
    <Screen padded={false}>
      <PageHeader title="Settings" subtitle="Appearance, sign-in and data" bare />

      <Section title="Server & sign-in" first>
        <Card variant="solid">
          <View layout={{ gap: SPACE[3] }}>
            <T step="body" color={t.textSecondary}>
              {`Signed in at ${settings.baseUrl}. Changes are sent to the server and the workspace is cached for offline reading.`}
            </T>
            <Notice tone="success" message="This device has its own revocable session." />
            {state.syncError !== null && <Notice tone="danger" message={state.syncError} />}
            <View layout={{ flexDirection: 'row' }}>
              <Button title="Sign out" variant="secondary" onPress={signOut} />
            </View>
          </View>
        </Card>
      </Section>

      <Section title="Appearance">
        <Card>
          <View layout={{ gap: SPACE[4] }}>
            <View layout={{ gap: SPACE[2] }}>
              <T step="micro" weight="semibold" color={t.textMuted} lines={1}>THEME</T>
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
              <View layout={{ flex: 1, gap: 2 }}>
                <T step="prose" color={t.textPrimary} lines={1}>Reduce transparency</T>
                <T step="small" color={t.textMuted} lines={2}>Solid surfaces instead of glass.</T>
              </View>
              <Switch on={settings.reduceTransparency} onPress={() => actions.setReduceTransparency(!settings.reduceTransparency)} />
            </View>
            <T step="small" color={t.textMuted}>Same graphite + phosphor-lime tokens as the desktop app.</T>
          </View>
        </Card>
      </Section>

      <Section title="Data on this device">
        <Card variant="solid">
          <T step="body" color={t.textSecondary}>
            {`Showing server data from ${settings.baseUrl}, cached on this device for offline reading. Signing out clears the cache.`}
          </T>
        </Card>
      </Section>

      <Section title="About">
        <Card>
          <View layout={{ gap: SPACE[2] }}>
            <T step="heading" weight="semibold" color={t.textPrimary} lines={1}>DevSpace Mobile 0.1.0</T>
            <T step="body" color={t.textSecondary}>
              Built with NitroUI (React + TypeScript rendering native iOS and Android views). The desktop app
              remains the full workspace: git operations, terminal, run commands, IDE launch and credential
              editing need your machine's repos and tools, so they stay there by design.
            </T>
          </View>
        </Card>
      </Section>
    </Screen>
  )
}
