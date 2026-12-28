import { useState } from 'react'
import { createStackNavigator, NavigationContainer } from 'nitro-ui-navigation'
import { Text, View, useColorScheme, useSafeAreaInsets } from 'nitro-ui-renderer'
import { StoreProvider, useStore } from './store'
import { FS, ThemeContext, opacity, resolveTheme, useTheme } from './theme'
import { AppIcon, Pressable, T } from './ui'
import type { IconName } from './ui'
import { ProjectsScreen } from './screens/ProjectsScreen'
import { FocusScreen } from './screens/FocusScreen'
import { SearchScreen } from './screens/SearchScreen'
import { VaultScreen } from './screens/VaultScreen'
import { SettingsScreen } from './screens/SettingsScreen'
import { SignInScreen } from './screens/SignInScreen'
import { ProjectDetailScreen } from './screens/ProjectDetailScreen'
import { TaskDetailScreen } from './screens/TaskDetailScreen'
import { NoteScreen } from './screens/NoteScreen'
import { CredentialDetailScreen } from './screens/CredentialDetailScreen'
import type { RootNavigation, RootStackParamList } from './nav'
import { isOverdue } from './domain'

const Stack = createStackNavigator<RootStackParamList>()

type TabId = 'projects' | 'focus' | 'search' | 'vault' | 'settings'

// Custom bottom tab bar inside the root stack screen: detail screens push
// above it with a native back button, and the bar never needs nested
// navigator plumbing. Icons are SF Symbols on iOS and Material Symbols on
// Android (object literals so the bundler plugin can find them).
function TabBar({ active, onSelect, focusBadge }: {
  active: TabId
  onSelect: (tab: TabId) => void
  focusBadge: number
}) {
  const insets = useSafeAreaInsets()
  const colors = useTheme()
  const bottomInset = insets.bottom
  const item = (id: TabId, label: string, icon: IconName, badge?: number) => {
    const selected = active === id
    return (
      <Pressable
        key={id}
        onPress={() => onSelect(id)}
        layout={{ flex: 1, minHeight: 56, alignItems: 'center', justifyContent: 'center', gap: 4 }}
        style={{ background: selected ? opacity(colors.accent, 0.10) : 'transparent' }}
      >
        {selected && <View layout={{ position: 'absolute', top: 0, left: 16, right: 16, height: 2 }} style={{ background: colors.accent }} />}
        <View layout={{ width: 26, height: 24, alignItems: 'center', justifyContent: 'center' }}>
          <AppIcon name={icon} size={22} color={selected ? colors.accent : colors.textMuted} />
          {badge !== undefined && badge > 0 && (
            <View
              layout={{ position: 'absolute', top: -4, right: -8, minWidth: 16, height: 16, paddingHorizontal: 4, alignItems: 'center', justifyContent: 'center' }}
              style={{ background: colors.danger, cornerRadius: 8 }}
            >
              <Text fontSize={FS.micro} fontWeight="semibold" color="#ffffffff" numberOfLines={1} iosRenderer="core-text">{String(badge)}</Text>
            </View>
          )}
        </View>
        <T step="micro" weight={selected ? 'semibold' : 'regular'} color={selected ? colors.accent : colors.textMuted} lines={1}>{label}</T>
      </Pressable>
    )
  }
  return (
    <View style={{ background: colors.surface }}>
      <View layout={{ height: 1 }} style={{ background: colors.borderLight }} />
      <View layout={{ flexDirection: 'row', paddingBottom: bottomInset }}>
        {item('projects', 'Projects', 'folder')}
        {item('focus', 'Focus', 'checklist', focusBadge)}
        {item('search', 'Search', 'search')}
        {item('vault', 'Vault', 'lock')}
        {item('settings', 'Settings', 'settings')}
      </View>
    </View>
  )
}

function MainHost({ navigation }: { navigation: RootNavigation }) {
  const { state } = useStore()
  const [tab, setTab] = useState<TabId>('projects')
  const insets = useSafeAreaInsets()
  const activeIds = new Set(state.projects.filter((p) => !p.archived).map((p) => p.id))
  const overdue = state.tasks.filter((task) => task.status !== 'done' && activeIds.has(task.projectId) && isOverdue(task)).length

  return (
    <View layout={{ flex: 1 }}>
      {/* No navigation bar on this screen: pad for the status bar ourselves. */}
      <View layout={{ flex: 1, paddingTop: insets.top }}>
        {tab === 'projects' && <ProjectsScreen navigation={navigation} />}
        {tab === 'focus' && <FocusScreen navigation={navigation} />}
        {tab === 'search' && <SearchScreen navigation={navigation} />}
        {tab === 'vault' && <VaultScreen navigation={navigation} />}
        {tab === 'settings' && <SettingsScreen />}
      </View>
      <TabBar active={tab} onSelect={setTab} focusBadge={overdue} />
    </View>
  )
}

function ThemedApp() {
  const { state } = useStore()
  const scheme = useColorScheme()
  const theme = resolveTheme(state.settings.themeMode, scheme !== 'light', state.settings.reduceTransparency)

  const signedIn =
    state.settings.connected &&
    state.settings.token !== null &&
    state.settings.baseUrl !== ''

  return (
    <ThemeContext.Provider value={theme}>
      {!signedIn ? <SignInScreen /> : <NavigationContainer>
        <Stack.Navigator initialRouteName="Main">
          <Stack.Screen name="Main" component={MainHost} options={{ title: 'DevSpace', headerShown: false }} />
          <Stack.Screen name="ProjectDetail" component={ProjectDetailScreen} options={{ title: 'Project' }} />
          <Stack.Screen name="TaskDetail" component={TaskDetailScreen} options={{ title: 'Task' }} />
          <Stack.Screen name="NoteDetail" component={NoteScreen} options={{ title: 'Note' }} />
          <Stack.Screen name="CredentialDetail" component={CredentialDetailScreen} options={{ title: 'Credential' }} />
        </Stack.Navigator>
      </NavigationContainer>}
    </ThemeContext.Provider>
  )
}

export function App() {
  return (
    <StoreProvider>
      <ThemedApp />
    </StoreProvider>
  )
}
