import type { StackNavigationProp } from 'nitro-ui-navigation'
import type { Id } from './domain'

export type RootStackParamList = {
  Main: undefined
  ProjectDetail: { projectId: Id }
  TaskDetail: { taskId: Id }
  NoteDetail: { noteId: Id }
  CredentialDetail: { credentialId: Id }
}

export type RootNavigation = StackNavigationProp<RootStackParamList>
