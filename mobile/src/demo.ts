import type {
  Attachment, CommitLink, CredentialMeta, Note, Project, Repo, Task, TimesheetRow,
} from './domain'
import { nowSeconds } from './domain'

export interface DemoData {
  projects: Project[]
  tasks: Task[]
  notes: Note[]
  repos: Repo[]
  attachments: Attachment[]
  credentials: CredentialMeta[]
  commitLinks: CommitLink[]
  timesheetRows: TimesheetRow[]
}

const DAY = 86400

function at(daysFromNow: number): number {
  const d = new Date()
  d.setHours(12, 0, 0, 0)
  return Math.floor(d.getTime() / 1000) + daysFromNow * DAY
}

/** Sample workspace so the app is fully usable with no server configured.
 * Dates are relative to first launch, so "overdue" and "due today" always
 * have examples. This is demo data only — Connect in Settings to sync. */
export function seedDemoData(): DemoData {
  const now = nowSeconds()

  const projects: Project[] = [
    { id: 'p_devspace', name: 'DevSpace', description: 'Local-first developer workspace (desktop GPUI app + this mobile companion)', archived: false, createdAt: now - 90 * DAY, updatedAt: now - DAY },
    { id: 'p_client', name: 'Acme client portal', description: 'Client site: billing, documents, support inbox', archived: false, createdAt: now - 45 * DAY, updatedAt: now - 2 * DAY },
    { id: 'p_old', name: 'Legacy intranet (archived)', description: null, archived: true, createdAt: now - 400 * DAY, updatedAt: now - 200 * DAY },
  ]

  const tasks: Task[] = [
    { id: 't_ship', projectId: 'p_devspace', parentId: null, title: 'Ship the mobile companion', status: 'in_progress', priority: 'urgent', dueAt: at(0), branch: 'feature/mobile', tags: ['mobile', 'nitro-ui'], issueNumber: 42, createdAt: now - 20 * DAY, updatedAt: now },
    { id: 't_ship_api', projectId: 'p_devspace', parentId: 't_ship', title: 'Design the sync API contract', status: 'done', priority: 'high', dueAt: at(-2), branch: null, tags: ['api'], issueNumber: null, createdAt: now - 18 * DAY, updatedAt: now - 2 * DAY },
    { id: 't_ship_screens', projectId: 'p_devspace', parentId: 't_ship', title: 'Build project / task / note screens', status: 'in_progress', priority: 'high', dueAt: at(1), branch: null, tags: ['mobile'], issueNumber: null, createdAt: now - 10 * DAY, updatedAt: now - DAY },
    { id: 't_ship_vault', projectId: 'p_devspace', parentId: 't_ship', title: 'Vault: metadata-first, reveal via API only', status: 'todo', priority: 'medium', dueAt: at(4), branch: null, tags: ['mobile', 'security'], issueNumber: null, createdAt: now - 10 * DAY, updatedAt: now - DAY },
    { id: 't_backup', projectId: 'p_devspace', parentId: null, title: 'Nightly backup verification on the NAS', status: 'blocked', priority: 'medium', dueAt: at(-1), branch: null, tags: ['ops'], issueNumber: null, createdAt: now - 30 * DAY, updatedAt: now - 3 * DAY },
    { id: 't_search', projectId: 'p_devspace', parentId: null, title: 'Global search across notes and commits', status: 'todo', priority: 'low', dueAt: null, branch: null, tags: ['search'], issueNumber: 17, createdAt: now - 12 * DAY, updatedAt: now - 12 * DAY },
    { id: 't_billing', projectId: 'p_client', parentId: null, title: 'Billing export: CSV matches the accountant sheet', status: 'in_progress', priority: 'high', dueAt: at(2), branch: 'billing-csv', tags: ['backend'], issueNumber: null, createdAt: now - 8 * DAY, updatedAt: now },
    { id: 't_billing_fix', projectId: 'p_client', parentId: 't_billing', title: 'Fix rounding on partial months', status: 'todo', priority: 'urgent', dueAt: at(-3), branch: null, tags: ['backend', 'bug'], issueNumber: null, createdAt: now - 6 * DAY, updatedAt: now - DAY },
    { id: 't_docs', projectId: 'p_client', parentId: null, title: 'Hand-over documents for the client', status: 'done', priority: 'low', dueAt: at(-7), branch: null, tags: ['docs'], issueNumber: null, createdAt: now - 20 * DAY, updatedAt: now - 7 * DAY },
  ]

  const notes: Note[] = [
    {
      id: 'n_ship_desc', projectId: 'p_devspace', taskId: 't_ship', kind: 'note', title: 'Ship the mobile companion',
      body: `# Mobile companion

A read-and-triage companion for DevSpace. The desktop stays the full
workspace (git, terminal, vault reveal); mobile covers the train ride:

- [x] Projects, task tree, status cycling
- [x] Notes with preview and editing
- [ ] Sync API on the server side
- [ ] Push notifications for overdue tasks

> GitHub issues are tasks on desktop, so they arrive here as tasks with a
> **#number** chip. Editing a linked task syncs back after a short debounce.
`,
      objectKey: 'devspace/projects/ship-mobile.md', updatedAt: now - DAY,
    },
    {
      id: 'n_standup', projectId: 'p_devspace', taskId: null, kind: 'todo', title: 'Standup notes',
      body: `- [x] Yesterday: landed the MySQL object-storage branch
- [x] Today: mobile screens
- [ ] Blocked on: backup verification (NAS SMART warnings)
`,
      objectKey: 'devspace/projects/standup.md', updatedAt: now,
    },
    {
      id: 'n_query', projectId: 'p_devspace', taskId: null, kind: 'sql', title: 'Open tasks per project',
      body: '```sql\nSELECT p.name, COUNT(*) AS open_tasks\nFROM projects p\nJOIN tasks t ON t.project_id = p.id\nWHERE t.status <> \'done\'\nGROUP BY p.name;\n```\n',
      objectKey: 'devspace/projects/open-tasks.sql', updatedAt: now - 5 * DAY,
    },
    {
      id: 'n_billing_desc', projectId: 'p_client', taskId: 't_billing', kind: 'note', title: 'Billing export',
      body: 'The accountant sheet has one column per line item. Our export must match column order exactly, including the totals row.\n\nPartial months round **per day**, then sum — that is the bug in the subtask below.\n',
      objectKey: 'acme/projects/billing.md', updatedAt: now - DAY,
    },
  ]

  const repos: Repo[] = [
    { id: 'r_devspace', projectId: 'p_devspace', name: 'dev-workspace', path: 'D:\\coding\\dev-workspace' },
    { id: 'r_portal', projectId: 'p_client', name: 'acme-portal', path: '/srv/acme/portal' },
  ]

  const attachments: Attachment[] = [
    { id: 'a_spec', projectId: 'p_devspace', taskId: 't_ship', name: 'mobile-companion-spec.pdf', objectKey: 'devspace/attachments/spec.pdf', sizeBytes: 248120, isLinked: false, createdAt: now - 9 * DAY },
    { id: 'a_sheet', projectId: 'p_client', taskId: 't_billing', name: 'accountant-columns-2026.xlsx', objectKey: 'acme/attachments/sheet.xlsx', sizeBytes: 48210, isLinked: false, createdAt: now - 4 * DAY },
    { id: 'a_setup', projectId: 'p_devspace', taskId: null, name: 'setup-dev-machine.ps1', objectKey: 'devspace/attachments/setup.ps1', sizeBytes: 3912, isLinked: false, createdAt: now - 60 * DAY },
  ]

  const credentials: CredentialMeta[] = [
    { id: 'c_mysql', projectId: 'p_devspace', label: 'MySQL (shared db)', kind: 'password', username: 'devspace', host: 'db.internal:3306', createdAt: now - 80 * DAY },
    { id: 'c_gh', projectId: 'p_devspace', label: 'GitHub token', kind: 'token', username: 'sidqi', host: 'github.com', createdAt: now - 70 * DAY },
    { id: 'c_prod', projectId: 'p_client', label: 'Production deploy key', kind: 'ssh_key', username: 'deploy', host: 'portal.acme.test', createdAt: now - 30 * DAY },
  ]

  const commitLinks: CommitLink[] = [
    { id: 'cl_1', taskId: 't_ship_api', repoId: 'r_devspace', hash: 'a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4', status: 'deployed', note: 'API contract v1', createdAt: now - 2 * DAY },
    { id: 'cl_2', taskId: 't_billing', repoId: 'r_portal', hash: 'f00dbabe1234567890abcdef1234567890abcdef', status: 'linked', note: null, createdAt: now - DAY },
  ]

  const month = new Date().toISOString().slice(0, 7)
  const timesheetRows: TimesheetRow[] = [
    { id: 'ts_1', projectId: 'p_devspace', month, title: 'DEVSPACE-42 mobile companion', dateFrom: `${month}-02`, dateTo: `${month}-09`, hours: 14.5, commitCount: 11 },
    { id: 'ts_2', projectId: 'p_client', month, title: 'ACME billing export', dateFrom: `${month}-03`, dateTo: `${month}-10`, hours: 6, commitCount: 4 },
  ]

  return { projects, tasks, notes, repos, attachments, credentials, commitLinks, timesheetRows }
}
