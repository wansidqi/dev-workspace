import { useState } from 'react'
import { View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { SPACE, useTheme } from '../theme'
import {
  AppIcon, Button, Card, Chip, EmptyState, ListGroup, ListRow, Notice, PageHeader, Screen, Section, T, TextField,
} from '../ui'
import type { RootNavigation } from '../nav'
import type { CredentialKind } from '../domain'
import { credentialKindLabel } from '../domain'

const KINDS: CredentialKind[] = ['password', 'api_key', 'token', 'ssh_key', 'other']

export function VaultScreen({ navigation }: { navigation: RootNavigation }) {
  const { state, actions } = useStore()
  const t = useTheme()
  const [adding, setAdding] = useState(false)
  const [projectId, setProjectId] = useState<string | null>(null)
  const [label, setLabel] = useState('')
  const [kind, setKind] = useState<CredentialKind>('password')
  const [username, setUsername] = useState('')
  const [host, setHost] = useState('')
  const [error, setError] = useState<string | null>(null)

  const activeProjects = state.projects.filter((p) => !p.archived)
  const selectedProjectId = projectId ?? activeProjects[0]?.id ?? null

  const projectName = (id: string) => state.projects.find((p) => p.id === id)?.name ?? 'Project'
  const grouped = new Map<string, typeof state.credentials>()
  for (const cred of state.credentials) {
    const list = grouped.get(cred.projectId) ?? []
    list.push(cred)
    grouped.set(cred.projectId, list)
  }

  const add = () => {
    if (selectedProjectId === null || label.trim() === '') {
      setError('Give the credential a label and pick a project.')
      return
    }
    actions.createCredentialMeta(selectedProjectId, label, kind, username, host)
    setLabel('')
    setUsername('')
    setHost('')
    setError(null)
    setAdding(false)
  }

  return (
    <Screen padded={false}>
      <PageHeader title="Vault" subtitle="Credentials by project" bare />
      <Card variant="solid">
        <Notice message="Only metadata is kept on mobile. Secret values stay encrypted on your server and can be revealed one at a time with your vault PIN." />
      </Card>

      <View layout={{ flexDirection: 'row' }}>
        <Chip title="Add credential metadata" tone="accent" onPress={() => setAdding(!adding)} />
      </View>

      {adding && (
        <Card>
          <View layout={{ gap: SPACE[3] }}>
            <View layout={{ gap: SPACE[2] }}>
              <T step="micro" weight="semibold" color={t.textMuted} lines={1}>PROJECT</T>
              {activeProjects.length === 0 ? (
                <T step="body" color={t.textMuted}>Create a project first.</T>
              ) : (
                <View layout={{ flexDirection: 'row', gap: SPACE[2], flexWrap: 'wrap' }}>
                  {activeProjects.map((p) => (
                    <Chip key={p.id} title={p.name} selected={selectedProjectId === p.id} onPress={() => setProjectId(p.id)} />
                  ))}
                </View>
              )}
            </View>
            <TextField label="Label" placeholder="Production database" onChanged={setLabel} />
            <View layout={{ gap: SPACE[2] }}>
              <T step="micro" weight="semibold" color={t.textMuted} lines={1}>KIND</T>
              <View layout={{ flexDirection: 'row', gap: SPACE[2], flexWrap: 'wrap' }}>
                {KINDS.map((k) => (
                  <Chip key={k} title={credentialKindLabel(k)} selected={kind === k} onPress={() => setKind(k)} />
                ))}
              </View>
            </View>
            <TextField label="Username (optional, not secret)" placeholder="deploy" onChanged={setUsername} />
            <TextField label="Host (optional, not secret)" placeholder="db.internal:3306" onChanged={setHost} />
            <T step="small" color={t.textMuted}>No secret field on mobile, by design. Add the value on desktop.</T>
            {error !== null && <Notice tone="danger" message={error} />}
            <View layout={{ flexDirection: 'row', gap: SPACE[2] }}>
              <Button title="Add metadata" onPress={add} disabled={label.trim() === '' || selectedProjectId === null} layout={{ flex: 1 }} />
              <Button title="Cancel" variant="ghost" onPress={() => setAdding(false)} />
            </View>
          </View>
        </Card>
      )}

      {state.credentials.length === 0 && !adding && (
        <EmptyState icon="lock" title="Vault is empty" body="Credentials you add on desktop appear here as metadata." />
      )}

      {[...grouped.entries()].map(([id, creds]) => (
        <Section key={id} title={projectName(id)}>
          <ListGroup solid>
            {creds.map((cred, i) => (
              <ListRow key={cred.id} last={i === creds.length - 1} onPress={() => navigation.push('CredentialDetail', { credentialId: cred.id })}>
                <View layout={{ flexDirection: 'row', alignItems: 'center', gap: SPACE[2] }}>
                  <View layout={{ flex: 1, gap: SPACE[1] }}>
                    <View layout={{ flexDirection: 'row', alignItems: 'center', gap: SPACE[2] }}>
                      <View layout={{ flex: 1 }}>
                        <T step="heading" weight="semibold" color={t.textPrimary} lines={1}>{cred.label}</T>
                      </View>
                      <Chip title={credentialKindLabel(cred.kind)} />
                    </View>
                    {(cred.username !== '' || cred.host !== '') && (
                      <T step="small" color={t.textMuted} lines={1}>
                        {[cred.username, cred.host].filter(Boolean).join(' · ')}
                      </T>
                    )}
                  </View>
                  <AppIcon name="lock" size={15} color={t.textMuted} />
                </View>
              </ListRow>
            ))}
          </ListGroup>
        </Section>
      ))}
    </Screen>
  )
}
