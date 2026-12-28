import { useState } from 'react'
import { View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { SPACE, useTheme } from '../theme'
import {
  AppIcon, Button, Card, Chip, EmptyState, ListGroup, ListRow, PageHeader, Pressable, Screen, T, TextField,
} from '../ui'
import type { RootNavigation } from '../nav'

export function ProjectsScreen({ navigation }: { navigation: RootNavigation }) {
  const { state, actions } = useStore()
  const t = useTheme()
  const [query, setQuery] = useState('')
  const [showArchived, setShowArchived] = useState(false)
  const [creating, setCreating] = useState(false)
  const [newName, setNewName] = useState('')
  const [newDescription, setNewDescription] = useState('')

  const visible = state.projects.filter((p) => {
    if (!showArchived && p.archived) return false
    return query.trim() === '' || p.name.toLowerCase().includes(query.trim().toLowerCase())
  })

  const create = () => {
    if (newName.trim() === '') return
    const project = actions.createProject(newName, newDescription)
    setCreating(false)
    setNewName('')
    setNewDescription('')
    navigation.push('ProjectDetail', { projectId: project.id })
  }

  return (
    <Screen padded={false}>
      <PageHeader title="Projects" subtitle="Your DevSpace workspaces" bare />
      <TextField label="Filter projects" placeholder="Filter by name" onChanged={setQuery} />

      <View layout={{ flexDirection: 'row', gap: SPACE[2], flexWrap: 'wrap' }}>
        <Chip title={showArchived ? 'Hide archived' : 'Show archived'} tone={showArchived ? 'accent' : 'neutral'} onPress={() => setShowArchived(!showArchived)} />
        <Chip title="New project" tone="accent" onPress={() => setCreating(!creating)} />
      </View>

      {creating && (
        <Card>
          <View layout={{ gap: SPACE[3] }}>
            <TextField label="Name" placeholder="My project" onChanged={setNewName} />
            <TextField label="Description (optional)" placeholder="What is this project?" onChanged={setNewDescription} />
            <View layout={{ flexDirection: 'row', gap: SPACE[2] }}>
              <Button title="Create project" onPress={create} disabled={newName.trim() === ''} layout={{ flex: 1 }} />
              <Button title="Cancel" variant="ghost" onPress={() => setCreating(false)} />
            </View>
          </View>
        </Card>
      )}

      {visible.length === 0 && (
        <EmptyState
          icon="folder"
          title="No projects"
          body={query.trim() !== '' ? 'Nothing matches that filter.' : 'Create your first project to get started.'}
          action={query.trim() === '' && !creating ? <Button title="New project" onPress={() => setCreating(true)} /> : undefined}
        />
      )}

      {visible.length > 0 && (
        <ListGroup>
          {visible.map((project, i) => {
            const projectTasks = state.tasks.filter((task) => task.projectId === project.id)
            const open = projectTasks.filter((task) => task.status !== 'done').length
            const notes = state.notes.filter((n) => n.projectId === project.id && n.taskId === null).length
            return (
              <ListRow
                key={project.id}
                last={i === visible.length - 1}
                onPress={() => navigation.push('ProjectDetail', { projectId: project.id })}
              >
                <View layout={{ flexDirection: 'row', alignItems: 'center', gap: SPACE[3] }}>
                  <View layout={{ flex: 1, gap: SPACE[1] }}>
                    <View layout={{ flexDirection: 'row', alignItems: 'center', gap: SPACE[2] }}>
                      <T step="heading" weight="semibold" color={t.textPrimary} lines={1}>{project.name}</T>
                      {project.archived && <Chip title="Archived" />}
                    </View>
                    {project.description !== null && <T step="body" color={t.textSecondary} lines={2}>{project.description}</T>}
                    <T step="small" color={t.textMuted} lines={1}>
                      {`${open} open · ${projectTasks.length - open} done · ${notes} notes`}
                    </T>
                  </View>
                  <AppIcon name="chevron_right" size={16} color={t.textMuted} />
                </View>
              </ListRow>
            )
          })}
        </ListGroup>
      )}
    </Screen>
  )
}
