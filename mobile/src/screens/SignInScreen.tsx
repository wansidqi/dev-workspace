import { useEffect, useRef, useState } from 'react'
import { Text, View } from 'nitro-ui-renderer'
import { Linking } from 'nitro-links'
import { GoogleSignIn, isSignInSuccess } from 'nitro-google-signin'
import { useStore } from '../store'
import { useTheme } from '../theme'
import * as api from '../api'
import { Button, Card, Screen, SectionTitle, TextField } from '../ui'

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms))
}

interface DeviceSignInState {
  deviceCode: string
  userCode: string
  verificationUrl: string
}

/** First screen of the app: sign in to the DevSpace server with Google before
 * any workspace data is shown. Leaving this screen clears the cached workspace
 * and revokes the device's session on the server. */
export function SignInScreen() {
  const { state, actions } = useStore()
  const t = useTheme()
  const [draftUrl, setDraftUrl] = useState(state.settings.baseUrl)
  const [draftToken, setDraftToken] = useState('')
  const [device, setDevice] = useState<DeviceSignInState | null>(null)
  const [signInError, setSignInError] = useState<string | null>(null)
  const [signingIn, setSigningIn] = useState(false)
  const [connectingToken, setConnectingToken] = useState(false)
  const pollEpoch = useRef(0)

  const baseUrl = (): string => draftUrl.trim().replace(/\/+$/, '')

  // Cancel a pending device sign-in when the screen closes.
  useEffect(() => () => {
    pollEpoch.current += 1
  }, [])

  const connectWithToken = () => {
    setSignInError(null)
    setConnectingToken(true)
    void actions.connect({
      baseUrl: baseUrl(),
      token: draftToken.trim() === '' ? null : draftToken.trim(),
    }).finally(() => setConnectingToken(false))
  }

  /** Native sign-in with nitro-google-signin (Credential Manager on Android):
   * the system account picker returns a Google ID token for the server's Web
   * client ID carrying the one-time nonce; the server verifies it and returns
   * this device's session. Returns false when native sign-in is unavailable
   * (unsupported platform or the server has no Web client configured), so the
   * caller can fall back to the device flow. */
  const tryNativeSignIn = async (cfg: api.ApiConfig): Promise<boolean> => {
    let config: api.AndroidAuthConfig
    try {
      config = await api.androidSignInConfig(cfg)
      GoogleSignIn.configure({ webClientId: config.webClientId, nonce: config.nonce })
    } catch (e) {
      const message = e instanceof Error ? e.message : ''
      if (/not supported|not configured/i.test(message)) return false
      throw e
    }
    const result = await GoogleSignIn.presentExplicitSignIn()
    if (!isSignInSuccess(result) || result.session.idToken === undefined) {
      throw new Error('Google sign-in was cancelled')
    }
    const session = await api.googleAndroidSignIn(
      cfg,
      result.session.idToken,
      config.nonce,
    )
    await actions.connect({ baseUrl: baseUrl(), token: session.token })
    return true
  }

  /** Google's device flow on the server: opens the verification page and
   * polls until the user approves or it expires. Used where native sign-in
   * is unavailable. */
  const deviceSignIn = async (cfg: api.ApiConfig, epoch: number) => {
    const start = await api.deviceSignInStart(cfg)
    if (epoch !== pollEpoch.current) return
    setDevice({ deviceCode: start.deviceCode, userCode: start.userCode, verificationUrl: start.verificationUrl })
    try {
      await Linking.openURL(start.verificationUrl)
    } catch {
      // The user can type the URL shown on screen into their browser.
    }
    let intervalMs = Math.max(1, start.interval) * 1000
    const deadline = Date.now() + Math.max(60, start.expiresIn) * 1000
    while (epoch === pollEpoch.current && Date.now() < deadline) {
      await sleep(intervalMs)
      if (epoch !== pollEpoch.current) return
      const poll = await api.deviceSignInPoll(cfg, start.deviceCode)
      if (poll.status === 'ok') {
        if (epoch !== pollEpoch.current) return
        setDevice(null)
        await actions.connect({ baseUrl: baseUrl(), token: poll.token })
        return
      }
      if (poll.status === 'slow_down') intervalMs += 5000
    }
    if (epoch === pollEpoch.current) {
      setDevice(null)
      setSignInError('The sign-in code expired. Tap Sign in with Google to try again.')
    }
  }

  const signInWithGoogle = async () => {
    if (signingIn || baseUrl() === '') return
    setSignInError(null)
    setSigningIn(true)
    const epoch = ++pollEpoch.current
    const cfg = { baseUrl: baseUrl(), token: null }
    try {
      if (await tryNativeSignIn(cfg)) return
      if (epoch !== pollEpoch.current) return
      await deviceSignIn(cfg, epoch)
    } catch (e) {
      if (epoch !== pollEpoch.current) return
      setDevice(null)
      setSignInError(e instanceof Error ? e.message : 'Google sign-in failed.')
    } finally {
      if (epoch === pollEpoch.current) setSigningIn(false)
    }
  }

  const cancelSignIn = () => {
    pollEpoch.current += 1
    setDevice(null)
    setSigningIn(false)
    setSignInError(null)
  }

  return (
    <Screen>
      <Text fontSize={28} fontWeight="bold" color={t.textPrimary}>Sign in to DevSpace</Text>

      <SectionTitle title="Server & sign-in" />
      <Card>
        <View layout={{ gap: 12 }}>
          <Text fontSize={13} color={t.textSecondary}>
            Sign in with your Google account to see your projects, tasks, notes and credentials.
            Run devspace-server on your computer and point this phone at its address.
          </Text>
          <TextField
            key={`url-${state.settings.baseUrl}`}
            label="Server base URL"
            placeholder="http://192.168.1.10:8787"
            defaultValue={state.settings.baseUrl}
            onChanged={setDraftUrl}
          />

          {device !== null ? (
            <View layout={{ gap: 10 }}>
              <Text fontSize={13} color={t.textPrimary}>
                {`Open ${device.verificationUrl} and enter this code:`}
              </Text>
              <View
                layout={{ paddingVertical: 12, paddingHorizontal: 16, alignItems: 'center', borderWidth: 1 }}
                style={{ background: t.surfaceSunken, borderColor: t.borderLight, cornerRadius: 8 }}
              >
                <Text fontSize={28} fontWeight="bold" color={t.accent} numberOfLines={1} iosRenderer="core-text">{device.userCode}</Text>
              </View>
              <Text fontSize={12} color={t.textMuted}>
                Waiting for you to approve it in your browser… Keep this screen open.
              </Text>
              <View layout={{ flexDirection: 'row', gap: 8, flexWrap: 'wrap' }}>
                <Button title="Open browser again" variant="ghost" onPress={() => { Linking.openURL(device.verificationUrl).catch(() => undefined) }} />
                <Button title="Cancel" variant="ghost" onPress={cancelSignIn} />
              </View>
            </View>
          ) : (
            <View layout={{ gap: 10 }}>
              <Button
                title={signingIn ? 'Starting sign-in…' : 'Sign in with Google'}
                onPress={() => { void signInWithGoogle() }}
                disabled={signingIn || state.syncing || baseUrl() === ''}
              />
              {signInError !== null && <Text fontSize={13} color={t.danger}>{signInError}</Text>}
              <Text fontSize={12} color={t.textMuted}>
                On Android this opens Google's account picker and the server turns it into this
                phone's own session token; on other platforms it approves a short code in your
                browser instead. The session is kept on the phone so you stay signed in; Sign out
                in Settings revokes it.
              </Text>
              <TextField
                key={`token-${state.settings.baseUrl}`}
                label="Or paste an access token (fallback)"
                placeholder="Only if your server has api_token configured"
                onChanged={setDraftToken}
              />
              <View layout={{ flexDirection: 'row' }}>
                <Button
                  title={connectingToken || state.syncing ? 'Connecting…' : 'Connect with token'}
                  variant="ghost"
                  onPress={connectWithToken}
                  disabled={state.syncing || baseUrl() === ''}
                />
              </View>
            </View>
          )}
          {state.syncing && <Text fontSize={13} color={t.textSecondary}>Connecting…</Text>}
          {state.syncError !== null && <Text fontSize={13} color={t.danger}>{state.syncError}</Text>}
        </View>
      </Card>
    </Screen>
  )
}
