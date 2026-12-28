import { Android, iOS, type HybridObject } from 'nitro-core'

export * from '#nitro/GoogleAuth'

@iOS({ language: 'swift', implementation: { className: 'HybridGoogleAuth' } })
@Android({ language: 'kotlin', implementation: { className: 'HybridGoogleAuth' } })
export declare class GoogleAuth extends HybridObject {
  /** Native Google sign-in (Android Credential Manager account picker).
   * Resolves with the Google ID token issued for `serverClientId` (the Web
   * application OAuth client ID) carrying `nonce` for replay protection. */
  static signIn(serverClientId: string, nonce: string): Promise<string>
  /** Clears the provider-side credential state so the next sign-in shows
   * the full account picker again. */
  static signOut(): Promise<void>
}
