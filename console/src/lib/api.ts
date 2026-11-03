// Typed client for the floord admin API. Types mirror crates/api/src/lib.rs.

export interface Project {
  id: string
  slug: string
  name: string
  hostnames: string[]
  created_at: string
  updated_at: string
}

export interface CreateProject {
  slug: string
  name: string
  hostnames: string[]
}

export interface UpdateProject {
  name?: string
  hostnames?: string[]
}

export interface SecretInfo {
  name: string
  version: number
  updated_at: string
}

export interface HealthCheck {
  name: string
  ok: boolean
  detail?: string
}

export interface Health {
  status: 'ok' | 'degraded'
  version: string
  checks?: HealthCheck[]
}

interface ErrorBody {
  error: { code: string; message: string }
}

export class ApiError extends Error {
  readonly status: number
  readonly code: string

  constructor(status: number, code: string, message: string) {
    super(message)
    this.status = status
    this.code = code
  }
}

let token: string | null = null
let onUnauthorized: () => void = () => {}

export function configureApi(opts: { token: string | null; onUnauthorized: () => void }) {
  token = opts.token
  onUnauthorized = opts.onUnauthorized
}

async function request<T>(
  method: string,
  path: string,
  body?: unknown,
  opts: { tokenOverride?: string; acceptStatus?: number[] } = {},
): Promise<T> {
  const auth = opts.tokenOverride ?? token
  const res = await fetch(path, {
    method,
    headers: {
      ...(body !== undefined ? { 'content-type': 'application/json' } : {}),
      ...(auth ? { authorization: `Bearer ${auth}` } : {}),
    },
    body: body !== undefined ? JSON.stringify(body) : undefined,
  })
  if (!res.ok && !opts.acceptStatus?.includes(res.status)) {
    const text = await res.text()
    let parsed: ErrorBody | null = null
    try {
      parsed = JSON.parse(text) as ErrorBody
    } catch {
      // not JSON (e.g. a proxy error page)
    }
    if (res.status === 401 && !opts.tokenOverride) onUnauthorized()
    throw new ApiError(
      res.status,
      parsed?.error.code ?? 'http_error',
      parsed?.error.message ?? `floord returned ${res.status}`,
    )
  }
  if (res.status === 204) return undefined as T
  return (await res.json()) as T
}

const enc = encodeURIComponent

export const api = {
  ready: () => request<Health>('GET', '/readyz', undefined, { acceptStatus: [503] }),

  /** Checks a token without storing it; used by the sign-in form. */
  verifyToken: (candidate: string) =>
    request<Project[]>('GET', '/v1/projects', undefined, { tokenOverride: candidate }),

  listProjects: () => request<Project[]>('GET', '/v1/projects'),
  getProject: (slug: string) => request<Project>('GET', `/v1/projects/${enc(slug)}`),
  createProject: (body: CreateProject) => request<Project>('POST', '/v1/projects', body),
  updateProject: (slug: string, body: UpdateProject) =>
    request<Project>('PATCH', `/v1/projects/${enc(slug)}`, body),
  deleteProject: (slug: string) => request<void>('DELETE', `/v1/projects/${enc(slug)}`),

  listSecrets: (slug: string) => request<SecretInfo[]>('GET', `/v1/projects/${enc(slug)}/secrets`),
  putSecret: (slug: string, name: string, value: string) =>
    request<SecretInfo>('PUT', `/v1/projects/${enc(slug)}/secrets/${enc(name)}`, { value }),
  deleteSecret: (slug: string, name: string) =>
    request<void>('DELETE', `/v1/projects/${enc(slug)}/secrets/${enc(name)}`),
}

export function errorMessage(err: unknown) {
  if (err instanceof ApiError) return err.message
  if (err instanceof TypeError) return 'Cannot reach floord. Is it running?'
  return err instanceof Error ? err.message : String(err)
}
