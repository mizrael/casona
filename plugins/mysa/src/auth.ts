import {
  AuthenticationDetails,
  CognitoAccessToken,
  CognitoIdToken,
  CognitoRefreshToken,
  CognitoUser,
  CognitoUserPool,
  CognitoUserSession,
  type ICognitoStorage,
} from 'amazon-cognito-identity-js'
import type { Failure } from 'casona-plugin'
import { MysaApiClient, MysaApiError, UnauthenticatedError, type Logger } from 'mysa-js-sdk'

export const POOL = { UserPoolId: 'us-east-1_GUFWfhI7g', ClientId: '19efs8tgqe942atbqmot5m36t3' }
export const HTTP_TIMEOUT_MS = 15_000

const SIGN_IN_CODES = new Set([
  'NotAuthorizedException',
  'UserNotFoundException',
  'PasswordResetRequiredException',
  'UserNotConfirmedException',
])
const THROTTLE_CODES = new Set(['TooManyRequestsException', 'LimitExceededException', 'ThrottlingException'])
const KNOWN_CODES = new Set([...SIGN_IN_CODES, ...THROTTLE_CODES, 'NetworkError', 'TimeoutError'])

export class ChallengeError extends Error {}

export type Trouble = 'signin' | 'ratelimit' | 'unreachable'

const silent: Logger = { debug() {}, info() {}, warn() {}, error() {} }

class MemoryStore implements ICognitoStorage {
  private readonly items = new Map<string, string>()
  setItem(key: string, value: string): void {
    this.items.set(key, value)
  }
  getItem(key: string): string | null {
    return this.items.get(key) ?? null
  }
  removeItem(key: string): void {
    this.items.delete(key)
  }
  clear(): void {
    this.items.clear()
  }
}

function newUser(username: string): CognitoUser {
  const storage = new MemoryStore()
  return new CognitoUser({ Username: username, Pool: new CognitoUserPool({ ...POOL, Storage: storage }), Storage: storage })
}

function withTimeout<T>(promise: Promise<T>, ms: number): Promise<T> {
  let timer: NodeJS.Timeout | undefined
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(Object.assign(new Error('timed out'), { code: 'TimeoutError' })), ms)
  })
  return Promise.race([promise, timeout]).finally(() => clearTimeout(timer))
}

function code(error: unknown): string | undefined {
  if (typeof error !== 'object' || error === null) return undefined
  const value = (error as { code?: unknown; name?: unknown }).code ?? (error as { name?: unknown }).name
  return typeof value === 'string' ? value : undefined
}

export function classify(error: unknown): Trouble {
  if (error instanceof MysaApiError) return error.status === 429 ? 'ratelimit' : 'unreachable'
  const inner = error instanceof UnauthenticatedError ? error.cause : error
  const name = code(inner)
  if (name !== undefined && SIGN_IN_CODES.has(name)) return 'signin'
  if (name !== undefined && THROTTLE_CODES.has(name)) return 'ratelimit'
  return 'unreachable'
}

export function reason(error: unknown): string {
  if (error instanceof MysaApiError) return `MysaApiError ${error.status}`
  const inner = error instanceof UnauthenticatedError ? error.cause : error
  const name = error instanceof Error ? error.constructor.name : typeof error
  const detail = code(inner)
  return `${name} ${detail !== undefined && KNOWN_CODES.has(detail) ? detail : 'other'}`
}

export function failure(error: unknown): Failure {
  const name = error instanceof Error ? error.constructor.name : typeof error
  if (error instanceof MysaApiError) {
    return {
      reason: error.status === 429 ? 'rate_limited' : 'other',
      code: `http.${error.status}`,
      details: { error: name, upstream_status: error.status },
    }
  }
  const inner = error instanceof UnauthenticatedError ? error.cause : error
  const detail = code(inner)
  const known = detail !== undefined && KNOWN_CODES.has(detail) ? detail : undefined
  const trouble = classify(error)
  return {
    reason:
      trouble === 'signin'
        ? 'wrong_credentials'
        : trouble === 'ratelimit'
          ? 'rate_limited'
          : known === 'TimeoutError'
            ? 'timeout'
            : 'connection_lost',
    code: known,
    details: { error: name },
  }
}

