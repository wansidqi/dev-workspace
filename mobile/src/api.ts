import type {
  Attachment, CommitLink, CredentialMeta, Note, Project, Repo, Task, TimesheetRow,
} from './domain'
import type { DemoData } from './demo'

// REST client for the DevSpace server (`crates/server`, see README.md).
//
// Sign-in is Google sign-in brokered by the server. On Android the native
// Credential Manager picker returns a Google ID token, which the server
// verifies and exchanges for a per-device session token used as the bearer
// for every request; elsewhere (or when the server has no Web client
// configured) the older device flow applies: start it, show the user code,
// open the verification URL, poll until approved. Until sign-in (or a base
// URL + token) is configured, the app runs on the seeded local store
// (demo.ts) and never calls the server.
//
// Ids travel as strings (BIGINT precision). Writes are best-effort from the
// UI's point of view: the local store is updated first, then the request is
// sent; failures are reported to the caller and shown in Settings.

export interface ApiConfig {
  baseUrl: string
  token: string | null
}

function url(config: ApiConfig, path: string): string {
  return `${config.baseUrl.replace(/\/+$/, '')}${path}`
}

type FetchInit = NonNullable<Parameters<typeof fetch>[1]>

async function request<T>(config: ApiConfig, path: string, init?: FetchInit): Promise<T> {
  const headers: Record<string, string> = { Accept: 'application/json' }
  if (config.token !== null && config.token !== '') headers.Authorization = `Bearer ${config.token}`
  let response: Awaited<ReturnType<typeof fetch>>
  try {
    response = await fetch(url(config, path), { ...init, headers: { ...headers, ...(init?.headers ?? {}) } })
  } catch {
    throw new Error('Could not reach the server. Check the base URL in Settings.')
  }
  if (!response.ok) {
    // The server sends {"error": "..."} with a safe, user-facing message
    // (e.g. "wrong PIN"); fall back to the status when the body is not JSON.
    let message = `Server answered with status ${response.status} for ${path}`
    try {
      const body = (await response.json()) as { error?: unknown }
      if (typeof body.error === 'string' && body.error !== '') message = body.error
    } catch { /* not JSON */ }
    throw new Error(message)
  }
  return (await response.json()) as T
}

const json = (body: unknown): FetchInit => ({
  method: 'POST',
  headers: { 'Content-Type': 'application/json' },
  body: JSON.stringify(body),
})

const patch = (body: unknown): FetchInit => ({
  method: 'PATCH',
  headers: { 'Content-Type': 'application/json' },
  body: JSON.stringify(body),
})

export async function ping(config: ApiConfig): Promise<void> {
  await request<unknown>(config, '/health')
}

// ---- Google sign-in (native Android ID token, brokered by the server) ----

export interface AndroidAuthConfig {
  webClientId: string
  nonce: string
}

/** Native sign-in parameters: Web client ID + one-time nonce. Public route. */
export async function androidSignInConfig(config: ApiConfig): Promise<AndroidAuthConfig> {
  return request<AndroidAuthConfig>(config, '/auth/google/android')
}

/** Exchanges a Credential Manager ID token for a session. Public route.
 * The ID token travels in the request body over the server connection and
 * is never logged or stored by this client. */
export async function googleAndroidSignIn(
  config: ApiConfig,
  idToken: string,
  nonce: string,
): Promise<AuthSession> {
  return request<AuthSession>(config, '/auth/google/android', json({ idToken, nonce }))
}

// ---- Google sign-in (device flow fallback, brokered by the server) ----

export interface AuthUser {
  id: string
  email: string
  name: string
}

export interface AuthSession {
  token: string
  user: AuthUser
}

export interface DeviceStart {
  deviceCode: string
  userCode: string
  verificationUrl: string
  interval: number
  expiresIn: number
}

export type DevicePoll =
  | { status: 'pending' }
  | { status: 'slow_down'; interval?: number }
  | { status: 'ok'; token: string; user: AuthUser }

/** Starts a device sign-in. Public route: no token needed. */
export async function deviceSignInStart(config: ApiConfig): Promise<DeviceStart> {
  return request<DeviceStart>(config, '/auth/google/device/start', json({}))
}

