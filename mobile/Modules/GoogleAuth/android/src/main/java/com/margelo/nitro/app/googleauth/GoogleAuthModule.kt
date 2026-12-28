package com.margelo.nitro.app.googleauth

import com.margelo.nitroui.runtime.NitroActivity
import com.margelo.nitroui.runtime.NitroActivityInitializer

object GoogleAuthModule : NitroActivityInitializer {
  override fun onCreate(activity: NitroActivity) {
    HybridGoogleAuth.initialize(activity)
  }
}
