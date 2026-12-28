import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react'
import type { ReactNode } from 'react'
import { MMKV } from 'nitro-mmkv'
import type {
  CredentialMeta, Id, Note, Project, Task,
} from './domain'
import { descendantIds, newId, normalizeTags, nowSeconds } from './domain'
import { seedDemoData } from './demo'
import type { DemoData } from './demo'
import * as api from './api'
import type { ThemeMode } from './theme'

// Local-first store. One state tree holds the whole workspace cache; in demo
// mode it is the only store, in API mode it is a cache in front of the server.
// Persisted to MMKV as JSON (unencrypted — app-scoped cache/settings). The
// bearer token is the device's revocable Google sign-in session; it is stored
// here so the phone stays signed in until Sign out, never a Google password.
// Secret vault values are never stored on the device.

export interface Settings {
  baseUrl: string
  themeMode: ThemeMode
  reduceTransparency: boolean
  /** Per-device session token from Google sign-in (or a static fallback). */
  token: string | null
  connected: boolean
}

export interface WorkspaceState extends DemoData {
  settings: Settings
  /** Last sync/API error, shown in Settings. */
  syncError: string | null
  syncing: boolean
}

interface KeyValue {
  get(key: string): string | undefined
  set(key: string, value: string): void
  remove(key: string): void
}

class MemoryKV implements KeyValue {
  private map = new Map<string, string>()
  get(key: string) { return this.map.get(key) }
  set(key: string, value: string) { this.map.set(key, value) }
  remove(key: string) { this.map.delete(key) }
}

let kvCache: KeyValue | null = null
function kv(): KeyValue {
  if (kvCache !== null) return kvCache
  try {
    const store = new MMKV({ id: 'devspace' })
    kvCache = {
      get: (k) => store.getString(k),
      set: (k, v) => store.set(k, v),
      remove: (k) => { store.remove(k) },
    }
  } catch {
    // No native store (e.g. plain Node tooling): keep working in-memory.
    kvCache = new MemoryKV()
  }
  return kvCache
}

const DATA_KEY = 'workspace.v1'
const SETTINGS_KEY = 'settings.v1'

// Workspace writes are JSON.stringify + MMKV, so coalesce bursts of state
// changes (including note-body hydration) into one write after a short quiet
// period instead of serializing the whole workspace on every keystroke.
const PERSIST_DEBOUNCE_MS = 450
// Small concurrency for the post-connect note-body hydration pass.
const HYDRATION_CONCURRENCY = 3

function loadInitial(): WorkspaceState {
  const defaults: Settings = {
    baseUrl: '',
    themeMode: 'system',
    reduceTransparency: false,
    token: null,
    connected: false,
  }
  let settings = defaults
  try {
    const raw = kv().get(SETTINGS_KEY)
    if (raw !== undefined) settings = { ...defaults, ...(JSON.parse(raw) as Partial<Settings>), connected: false }
  } catch { /* keep defaults */ }

  let data: DemoData
  try {
    const raw = kv().get(DATA_KEY)
    data = raw !== undefined ? (JSON.parse(raw) as DemoData) : seedDemoData()
  } catch {
    data = seedDemoData()
  }
  return { ...data, settings, syncError: null, syncing: false }
}

export interface StoreActions {
  setThemeMode(mode: ThemeMode): void
  setReduceTransparency(value: boolean): void
  setBaseUrl(url: string): void
  setToken(token: string | null): void
  connect(overrides?: { baseUrl: string; token: string | null }): Promise<void>
  disconnect(): void
  /** Revokes the session on the server (best effort), forgets the token and
   * returns to the demo workspace. */
  signOut(): Promise<void>
  resetDemoData(): void

  createProject(name: string, description: string): Project
  setProjectArchived(id: Id, archived: boolean): void

  createTask(projectId: Id, parentId: Id | null, title: string, priority: Task['priority']): Task
  updateTask(id: Id, changes: Partial<Task>): void
  cycleTaskStatus(id: Id): void
  deleteTask(id: Id): void

  createNote(projectId: Id, taskId: Id | null, title: string, kind: Note['kind']): Note
  updateNote(id: Id, changes: { title?: string; kind?: Note['kind']; body?: string }): void
  /** Make sure a note's body has been fetched (connected mode only). Resolves
   * once the body is in the store; rejects with a user-facing message. */
  ensureNoteBody(id: Id): Promise<void>

  createCredentialMeta(projectId: Id, label: string, kind: CredentialMeta['kind'], username: string, host: string): CredentialMeta
  revealCredential(id: Id, pin: string): Promise<string>
}

