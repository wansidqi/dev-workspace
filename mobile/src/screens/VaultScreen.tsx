import { useState } from 'react'
import { Text, View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { useTheme } from '../theme'
import { Button, Card, Chip, EmptyState, Pressable, Screen, SectionTitle, TextField } from '../ui'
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
    <Screen>
      <Text fontSize={28} fontWeight="bold" color={t.textPrimary}>Vault</Text>
      <Card>
        <Text fontSize={13} color={t.textSecondary}>
          Metadata only on mobile. Secret values are encrypted on your server/desktop vault, are never
          stored on this device, and can only be revealed one at a time through your connected server
          (Settings). Set a new secret on desktop.
        </Text>
      </Card>

      <View layout={{ flexDirection: 'row' }}>
        <Chip title="+ Add credential" onPress={() => setAdding(!adding)} />
      </View>

      {adding && (
        <Card>
          <View layout={{ gap: 12 }}>
            <View layout={{ gap: 6 }}>
              <Text fontSize={12} fontWeight="semibold" color={t.textSecondary} numberOfLines={1} iosRenderer="core-text">PROJECT</Text>
              {activeProjects.length === 0 ? (
                <Text fontSize={13} color={t.textMuted}>Create a project first.</Text>
              ) : (
                <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
                  {activeProjects.map((p) => (
                    <Chip key={p.id} title={p.name} selected={selectedProjectId === p.id} onPress={() => setProjectId(p.id)} />
                  ))}
                </View>
              )}
            </View>
            <TextField label="Label" placeholder="Production database" onChanged={setLabel} />
            <View layout={{ gap: 6 }}>
              <Text fontSize={12} fontWeight="semibold" color={t.textSecondary} numberOfLines={1} iosRenderer="core-text">KIND</Text>
              <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
                {KINDS.map((k) => (
                  <Chip key={k} title={credentialKindLabel(k)} selected={kind === k} onPress={() => setKind(k)} />
                ))}
              </View>
            </View>
            <TextField label="Username (optional, not secret)" placeholder="deploy" onChanged={setUsername} />
            <TextField label="Host (optional, not secret)" placeholder="db.internal:3306" onChanged={setHost} />
            <Text fontSize={12} color={t.textMuted}>No secret field on mobile, by design. Add the value on desktop.</Text>
            {error !== null && <Text fontSize={13} color={t.danger}>{error}</Text>}
            <View layout={{ flexDirection: 'row', gap: 8 }}>
              <Button title="Add metadata" onPress={add} disabled={label.trim() === '' || selectedProjectId === null} />
              <Button title="Cancel" variant="ghost" onPress={() => setAdding(false)} />
            </View>
          </View>
        </Card>
      )}

      {state.credentials.length === 0 && !adding && (
        <EmptyState title="Vault is empty" body="Credentials you add on desktop appear here as metadata." />
      )}

      {[...grouped.entries()].map(([id, creds]) => (
        <View key={id} layout={{ gap: 10 }}>
          <SectionTitle title={projectName(id)} />
          {creds.map((cred) => (
            <Pressable key={cred.id} onPress={() => navigation.push('CredentialDetail', { credentialId: cred.id })}>
              <Card>
                <View layout={{ gap: 3 }}>
                  <View layout={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
                    <Text fontSize={16} fontWeight="semibold" color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">{cred.label}</Text>
                    <Chip title={credentialKindLabel(cred.kind)} />
                  </View>
                  {(cred.username !== '' || cred.host !== '') && (
                    <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">
                      {[cred.username, cred.host].filter(Boolean).join(' · ')}
                    </Text>
                  )}
                  <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">Secret hidden · reveal via server</Text>
                </View>
              </Card>
            </Pressable>
          ))}
        </View>
      ))}
    </Screen>
  )
}
