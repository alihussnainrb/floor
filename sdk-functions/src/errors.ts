/**
 * An error that becomes an HTTP answer: `{ "error": { "code", "message" } }` with its status.
 * Thrown from a route, it's the caller's answer. Thrown from an event handler, a 4xx tells Floor
 * not to retry (the event is counted as rejected); anything else is retried.
 */
export class HttpError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    readonly headers: Record<string, string> = {},
  ) {
    super(message)
    this.name = 'HttpError'
  }

  toResponse(): Response {
    return Response.json(
      { error: { code: this.code, message: this.message } },
      { status: this.status, headers: this.headers },
    )
  }
}

export const badRequest = (message = 'bad request') => new HttpError(400, 'bad_request', message)
export const unauthorized = (message = 'sign in first') => new HttpError(401, 'unauthorized', message)
export const forbidden = (message = 'not allowed') => new HttpError(403, 'forbidden', message)
export const notFound = (message = 'not found') => new HttpError(404, 'not_found', message)
export const conflict = (message = 'conflict') => new HttpError(409, 'conflict', message)
export const tooManyRequests = (retryAfterSecs: number, message = 'too many requests') =>
  new HttpError(429, 'too_many_requests', message, { 'retry-after': String(Math.max(1, Math.ceil(retryAfterSecs))) })

/** A call to Floor (the bindings) that failed. Becomes a 502 when a route doesn't catch it. */
export class FloorCallError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    readonly retryable: boolean,
  ) {
    super(message)
    this.name = 'FloorCallError'
  }
}
