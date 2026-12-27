import { useEffect, useState } from 'react'
import { Text, View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { useTheme } from '../theme'
import { Button, Card, Chip, EmptyState, Screen, TextField } from '../ui'
import type { RootNavigation } from '../nav'
import type { Id } from '../domain'
import { credentialKindLabel, formatDate } from '../domain'

const REVEAL_SECONDS = 30

export function CredentialDetailScreen({ navigation, route }: {
  navigation: RootNavigation
  route: { params: { credentialId: Id } }
}) {
  const { state, actions } = useStore()
  const t = useTheme()
  const [secret, setSecret] = useState<string | null>(null)
  const [secondsLeft, setSecondsLeft] = useState(0)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  // Vault PIN for this reveal only: kept in this screen's memory, never saved.
  const [pin, setPin] = useState('')

  const cred = state.credentials.find((c) => c.id === route.params.credentialId)
  const project = cred !== undefined ? state.projects.find((p) => p.id === cred.projectId) : undefined

  useEffect(() => {
    if (secondsLeft <= 0) {
      setSecret(null)
      return
    }
    const timer = setTimeout(() => setSecondsLeft((s) => s - 1), 1000)
    return () => clearTimeout(timer)
  }, [secondsLeft])

  if (cred === undefined) {
    return (
      <Screen>
        <EmptyState title="Credential not found" body="It may have been deleted on another device." />
      </Screen>
    )
  }

  const reveal = () => {
    if (!/^\d{6}$/.test(pin)) {
      setError('Enter your 6-digit vault PIN.')
      return
    }
    setBusy(true)
    setError(null)
    actions.revealCredential(cred.id, pin)
      .then((value) => {
        setSecret(value)
        setSecondsLeft(REVEAL_SECONDS)
        setPin('')
      })
      .catch((e: unknown) => {
        setError(e instanceof Error ? e.message : 'Reveal failed.')
      })
      .finally(() => setBusy(false))
  }

  const hide = () => {
    setSecret(null)
    setSecondsLeft(0)
    setPin('')
  }

  return (
    <Screen>
      <Text fontSize={24} fontWeight="bold" color={t.textPrimary}>{cred.label}</Text>
      <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
        <Chip title={credentialKindLabel(cred.kind)} />
        {project !== undefined && (
          <Chip title={project.name} onPress={() => navigation.push('ProjectDetail', { projectId: project.id })} />
        )}
      </View>

      <Card>
        <View layout={{ gap: 8 }}>
          <MetaRow label="Username" value={cred.username === '' ? '—' : cred.username} />
          <MetaRow label="Host" value={cred.host === '' ? '—' : cred.host} />
          <MetaRow label="Created" value={formatDate(cred.createdAt)} />
        </View>
      </Card>

      <Card>
        <View layout={{ gap: 10 }}>
          <Text fontSize={13} fontWeight="semibold" color={t.textSecondary} numberOfLines={1} iosRenderer="core-text">SECRET VALUE</Text>
          {secret !== null ? (
            <>
              <View
                layout={{ padding: 12, borderWidth: 1 }}
                style={{ background: t.surfaceSunken, borderColor: t.borderLight, cornerRadius: 8 }}
              >
                <Text fontSize={15} color={t.textPrimary}>{secret}</Text>
              </View>
              <Text fontSize={12} color={t.warning} numberOfLines={1} iosRenderer="core-text">
                {`Hides automatically in ${secondsLeft}s. It is not copied or stored.`}
              </Text>
              <Button title="Hide now" variant="ghost" onPress={hide} />
            </>
          ) : !state.settings.connected ? (
            <Text fontSize={13} color={t.textSecondary}>
              Not connected to a server, so there is nothing to reveal from. Secrets live in the encrypted
              desktop/server vault — connect in Settings, or reveal on desktop.
            </Text>
          ) : (
            <>
              <Text fontSize={13} color={t.textSecondary}>
                Reveal asks your server to decrypt the value for this screen only, then auto-hides after
                30 seconds. The vault PIN is sent with that one request and is never stored on this phone.
                Credentials added here have no secret yet — set the value on desktop.
              </Text>
              <TextField
                key={`pin-${cred.id}`}
                label="Vault PIN (6 digits)"
                placeholder="••••••"
                onChanged={setPin}
              />
              {error !== null && <Text fontSize={13} color={t.danger}>{error}</Text>}
              <Button title={busy ? 'Revealing…' : 'Reveal secret'} onPress={reveal} disabled={busy} />
            </>
          )}
        </View>
      </Card>
    </Screen>
  )
}

function MetaRow({ label, value }: { label: string; value: string }) {
  const t = useTheme()
  return (
    <View layout={{ flexDirection: 'row', justifyContent: 'space-between' }}>
      <Text fontSize={13} color={t.textSecondary} numberOfLines={1} iosRenderer="core-text">{label}</Text>
      <Text fontSize={13} fontWeight="medium" color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">{value}</Text>
    </View>
  )
}
