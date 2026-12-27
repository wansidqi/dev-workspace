import { useState } from 'react'
import { Text, View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { useTheme } from '../theme'
import { Button, Card, Chip, EmptyState, Pressable, Screen, SectionTitle, Segmented, StatusDot, TextField } from '../ui'
import type { RootNavigation } from '../nav'
import type { Id, NoteKind, TaskPriority } from '../domain'
import {
  NOTE_KINDS, TASK_PRIORITIES, childCount, flattenTasks, formatDate, formatDue, formatSize,
  isLaunchRisky, isOverdue, noteKindLabel, priorityLabel, statusLabel,
} from '../domain'

type Segment = 'tasks' | 'notes' | 'files' | 'repos' | 'time'

const SEGMENTS: readonly { value: Segment; label: string }[] = [
  { value: 'tasks', label: 'Tasks' },
  { value: 'notes', label: 'Notes' },
  { value: 'files', label: 'Files' },
  { value: 'repos', label: 'Repos' },
  { value: 'time', label: 'Time' },
]

export function ProjectDetailScreen({ navigation, route }: {
  navigation: RootNavigation
  route: { params: { projectId: Id } }
}) {
  const { state, actions } = useStore()
  const t = useTheme()
  const project = state.projects.find((p) => p.id === route.params.projectId)
  const [segment, setSegment] = useState<Segment>('tasks')
  const [collapsed, setCollapsed] = useState<ReadonlySet<Id>>(new Set())
  const [tagFilter, setTagFilter] = useState<string | null>(null)
  const [addingTask, setAddingTask] = useState(false)
  const [newTaskTitle, setNewTaskTitle] = useState('')
  const [newTaskPriority, setNewTaskPriority] = useState<TaskPriority>('medium')
  const [addingNote, setAddingNote] = useState(false)
  const [newNoteTitle, setNewNoteTitle] = useState('')
  const [newNoteKind, setNewNoteKind] = useState<NoteKind>('note')
  const [openAttachment, setOpenAttachment] = useState<Id | null>(null)

  if (project === undefined) {
    return (
      <Screen>
        <EmptyState title="Project not found" body="It may have been deleted on another device." />
      </Screen>
    )
  }

  const projectTasks = state.tasks.filter((task) => task.projectId === project.id)
  const openCount = projectTasks.filter((task) => task.status !== 'done').length
  const overdueCount = projectTasks.filter(isOverdue).length
  const projectNotes = state.notes.filter((n) => n.projectId === project.id && n.taskId === null)
  const projectFiles = state.attachments.filter((a) => a.projectId === project.id)
  const projectRepos = state.repos.filter((r) => r.projectId === project.id)
  const allTags = [...new Set(projectTasks.flatMap((task) => task.tags))].sort((a, b) => a.localeCompare(b))
  const visibleTasks = tagFilter === null
    ? flattenTasks(projectTasks, collapsed)
    : projectTasks.filter((task) => task.tags.some((tag) => tag.toLowerCase() === tagFilter.toLowerCase()))
        .map((task) => ({ task, depth: 0 }))
  const month = new Date().toISOString().slice(0, 7)
  const monthRows = state.timesheetRows.filter((r) => r.projectId === project.id && r.month === month)
  const monthHours = monthRows.reduce((sum, r) => sum + (r.hours ?? 0), 0)

  const toggleCollapsed = (id: Id) => {
    setCollapsed((prev) => {
      const next = new Set(prev)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  const createTask = () => {
    if (newTaskTitle.trim() === '') return
    const task = actions.createTask(project.id, null, newTaskTitle, newTaskPriority)
    setNewTaskTitle('')
    setAddingTask(false)
    navigation.push('TaskDetail', { taskId: task.id })
  }

  const createNote = () => {
    if (newNoteTitle.trim() === '') return
    const note = actions.createNote(project.id, null, newNoteTitle, newNoteKind)
    setNewNoteTitle('')
    setAddingNote(false)
    navigation.push('NoteDetail', { noteId: note.id })
  }

  return (
    <Screen>
      <View layout={{ gap: 4 }}>
        <Text fontSize={26} fontWeight="bold" color={t.textPrimary}>{project.name}</Text>
        {project.description !== null && <Text fontSize={14} color={t.textSecondary}>{project.description}</Text>}
        <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">
          {project.archived ? 'Archived' : 'Active'}
          {` · Updated ${formatDate(project.updatedAt)}`}
        </Text>
      </View>

      <View layout={{ flexDirection: 'row', gap: 8 }}>
        <Button
          title={project.archived ? 'Unarchive' : 'Archive'}
          variant="ghost"
          onPress={() => actions.setProjectArchived(project.id, !project.archived)}
        />
      </View>

      <View layout={{ flexDirection: 'row', gap: 8 }}>
        {[
          { label: 'Open tasks', value: String(openCount) },
          { label: 'Done', value: String(projectTasks.length - openCount) },
          { label: 'Overdue', value: String(overdueCount) },
        ].map((stat) => (
          <View key={stat.label} layout={{ flex: 1 }}>
            <Card>
              <View layout={{ alignItems: 'center', gap: 2 }}>
                <Text fontSize={20} fontWeight="bold" color={stat.label === 'Overdue' && overdueCount > 0 ? t.danger : t.textPrimary} numberOfLines={1} iosRenderer="core-text">{stat.value}</Text>
                <Text fontSize={11} color={t.textSecondary} numberOfLines={1} iosRenderer="core-text">{stat.label.toUpperCase()}</Text>
              </View>
            </Card>
          </View>
        ))}
      </View>

      <Segmented options={SEGMENTS} value={segment} onChange={setSegment} />

      {segment === 'tasks' && (
        <>
          <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap', alignItems: 'center' }}>
            <Chip title="+ New task" onPress={() => setAddingTask(!addingTask)} />
            {tagFilter === null && projectTasks.length > 0 && (
              <>
                <Chip title="Collapse all" onPress={() => setCollapsed(new Set(projectTasks.filter((task) => childCount(projectTasks, task.id) > 0).map((task) => task.id)))} />
                <Chip title="Expand all" onPress={() => setCollapsed(new Set())} />
              </>
            )}
          </View>

          {allTags.length > 0 && (
            <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
              <Chip title="All tags" selected={tagFilter === null} onPress={() => setTagFilter(null)} />
              {allTags.map((tag) => (
                <Chip key={tag} title={tag} selected={tagFilter === tag} onPress={() => setTagFilter(tagFilter === tag ? null : tag)} />
              ))}
            </View>
          )}

          {addingTask && (
            <Card>
              <View layout={{ gap: 12 }}>
                <TextField label="Title" placeholder="What needs doing?" onChanged={setNewTaskTitle} />
                <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
                  {TASK_PRIORITIES.map((p) => (
                    <Chip key={p} title={priorityLabel(p)} selected={newTaskPriority === p} onPress={() => setNewTaskPriority(p)} />
                  ))}
                </View>
                <View layout={{ flexDirection: 'row', gap: 8 }}>
                  <Button title="Add task" onPress={createTask} disabled={newTaskTitle.trim() === ''} />
                  <Button title="Cancel" variant="ghost" onPress={() => setAddingTask(false)} />
                </View>
              </View>
            </Card>
          )}

          {visibleTasks.length === 0 && !addingTask && (
            <EmptyState title="No tasks" body={tagFilter !== null ? `No tasks tagged “${tagFilter}”.` : 'Add the first task, or create one from desktop.'} />
          )}

          <Card>
            {visibleTasks.map(({ task, depth }, i) => {
              const kids = childCount(projectTasks, task.id)
              const isCollapsed = collapsed.has(task.id)
              return (
                <View key={task.id}>
                  {i > 0 && <View layout={{ height: 1 }} style={{ background: t.borderSubtle }} />}
                  <View layout={{ flexDirection: 'row', gap: 10, paddingVertical: 11, marginLeft: depth * 18, alignItems: 'flex-start' }}>
                    <Pressable onPress={() => actions.cycleTaskStatus(task.id)} layout={{ paddingTop: 4 }}>
                      <StatusDot status={task.status} />
                    </Pressable>
                    <Pressable onPress={() => navigation.push('TaskDetail', { taskId: task.id })} layout={{ flex: 1 }}>
                      <View layout={{ gap: 2 }}>
                        <Text fontSize={15} fontWeight="medium" color={task.status === 'done' ? t.textMuted : t.textPrimary} numberOfLines={2}>{task.title}</Text>
                        <Text fontSize={12} color={isOverdue(task) ? t.danger : t.textMuted} numberOfLines={1} iosRenderer="core-text">
                          {`${statusLabel(task.status)} · ${priorityLabel(task.priority)} · ${formatDue(task.dueAt, task.status)}${task.issueNumber !== null ? ` · #${task.issueNumber}` : ''}`}
                        </Text>
                        {task.tags.length > 0 && (
                          <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">{task.tags.map((tag) => `#${tag}`).join('  ')}</Text>
                        )}
                      </View>
                    </Pressable>
                    {kids > 0 && (
                      <Pressable onPress={() => toggleCollapsed(task.id)} layout={{ paddingTop: 2 }}>
                        <Text fontSize={13} color={t.accent} numberOfLines={1} iosRenderer="core-text">
                          {isCollapsed ? `› +${kids}` : '⌄'}
                        </Text>
                      </Pressable>
                    )}
                  </View>
                </View>
              )
            })}
          </Card>
        </>
      )}

      {segment === 'notes' && (
        <>
          <View layout={{ flexDirection: 'row' }}>
            <Chip title="+ New note" onPress={() => setAddingNote(!addingNote)} />
          </View>
          {addingNote && (
            <Card>
              <View layout={{ gap: 12 }}>
                <TextField label="Title" placeholder="Note title" onChanged={setNewNoteTitle} />
                <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
                  {NOTE_KINDS.map((kind) => (
                    <Chip key={kind} title={noteKindLabel(kind)} selected={newNoteKind === kind} onPress={() => setNewNoteKind(kind)} />
                  ))}
                </View>
                <View layout={{ flexDirection: 'row', gap: 8 }}>
                  <Button title="Create note" onPress={createNote} disabled={newNoteTitle.trim() === ''} />
                  <Button title="Cancel" variant="ghost" onPress={() => setAddingNote(false)} />
                </View>
              </View>
            </Card>
          )}
          {projectNotes.length === 0 && !addingNote && (
            <EmptyState title="No project notes" body="Notes here are not attached to a task. Task descriptions live on each task page." />
          )}
          {projectNotes.map((note) => (
            <Pressable key={note.id} onPress={() => navigation.push('NoteDetail', { noteId: note.id })}>
              <Card>
                <View layout={{ gap: 3 }}>
                  <View layout={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
                    <Text fontSize={16} fontWeight="semibold" color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">{note.title}</Text>
                    <Chip title={noteKindLabel(note.kind)} />
                  </View>
                  <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">{`Updated ${formatDate(note.updatedAt)}`}</Text>
                </View>
              </Card>
            </Pressable>
          ))}
        </>
      )}

      {segment === 'files' && (
        <>
          {projectFiles.length === 0 && (
            <EmptyState title="No files" body="Attachments copied into this project on desktop show up here." />
          )}
          {projectFiles.map((file) => {
            const task = file.taskId !== null ? state.tasks.find((task) => task.id === file.taskId) : undefined
            const risky = isLaunchRisky(file.name)
            const expanded = openAttachment === file.id
            return (
              <Pressable key={file.id} onPress={() => setOpenAttachment(expanded ? null : file.id)}>
                <Card>
                  <View layout={{ gap: 3 }}>
                    <Text fontSize={15} fontWeight="medium" color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">{file.name}</Text>
                    <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">
                      {`${formatSize(file.sizeBytes)} · ${formatDate(file.createdAt)}${task !== undefined ? ` · ${task.title}` : ''}${file.isLinked ? ' · Linked' : ''}`}
                    </Text>
                    {risky && <Text fontSize={12} color={t.warning}>Executable/script: never auto-opened on mobile. Open on desktop.</Text>}
                    {expanded && !risky && (
                      <Text fontSize={12} color={t.textSecondary}>
                        {state.settings.connected
                          ? 'Tap again to close. File delivery goes through your DevSpace server.'
                          : 'In demo mode files stay on the desktop bucket; connect a server to fetch them.'}
                      </Text>
                    )}
                  </View>
                </Card>
              </Pressable>
            )
          })}
        </>
      )}

      {segment === 'repos' && (
        <>
          {projectRepos.length === 0 && (
            <EmptyState title="No repositories" body="Link git repos from the desktop app. Mobile lists them; it never runs git." />
          )}
          {projectRepos.map((repo) => {
            const links = state.commitLinks.filter((l) => l.repoId === repo.id).length
            return (
              <Card key={repo.id}>
                <View layout={{ gap: 3 }}>
                  <Text fontSize={16} fontWeight="semibold" color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">{repo.name}</Text>
                  <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">{`${links} linked commits · path on desktop: ${repo.path}`}</Text>
                </View>
              </Card>
            )
          })}
        </>
      )}

      {segment === 'time' && (
        <>
          <Text fontSize={13} color={t.textMuted}>
            {`Timesheet for ${month}, built from git commits on desktop. Total: ${monthHours.toFixed(1)} h`}
          </Text>
          {monthRows.length === 0 && (
            <EmptyState title="No rows this month" body="Generate the timesheet on desktop; rows appear here." />
          )}
          <Card>
            {monthRows.map((row, i) => (
              <View key={row.id}>
                {i > 0 && <View layout={{ height: 1 }} style={{ background: t.borderSubtle }} />}
                <View layout={{ paddingVertical: 10, gap: 2 }}>
                  <View layout={{ flexDirection: 'row', justifyContent: 'space-between' }}>
                    <Text fontSize={15} fontWeight="medium" color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">{row.title}</Text>
                    <Text fontSize={15} fontWeight="semibold" color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">{row.hours !== null ? `${row.hours} h` : '—'}</Text>
                  </View>
                  <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">
                    {`${row.dateFrom} → ${row.dateTo} · ${row.commitCount} commits`}
                  </Text>
                </View>
              </View>
            ))}
          </Card>
        </>
      )}

      <SectionTitle title="More on desktop" />
      <Text fontSize={13} color={t.textMuted}>
        Git changes/history, terminal, run commands and the IDE launch live on desktop where your repos are. Mobile is for triage and notes.
      </Text>
    </Screen>
  )
}