export function signIn(email: string, password: string): Promise<CognitoUserSession> {
  const user = newUser(email)
  const details = new AuthenticationDetails({ Username: email, Password: password })
  const attempt = new Promise<CognitoUserSession>((resolve, reject) => {
    const challenge = () => reject(new ChallengeError())
    user.authenticateUser(details, {
      onSuccess: resolve,
      onFailure: reject,
      newPasswordRequired: challenge,
      mfaRequired: challenge,
      totpRequired: challenge,
      customChallenge: challenge,
      mfaSetup: challenge,
      selectMFAType: challenge,
    })
  })
  return withTimeout(attempt, HTTP_TIMEOUT_MS)
}

function refresh(user: CognitoUser, token: CognitoRefreshToken): Promise<CognitoUserSession> {
  const attempt = new Promise<CognitoUserSession>((resolve, reject) => {
    user.refreshSession(token, (error: unknown, session: CognitoUserSession | null) => {
      if (error || session === null) reject(error ?? new Error('no session'))
      else resolve(session)
    })
  })
  return withTimeout(attempt, HTTP_TIMEOUT_MS)
}

interface Connection {
  disconnect(): Promise<unknown>
  removeAllListeners(): unknown
  on(event: string, handler: () => void): unknown
}

interface Internals {
  _cognitoUser: CognitoUser | undefined
  _cognitoUserSession: CognitoUserSession | undefined
  _acquireFreshSession: () => Promise<CognitoUserSession>
  _getMqttConnection: () => Promise<Connection>
  _mqttConnectionPromise: Promise<Connection> | undefined
  _mqttGeneration: number
  _realtimeDeviceIds: Map<string, NodeJS.Timeout>
}

const INTERNALS = [
  '_cognitoUser',
  '_cognitoUserSession',
  '_acquireFreshSession',
  '_getMqttConnection',
  '_mqttConnectionPromise',
  '_mqttGeneration',
  '_realtimeDeviceIds',
] as const

export function internals(client: MysaApiClient): Internals {
  const target = client as unknown as Record<string, unknown>
  for (const name of INTERNALS) {
    if (!(name in target)) throw new Error(`mysa-js-sdk changed: ${name} is missing`)
  }
  if (typeof target._acquireFreshSession !== 'function' || !(target._realtimeDeviceIds instanceof Map)) {
    throw new Error('mysa-js-sdk changed: session internals differ')
  }
  return client as unknown as Internals
}

const timedFetch: typeof fetch = (input, init) =>
  fetch(input, { ...init, signal: init?.signal ?? AbortSignal.timeout(HTTP_TIMEOUT_MS) })

function placeholder(refreshToken: string): CognitoUserSession {
  return new CognitoUserSession({
    IdToken: new CognitoIdToken({ IdToken: '' }),
    AccessToken: new CognitoAccessToken({ AccessToken: '' }),
    RefreshToken: new CognitoRefreshToken({ RefreshToken: refreshToken }),
  })
}

export class Session {
  readonly client: MysaApiClient
  private readonly inner: Internals
  private closed = false

  constructor(username: string, start: CognitoUserSession | string) {
    this.client = new MysaApiClient({ username, password: '' }, { logger: silent, fetcher: timedFetch })
    const inner = internals(this.client)
    const user = newUser(username)
    inner._cognitoUser = user
    inner._cognitoUserSession = typeof start === 'string' ? placeholder(start) : start
    inner._acquireFreshSession = async () => {
      if (this.closed) throw new UnauthenticatedError('Session closed.')
      try {
        const session = await refresh(user, inner._cognitoUserSession!.getRefreshToken())
        inner._cognitoUserSession = session
        return session
      } catch (error) {
        throw new UnauthenticatedError('Unable to refresh the session.', error)
      }
    }
    this.inner = inner
  }

  get refreshToken(): string | undefined {
    return this.inner._cognitoUserSession?.getRefreshToken().getToken() || undefined
  }

  async close(): Promise<void> {
    if (this.closed) return
    this.closed = true
    const inner = this.inner
    for (const timer of inner._realtimeDeviceIds.values()) clearInterval(timer)
    const sink = new Map<string, NodeJS.Timeout>()
    sink.set = (_id, timer) => {
      clearInterval(timer)
      return sink
    }
    inner._realtimeDeviceIds = sink
    inner._mqttGeneration += 1
    const pending = inner._mqttConnectionPromise
    inner._mqttConnectionPromise = undefined
    inner._getMqttConnection = () => Promise.reject(new Error('closed'))
    if (pending === undefined) return
    try {
      const connection = await pending
      connection.removeAllListeners()
      connection.on('error', () => {})
      await withTimeout(connection.disconnect(), HTTP_TIMEOUT_MS)
    } catch {
      return
    }
  }
}
