// Domain types mirroring crates/core (see ../crates/core/src).
// Ids are strings on the wire: desktop ids are BIGINTs from MySQL, and JSON
// numbers lose precision past 2^53, so the mobile API sends them as strings.

export type Id = string

export interface Project {
  id: Id
  name: string
  description: string | null
  archived: boolean
  createdAt: number
  updatedAt: number
}

export type TaskStatus = 'todo' | 'in_progress' | 'blocked' | 'done'
export type TaskPriority = 'low' | 'medium' | 'high' | 'urgent'

export const TASK_STATUSES: TaskStatus[] = ['todo', 'in_progress', 'blocked', 'done']
export const TASK_PRIORITIES: TaskPriority[] = ['low', 'medium', 'high', 'urgent']

export function statusLabel(status: TaskStatus): string {
  switch (status) {
    case 'todo': return 'Todo'
    case 'in_progress': return 'In progress'
    case 'blocked': return 'Blocked'
    case 'done': return 'Done'
  }
}

export function priorityLabel(priority: TaskPriority): string {
  return priority === 'urgent' ? 'Urgent' : priority[0].toUpperCase() + priority.slice(1)
}

export function nextStatus(status: TaskStatus): TaskStatus {
  const i = TASK_STATUSES.indexOf(status)
  return TASK_STATUSES[(i + 1) % TASK_STATUSES.length]
}

export interface Task {
  id: Id
  projectId: Id
  parentId: Id | null
  title: string
  status: TaskStatus
  priority: TaskPriority
  /** Unix seconds, or null. */
  dueAt: number | null
  branch: string | null
  tags: string[]
  /** GitHub issue number when this task is synced from an issue. */
  issueNumber: number | null
  createdAt: number
  updatedAt: number
}

export type NoteKind = 'note' | 'todo' | 'script' | 'sql'
export const NOTE_KINDS: NoteKind[] = ['note', 'todo', 'script', 'sql']

export function noteKindLabel(kind: NoteKind): string {
  switch (kind) {
    case 'note': return 'Note'
    case 'todo': return 'Todo'
    case 'script': return 'Script'
    case 'sql': return 'SQL'
  }
}

export interface Note {
  id: Id
  projectId: Id
  /** A task's oldest note is its description (desktop rule, CLAUDE.md). */
  taskId: Id | null
  kind: NoteKind
  title: string
  /** Markdown body. On desktop this lives in object storage under objectKey. */
  body: string
  objectKey: string | null
  updatedAt: number
  /** Local-only hydration flag (never sent to the server). False when the note
   * came from `GET /projects/:id/notes?bodies=false` and `body` has not been
   * fetched yet; undefined counts as loaded (older cached data, local edits). */
  bodyLoaded?: boolean
}

/** True when `note.body` is safe to render, search or edit. */
export function isNoteBodyLoaded(note: Note): boolean {
  return note.bodyLoaded !== false
}

export interface Repo {
  id: Id
  projectId: Id
  name: string
  /** Path on the desktop machine. Shown muted; mobile never opens it. */
  path: string
}

export interface Attachment {
  id: Id
  projectId: Id
  taskId: Id | null
  name: string
  objectKey: string | null
  sizeBytes: number
  isLinked: boolean
  createdAt: number
}

export type CredentialKind = 'password' | 'api_key' | 'token' | 'ssh_key' | 'other'

export function credentialKindLabel(kind: CredentialKind): string {
  switch (kind) {
    case 'password': return 'Password'
    case 'api_key': return 'API key'
    case 'token': return 'Token'
    case 'ssh_key': return 'SSH key'
    case 'other': return 'Other'
  }
}

/** Metadata only. The secret value never lives in this struct — same rule as
 * desktop core::CredentialMeta. Reveal happens through the API, on demand. */
export interface CredentialMeta {
  id: Id
  projectId: Id
  label: string
  kind: CredentialKind
  username: string
  host: string
  createdAt: number
}

export type CommitLinkStatus = 'linked' | 'needs_migration' | 'cherry_picked' | 'deployed' | 'missing'

export function commitStatusLabel(status: CommitLinkStatus): string {
  switch (status) {
    case 'linked': return 'Linked'
    case 'needs_migration': return 'Needs migration'
    case 'cherry_picked': return 'Cherry-picked'
    case 'deployed': return 'Deployed'
    case 'missing': return 'Missing'
  }
}

export interface CommitLink {
  id: Id
  taskId: Id
  repoId: Id
  hash: string
  status: CommitLinkStatus
  note: string | null
  createdAt: number
}

export interface TimesheetRow {
  id: Id
  projectId: Id
  month: string
  title: string
  dateFrom: string
  dateTo: string
  hours: number | null
  commitCount: number
}

/** Tag rules ported from core::normalize_tag (≤32 chars, no commas/control,
 * whitespace collapsed, unique ignoring case, sorted ignoring case). */
export function normalizeTag(raw: string): string | null {
  if (raw.includes(',') || [...raw].some((c) => c < ' ' && c !== '\t' && c !== '\n')) return null
  const tag = raw.trim().split(/\s+/).filter(Boolean).join(' ')
  if (tag === '' || [...tag].length > 32) return null
  return tag
}

export function normalizeTags(raw: string[]): string[] {
  const out: string[] = []
  for (const item of raw) {
    const tag = normalizeTag(item)
    if (tag !== null && !out.some((t) => t.toLowerCase() === tag.toLowerCase())) out.push(tag)
  }
  out.sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase()))
  return out
}