interface StoreContextValue {
  state: WorkspaceState
  actions: StoreActions
}

const StoreContext = createContext<StoreContextValue | null>(null)

export function useStore(): StoreContextValue {
  const ctx = useContext(StoreContext)
  if (ctx === null) throw new Error('useStore must be used inside StoreProvider')
  return ctx
}

export function StoreProvider({ children }: { children: ReactNode }) {
  const [state, setState] = useState<WorkspaceState>(loadInitial)
  const stateRef = useRef(state)
  stateRef.current = state
  const persistTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  // Each connect/disconnect/reset starts a new hydration generation; results
  // from an older generation are discarded.
  const hydrationGen = useRef(0)
  // In-flight body requests keyed by note id, so the background pass and an
  // open NoteScreen share one fetch instead of racing.
  const hydrationInFlight = useRef<Map<Id, Promise<void>>>(new Map())

  const persistNow = useCallback((s: WorkspaceState) => {
    const { settings, syncError: _s, syncing: _y, ...data } = s
    try {
      kv().set(DATA_KEY, JSON.stringify(data))
      // Keep the session token so the phone stays signed in across launches.
      const { connected: _c, ...persisted } = settings
      kv().set(SETTINGS_KEY, JSON.stringify(persisted))
    } catch { /* storage unavailable: the session still works in-memory */ }
  }, [])

  // Persist data + settings (including the session token) shortly after the
  // last change.
  useEffect(() => {
    if (persistTimer.current !== null) clearTimeout(persistTimer.current)
    persistTimer.current = setTimeout(() => {
      persistTimer.current = null
      persistNow(stateRef.current)
    }, PERSIST_DEBOUNCE_MS)
    return () => {
      if (persistTimer.current !== null) {
        clearTimeout(persistTimer.current)
        persistTimer.current = null
      }
    }
  }, [state, persistNow])

  // Flush a pending write when the provider unmounts.
  useEffect(() => () => {
    persistNow(stateRef.current)
  }, [persistNow])

  const mutate = useCallback((fn: (s: WorkspaceState) => Partial<WorkspaceState>) => {
    setState((prev) => ({ ...prev, ...fn(prev) }))
  }, [])

  const push = useCallback((label: string, run: (config: api.ApiConfig) => Promise<unknown>) => {
    const { settings } = stateRef.current
    if (!settings.connected || settings.baseUrl === '') return
    run({ baseUrl: settings.baseUrl, token: settings.token }).catch((e: unknown) => {
      mutate(() => ({ syncError: `${label}: ${e instanceof Error ? e.message : 'sync failed'}` }))
    })
  }, [mutate])

  const config = useCallback((): api.ApiConfig => ({
    baseUrl: stateRef.current.settings.baseUrl,
    token: stateRef.current.settings.token,
  }), [])

  const invalidateHydration = useCallback((): number => {
    hydrationGen.current += 1
    hydrationInFlight.current = new Map()
    return hydrationGen.current
  }, [])

  // Fetch one note body for hydration generation `gen`. `cfg` is passed in so
  // the post-connect pass does not depend on the new settings having rendered
  // into stateRef yet.
  const fetchNoteBody = useCallback((id: Id, gen: number, cfg: api.ApiConfig): Promise<void> => {
    const pending = hydrationInFlight.current.get(id)
    if (pending !== undefined) return pending
    if (gen !== hydrationGen.current) return Promise.resolve()
    let promise: Promise<void>
    const run = async () => {
      const fetched = await api.getNote(cfg, id)
      if (gen !== hydrationGen.current) return
      setState((prev) => {
        const target = prev.notes.find((n) => n.id === id)
        // Deleted meanwhile, or already loaded/edited locally: never clobber
        // a body the user changed while this request was in flight.
        if (target === undefined || target.bodyLoaded !== false) return prev
        return {
          ...prev,
          notes: prev.notes.map((n) => (n.id === id
            ? { ...n, body: fetched.body, objectKey: fetched.objectKey ?? n.objectKey, bodyLoaded: true }
            : n)),
        }
      })
    }
    promise = run()
    hydrationInFlight.current.set(id, promise)
    const clear = () => {
      if (hydrationInFlight.current.get(id) === promise) hydrationInFlight.current.delete(id)
    }
    promise.then(clear, clear)
    return promise
  }, [])

  // Background pass after connect: hydrates note bodies a few at a time so
  // full-text note search fills in, stopping on disconnect/reset/reconnect.
  const hydrateNotesInBackground = useCallback(async (ids: Id[], gen: number, cfg: api.ApiConfig) => {
    let next = 0
    const worker = async () => {
      while (next < ids.length) {
        if (gen !== hydrationGen.current) return
        const id = ids[next]
        next += 1
        try {
          await fetchNoteBody(id, gen, cfg)
        } catch {
          // Leave bodyLoaded false: opening the note retries, and the next
          // connect runs the pass again.
        }
      }
    }
    await Promise.all(Array.from({ length: Math.min(HYDRATION_CONCURRENCY, ids.length) }, () => worker()))
  }, [fetchNoteBody])

  const actions = useMemo<StoreActions>(() => ({
    setThemeMode: (mode) => mutate((s) => ({ settings: { ...s.settings, themeMode: mode } })),
    setReduceTransparency: (value) => mutate((s) => ({ settings: { ...s.settings, reduceTransparency: value } })),
    setBaseUrl: (url) => {
      invalidateHydration()
      mutate((s) => ({ syncing: false, settings: { ...s.settings, baseUrl: url, connected: false } }))
    },
    setToken: (token) => {
      invalidateHydration()
      mutate((s) => ({ syncing: false, settings: { ...s.settings, token } }))
    },

    connect: async (overrides) => {
      // Settings passes fresh field values: setState has not landed yet when
      // this runs, so reading stateRef here would use the previous URL/token.
      const cfg = overrides ?? config()
      const gen = invalidateHydration()
      mutate((s) => ({
        syncing: true,
        syncError: null,
        settings: overrides === undefined
          ? s.settings
          : { ...s.settings, baseUrl: overrides.baseUrl, token: overrides.token },
      }))
      try {
        const data = await api.loadAll(cfg)
        if (gen !== hydrationGen.current) return
        mutate((s) => ({
          ...data,
          syncing: false,
          settings: { ...s.settings, baseUrl: cfg.baseUrl, token: cfg.token, connected: true },
        }))
        // loadAll returns note metadata only (bodies are empty, bodyLoaded
        // false). Fill the bodies in the background; NoteScreen fetches on
        // demand from the same in-flight map.
        const pendingIds = data.notes.filter((n) => n.bodyLoaded === false).map((n) => n.id)
        void hydrateNotesInBackground(pendingIds, gen, cfg)
      } catch (e) {
        if (gen !== hydrationGen.current) return
        mutate(() => ({
          syncing: false,
          syncError: e instanceof Error ? e.message : 'Could not connect to the server.',
        }))
      }
    },
    disconnect: () => {
      invalidateHydration()
      mutate((s) => ({ syncing: false, settings: { ...s.settings, connected: false, token: null } }))
    },
    signOut: async () => {
      const { settings } = stateRef.current
      if (settings.token !== null && settings.baseUrl !== '') {
        try {
          await api.signOut({ baseUrl: settings.baseUrl, token: settings.token })
        } catch {
          // Revocation is best effort; the local token is dropped either way.
        }
      }
      invalidateHydration()
      kv().remove(DATA_KEY)
      mutate((s) => ({
        ...seedDemoData(),
        syncing: false,
        syncError: null,
        // Keep the server URL so signing in again is one tap.
        settings: { ...s.settings, connected: false, token: null },
      }))
    },
    resetDemoData: () => {
      invalidateHydration()
      kv().remove(DATA_KEY)
      mutate((s) => ({
        ...seedDemoData(),
        syncing: false,
        settings: { ...s.settings, connected: false },
        syncError: null,
      }))
    },

    createProject: (name, description) => {
      const project: Project = {
        id: newId(), name: name.trim(), description: description.trim() === '' ? null : description.trim(),
        archived: false, createdAt: nowSeconds(), updatedAt: nowSeconds(),
      }
      mutate((s) => ({ projects: [...s.projects, project] }))
      push('create project', (c) => api.pushProject(c, project))
      return project
    },
    setProjectArchived: (id, archived) => {
      mutate((s) => ({
        projects: s.projects.map((p) => (p.id === id ? { ...p, archived, updatedAt: nowSeconds() } : p)),
      }))
      push('update project', (c) => api.patchProject(c, id, { archived, updatedAt: nowSeconds() }))
    },

    createTask: (projectId, parentId, title, priority) => {
      const now = nowSeconds()
      const task: Task = {
        id: newId(), projectId, parentId, title: title.trim(), status: 'todo', priority,
        dueAt: null, branch: null, tags: [], issueNumber: null, createdAt: now, updatedAt: now,
      }
      // A task's description is its oldest note on desktop; start one empty so
      // the task page always has somewhere to write.
      const note: Note = {
        id: newId(), projectId, taskId: task.id, kind: 'note', title: task.title,
        body: '', objectKey: null, updatedAt: now, bodyLoaded: true,
      }
      mutate((s) => ({ tasks: [...s.tasks, task], notes: [...s.notes, note] }))
      // Both are pushed: the server has no implicit description note on
      // POST /tasks, so a connected workspace would lose it on the next sync.
      push('create task', (c) => api.pushTask(c, task))
      push('create description note', (c) => api.pushNote(c, note))
      return task
    },
    updateTask: (id, changes) => {
      const normalized: Partial<Task> = { ...changes }
      if (changes.tags !== undefined) normalized.tags = normalizeTags(changes.tags)
      mutate((s) => ({
        tasks: s.tasks.map((t) => (t.id === id ? { ...t, ...normalized, updatedAt: nowSeconds() } : t)),
      }))
      push('update task', (c) => api.patchTask(c, id, normalized))
    },
    cycleTaskStatus: (id) => {
      const task = stateRef.current.tasks.find((t) => t.id === id)
      if (task === undefined) return
      const order: Task['status'][] = ['todo', 'in_progress', 'blocked', 'done']
      const next = order[(order.indexOf(task.status) + 1) % order.length]
      mutate((s) => ({
        tasks: s.tasks.map((t) => (t.id === id ? { ...t, status: next, updatedAt: nowSeconds() } : t)),
      }))
      push('update task status', (c) => api.patchTask(c, id, { status: next }))
    },
    deleteTask: (id) => {
      mutate((s) => {
        const gone = new Set([id, ...descendantIds(s.tasks, id)])
        return {
          tasks: s.tasks.filter((t) => !gone.has(t.id)),
          notes: s.notes.filter((n) => n.taskId === null || !gone.has(n.taskId)),
          attachments: s.attachments.filter((a) => a.taskId === null || !gone.has(a.taskId)),
          commitLinks: s.commitLinks.filter((l) => !gone.has(l.taskId)),
        }
      })
      push('delete task', (c) => api.deleteTask(c, id))
    },

    createNote: (projectId, taskId, title, kind) => {
      const note: Note = {
        id: newId(), projectId, taskId, kind, title: title.trim(),
        body: '', objectKey: null, updatedAt: nowSeconds(), bodyLoaded: true,
      }
      mutate((s) => ({ notes: [...s.notes, note] }))
      push('create note', (c) => api.pushNote(c, note))
      return note
    },
    updateNote: (id, changes) => {
      mutate((s) => ({
        notes: s.notes.map((n) => (n.id === id ? { ...n, ...changes, updatedAt: nowSeconds(), bodyLoaded: true } : n)),
      }))
      push('update note', (c) => api.patchNote(c, id, changes))
    },
    ensureNoteBody: async (id) => {
      const note = stateRef.current.notes.find((n) => n.id === id)
      if (note === undefined || note.bodyLoaded !== false) return
      const gen = hydrationGen.current
      const pending = hydrationInFlight.current.get(id)
      if (pending !== undefined) return pending
      const { settings } = stateRef.current
      if (!settings.connected || settings.baseUrl === '') {
        throw new Error('Note text has not been downloaded yet. Connect to the server in Settings to load it.')
      }
      await fetchNoteBody(id, gen, { baseUrl: settings.baseUrl, token: settings.token })
    },

    createCredentialMeta: (projectId, label, kind, username, host) => {
      const meta: CredentialMeta = {
        id: newId(), projectId, label: label.trim(), kind,
        username: username.trim(), host: host.trim(), createdAt: nowSeconds(),
      }
      mutate((s) => ({ credentials: [...s.credentials, meta] }))
      // Metadata only: there is deliberately no secret value to send. Setting
      // the secret itself happens on desktop (or a future set-secret call).
      push('add credential', (c) => api.pushCredentialMeta(c, meta))
      return meta
    },
    revealCredential: async (id, pin) => {
      const { value } = await api.revealCredential(config(), id, pin)
      return value
    },
  }), [config, fetchNoteBody, hydrateNotesInBackground, invalidateHydration, mutate, push])

  // Stay signed in across launches: a saved session token with a server URL
  // reconnects once on mount (the token was revoked on Sign out, so it is
  // only present for an active session).
  const autoConnectTried = useRef(false)
  useEffect(() => {
    if (autoConnectTried.current) return
    autoConnectTried.current = true
    const s = stateRef.current.settings
    if (!s.connected && s.token !== null && s.baseUrl !== '') {
      void actions.connect({ baseUrl: s.baseUrl, token: s.token })
    }
    // Run once on mount; actions is stable enough for this single call.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  const value = useMemo(() => ({ state, actions }), [state, actions])
  return <StoreContext.Provider value={value}>{children}</StoreContext.Provider>
}

