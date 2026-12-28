package com.margelo.nitro.app.googleauth

import android.app.Activity
import androidx.credentials.ClearCredentialStateRequest
import androidx.credentials.CredentialManager
import androidx.credentials.CustomCredential
import androidx.credentials.GetCredentialRequest
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.NoCredentialException
import com.google.android.libraries.identity.googleid.GetGoogleIdOption
import com.google.android.libraries.identity.googleid.GoogleIdTokenCredential
import com.margelo.nitro.core.Promise
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

/**
 * Native Google sign-in via Android Credential Manager: the system account
 * picker returns a Google ID token for [serverClientId] (a Web application
 * OAuth client ID); the DevSpace server verifies it and issues a session.
 * The ID token itself is handed to JavaScript once and never stored here.
 */
internal object GoogleSignIn {
  private val mainScope = CoroutineScope(Dispatchers.Main.immediate)

  fun signIn(activity: Activity, serverClientId: String, nonce: String): Promise<String> =
    Promise.async(mainScope) {
      val manager = CredentialManager.create(activity)
      val context = activity
      try {
        requestToken(manager, context, serverClientId, nonce, filterAuthorizedAccounts = true)
      } catch (e: NoCredentialException) {
        // No account has authorized this app yet: show every account.
        requestToken(manager, context, serverClientId, nonce, filterAuthorizedAccounts = false)
      } catch (e: GetCredentialCancellationException) {
        throw IllegalStateException("Google sign-in was cancelled")
      } catch (e: GetCredentialException) {
        throw IllegalStateException("Google sign-in failed. Try again.")
      }
    }

  fun signOut(activity: Activity): Promise<Unit> =
    Promise.async(mainScope) {
      CredentialManager.create(activity).clearCredentialState(ClearCredentialStateRequest())
    }

  private suspend fun requestToken(
    manager: CredentialManager,
    context: android.content.Context,
    serverClientId: String,
    nonce: String,
    filterAuthorizedAccounts: Boolean,
  ): String {
    val option = GetGoogleIdOption.Builder()
      .setFilterByAuthorizedAccounts(filterAuthorizedAccounts)
      .setServerClientId(serverClientId)
      .setNonce(nonce)
      .build()
    val request = GetCredentialRequest.Builder().addCredentialOption(option).build()
    val result = manager.getCredential(context = context, request = request)
    val credential = result.credential
    if (credential !is CustomCredential ||
      credential.type != GoogleIdTokenCredential.TYPE_GOOGLE_ID_TOKEN_CREDENTIAL) {
      throw IllegalStateException("Google sign-in returned an unexpected credential")
    }
    return GoogleIdTokenCredential.createFrom(credential.data).idToken
  }
}