/** Extensions that could run code if handed to an OS "open" action. Ported
 * from core::is_launch_risky; mobile shows a badge instead of opening these. */
const RISKY_EXTENSIONS = new Set([
  'exe', 'com', 'bat', 'cmd', 'ps1', 'psm1', 'vbs', 'vbe', 'js', 'jse', 'wsf', 'wsh', 'msi',
  'msp', 'scr', 'pif', 'lnk', 'url', 'reg', 'hta', 'cpl', 'jar', 'dll', 'sh', 'bash', 'command',
  'app', 'pkg', 'dmg', 'run', 'bin', 'appimage', 'desktop', 'scpt', 'workflow',
])

export function isLaunchRisky(fileName: string): boolean {
  const name = fileName.trim().replace(/[. ]+$/, '')
  const dot = name.lastIndexOf('.')
  if (dot <= 0) return true
  return RISKY_EXTENSIONS.has(name.slice(dot + 1).toLowerCase())
}

/** Ids for locally created rows, sent to the sync server as strings and
 * stored there as MySQL BIGINTs. Kept as decimal digits within JS's safe
 * integer range (Date.now() * 1000 is ~1.8e15) so parsing never loses
 * precision; the random suffix keeps same-millisecond rows apart. */
export function newId(): Id {
  return String(Date.now() * 1000 + Math.floor(Math.random() * 1000))
}

export function nowSeconds(): number {
  return Math.floor(Date.now() / 1000)
}

export function formatDate(seconds: number | null): string {
  if (seconds === null) return '—'
  const d = new Date(seconds * 1000)
  return d.toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' })
}

export function formatDue(seconds: number | null, status?: TaskStatus): string {
  if (seconds === null) return 'No due date'
  if (status === 'done') return `Due ${formatDate(seconds)}`
  const now = new Date()
  const due = new Date(seconds * 1000)
  const startOf = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime()
  const days = Math.round((startOf(due) - startOf(now)) / 86400000)
  if (days < 0) return `Overdue · ${formatDate(seconds)}`
  if (days === 0) return 'Due today'
  if (days === 1) return 'Due tomorrow'
  return `Due ${formatDate(seconds)}`
}

/** Overdue = due date is before the start of today (UTC) and unfinished.
 * Mirrors crates/app/src/task_detail.rs; a task due today is never overdue. */
export function isOverdue(task: Task): boolean {
  if (task.dueAt === null || task.status === 'done') return false
  const now = Math.floor(Date.now() / 1000)
  return task.dueAt < now - (((now % 86400) + 86400) % 86400)
}

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}

/** 'YYYY-MM-DD' from a text field, or null when it is not a real date. */
export function parseDateInput(text: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text.trim())
  if (m === null) return null
  const ms = Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3]))
  const d = new Date(ms)
  if (d.getUTCFullYear() !== Number(m[1]) || d.getUTCMonth() !== Number(m[2]) - 1 || d.getUTCDate() !== Number(m[3])) return null
  return Math.floor(ms / 1000)
}

export function toDateInput(seconds: number | null): string {
  if (seconds === null) return ''
  const d = new Date(seconds * 1000)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`
}

/** Depth-first flattening of a task tree, respecting collapsed ids. */
export interface FlatTask { task: Task; depth: number }

export function flattenTasks(tasks: Task[], collapsed: ReadonlySet<Id>): FlatTask[] {
  const byParent = new Map<Id | null, Task[]>()
  for (const t of tasks) {
    const list = byParent.get(t.parentId) ?? []
    list.push(t)
    byParent.set(t.parentId, list)
  }
  const out: FlatTask[] = []
  const walk = (parentId: Id | null, depth: number) => {
    for (const t of byParent.get(parentId) ?? []) {
      out.push({ task: t, depth })
      if (!collapsed.has(t.id)) walk(t.id, depth + 1)
    }
  }
  walk(null, 0)
  // Orphans (parent missing/filtered out) still show, at the end.
  const seen = new Set(out.map((f) => f.task.id))
  for (const t of tasks) if (!seen.has(t.id)) out.push({ task: t, depth: 0 })
  return out
}

export function descendantIds(tasks: Task[], root: Id): Id[] {
  const out: Id[] = []
  let frontier = [root]
  while (frontier.length > 0) {
    const next: Id[] = []
    for (const t of tasks) {
      if (t.parentId !== null && frontier.includes(t.parentId)) {
        out.push(t.id)
        next.push(t.id)
      }
    }
    frontier = next
  }
  return out
}

export function childCount(tasks: Task[], id: Id): number {
  return tasks.filter((t) => t.parentId === id).length
}

/** The workspace data tree mirrored from the server (no local demo content). */
export interface WorkspaceData {
  projects: Project[]
  tasks: Task[]
  notes: Note[]
  repos: Repo[]
  attachments: Attachment[]
  credentials: CredentialMeta[]
  commitLinks: CommitLink[]
  timesheetRows: TimesheetRow[]
}

/** Used only before the first successful sign-in; the workspace is hidden then. */
export function emptyWorkspace(): WorkspaceData {
  return {
    projects: [],
    tasks: [],
    notes: [],
    repos: [],
    attachments: [],
    credentials: [],
    commitLinks: [],
    timesheetRows: [],
  }
}
