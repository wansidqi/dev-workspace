import { useState } from 'react'
import { Text, View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { useTheme } from '../theme'
import { Card, Chip, EmptyState, Pressable, Screen, SectionTitle, TextField } from '../ui'
import type { RootNavigation } from '../nav'
import { isNoteBodyLoaded, statusLabel } from '../domain'

const LIMIT = 8

export function SearchScreen({ navigation }: { navigation: RootNavigation }) {
  const { state } = useStore()
  const t = useTheme()
  const [query, setQuery] = useState('')
  const q = query.trim().toLowerCase()

  if (q === '') {
    return (
      <Screen>
        <Text fontSize={28} fontWeight="bold" color={t.textPrimary}>Search</Text>
        <TextField label="Search" placeholder="Projects, tasks, notes, commit hashes…" onChanged={setQuery} />
        <EmptyState title="Search everything" body="Matches project names, task titles and tags, note titles and bodies, and linked commit hashes." />
      </Screen>
    )
  }

  const projects = state.projects.filter((p) => p.name.toLowerCase().includes(q)).slice(0, LIMIT)
  const tasks = state.tasks.filter((task) =>
    task.title.toLowerCase().includes(q) ||
    task.tags.some((tag) => tag.toLowerCase().includes(q)) ||
    (task.branch ?? '').toLowerCase().includes(q),
  ).slice(0, LIMIT)
  // Unhydrated notes (connected mode, body still downloading) match by title;
  // bodies are searched as soon as hydration fills them in.
  const notes = state.notes.filter((n) =>
    n.title.toLowerCase().includes(q) || (isNoteBodyLoaded(n) && n.body.toLowerCase().includes(q)),
  ).slice(0, LIMIT)
  const pendingBodies = state.notes.filter((n) => !isNoteBodyLoaded(n)).length
  const commits = state.commitLinks.filter((l) => l.hash.toLowerCase().includes(q)).slice(0, LIMIT)
  const projectName = (id: string) => state.projects.find((p) => p.id === id)?.name ?? 'Project'
  const total = projects.length + tasks.length + notes.length + commits.length

  return (
    <Screen>
      <Text fontSize={28} fontWeight="bold" color={t.textPrimary}>Search</Text>
      <TextField key="search" label="Search" placeholder="Projects, tasks, notes, commit hashes…" onChanged={setQuery} />
      {pendingBodies > 0 && (
        <Text fontSize={12} color={t.textMuted}>
          {`Loading note text… ${pendingBodies} note${pendingBodies === 1 ? '' : 's'} still syncing, so only titles match for now.`}
        </Text>
      )}
      {total === 0 && <EmptyState title="Nothing found" body={`No matches for “${query.trim()}”.`} />}

      {projects.length > 0 && (
        <>
          <SectionTitle title="Projects" />
          {projects.map((p) => (
            <Pressable key={p.id} onPress={() => navigation.push('ProjectDetail', { projectId: p.id })}>
              <Card>
                <Text fontSize={16} fontWeight="semibold" color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">{p.name}</Text>
              </Card>
            </Pressable>
          ))}
        </>
      )}

      {tasks.length > 0 && (
        <>
          <SectionTitle title="Tasks" />
          {tasks.map((task) => (
            <Pressable key={task.id} onPress={() => navigation.push('TaskDetail', { taskId: task.id })}>
              <Card>
                <View layout={{ gap: 3 }}>
                  <Text fontSize={15} fontWeight="medium" color={t.textPrimary} numberOfLines={2}>{task.title}</Text>
                  <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">
                    {`${projectName(task.projectId)} · ${statusLabel(task.status)}`}
                  </Text>
                </View>
              </Card>
            </Pressable>
          ))}
        </>
      )}

      {notes.length > 0 && (
        <>
          <SectionTitle title="Notes" />
          {notes.map((note) => (
            <Pressable key={note.id} onPress={() => navigation.push('NoteDetail', { noteId: note.id })}>
              <Card>
                <View layout={{ gap: 3 }}>
                  <View layout={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
                    <Text fontSize={15} fontWeight="medium" color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">{note.title}</Text>
                    <Chip title={projectName(note.projectId)} />
                  </View>
                  {isNoteBodyLoaded(note) && note.body.trim() !== '' ? (
                    <Text fontSize={13} color={t.textSecondary} numberOfLines={2}>{note.body.trim().slice(0, 160)}</Text>
                  ) : !isNoteBodyLoaded(note) ? (
                    <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">Loading note text…</Text>
                  ) : null}
                </View>
              </Card>
            </Pressable>
          ))}
        </>
      )}

      {commits.length > 0 && (
        <>
          <SectionTitle title="Linked commits" />
          {commits.map((link) => {
            const task = state.tasks.find((candidate) => candidate.id === link.taskId)
            const repo = state.repos.find((r) => r.id === link.repoId)
            return (
              <Pressable
                key={link.id}
                onPress={() => { if (task !== undefined) navigation.push('TaskDetail', { taskId: task.id }) }}
              >
                <Card>
                  <View layout={{ gap: 3 }}>
                    <Text fontSize={14} fontWeight="semibold" color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">{link.hash.slice(0, 12)}</Text>
                    <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">
                      {`${repo?.name ?? 'repo'} → ${task?.title ?? 'task'}`}
                    </Text>
                  </View>
                </Card>
              </Pressable>
            )
          })}
        </>
      )}
    </Screen>
  )
}
