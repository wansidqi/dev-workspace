import { useState } from 'react'
import { Text, View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { useTheme } from '../theme'
import { Button, Card, Chip, EmptyState, Pressable, Screen, TextField } from '../ui'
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
    <Screen>
      <Text fontSize={28} fontWeight="bold" color={t.textPrimary}>Projects</Text>
      {!state.settings.connected && (
        <Text fontSize={13} color={t.textMuted}>
          Demo data on this device. Connect your DevSpace server in Settings to sync.
        </Text>
      )}

      <TextField label="Search projects" placeholder="Filter by name" onChanged={setQuery} />

      <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
        <Chip title={showArchived ? 'Hide archived' : 'Show archived'} selected={showArchived} onPress={() => setShowArchived(!showArchived)} />
        <Chip title="+ New project" onPress={() => setCreating(!creating)} />
      </View>

      {creating && (
        <Card>
          <View layout={{ gap: 12 }}>
            <TextField label="Name" placeholder="My project" onChanged={setNewName} />
            <TextField label="Description (optional)" placeholder="What is this project?" onChanged={setNewDescription} />
            <View layout={{ flexDirection: 'row', gap: 8 }}>
              <Button title="Create project" onPress={create} disabled={newName.trim() === ''} />
              <Button title="Cancel" variant="ghost" onPress={() => setCreating(false)} />
            </View>
          </View>
        </Card>
      )}

      {visible.length === 0 && (
        <EmptyState
          title="No projects"
          body={query.trim() !== '' ? 'Nothing matches that filter.' : 'Create your first project to get started.'}
        />
      )}

      {visible.map((project) => {
        const projectTasks = state.tasks.filter((task) => task.projectId === project.id)
        const open = projectTasks.filter((task) => task.status !== 'done').length
        const notes = state.notes.filter((n) => n.projectId === project.id && n.taskId === null).length
        return (
          <Pressable key={project.id} onPress={() => navigation.push('ProjectDetail', { projectId: project.id })}>
            <Card>
              <View layout={{ gap: 4 }}>
                <View layout={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
                  <Text fontSize={17} fontWeight="semibold" color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">{project.name}</Text>
                  {project.archived && <Chip title="Archived" />}
                </View>
                {project.description !== null && (
                  <Text fontSize={14} color={t.textSecondary} numberOfLines={2}>{project.description}</Text>
                )}
                <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">
                  {`${open} open · ${projectTasks.length - open} done · ${notes} notes`}
                </Text>
              </View>
            </Card>
          </Pressable>
        )
      })}
    </Screen>
  )
}
