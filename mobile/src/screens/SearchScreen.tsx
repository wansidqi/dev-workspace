import { useState } from 'react'
import { View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { SPACE, useTheme } from '../theme'
import {
  AppIcon, Chip, EmptyState, ListGroup, ListRow, Notice, PageHeader, Screen, Section, T, TextField,
} from '../ui'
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
      <Screen padded={false}>
        <PageHeader title="Search" subtitle="Projects, tasks, notes and linked commits" bare />
        <TextField label="Search" placeholder="Projects, tasks, notes, commit hashes…" onChanged={setQuery} />
        <EmptyState
          icon="search"
          title="Search everything"
          body="Matches project names, task titles and tags, note titles and bodies, and linked commit hashes."
        />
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
    <Screen padded={false}>
      <PageHeader title="Search" subtitle={`Results for “${query.trim()}”`} bare />
      <TextField key="search" label="Search" placeholder="Projects, tasks, notes, commit hashes…" onChanged={setQuery} />
      {pendingBodies > 0 && (
        <Notice message={`Loading note text… ${pendingBodies} note${pendingBodies === 1 ? '' : 's'} still syncing, so only titles match for now.`} />
      )}
      {total === 0 && <EmptyState icon="search" title="Nothing found" body={`No matches for “${query.trim()}”.`} />}

      {projects.length > 0 && (
        <Section title={`Projects (${projects.length})`}>
          <ListGroup>
            {projects.map((p, i) => (
              <ListRow key={p.id} last={i === projects.length - 1} onPress={() => navigation.push('ProjectDetail', { projectId: p.id })}>
                <View layout={{ flexDirection: 'row', alignItems: 'center', gap: SPACE[3] }}>
                  <View layout={{ flex: 1 }}>
                    <T step="heading" weight="semibold" color={t.textPrimary} lines={1}>{p.name}</T>
                  </View>
                  <AppIcon name="chevron_right" size={16} color={t.textMuted} />
                </View>
              </ListRow>
            ))}
          </ListGroup>
        </Section>
      )}

      {tasks.length > 0 && (
        <Section title={`Tasks (${tasks.length})`}>
          <ListGroup>
            {tasks.map((task, i) => (
              <ListRow key={task.id} last={i === tasks.length - 1} onPress={() => navigation.push('TaskDetail', { taskId: task.id })}>
                <View layout={{ flexDirection: 'row', alignItems: 'center', gap: SPACE[3] }}>
                  <View layout={{ flex: 1, gap: SPACE[1] }}>
                    <T step="heading" weight="medium" color={t.textPrimary} lines={2}>{task.title}</T>
                    <T step="small" color={t.textMuted} lines={1}>
                      {`${projectName(task.projectId)} · ${statusLabel(task.status)}`}
                    </T>
                  </View>
                  <AppIcon name="chevron_right" size={16} color={t.textMuted} />
                </View>
              </ListRow>
            ))}
          </ListGroup>
        </Section>
      )}

      {notes.length > 0 && (
        <Section title={`Notes (${notes.length})`}>
          <ListGroup>
            {notes.map((note, i) => (
              <ListRow key={note.id} last={i === notes.length - 1} onPress={() => navigation.push('NoteDetail', { noteId: note.id })}>
                <View layout={{ flexDirection: 'row', alignItems: 'center', gap: SPACE[2] }}>
                  <View layout={{ flex: 1, gap: SPACE[1] }}>
                    <View layout={{ flexDirection: 'row', alignItems: 'center', gap: SPACE[2] }}>
                      <View layout={{ flex: 1 }}>
                        <T step="heading" weight="medium" color={t.textPrimary} lines={1}>{note.title}</T>
                      </View>
                      <Chip title={projectName(note.projectId)} />
                    </View>
                    {isNoteBodyLoaded(note) && note.body.trim() !== '' ? (
                      <T step="body" color={t.textSecondary} lines={2}>{note.body.trim().slice(0, 160)}</T>
                    ) : !isNoteBodyLoaded(note) ? (
                      <T step="small" color={t.textMuted} lines={1}>Loading note text…</T>
                    ) : null}
                  </View>
                  <AppIcon name="chevron_right" size={16} color={t.textMuted} />
                </View>
              </ListRow>
            ))}
          </ListGroup>
        </Section>
      )}

      {commits.length > 0 && (
        <Section title={`Linked commits (${commits.length})`}>
          <ListGroup solid>
            {commits.map((link, i) => {
              const task = state.tasks.find((candidate) => candidate.id === link.taskId)
              const repo = state.repos.find((r) => r.id === link.repoId)
              return (
                <ListRow
                  key={link.id}
                  last={i === commits.length - 1}
                  onPress={() => { if (task !== undefined) navigation.push('TaskDetail', { taskId: task.id }) }}
                >
                  <View layout={{ gap: SPACE[1] }}>
                    <T step="body" weight="semibold" color={t.textPrimary} lines={1}>{link.hash.slice(0, 12)}</T>
                    <T step="small" color={t.textMuted} lines={1}>
                      {`${repo?.name ?? 'repo'} → ${task?.title ?? 'task'}`}
                    </T>
                  </View>
                </ListRow>
              )
            })}
          </ListGroup>
        </Section>
      )}
    </Screen>
  )
}