/** One poll of a device sign-in. Public route: no token needed. */
export async function deviceSignInPoll(config: ApiConfig, deviceCode: string): Promise<DevicePoll> {
  return request<DevicePoll>(config, '/auth/google/device/poll', json({ deviceCode }))
}

/** Revokes this device's session on the server. */
export async function signOut(config: ApiConfig): Promise<void> {
  await request<unknown>(config, '/auth/signout', json({}))
}

export async function loadAll(config: ApiConfig): Promise<DemoData> {
  const projects = await request<Project[]>(config, '/projects?includeArchived=true')
  const perProject = await Promise.all(projects.map(async (p) => {
    const [tasks, notes, repos, attachments, credentials, timesheetRows] = await Promise.all([
      request<Task[]>(config, `/projects/${p.id}/tasks`),
      // Metadata only: reading every note body from object storage is slow.
      // Each body is fetched on demand with getNote (see store hydration).
      request<Note[]>(config, `/projects/${p.id}/notes?bodies=false`),
      request<Repo[]>(config, `/projects/${p.id}/repos`),
      request<Attachment[]>(config, `/projects/${p.id}/attachments`),
      request<CredentialMeta[]>(config, `/projects/${p.id}/credentials`),
      request<TimesheetRow[]>(config, `/projects/${p.id}/timesheet`),
    ])
    return { tasks, notes, repos, attachments, credentials, timesheetRows }
  }))
  const commitLinks = await request<CommitLink[]>(config, '/commit-links')
  const merge = <K extends keyof DemoData>(key: K): DemoData[K] =>
    perProject.flatMap((x) => x[key as 'tasks']) as DemoData[K]
  return {
    projects,
    tasks: merge('tasks'),
    notes: merge('notes').map((note) => ({ ...note, body: '', bodyLoaded: false })),
    repos: merge('repos'),
    attachments: merge('attachments'),
    credentials: merge('credentials'),
    commitLinks,
    timesheetRows: merge('timesheetRows'),
  }
}

export function pushProject(config: ApiConfig, project: Project): Promise<unknown> {
  return request(config, '/projects', json(project))
}

export function patchProject(config: ApiConfig, id: string, body: Partial<Project>): Promise<unknown> {
  return request(config, `/projects/${id}`, patch(body))
}

export function pushTask(config: ApiConfig, task: Task): Promise<unknown> {
  return request(config, '/tasks', json(task))
}

export function patchTask(config: ApiConfig, id: string, body: Partial<Task>): Promise<unknown> {
  return request(config, `/tasks/${id}`, patch(body))
}

export function deleteTask(config: ApiConfig, id: string): Promise<unknown> {
  return request(config, `/tasks/${id}`, { method: 'DELETE' })
}

export function pushNote(config: ApiConfig, note: Note): Promise<unknown> {
  // bodyLoaded is a local hydration flag, not part of the wire contract.
  const { bodyLoaded: _bodyLoaded, ...wire } = note
  return request(config, '/notes', json(wire))
}

/** One note including its markdown body (object storage read on the server). */
export function getNote(config: ApiConfig, id: string): Promise<Note> {
  return request<Note>(config, `/notes/${id}`)
}

export function patchNote(config: ApiConfig, id: string, body: { title?: string; kind?: Note['kind']; body?: string }): Promise<unknown> {
  return request(config, `/notes/${id}`, patch(body))
}

/** Metadata only — the server never lists secret values. */
export function pushCredentialMeta(config: ApiConfig, credential: CredentialMeta): Promise<unknown> {
  return request(config, '/credentials', json(credential))
}

/** The one call that returns a secret. The vault PIN goes in a header and is
 * never part of the URL; the server derives the key per request. The client
 * keeps the returned value on screen briefly and never persists it. */
export function revealCredential(config: ApiConfig, id: string, pin: string): Promise<{ value: string }> {
  return request<{ value: string }>(config, `/credentials/${id}/secret`, {
    headers: { 'X-Vault-Pin': pin },
  })
}

