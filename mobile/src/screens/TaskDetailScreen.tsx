import { useEffect, useState } from 'react'
import { View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { SPACE, useTheme } from '../theme'
import {
  AppIcon, Button, Card, Chip, EmptyState, ListGroup, ListRow, Notice, PageHeader, Pressable, Screen,
  Section, Segmented, StatusButton, T, TextField,
} from '../ui'
import { MarkdownPreview } from '../markdown'
import type { RootNavigation } from '../nav'
import type { Id, TaskPriority, TaskStatus } from '../domain'
import {
  TASK_PRIORITIES, TASK_STATUSES, commitStatusLabel, formatDue, isNoteBodyLoaded, isOverdue,
  parseDateInput, priorityLabel, statusLabel, toDateInput,
} from '../domain'

export function TaskDetailScreen({ navigation, route }: {
  navigation: RootNavigation
  route: { params: { taskId: Id } }
}) {
  const { state, actions } = useStore()
  const t = useTheme()
  const [editing, setEditing] = useState(false)
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [addingSubtask, setAddingSubtask] = useState(false)

  // Edit-form drafts (TextInput is uncontrolled; these mirror its text).
  const [draftTitle, setDraftTitle] = useState('')
  const [draftPriority, setDraftPriority] = useState<TaskPriority>('medium')
  const [draftBranch, setDraftBranch] = useState('')
  const [draftDue, setDraftDue] = useState('')
  const [draftTags, setDraftTags] = useState('')
  const [formError, setFormError] = useState<string | null>(null)
  const [newSubtaskTitle, setNewSubtaskTitle] = useState('')
  const [descriptionError, setDescriptionError] = useState<string | null>(null)
  const [descriptionAttempt, setDescriptionAttempt] = useState(0)

  const task = state.tasks.find((candidate) => candidate.id === route.params.taskId)
  const descriptionNote = task !== undefined ? state.notes.find((n) => n.taskId === task.id) : undefined
  const descriptionLoaded = descriptionNote === undefined || isNoteBodyLoaded(descriptionNote)
  const descriptionNoteId = descriptionNote?.id

  // The description is the task's oldest note; in connected mode its body is
  // fetched on demand like any other note.
  useEffect(() => {
    if (descriptionNoteId === undefined || descriptionLoaded) {
      setDescriptionError(null)
      return
    }
    let cancelled = false
    setDescriptionError(null)
    actions.ensureNoteBody(descriptionNoteId).then(
      () => { if (!cancelled) setDescriptionError(null) },
      (e: unknown) => {
        if (!cancelled) setDescriptionError(e instanceof Error ? e.message : 'Could not load the description.')
      },
    )
    return () => { cancelled = true }
  }, [descriptionNoteId, descriptionLoaded, descriptionAttempt, actions])

  if (task === undefined) {
    return (
      <Screen>
        <EmptyState icon="checklist" title="Task not found" body="It may have been deleted on another device." />
      </Screen>
    )
  }

  const project = state.projects.find((p) => p.id === task.projectId)
  const parent = task.parentId !== null ? state.tasks.find((candidate) => candidate.id === task.parentId) : undefined
  const subtasks = state.tasks.filter((candidate) => candidate.parentId === task.id)
  const links = state.commitLinks.filter((l) => l.taskId === task.id)
  const files = state.attachments.filter((a) => a.taskId === task.id)
  const overdue = isOverdue(task)

  const startEditing = () => {
    setDraftTitle(task.title)
    setDraftPriority(task.priority)
    setDraftBranch(task.branch ?? '')
    setDraftDue(toDateInput(task.dueAt))
    setDraftTags(task.tags.join(', '))
    setFormError(null)
    setEditing(true)
  }

  const saveEditing = () => {
    if (draftTitle.trim() === '') {
      setFormError('Title must not be empty.')
      return
    }
    let dueAt: number | null = null
    if (draftDue.trim() !== '') {
      dueAt = parseDateInput(draftDue)
      if (dueAt === null) {
        setFormError('Due date must be a real date like 2026-01-31, or blank.')
        return
      }
    }
    actions.updateTask(task.id, {
      title: draftTitle.trim(),
      priority: draftPriority,
      branch: draftBranch.trim() === '' ? null : draftBranch.trim(),
      dueAt,
      tags: draftTags.split(','),
    })
    setEditing(false)
  }

  const openDescription = () => {
    if (descriptionNote !== undefined) {
      navigation.push('NoteDetail', { noteId: descriptionNote.id })
    } else {
      const note = actions.createNote(task.projectId, task.id, task.title, 'note')
      navigation.push('NoteDetail', { noteId: note.id })
    }
  }

  const deleteTask = () => {
    actions.deleteTask(task.id)
    navigation.goBack()
  }

  return (
    <Screen padded={false} opaque>
      <View layout={{ flexDirection: 'row', gap: SPACE[2], flexWrap: 'wrap', paddingTop: SPACE[2] }}>
        {project !== undefined && (
          <Chip title={project.name} onPress={() => navigation.push('ProjectDetail', { projectId: project.id })} />
        )}
        {parent !== undefined && (
          <Pressable onPress={() => navigation.push('TaskDetail', { taskId: parent.id })}>
            <View layout={{ flexDirection: 'row', alignItems: 'center', gap: 4, paddingHorizontal: 8, paddingVertical: 5, minHeight: 30 }}>
              <AppIcon name="subtask" size={13} color={t.textSecondary} />
              <T step="small" weight="medium" color={t.textSecondary} lines={1}>{parent.title}</T>
            </View>
          </Pressable>
        )}
        {task.issueNumber !== null && <Chip title={`GitHub #${task.issueNumber}`} tone="accent" />}
      </View>

      <PageHeader
        title={task.title}
        subtitle={`${priorityLabel(task.priority)} priority · ${formatDue(task.dueAt, task.status)}${task.branch !== null ? ` · ${task.branch}` : ''}`}
        subtitleColor={overdue ? t.danger : t.textSecondary}
      />

      <Segmented
        options={TASK_STATUSES.map((s) => ({ value: s as TaskStatus, label: statusLabel(s) }))}
        value={task.status}
        onChange={(status) => actions.updateTask(task.id, { status })}
      />

      {task.tags.length > 0 && (
        <View layout={{ flexDirection: 'row', gap: SPACE[2], flexWrap: 'wrap' }}>
          {task.tags.map((tag) => <Chip key={tag} title={`#${tag}`} tone="tag" />)}
        </View>
      )}

      {!editing ? (
        <View layout={{ flexDirection: 'row' }}>
          <Button title="Edit details" variant="secondary" onPress={startEditing} />
        </View>
      ) : (
        <Card>
          <View layout={{ gap: SPACE[3] }}>
            <TextField key={`title-${task.id}-${task.updatedAt}`} label="Title" defaultValue={task.title} onChanged={setDraftTitle} />
            <View layout={{ gap: SPACE[2] }}>
              <T step="micro" weight="semibold" color={t.textMuted} lines={1}>PRIORITY</T>
              <View layout={{ flexDirection: 'row', gap: SPACE[2], flexWrap: 'wrap' }}>
                {TASK_PRIORITIES.map((p) => (
                  <Chip key={p} title={priorityLabel(p)} selected={draftPriority === p} onPress={() => setDraftPriority(p)} />
                ))}
              </View>
            </View>
            <TextField key={`branch-${task.id}-${task.updatedAt}`} label="Branch (optional)" placeholder="feature/my-branch" defaultValue={task.branch ?? ''} onChanged={setDraftBranch} />
            <TextField key={`due-${task.id}-${task.updatedAt}`} label="Due date (YYYY-MM-DD, blank = none)" placeholder="2026-01-31" defaultValue={toDateInput(task.dueAt)} onChanged={setDraftDue} />
            <TextField key={`tags-${task.id}-${task.updatedAt}`} label="Tags (comma separated)" placeholder="backend, urgent-fix" defaultValue={task.tags.join(', ')} onChanged={setDraftTags} />
            {formError !== null && <Notice tone="danger" message={formError} />}
            <View layout={{ flexDirection: 'row', gap: SPACE[2] }}>
              <Button title="Save" onPress={saveEditing} disabled={draftTitle.trim() === ''} layout={{ flex: 1 }} />
              <Button title="Cancel" variant="ghost" onPress={() => setEditing(false)} />
            </View>
          </View>
        </Card>
      )}

      <Section title="Description" action={<Chip title={descriptionNote !== undefined ? 'Edit' : 'Write'} tone="accent" onPress={openDescription} />}>
        <Card variant="solid">
          {descriptionNote !== undefined && !descriptionLoaded ? (
            <View layout={{ gap: SPACE[2] }}>
              {descriptionError === null ? (
                <T step="prose" color={t.textMuted}>Loading description…</T>
              ) : (
                <>
                  <Notice tone="danger" message={descriptionError} />
                  <View layout={{ flexDirection: 'row' }}>
                    <Button title="Retry" variant="secondary" onPress={() => setDescriptionAttempt((n) => n + 1)} />
                  </View>
                </>
              )}
            </View>
          ) : descriptionNote === undefined || descriptionNote.body.trim() === '' ? (
            <T step="prose" color={t.textMuted}>No description yet. Tap Write to add one.</T>
          ) : (
            <MarkdownPreview body={descriptionNote.body} />
          )}
        </Card>
      </Section>

      <Section title={`Subtasks (${subtasks.length})`} action={<Chip title="Add subtask" tone="accent" onPress={() => setAddingSubtask(!addingSubtask)} />}>
        {addingSubtask && (
          <Card>
            <View layout={{ gap: SPACE[3] }}>
              <TextField label="Subtask title" placeholder="Break this down…" onChanged={setNewSubtaskTitle} />
              <View layout={{ flexDirection: 'row', gap: SPACE[2] }}>
                <Button
                  title="Add subtask"
                  disabled={newSubtaskTitle.trim() === ''}
                  layout={{ flex: 1 }}
                  onPress={() => {
                    actions.createTask(task.projectId, task.id, newSubtaskTitle, 'medium')
                    setNewSubtaskTitle('')
                    setAddingSubtask(false)
                  }}
                />
                <Button title="Cancel" variant="ghost" onPress={() => setAddingSubtask(false)} />
              </View>
            </View>
          </Card>
        )}
        {subtasks.length === 0 && !addingSubtask && (
          <T step="small" color={t.textMuted}>No subtasks. Nesting is unlimited, like on desktop.</T>
        )}
        {subtasks.length > 0 && (
          <ListGroup>
            {subtasks.map((sub, i) => (
              <ListRow key={sub.id} last={i === subtasks.length - 1} onPress={() => navigation.push('TaskDetail', { taskId: sub.id })}>
                <View layout={{ flexDirection: 'row', alignItems: 'center', gap: SPACE[2] }}>
                  <StatusButton status={sub.status} onCycle={() => actions.cycleTaskStatus(sub.id)} />
                  <View layout={{ flex: 1 }}>
                    <T step="heading" weight="medium" color={sub.status === 'done' ? t.textMuted : t.textPrimary} lines={2}>{sub.title}</T>
                  </View>
                  <Chip title={statusLabel(sub.status)} />
                </View>
              </ListRow>
            ))}
          </ListGroup>
        )}
      </Section>

      <Section title={`Linked commits (${links.length})`}>
        {links.length === 0 ? (
          <T step="small" color={t.textMuted}>No commits linked yet. Link them from the desktop Git view — a commit can map to several tasks.</T>
        ) : (
          <ListGroup solid>
            {links.map((link, i) => {
              const repo = state.repos.find((r) => r.id === link.repoId)
              return (
                <ListRow key={link.id} last={i === links.length - 1}>
                  <View layout={{ gap: SPACE[1] }}>
                    <View layout={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
                      <T step="body" weight="semibold" color={t.textPrimary} lines={1}>{link.hash.slice(0, 7)}</T>
                      <Chip title={commitStatusLabel(link.status)} />
                    </View>
                    <T step="small" color={t.textMuted} lines={1}>
                      {`${repo?.name ?? 'repo'}${link.note !== null ? ` · ${link.note}` : ''}`}
                    </T>
                  </View>
                </ListRow>
              )
            })}
          </ListGroup>
        )}
      </Section>

      {files.length > 0 && (
        <Section title={`Attachments (${files.length})`}>
          <ListGroup>
            {files.map((file, i) => (
              <ListRow key={file.id} last={i === files.length - 1}>
                <T step="body" color={t.textPrimary} lines={1}>{file.name}</T>
              </ListRow>
            ))}
          </ListGroup>
        </Section>
      )}

      <Section title="Danger zone">
        {confirmDelete ? (
          <Card variant="raised">
            <View layout={{ gap: SPACE[3] }}>
              <Notice tone="danger" message={`Delete this task${subtasks.length > 0 ? ` and its ${subtasks.length} subtask(s)` : ''}? This cannot be undone here.`} />
              <View layout={{ flexDirection: 'row', gap: SPACE[2] }}>
                <Button title="Delete task" variant="danger" onPress={deleteTask} />
                <Button title="Keep it" variant="ghost" onPress={() => setConfirmDelete(false)} />
              </View>
            </View>
          </Card>
        ) : (
          <Button title="Delete task" variant="danger" onPress={() => setConfirmDelete(true)} />
        )}
      </Section>
    </Screen>
  )
}
