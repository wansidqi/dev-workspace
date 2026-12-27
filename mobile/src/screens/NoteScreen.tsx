import { useEffect, useState } from 'react'
import { Text, View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { useTheme } from '../theme'
import { Button, Card, Chip, EmptyState, Screen, Segmented, TextField } from '../ui'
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
        <EmptyState title="Note not found" body="It may have been deleted on another device." />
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
    <Screen>
      <Text fontSize={24} fontWeight="bold" color={t.textPrimary}>{title}</Text>
      <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
        <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">
          {`Updated ${formatDate(note.updatedAt)}`}
        </Text>
        {parentTask !== undefined && (
          <Chip title={`Task: ${parentTask.title}`} onPress={() => navigation.push('TaskDetail', { taskId: parentTask.id })} />
        )}
      </View>

      {!loaded ? (
        <Card>
          <View layout={{ gap: 10 }}>
            {loadError === null ? (
              <Text fontSize={14} color={t.textSecondary}>Loading note…</Text>
            ) : (
              <>
                <Text fontSize={14} color={t.danger}>{loadError}</Text>
                <View layout={{ flexDirection: 'row' }}>
                  <Button title="Retry" variant="ghost" onPress={() => setLoadAttempt((n) => n + 1)} />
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
            <MarkdownPreview body={body} />
          ) : (
            <View layout={{ gap: 14 }}>
              <TextField
                key={`title-${note.id}-${note.updatedAt}`}
                label="Title"
                defaultValue={note.title}
                onChanged={setDraftTitle}
              />
              <View layout={{ gap: 6 }}>
                <Text fontSize={12} fontWeight="semibold" color={t.textSecondary} numberOfLines={1} iosRenderer="core-text">KIND</Text>
                <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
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
              {dirty && <Text fontSize={13} color={t.warning}>Unsaved changes — Preview shows your draft.</Text>}
              {savedFlash && !dirty && <Text fontSize={13} color={t.success}>Saved.</Text>}
              <View layout={{ flexDirection: 'row', gap: 8 }}>
                <Button title="Save note" onPress={save} disabled={title.trim() === ''} />
              </View>
            </View>
          )}
        </>
      )}

      {note.objectKey !== null && (
        <Card>
          <Text fontSize={12} color={t.textMuted} numberOfLines={1} iosRenderer="core-text">
            {`Stored as object ${note.objectKey} · plain markdown, like desktop files.`}
          </Text>
        </Card>
      )}
    </Screen>
  )
}
