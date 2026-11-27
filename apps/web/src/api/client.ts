// The typed API client. Types come from apps/server/openapi.json
// (`pnpm gen:api`); every call goes through the transport.

import createClient from "openapi-fetch";
import type { components, paths } from "./schema";
import { defaultTransport, type Transport } from "./transport";

export type Schemas = components["schemas"];
export type User = Schemas["User"];
export type Meta = Schemas["Meta"];
export type Folder = Schemas["Folder"];
export type Subscription = Schemas["Subscription"];
export type Library = Schemas["Library"];
export type EntrySummary = Schemas["EntrySummary"];
export type Entry = Schemas["Entry"];
export type EntryPage = Schemas["EntryPage"];
export type SessionView = Schemas["SessionView"];
export type ServerSettings = Schemas["ServerSettings"];
export type Invite = Schemas["Invite"];
export type LiveEvent = Schemas["Event"];
export type Rule = Schemas["Rule"];
export type RuleBody = Schemas["RuleBody"];
export type Conditions = Schemas["Conditions"];
export type Condition = Schemas["Condition"];
export type Action = Schemas["Action"];
export type RuleScope = Schemas["RuleScope"];
export type SmartFolder = Schemas["SmartFolder"];
export type SmartQuery = Schemas["SmartQuery"];
export type List = Schemas["List"];

/** An error answer from the server (`{ error, message }`), or a network failure (status 0). */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

let transport: Transport = defaultTransport();

/** Swaps the transport (tests). */
export function setTransport(next: Transport): void {
  transport = next;
}

export const api = createClient<paths>({
  baseUrl: typeof location === "undefined" ? "http://localhost" : location.origin,
  fetch: (request: Request) => transport(request),
});

interface Result<T> {
  data?: T;
  error?: unknown;
  response: Response;
}

/** Returns the data, or throws an [`ApiError`]. */
export async function unwrap<T>(call: Promise<Result<T>>): Promise<T> {
  let result: Result<T>;
  try {
    result = await call;
  } catch (e) {
    throw new ApiError(0, "network", e instanceof Error ? e.message : String(e));
  }
  const { data, error, response } = result;
  if (response.ok) return data as T;
  const body = (error ?? {}) as Partial<Schemas["ErrorBody"]>;
  throw new ApiError(response.status, body.error ?? "http", body.message ?? response.statusText);
}
