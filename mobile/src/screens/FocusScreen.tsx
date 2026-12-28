import { View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { SPACE, useTheme } from '../theme'
import { Chip, EmptyState, ListGroup, ListRow, PageHeader, Screen, Section, StatusButton, T } from '../ui'
import type { RootNavigation } from '../nav'
import type { Task } from '../domain'
import { formatDue, isOverdue, priorityLabel } from '../domain'

const PRIORITY_RANK: Record<Task['priority'], number> = { urgent: 0, high: 1, medium: 2, low: 3 }

function byUrgency(a: Task, b: Task): number {
  const rank = PRIORITY_RANK[a.priority] - PRIORITY_RANK[b.priority]
  if (rank !== 0) return rank
  return (a.dueAt ?? Number.MAX_SAFE_INTEGER) - (b.dueAt ?? Number.MAX_SAFE_INTEGER)
}

export function FocusScreen({ navigation }: { navigation: RootNavigation }) {
  const { state, actions } = useStore()
  const t = useTheme()
  const activeProjectIds = new Set(state.projects.filter((p) => !p.archived).map((p) => p.id))
  const open = state.tasks.filter((task) => task.status !== 'done' && activeProjectIds.has(task.projectId))
  const nameOf = (id: string) => state.projects.find((p) => p.id === id)?.name ?? 'Project'

  const now = Date.now() / 1000
  const endOfTomorrow = now + 2 * 86400
  const overdue = open.filter(isOverdue).sort(byUrgency)
  const dueSoon = open.filter((task) => !isOverdue(task) && task.dueAt !== null && task.dueAt < endOfTomorrow).sort(byUrgency)
  const blocked = open.filter((task) => task.status === 'blocked' && !overdue.includes(task) && !dueSoon.includes(task)).sort(byUrgency)
  const rest = open.filter((task) => !overdue.includes(task) && !dueSoon.includes(task) && !blocked.includes(task)).sort(byUrgency)

  const section = (title: string, tasks: Task[]) => tasks.length > 0 && (
    <Section key={title} title={`${title} (${tasks.length})`}>
      <ListGroup>
        {tasks.map((task, i) => {
          const taskOverdue = isOverdue(task)
          return (
            <ListRow
              key={task.id}
              last={i === tasks.length - 1}
              onPress={() => navigation.push('TaskDetail', { taskId: task.id })}
            >
              <View layout={{ flexDirection: 'row', alignItems: 'flex-start', gap: SPACE[2] }}>
                <StatusButton status={task.status} onCycle={() => actions.cycleTaskStatus(task.id)} />
                <View layout={{ flex: 1, gap: SPACE[1], paddingTop: 2 }}>
                  <T step="heading" weight="medium" color={t.textPrimary} lines={2}>{task.title}</T>
                  <T step="small" color={taskOverdue ? t.danger : t.textMuted} lines={1}>
                    {`${nameOf(task.projectId)} · ${priorityLabel(task.priority)} · ${formatDue(task.dueAt)}`}
                  </T>
                </View>
                {task.issueNumber !== null && <Chip title={`#${task.issueNumber}`} tone="accent" />}
              </View>
            </ListRow>
          )
        })}
      </ListGroup>
    </Section>
  )

  return (
    <Screen padded={false}>
      <PageHeader title="Focus" subtitle="Open work across projects, most urgent first. Tap a status icon to cycle it." bare />
      {open.length === 0 && (
        <EmptyState
          icon="checklist"
          title="All clear"
          body="No open tasks in active projects. Enjoy the quiet."
        />
      )}
      {section('Overdue', overdue)}
      {section('Due today / tomorrow', dueSoon)}
      {section('Blocked', blocked)}
      {section('Up next', rest)}
    </Screen>
  )
}
