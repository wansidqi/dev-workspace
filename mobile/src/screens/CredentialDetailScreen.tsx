import { useEffect, useState } from 'react'
import { View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { RADIUS_MD, SPACE, useTheme } from '../theme'
import {
  Button, Card, Chip, EmptyState, Label, ListGroup, ListRow, Notice, PageHeader, Pressable, Screen, T, TextField,
} from '../ui'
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
        <EmptyState icon="lock" title="Credential not found" body="It may have been deleted on another device." />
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
    <Screen padded={false} opaque>
      <View layout={{ flexDirection: 'row', gap: SPACE[2], flexWrap: 'wrap', paddingTop: SPACE[2] }}>
        <Chip title={credentialKindLabel(cred.kind)} />
        {project !== undefined && (
          <Pressable onPress={() => navigation.push('ProjectDetail', { projectId: project.id })}>
            <Chip title={project.name} />
          </Pressable>
        )}
      </View>
      <PageHeader title={cred.label} subtitle="Reveal requires your vault PIN" />

      <ListGroup solid>
        <MetaRow label="Username" value={cred.username === '' ? '—' : cred.username} />
        <MetaRow label="Host" value={cred.host === '' ? '—' : cred.host} last />
      </ListGroup>
      <T step="micro" color={t.textMuted} lines={1}>{`CREATED ${formatDate(cred.createdAt)}`}</T>

      <Card variant="sunken">
        <View layout={{ gap: SPACE[3] }}>
          <Label title="Secret value" />
          {secret !== null ? (
            <>
              <View
                layout={{ padding: SPACE[3], borderWidth: 1 }}
                style={{ background: t.surfaceSolid, borderColor: t.borderLight, cornerRadius: RADIUS_MD }}
              >
                <T step="heading" color={t.textPrimary}>{secret}</T>
              </View>
              <Notice tone="warning" message={`Hides automatically in ${secondsLeft}s. It is not copied or stored.`} />
              <Button title="Hide now" variant="secondary" onPress={hide} />
            </>
          ) : !state.settings.connected ? (
            <T step="body" color={t.textSecondary}>
              Not connected to a server, so there is nothing to reveal from. Secrets live in the encrypted
              desktop/server vault — connect in Settings, or reveal on desktop.
            </T>
          ) : (
            <>
              <T step="body" color={t.textSecondary}>
                Reveal asks your server to decrypt the value for this screen only, then auto-hides after
                30 seconds. The vault PIN is sent with that one request and is never stored on this phone.
                Credentials added here have no secret yet — set the value on desktop.
              </T>
              <TextField
                key={`pin-${cred.id}`}
                label="Vault PIN (6 digits)"
                placeholder="••••••"
                onChanged={setPin}
              />
              {error !== null && <Notice tone="danger" message={error} />}
              <Button title={busy ? 'Revealing…' : 'Reveal secret'} onPress={reveal} disabled={busy} />
            </>
          )}
        </View>
      </Card>
    </Screen>
  )
}

function MetaRow({ label, value, last = false }: { label: string; value: string; last?: boolean }) {
  const t = useTheme()
  return (
    <ListRow last={last}>
      <View layout={{ flexDirection: 'row', justifyContent: 'space-between', gap: SPACE[3] }}>
        <T step="body" color={t.textSecondary} lines={1}>{label}</T>
        <T step="body" weight="medium" color={t.textPrimary} lines={1}>{value}</T>
      </View>
    </ListRow>
  )
}
