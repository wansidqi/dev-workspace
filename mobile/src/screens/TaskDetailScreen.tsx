import { useEffect, useState } from 'react'
import { Text, View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { useTheme } from '../theme'
import { Button, Card, Chip, EmptyState, Pressable, Screen, SectionTitle, Segmented, StatusDot, TextField } from '../ui'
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
        <EmptyState title="Task not found" body="It may have been deleted on another device." />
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
    <Screen>
      <View layout={{ gap: 6 }}>
        <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap', alignItems: 'center' }}>
          {project !== undefined && (
            <Chip title={project.name} onPress={() => navigation.push('ProjectDetail', { projectId: project.id })} />
          )}
          {task.issueNumber !== null && <Chip title={`GitHub #${task.issueNumber}`} />}
          {parent !== undefined && (
            <Chip title={`↳ ${parent.title}`} onPress={() => navigation.push('TaskDetail', { taskId: parent.id })} />
          )}
        </View>
        <Text fontSize={24} fontWeight="bold" color={t.textPrimary}>{task.title}</Text>
        <Text fontSize={13} color={overdue ? t.danger : t.textSecondary} numberOfLines={1} iosRenderer="core-text">
          {`${priorityLabel(task.priority)} priority · ${formatDue(task.dueAt, task.status)}${task.branch !== null ? ` · ${task.branch}` : ''}`}
        </Text>
      </View>

      <Segmented
        options={TASK_STATUSES.map((s) => ({ value: s as TaskStatus, label: statusLabel(s) }))}
        value={task.status}
        onChange={(status) => actions.updateTask(task.id, { status })}
      />

      {task.tags.length > 0 && (
        <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
          {task.tags.map((tag) => <Chip key={tag} title={`#${tag}`} />)}
        </View>
      )}

      {!editing ? (
        <View layout={{ flexDirection: 'row' }}>
          <Button title="Edit details" variant="ghost" onPress={startEditing} />
        </View>
      ) : (
        <Card>
          <View layout={{ gap: 12 }}>
            <TextField key={`title-${task.id}-${task.updatedAt}`} label="Title" defaultValue={task.title} onChanged={setDraftTitle} />
            <View layout={{ gap: 6 }}>
              <Text fontSize={12} fontWeight="semibold" color={t.textSecondary} numberOfLines={1} iosRenderer="core-text">PRIORITY</Text>
              <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
                {TASK_PRIORITIES.map((p) => (
                  <Chip key={p} title={priorityLabel(p)} selected={draftPriority === p} onPress={() => setDraftPriority(p)} />
                ))}
              </View>
            </View>
            <TextField key={`branch-${task.id}-${task.updatedAt}`} label="Branch (optional)" placeholder="feature/my-branch" defaultValue={task.branch ?? ''} onChanged={setDraftBranch} />
            <TextField key={`due-${task.id}-${task.updatedAt}`} label="Due date (YYYY-MM-DD, blank = none)" placeholder="2026-01-31" defaultValue={toDateInput(task.dueAt)} onChanged={setDraftDue} />
            <TextField key={`tags-${task.id}-${task.updatedAt}`} label="Tags (comma separated)" placeholder="backend, urgent-fix" defaultValue={task.tags.join(', ')} onChanged={setDraftTags} />
            {formError !== null && <Text fontSize={13} color={t.danger}>{formError}</Text>}
            <View layout={{ flexDirection: 'row', gap: 8 }}>
              <Button title="Save" onPress={saveEditing} disabled={draftTitle.trim() === ''} />
              <Button title="Cancel" variant="ghost" onPress={() => setEditing(false)} />
            </View>
          </View>
        </Card>
      )}

      <SectionTitle title="Description" action={<Chip title={descriptionNote !== undefined ? 'Edit' : 'Write'} onPress={openDescription} />} />
      <Card>
        {descriptionNote !== undefined && !descriptionLoaded ? (
          <View layout={{ gap: 8 }}>
            {descriptionError === null ? (
              <Text fontSize={14} color={t.textMuted}>Loading description…</Text>
            ) : (
              <>
                <Text fontSize={14} color={t.danger}>{descriptionError}</Text>
                <View layout={{ flexDirection: 'row' }}>
                  <Button title="Retry" variant="ghost" onPress={() => setDescriptionAttempt((n) => n + 1)} />
                </View>
              </>
            )}
          </View>
        ) : descriptionNote === undefined || descriptionNote.body.trim() === '' ? (
          <Text fontSize={14} color={t.textMuted}>No description yet. Tap Write to add one.</Text>
        ) : (
          <MarkdownPreview body={descriptionNote.body} />
        )}
      </Card>

      <SectionTitle title={`Subtasks (${subtasks.length})`} action={<Chip title="+ Add" onPress={() => setAddingSubtask(!addingSubtask)} />} />
      {addingSubtask && (
        <Card>
          <View layout={{ gap: 12 }}>
            <TextField label="Subtask title" placeholder="Break this down…" onChanged={setNewSubtaskTitle} />
            <View layout={{ flexDirection: 'row', gap: 8 }}>
              <Button
                title="Add subtask"
                disabled={newSubtaskTitle.trim() === ''}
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
        <Text fontSize={13} color={t.textMuted}>No subtasks. Nesting is unlimited, like on desktop.</Text>
      )}
      {subtasks.length > 0 && (
        <Card>
          {subtasks.map((sub, i) => (
            <View key={sub.id}>
              {i > 0 && <View layout={{ height: 1 }} style={{ background: t.borderSubtle }} />}
              <View layout={{ flexDirection: 'row', gap: 10, paddingVertical: 10, alignItems: 'flex-start' }}>
                <Pressable onPress={() => actions.cycleTaskStatus(sub.id)} layout={{ paddingTop: 4 }}>
                  <StatusDot status={sub.status} />
                </Pressable>
                <Pressable onPress={() => navigation.push('TaskDetail', { taskId: sub.id })} layout={{ flex: 1 }}>
                  <Text fontSize={15} color={sub.status === 'done' ? t.textMuted : t.textPrimary} numberOfLines={2}>{sub.title}</Text>
                </Pressable>
                <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">{statusLabel(sub.status)}</Text>
              </View>
            </View>
          ))}
        </Card>
      )}

      <SectionTitle title={`Linked commits (${links.length})`} />
      {links.length === 0 ? (
        <Text fontSize={13} color={t.textMuted}>No commits linked yet. Link them from the desktop Git view — a commit can map to several tasks.</Text>
      ) : (
        links.map((link) => {
          const repo = state.repos.find((r) => r.id === link.repoId)
          return (
            <Card key={link.id}>
              <View layout={{ gap: 3 }}>
                <View layout={{ flexDirection: 'row', justifyContent: 'space-between', alignItems: 'center' }}>
                  <Text fontSize={14} fontWeight="semibold" color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">{link.hash.slice(0, 7)}</Text>
                  <Chip title={commitStatusLabel(link.status)} />
                </View>
                <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">
                  {`${repo?.name ?? 'repo'}${link.note !== null ? ` · ${link.note}` : ''}`}
                </Text>
              </View>
            </Card>
          )
        })
      )}

      {files.length > 0 && (
        <>
          <SectionTitle title={`Attachments (${files.length})`} />
          {files.map((file) => (
            <Card key={file.id}>
              <Text fontSize={14} color={t.textPrimary} numberOfLines={1} iosRenderer="core-text">{file.name}</Text>
            </Card>
          ))}
        </>
      )}

      <View layout={{ marginTop: 12, gap: 8 }}>
        {confirmDelete ? (
          <>
            <Text fontSize={13} color={t.danger}>
              {`Delete this task${subtasks.length > 0 ? ` and its ${subtasks.length} subtask(s)` : ''}? This cannot be undone here.`}
            </Text>
            <View layout={{ flexDirection: 'row', gap: 8 }}>
              <Button title="Delete task" variant="danger" onPress={deleteTask} />
              <Button title="Keep it" variant="ghost" onPress={() => setConfirmDelete(false)} />
            </View>
          </>
        ) : (
          <Button title="Delete task" variant="ghost" onPress={() => setConfirmDelete(true)} />
        )}
      </View>
    </Screen>
  )
}
