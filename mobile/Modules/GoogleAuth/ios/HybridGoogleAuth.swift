internal import NitroModules

final class HybridGoogleAuth: HybridGoogleAuthSpec {
  static func signIn(serverClientId: String, nonce: String) throws -> any Promise<String> {
    throw RuntimeError("Google native sign-in is not supported on this platform")
  }

  static func signOut() throws -> any Promise<Void> {
    throw RuntimeError("Google native sign-in is not supported on this platform")
  }
}
