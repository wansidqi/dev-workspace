import { useState } from 'react'
import { Text, View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { useTheme } from '../theme'
import type { ThemeMode } from '../theme'
import { Button, Card, Chip, Screen, SectionTitle, Segmented, TextField } from '../ui'

export function SettingsScreen() {
  const { state, actions } = useStore()
  const t = useTheme()
  const [draftUrl, setDraftUrl] = useState(state.settings.baseUrl)
  const [draftToken, setDraftToken] = useState('')
  const [confirmReset, setConfirmReset] = useState(false)
  const { settings } = state

  const connect = () => {
    void actions.connect({
      baseUrl: draftUrl.trim().replace(/\/+$/, ''),
      token: draftToken.trim() === '' ? null : draftToken.trim(),
    })
  }

  return (
    <Screen>
      <Text fontSize={28} fontWeight="bold" color={t.textPrimary}>Settings</Text>

      <SectionTitle title="Server connection" />
      <Card>
        <View layout={{ gap: 12 }}>
          <Text fontSize={13} color={t.textSecondary}>
            {settings.connected
              ? `Connected to ${settings.baseUrl}. Local changes are pushed to the server (best-effort) and shown in Sync status below on failure.`
              : 'Point the app at your DevSpace sync server (see mobile/README.md for the API contract). Leave the URL blank to stay on this device\'s demo data.'}
          </Text>
          <TextField
            key={`url-${settings.baseUrl}`}
            label="Server base URL"
            placeholder="https://devspace.example.com"
            defaultValue={settings.baseUrl}
            onChanged={setDraftUrl}
          />
          <TextField
            label="Access token (this session only)"
            placeholder="Bearer token — never stored on disk"
            onChanged={setDraftToken}
          />
          {state.syncing && <Text fontSize={13} color={t.textSecondary}>Connecting…</Text>}
          {state.syncError !== null && <Text fontSize={13} color={t.danger}>{state.syncError}</Text>}
          {settings.connected && !state.syncing && (
            <Text fontSize={13} color={t.success}>Connected and synced.</Text>
          )}
          <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
            <Button
              title={state.syncing ? 'Connecting…' : 'Connect & sync'}
              onPress={connect}
              disabled={state.syncing || draftUrl.trim() === ''}
            />
            {settings.connected && (
              <Button title="Disconnect" variant="ghost" onPress={actions.disconnect} />
            )}
          </View>
          <Text fontSize={12} color={t.textMuted}>
            The token lives in memory only and is cleared on disconnect or relaunch. Use a revocable,
            short-lived token.
          </Text>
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
            {settings.connected
              ? `Showing server data from ${settings.baseUrl}, cached on this device for offline reading.`
              : 'Showing the local demo workspace stored on this device (projects, tasks, notes). Edits persist across launches. Reset restores the sample data.'}
          </Text>
          {confirmReset ? (
            <View layout={{ gap: 8 }}>
              <Text fontSize={13} color={t.danger}>Replace everything on this device with fresh demo data?</Text>
              <View layout={{ flexDirection: 'row', gap: 8 }}>
                <Button title="Reset demo data" variant="danger" onPress={() => { actions.resetDemoData(); setConfirmReset(false) }} />
                <Button title="Cancel" variant="ghost" onPress={() => setConfirmReset(false)} />
              </View>
            </View>
          ) : (
            <Button title="Reset demo data" variant="ghost" onPress={() => setConfirmReset(true)} />
          )}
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
