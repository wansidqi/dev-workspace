package com.margelo.nitro.app.googleauth

import android.app.Activity
import com.margelo.nitro.core.Promise
import com.margelo.nitroui.runtime.NitroActivity
import java.lang.ref.WeakReference

class HybridGoogleAuth : HybridGoogleAuthSpec() {
  companion object : HybridGoogleAuthSpec.Companion {
    @Volatile private var activityRef: WeakReference<Activity>? = null

    internal fun initialize(activity: NitroActivity) {
      activityRef = WeakReference(activity)
    }

    override fun signIn(serverClientId: String, nonce: String): Promise<String> {
      val activity = activityRef?.get()
        ?: return Promise.rejected(IllegalStateException("Google sign-in is not available yet"))
      if (serverClientId.isBlank() || nonce.isBlank()) {
        return Promise.rejected(IllegalArgumentException("Google sign-in is not configured"))
      }
      return GoogleSignIn.signIn(activity, serverClientId, nonce)
    }

    override fun signOut(): Promise<Unit> {
      val activity = activityRef?.get()
        ?: return Promise.rejected(IllegalStateException("Google sign-in is not available yet"))
      return GoogleSignIn.signOut(activity)
    }
  }
}
