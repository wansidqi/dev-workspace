import { Text, View } from 'nitro-ui-renderer'
import { useStore } from '../store'
import { useTheme } from '../theme'
import { Card, EmptyState, Pressable, Screen, SectionTitle, StatusDot } from '../ui'
import type { RootNavigation } from '../nav'
import type { Task } from '../domain'
import { formatDue, isOverdue, priorityLabel } from '../domain'

const PRIORITY_RANK: Record<Task['priority'], number> = { urgent: 0, high: 1, medium: 2, low: 3 }

function byUrgency(a: Task, b: Task): number {
  const rank = PRIORITY_RANK[a.priority] - PRIORITY_RANK[b.priority]
  if (rank !== 0) return rank
  return (a.dueAt ?? Number.MAX_SAFE_INTEGER) - (b.dueAt ?? Number.MAX_SAFE_INTEGER)
}

function TaskRow({ task, projectName, onOpen, onCycle }: {
  task: Task
  projectName: string
  onOpen: () => void
  onCycle: () => void
}) {
  const t = useTheme()
  const overdue = isOverdue(task)
  return (
    <Pressable onPress={onOpen}>
      <View layout={{ flexDirection: 'row', gap: 12, paddingVertical: 11, alignItems: 'flex-start' }}>
        <Pressable onPress={onCycle} layout={{ paddingTop: 4 }}>
          <StatusDot status={task.status} />
        </Pressable>
        <View layout={{ flex: 1, gap: 2 }}>
          <Text fontSize={15} fontWeight="medium" color={t.textPrimary} numberOfLines={2}>{task.title}</Text>
          <Text fontSize={12} color={overdue ? t.danger : t.textMuted} numberOfLines={1} iosRenderer="core-text">
            {`${projectName} · ${priorityLabel(task.priority)} · ${formatDue(task.dueAt)}`}
          </Text>
        </View>
        {task.issueNumber !== null && (
          <Text fontSize={12} color={t.accent} numberOfLines={1} iosRenderer="core-text">{`#${task.issueNumber}`}</Text>
        )}
      </View>
    </Pressable>
  )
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
    <View key={title}>
      <SectionTitle title={title} />
      <Card>
        {tasks.map((task, i) => (
          <View key={task.id}>
            {i > 0 && <View layout={{ height: 1 }} style={{ background: t.borderSubtle }} />}
            <TaskRow
              task={task}
              projectName={nameOf(task.projectId)}
              onOpen={() => navigation.push('TaskDetail', { taskId: task.id })}
              onCycle={() => actions.cycleTaskStatus(task.id)}
            />
          </View>
        ))}
      </Card>
    </View>
  )

  return (
    <Screen>
      <Text fontSize={28} fontWeight="bold" color={t.textPrimary}>Focus</Text>
      <Text fontSize={13} color={t.textMuted}>Open work across projects, most urgent first. Tap the dot to cycle status.</Text>
      {open.length === 0 && (
        <EmptyState title="All clear" body="No open tasks in active projects. Enjoy the quiet." />
      )}
      {section('Overdue', overdue)}
      {section('Due today / tomorrow', dueSoon)}
      {section('Blocked', blocked)}
      {section('Up next', rest)}
    </Screen>
  )
}
