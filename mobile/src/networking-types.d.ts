// Pulls in nitro-networking's global declarations (fetch, Headers, …) for
// typechecking. The runtime installs fetch itself; this file is types-only.
import type {} from 'nitro-networking/globals'
