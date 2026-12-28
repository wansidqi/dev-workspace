import { useState } from 'react'
import { View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { SPACE, useTheme } from '../theme'
import {
  AppIcon, Button, Card, Chip, EmptyState, ListGroup, ListRow, Notice, PageHeader, Pressable, Screen,
  Section, Segmented, StatusButton, T, TextField,
} from '../ui'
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
        <EmptyState icon="folder" title="Project not found" body="It may have been deleted on another device." />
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

  const statusStrip = [
    { label: 'Open', value: String(openCount), danger: false },
    { label: 'Done', value: String(projectTasks.length - openCount), danger: false },
    { label: 'Overdue', value: String(overdueCount), danger: overdueCount > 0 },
  ]

  return (
    <Screen padded={false}>
      <PageHeader
        title={project.name}
        subtitle={`${project.archived ? 'Archived' : 'Active'} · Updated ${formatDate(project.updatedAt)}`}
        actions={<Chip title={project.archived ? 'Unarchive' : 'Archive'} onPress={() => actions.setProjectArchived(project.id, !project.archived)} />}
        bare
      />

      {/* Flat status strip instead of a row of metric cards. */}
      <View>
        <View layout={{ flexDirection: 'row', alignItems: 'center', paddingVertical: SPACE[3] }}>
          {statusStrip.map((stat, i) => (
            <View key={stat.label} layout={{ flexDirection: 'row', alignItems: 'center', flex: 1 }}>
              {i > 0 && <View layout={{ width: 1, height: 20, marginRight: SPACE[4] }} style={{ background: t.borderSubtle }} />}
              <View layout={{ flexDirection: 'row', alignItems: 'center', gap: SPACE[1] }}>
                {stat.danger && <AppIcon name="alert" size={14} color={t.danger} />}
                <T step="heading" weight="semibold" color={stat.danger ? t.danger : t.textPrimary} lines={1}>{stat.value}</T>
                <T step="small" color={t.textMuted} lines={1}>{stat.label}</T>
              </View>
            </View>
          ))}
        </View>
        <View layout={{ height: 1 }} style={{ background: t.borderSubtle }} />
      </View>

      <Segmented options={SEGMENTS} value={segment} onChange={setSegment} />

      {segment === 'tasks' && (
        <>
          <View layout={{ flexDirection: 'row', gap: SPACE[2], flexWrap: 'wrap', alignItems: 'center' }}>
            <Chip title="New task" tone="accent" onPress={() => setAddingTask(!addingTask)} />
            {tagFilter === null && projectTasks.length > 0 && (
              <>
                <Chip title="Collapse all" onPress={() => setCollapsed(new Set(projectTasks.filter((task) => childCount(projectTasks, task.id) > 0).map((task) => task.id)))} />
                <Chip title="Expand all" onPress={() => setCollapsed(new Set())} />
              </>
            )}
          </View>

          {allTags.length > 0 && (
            <View layout={{ flexDirection: 'row', gap: SPACE[2], flexWrap: 'wrap' }}>
              <Chip title="All tags" selected={tagFilter === null} onPress={() => setTagFilter(null)} />
              {allTags.map((tag) => (
                <Chip key={tag} title={tag} tone="tag" selected={tagFilter === tag} onPress={() => setTagFilter(tagFilter === tag ? null : tag)} />
              ))}
            </View>
          )}

          {addingTask && (
            <Card>
              <View layout={{ gap: SPACE[3] }}>
                <TextField label="Title" placeholder="What needs doing?" onChanged={setNewTaskTitle} />
                <View layout={{ gap: SPACE[2] }}>
                  <T step="micro" weight="semibold" color={t.textMuted} lines={1}>PRIORITY</T>
                  <View layout={{ flexDirection: 'row', gap: SPACE[2], flexWrap: 'wrap' }}>
                    {TASK_PRIORITIES.map((p) => (
                      <Chip key={p} title={priorityLabel(p)} selected={newTaskPriority === p} onPress={() => setNewTaskPriority(p)} />
                    ))}
                  </View>
                </View>
                <View layout={{ flexDirection: 'row', gap: SPACE[2] }}>
                  <Button title="Add task" onPress={createTask} disabled={newTaskTitle.trim() === ''} layout={{ flex: 1 }} />
                  <Button title="Cancel" variant="ghost" onPress={() => setAddingTask(false)} />
                </View>
              </View>
            </Card>
          )}

          {visibleTasks.length === 0 && !addingTask && (
            <EmptyState
              icon="checklist"
              title="No tasks"
              body={tagFilter !== null ? `No tasks tagged “${tagFilter}”.` : 'Add the first task, or create one from desktop.'}
              action={tagFilter === null ? <Button title="New task" onPress={() => setAddingTask(true)} /> : undefined}
            />
          )}

          {visibleTasks.length > 0 && (
            <ListGroup>
              {visibleTasks.map(({ task, depth }, i) => {
                const kids = childCount(projectTasks, task.id)
                const isCollapsed = collapsed.has(task.id)
                const indent = depth * SPACE[4]
                return (
                  <ListRow
                    key={task.id}
                    last={i === visibleTasks.length - 1}
                    indent={indent}
                    onPress={() => navigation.push('TaskDetail', { taskId: task.id })}
                  >
                    <View layout={{ flexDirection: 'row', gap: SPACE[2], alignItems: 'flex-start' }}>
                      <StatusButton status={task.status} onCycle={() => actions.cycleTaskStatus(task.id)} />
                      <View layout={{ flex: 1, gap: SPACE[1] }}>
                        <T step="heading" weight="medium" color={task.status === 'done' ? t.textMuted : t.textPrimary} lines={2}>{task.title}</T>
                        <T step="small" color={isOverdue(task) ? t.danger : t.textMuted} lines={1}>
                          {`${statusLabel(task.status)} · ${priorityLabel(task.priority)} · ${formatDue(task.dueAt, task.status)}${task.issueNumber !== null ? ` · #${task.issueNumber}` : ''}`}
                        </T>
                        {task.tags.length > 0 && (
                          <View layout={{ flexDirection: 'row', gap: SPACE[1], flexWrap: 'wrap' }}>
                            {task.tags.map((tag) => <Chip key={tag} title={`#${tag}`} tone="tag" />)}
                          </View>
                        )}
                      </View>
                      {kids > 0 && (
                        <Pressable onPress={() => toggleCollapsed(task.id)} layout={{ minWidth: 44, minHeight: 36, alignItems: 'center', justifyContent: 'center' }}>
                          <View layout={{ flexDirection: 'row', alignItems: 'center', gap: 2 }}>
                            <AppIcon name={isCollapsed ? 'chevron_right' : 'chevron_down'} size={16} color={t.textMuted} />
                            {isCollapsed && <T step="small" color={t.textMuted} lines={1}>{`+${kids}`}</T>}
                          </View>
                        </Pressable>
                      )}
                    </View>
                  </ListRow>
                )
              })}
            </ListGroup>
          )}
        </>
      )}

      {segment === 'notes' && (
        <>
          <View layout={{ flexDirection: 'row' }}>
            <Chip title="New note" tone="accent" onPress={() => setAddingNote(!addingNote)} />
          </View>
          {addingNote && (
            <Card>
              <View layout={{ gap: SPACE[3] }}>
                <TextField label="Title" placeholder="Note title" onChanged={setNewNoteTitle} />
                <View layout={{ gap: SPACE[2] }}>
                  <T step="micro" weight="semibold" color={t.textMuted} lines={1}>KIND</T>
                  <View layout={{ flexDirection: 'row', gap: SPACE[2], flexWrap: 'wrap' }}>
                    {NOTE_KINDS.map((kind) => (
                      <Chip key={kind} title={noteKindLabel(kind)} selected={newNoteKind === kind} onPress={() => setNewNoteKind(kind)} />
                    ))}
                  </View>
                </View>
                <View layout={{ flexDirection: 'row', gap: SPACE[2] }}>
                  <Button title="Create note" onPress={createNote} disabled={newNoteTitle.trim() === ''} layout={{ flex: 1 }} />
                  <Button title="Cancel" variant="ghost" onPress={() => setAddingNote(false)} />
                </View>
              </View>
            </Card>
          )}
          {projectNotes.length === 0 && !addingNote && (
            <EmptyState
              icon="edit"
              title="No project notes"
              body="Notes here are not attached to a task. Task descriptions live on each task page."
              action={<Button title="New note" onPress={() => setAddingNote(true)} />}
            />
          )}
          {projectNotes.length > 0 && (
            <ListGroup>
              {projectNotes.map((note, i) => (
                <ListRow key={note.id} last={i === projectNotes.length - 1} onPress={() => navigation.push('NoteDetail', { noteId: note.id })}>
                  <View layout={{ flexDirection: 'row', alignItems: 'center', gap: SPACE[3] }}>
                    <View layout={{ flex: 1, gap: SPACE[1] }}>
                      <T step="heading" weight="medium" color={t.textPrimary} lines={1}>{note.title}</T>
                      <T step="small" color={t.textMuted} lines={1}>{`Updated ${formatDate(note.updatedAt)}`}</T>
                    </View>
                    <Chip title={noteKindLabel(note.kind)} />
                    <AppIcon name="chevron_right" size={16} color={t.textMuted} />
                  </View>
                </ListRow>
              ))}
            </ListGroup>
          )}
        </>
      )}

      {segment === 'files' && (
        <>
          {projectFiles.length === 0 && (
            <EmptyState icon="folder" title="No files" body="Attachments copied into this project on desktop show up here." />
          )}
          {projectFiles.length > 0 && (
            <ListGroup>
              {projectFiles.map((file, i) => {
                const task = file.taskId !== null ? state.tasks.find((task) => task.id === file.taskId) : undefined
                const risky = isLaunchRisky(file.name)
                const expanded = openAttachment === file.id
                return (
                  <ListRow key={file.id} last={i === projectFiles.length - 1} onPress={() => setOpenAttachment(expanded ? null : file.id)}>
                    <View layout={{ gap: SPACE[1] }}>
                      <View layout={{ flexDirection: 'row', alignItems: 'center', gap: SPACE[2] }}>
                        <View layout={{ flex: 1 }}>
                          <T step="heading" weight="medium" color={t.textPrimary} lines={1}>{file.name}</T>
                        </View>
                        <AppIcon name={expanded ? 'chevron_down' : 'chevron_right'} size={16} color={t.textMuted} />
                      </View>
                      <T step="small" color={t.textMuted} lines={1}>
                        {`${formatSize(file.sizeBytes)} · ${formatDate(file.createdAt)}${task !== undefined ? ` · ${task.title}` : ''}${file.isLinked ? ' · Linked' : ''}`}
                      </T>
                      {risky && <Notice tone="warning" message="Executable or script: never auto-opened on mobile. Open on desktop." />}
                      {expanded && !risky && <T step="small" color={t.textSecondary}>File delivery goes through your DevSpace server.</T>}
                    </View>
                  </ListRow>
                )
              })}
            </ListGroup>
          )}
        </>
      )}

      {segment === 'repos' && (
        <>
          {projectRepos.length === 0 && (
            <EmptyState icon="folder" title="No repositories" body="Link git repos from the desktop app. Mobile lists them; it never runs git." />
          )}
          {projectRepos.length > 0 && (
            <ListGroup>
              {projectRepos.map((repo, i) => {
                const links = state.commitLinks.filter((l) => l.repoId === repo.id).length
                return (
                  <ListRow key={repo.id} last={i === projectRepos.length - 1}>
                    <View layout={{ gap: SPACE[1] }}>
                      <T step="heading" weight="semibold" color={t.textPrimary} lines={1}>{repo.name}</T>
                      <T step="small" color={t.textMuted} lines={1}>{`${links} linked commits · path on desktop: ${repo.path}`}</T>
                    </View>
                  </ListRow>
                )
              })}
            </ListGroup>
          )}
        </>
      )}

      {segment === 'time' && (
        <>
          <Notice message={`Timesheet for ${month}, built from git commits on desktop. Total: ${monthHours.toFixed(1)} h`} />
          {monthRows.length === 0 && (
            <EmptyState icon="checklist" title="No rows this month" body="Generate the timesheet on desktop; rows appear here." />
          )}
          {monthRows.length > 0 && (
            <ListGroup solid>
              {monthRows.map((row, i) => (
                <ListRow key={row.id} last={i === monthRows.length - 1}>
                  <View layout={{ gap: SPACE[1] }}>
                    <View layout={{ flexDirection: 'row', justifyContent: 'space-between', gap: SPACE[2] }}>
                      <View layout={{ flex: 1 }}>
                        <T step="heading" weight="medium" color={t.textPrimary} lines={1}>{row.title}</T>
                      </View>
                      <T step="heading" weight="semibold" color={t.textPrimary} lines={1}>{row.hours !== null ? `${row.hours} h` : '—'}</T>
                    </View>
                    <T step="small" color={t.textMuted} lines={1}>
                      {`${row.dateFrom} → ${row.dateTo} · ${row.commitCount} commits`}
                    </T>
                  </View>
                </ListRow>
              ))}
            </ListGroup>
          )}
        </>
      )}

      <Section title="More on desktop">
        <T step="small" color={t.textMuted}>
          Git changes/history, terminal, run commands and the IDE launch live on desktop where your repos are. Mobile is for triage and notes.
        </T>
      </Section>
    </Screen>
  )
}
