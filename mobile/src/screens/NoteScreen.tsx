import { useEffect, useState } from 'react'
import { View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { SPACE, useTheme } from '../theme'
import {
  Button, Card, Chip, EmptyState, Notice, PageHeader, Pressable, Screen, Segmented, T, TextField,
} from '../ui'
import { MarkdownPreview } from '../markdown'
import type { RootNavigation } from '../nav'
import type { Id, NoteKind } from '../domain'
import { NOTE_KINDS, formatDate, isNoteBodyLoaded, noteKindLabel } from '../domain'

type Mode = 'preview' | 'edit'

export function NoteScreen({ navigation, route }: {
  navigation: RootNavigation
  route: { params: { noteId: Id } }
}) {
  const { state, actions } = useStore()
  const t = useTheme()
  const note = state.notes.find((n) => n.id === route.params.noteId)
  const [mode, setMode] = useState<Mode>('preview')
  const [draftTitle, setDraftTitle] = useState<string | null>(null)
  const [draftKind, setDraftKind] = useState<NoteKind | null>(null)
  const [draftBody, setDraftBody] = useState<string | null>(null)
  const [savedFlash, setSavedFlash] = useState(false)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [loadAttempt, setLoadAttempt] = useState(0)

  const noteId = note?.id
  const loaded = note !== undefined && isNoteBodyLoaded(note)

  // Connected-mode notes arrive as metadata only; fetch the body on open.
  // The background pass shares the same in-flight request.
  useEffect(() => {
    if (noteId === undefined || loaded) {
      setLoadError(null)
      return
    }
    let cancelled = false
    setLoadError(null)
    actions.ensureNoteBody(noteId).then(
      () => { if (!cancelled) setLoadError(null) },
      (e: unknown) => {
        if (!cancelled) setLoadError(e instanceof Error ? e.message : 'Could not load this note.')
      },
    )
    return () => { cancelled = true }
  }, [noteId, loaded, loadAttempt, actions])

  if (note === undefined) {
    return (
      <Screen>
        <EmptyState icon="edit" title="Note not found" body="It may have been deleted on another device." />
      </Screen>
    )
  }

  const title = draftTitle ?? note.title
  const kind = draftKind ?? note.kind
  const body = draftBody ?? note.body
  const dirty = draftBody !== null && draftBody !== note.body
  const parentTask = note.taskId !== null ? state.tasks.find((task) => task.id === note.taskId) : undefined

  const save = () => {
    actions.updateNote(note.id, { title: title.trim() === '' ? note.title : title.trim(), kind, body })
    setDraftTitle(null)
    setDraftKind(null)
    setDraftBody(null)
    setSavedFlash(true)
    setMode('preview')
  }

  return (
    <Screen padded={false} opaque>
      <PageHeader title={title} subtitle={`Updated ${formatDate(note.updatedAt)} · ${noteKindLabel(kind)}`} bare />
      {parentTask !== undefined && (
        <View layout={{ flexDirection: 'row' }}>
          <Pressable onPress={() => navigation.push('TaskDetail', { taskId: parentTask.id })}>
            <Chip title={`Task: ${parentTask.title}`} />
          </Pressable>
        </View>
      )}

      {!loaded ? (
        <Card variant="solid">
          <View layout={{ gap: SPACE[2] }}>
            {loadError === null ? (
              <T step="prose" color={t.textMuted}>Loading note…</T>
            ) : (
              <>
                <Notice tone="danger" message={loadError} />
                <View layout={{ flexDirection: 'row' }}>
                  <Button title="Retry" variant="secondary" onPress={() => setLoadAttempt((n) => n + 1)} />
                </View>
              </>
            )}
          </View>
        </Card>
      ) : (
        <>
          <Segmented
            options={[
              { value: 'preview' as Mode, label: 'Preview' },
              { value: 'edit' as Mode, label: 'Edit' },
            ]}
            value={mode}
            onChange={setMode}
          />

          {mode === 'preview' ? (
            <Card variant="solid">
              <MarkdownPreview body={body} />
            </Card>
          ) : (
            <View layout={{ gap: SPACE[3] }}>
              <TextField
                key={`title-${note.id}-${note.updatedAt}`}
                label="Title"
                defaultValue={note.title}
                onChanged={setDraftTitle}
              />
              <View layout={{ gap: SPACE[2] }}>
                <T step="micro" weight="semibold" color={t.textMuted} lines={1}>KIND</T>
                <View layout={{ flexDirection: 'row', gap: SPACE[2], flexWrap: 'wrap' }}>
                  {NOTE_KINDS.map((k) => (
                    <Chip key={k} title={noteKindLabel(k)} selected={kind === k} onPress={() => setDraftKind(k)} />
                  ))}
                </View>
              </View>
              <TextField
                key={`body-${note.id}-${note.updatedAt}`}
                label="Markdown"
                multiline
                minHeight={280}
                placeholder={'# Heading\n\n- [ ] a thing'}
                defaultValue={note.body}
                onChanged={setDraftBody}
              />
              {dirty && <Notice tone="warning" message="Unsaved changes — Preview shows your draft." />}
              {savedFlash && !dirty && <Notice tone="success" message="Saved." />}
              <View layout={{ flexDirection: 'row' }}>
                <Button title="Save note" onPress={save} disabled={title.trim() === ''} />
              </View>
            </View>
          )}
        </>
      )}

      {note.objectKey !== null && (
        <T step="micro" color={t.textMuted} lines={1}>
          {`Stored as object ${note.objectKey} · plain markdown, like desktop files.`}
        </T>
      )}
    </Screen>
  )
}
