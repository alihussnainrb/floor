// Types for `floor:app`, what a backend's TypeScript handlers import (docs/framework.md,
// "TypeScript handlers"). `floor new route <path> --ts` writes this file next to Cargo.toml.

declare module "floor:app" {
  /** Who is calling, as Floor vouches for them. */
  export interface User {
    sub: string;
    kind: "user" | "service" | "device";
    org: string | null;
    roles: string[];
    email: string | null;
    name: string | null;
    /** The hardware id, when a device is calling. */
    device: string | null;
  }

  export interface Db {
    /** Rows as objects. `$1`, `$2`, … are `params`; cast where a column isn't text: `$1::int`. */
    query<T = Record<string, unknown>>(sql: string, ...params: unknown[]): Promise<T[]>;
    /** The first row, or null. */
    one<T = Record<string, unknown>>(sql: string, ...params: unknown[]): Promise<T | null>;
    /** How many rows a statement changed. */
    execute(sql: string, ...params: unknown[]): Promise<number>;
  }

  export interface Kv {
    get<T = unknown>(key: string): Promise<T | null>;
    set(key: string, value: unknown, ttlSecs?: number): Promise<void>;
    delete(key: string): Promise<void>;
  }

  /** What a handler gets first: the same Floor a Rust handler's `Cx` reaches. */
  export interface Cx {
    /** Null on a public route called without a token. */
    user: User | null;
    db: Db;
    /** Publishes on a realtime channel; how many listeners got it. */
    publish(channel: string, message: unknown): Promise<number>;
    kv: Kv;
    /** Whether the caller's roles allow `resource:action` (permissions.rs). */
    can(permission: string): Promise<boolean>;
  }

  export interface Req {
    method: string;
    path: string;
    query: Record<string, string>;
    /** Path parameters: `id` for `api/notes/[id].ts`. */
    params: Record<string, string>;
    headers: Record<string, string>;
    /** The JSON body (or its text when it isn't JSON); null when there's none. */
    body: any;
  }

  /** Who may call a route, and its limits (as `#[get(…)]` says it in Rust). */
  export type Spec = (
    | { public: true }
    | { signed_in: true }
    | { device: true }
    | { role: string }
    | { roles: string }
    | { can: `${string}:${string}` }
  ) & { body?: string; timeout?: string };

  export interface Route<T> {
    spec: Spec;
    handler: (cx: Cx, req: Req) => Promise<T>;
  }

  /** `export const GET = route({ can: "notes:read" }, async (cx, req) => …)`. */
  export function route<T>(spec: Spec, handler: (cx: Cx, req: Req) => Promise<T>): Route<T>;

  /** A response with its own status: `return status(201, created)`. */
  export function status<T>(code: number, body: T): T;

  /** An error with an HTTP status: `throw new HttpError(404, "no such note")`. */
  export class HttpError extends Error {
    status: number;
    constructor(status: number, message: string);
  }
}
