// Read / star / read-later changes, written to the device before they are
// sent, and sent in order when the server can be reached.
//
// Every change goes through here, online or not: it is saved first, then
// sent. A change that can't be sent stays saved (and is sent on the next
// try: back online, a page load, a reconnect, or a timer), so closing the
// tab or losing the connection never loses it. Fixes legacy bugs
// (LEGACY-PARITY §5 item 10):
//   - a 401 keeps the queue; it is sent once the same account signs in again;
//   - only a definitive 404, 409 or 422 drops a change (with a log); any other
//     error (offline, 5xx, 408, 429, …) keeps it for the next try.
//
// Before sending, the waiting changes are coalesced: the latest value of
// each flag of each entry wins (read then unread sends nothing but
// "unread"), and entries that want the same flags go in one request.

export interface StatePatch {
  read?: boolean;
  starred?: boolean;
  read_later?: boolean;
  hidden?: boolean;
}

const FLAGS = ["read", "starred", "read_later", "hidden"] as const;

export interface QueuedChange {
  /** Unique across tabs; the array order is the order of the changes. */
  id: string;
  ids: number[];
  patch: StatePatch;
  /** When it was made (ms). */
  at: number;
}

/** One request to send: entries that want the same flags. */
export interface Batch {
  ids: number[];
  patch: StatePatch;
  /** The queued changes that contributed to it. */
  sources: string[];
}

/** The most entries in one request (the server takes up to 1000). */
const BATCH_SIZE = 500;

/** Merges changes so each entry's flags end at their latest value. */
export function coalesce(changes: readonly QueuedChange[]): Batch[] {
  const perEntry = new Map<number, { patch: StatePatch; sources: Set<string> }>();
  for (const c of changes) {
    for (const id of c.ids) {
      let e = perEntry.get(id);
      if (!e) {
        e = { patch: {}, sources: new Set() };
        perEntry.set(id, e);
      }
      for (const f of FLAGS) {
        const v = c.patch[f];
        if (v !== undefined) e.patch[f] = v;
      }
      e.sources.add(c.id);
    }
  }
  const groups = new Map<string, Batch>();
  for (const [id, e] of perEntry) {
    const keys = FLAGS.filter((f) => e.patch[f] !== undefined);
    if (keys.length === 0) continue;
    const key = keys.map((f) => `${f}=${e.patch[f]}`).join("&");
    let g = groups.get(key);
    if (!g) {
      g = { ids: [], patch: { ...e.patch }, sources: [] };
      groups.set(key, g);
    }
    g.ids.push(id);
    for (const s of e.sources) if (!g.sources.includes(s)) g.sources.push(s);
  }
  const out: Batch[] = [];
  for (const g of groups.values()) {
    for (let i = 0; i < g.ids.length; i += BATCH_SIZE) {
      out.push({ ids: g.ids.slice(i, i + BATCH_SIZE), patch: g.patch, sources: g.sources });
    }
  }
  return out;
}

/** How many entries have a change waiting. */
export function waitingEntries(changes: readonly QueuedChange[]): number {
  return coalesce(changes).reduce((n, b) => n + b.ids.length, 0);
}

/** What to do after a failed send. */
type Verdict = "drop" | "retry" | "auth";

/**
 * 401: keep, wait for sign-in. 404 / 409 / 422: the server will never take
 * it, drop it. Anything else (status 0 = no connection, 5xx, 408, 429, …):
 * keep and try again.
 */
export function classify(error: unknown): Verdict {
  const status = typeof error === "object" && error !== null && "status" in error ? Number(error.status) : 0;
  if (status === 401) return "auth";
  if (status === 404 || status === 409 || status === 422) return "drop";
  return "retry";
}

/** Where the queue is kept (localStorage in the app, a variable in tests). */
interface QueueStorage {
  read(): string | null;
  /** Returns `false` when it couldn't be saved (blocked site data, quota). */
  write(value: string | null): unknown;
}

export type Outcome = "sent" | "queued";

interface QueueOptions {
  storage: QueueStorage;
  send: (ids: number[], patch: StatePatch) => Promise<void>;
  /** A change the server refused for good (its entries' state should be reloaded). */
  onDropped?: (batch: Batch, error: unknown) => void;
  /** The number of entries with a change waiting after a failed send (0 once all are sent). */
  onWaiting?: (count: number) => void;
  /** Schedules the next try after a connection failure (tests pass a fake). */
  schedule?: (fn: () => void, ms: number) => unknown;
  cancel?: (handle: unknown) => void;
  /**
   * Runs a round alone among this account's tabs (the app passes a Web
   * Lock), so two tabs can't send the same entry's changes out of order.
   */
  exclusive?: ((round: () => Promise<void>) => Promise<void>) | undefined;
  now?: () => number;
  log?: (message: string, detail: unknown) => void;
}

const MIN_RETRY = 2_000;
const MAX_RETRY = 60_000;
/** Past this many queued changes, they are coalesced in storage. */
const COMPACT_AT = 500;

export class OfflineQueue {
  private readonly opts: QueueOptions;
  private running: Promise<void> | undefined;
  private again = false;
  private blocked: Verdict | undefined;
  private retryDelay = MIN_RETRY;
  private retryTimer: unknown;
  private counter = 0;
  private stopped = false;
  /** The changes, while the storage can't keep them (still sent from this page). */
  private memory: QueuedChange[] | undefined;
  private readonly waiters = new Map<
    string,
    { resolve: (o: Outcome) => void; reject: (e: unknown) => void }
  >();

  constructor(opts: QueueOptions) {
    this.opts = opts;
  }

  /** The waiting changes, oldest first. */
  load(): QueuedChange[] {
    if (this.memory) return [...this.memory];
    const raw = this.opts.storage.read();
    if (!raw) return [];
    try {
      const parsed = JSON.parse(raw) as unknown;
      return Array.isArray(parsed) ? (parsed as QueuedChange[]).filter((c) => Array.isArray(c?.ids)) : [];
    } catch {
      return [];
    }
  }

  private save(changes: QueuedChange[]): void {
    const saved = this.opts.storage.write(changes.length ? JSON.stringify(changes) : null) !== false;
    // Unsaved, the changes stay here: this page still sends them.
    this.memory = saved ? undefined : [...changes];
  }

  /**
   * Resolves once the send running now (if any) ends, sent or not: never
   * waits for a retry later, so it can't hang while offline.
   */
  settled(): Promise<void> {
    return this.running ?? Promise.resolve();
  }

  /** Why sending is paused, if it is: "retry" (no connection) or "auth" (signed out). */
  get state(): Verdict | undefined {
    return this.blocked;
  }

  /**
   * Saves a change and sends it. Resolves "sent" once the server has it,
   * "queued" when it is kept for later; rejects when the server refused it
   * for good.
   */
  enqueue(ids: readonly number[], patch: StatePatch): Promise<Outcome> {
    const now = (this.opts.now ?? Date.now)();
    const id = `${now.toString(36)}-${(this.counter++).toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
    // Waiting before a compaction, which re-ids the changes: this one then
    // learns "queued" with the others instead of never settling.
    const done = new Promise<Outcome>((resolve, reject) => this.waiters.set(id, { resolve, reject }));
    let changes = this.load();
    changes.push({ id, ids: [...ids], patch: { ...patch }, at: now });
    if (changes.length > COMPACT_AT) changes = this.compact(changes);
    this.save(changes);
    void this.flush();
    return done;
  }

  /** Coalesces stored changes; their waiters learn "queued". */
  private compact(changes: QueuedChange[]): QueuedChange[] {
    const now = (this.opts.now ?? Date.now)();
    const kept = coalesce(changes).map((b, i) => ({
      id: `${now.toString(36)}-c${i}-${Math.random().toString(36).slice(2, 8)}`,
      ids: b.ids,
      patch: b.patch,
      at: now,
    }));
    this.settleAll("queued");
    return kept;
  }

  /** Sends everything waiting. Runs one flush at a time; calls during one run it again after. */
  flush(): Promise<void> {
    if (this.stopped) return Promise.resolve();
    if (this.running) {
      this.again = true;
      return this.running;
    }
    if (this.retryTimer !== undefined) {
      (this.opts.cancel ?? clearTimeout)(this.retryTimer as ReturnType<typeof setTimeout>);
      this.retryTimer = undefined;
    }
    this.running = (async () => {
      do {
        this.again = false;
        const round = () => this.round();
        await (this.opts.exclusive ? this.opts.exclusive(round) : round());
      } while (this.again && !this.blocked && !this.stopped);
    })().finally(() => {
      this.running = undefined;
    });
    return this.running;
  }

  private settleAll(outcome: Outcome): void {
    for (const w of this.waiters.values()) w.resolve(outcome);
    this.waiters.clear();
  }

  private async round(): Promise<void> {
    const snapshot = this.load();
    if (snapshot.length === 0) {
      this.blocked = undefined;
      this.opts.onWaiting?.(0);
      this.settleAll("sent");
      return;
    }
    const failed = new Map<string, unknown>();
    const batches = coalesce(snapshot);
    // The last batch each queued change contributes to: done once that is.
    const lastBatch = new Map<string, number>();
    batches.forEach((b, i) => {
      for (const src of b.sources) lastBatch.set(src, i);
    });
    for (const [index, batch] of batches.entries()) {
      // Stopped (signed out) mid-round: the rest waits for that account.
      if (this.stopped) return;
      try {
        await this.opts.send(batch.ids, batch.patch);
      } catch (error) {
        const verdict = classify(error);
        if (verdict === "drop") {
          (this.opts.log ?? console.warn)("Lumen: a read/star change was refused and dropped", {
            batch,
            error,
          });
          this.opts.onDropped?.(batch, error);
          for (const s of batch.sources) failed.set(s, error);
          continue;
        }
        // Offline, server trouble or signed out: keep the rest for later.
        // Changes whose batches all went through (or were refused) before
        // this one are done: not sent (or refused, and refetched) again.
        const done = new Set([...lastBatch].filter(([, last]) => last < index).map(([src]) => src));
        if (done.size > 0) this.save(this.load().filter((c) => !done.has(c.id)));
        this.blocked = verdict;
        this.opts.onWaiting?.(waitingEntries(this.load()));
        for (const src of done) {
          const w = this.waiters.get(src);
          this.waiters.delete(src);
          if (failed.has(src)) w?.reject(failed.get(src));
          else w?.resolve("sent");
        }
        this.settleAll("queued");
        if (verdict === "retry") this.scheduleRetry();
        return;
      }
    }
    // Everything in the snapshot reached the server (or was refused for good).
    const sent = new Set(snapshot.map((c) => c.id));
    const rest = this.load().filter((c) => !sent.has(c.id));
    this.save(rest);
    this.blocked = undefined;
    this.retryDelay = MIN_RETRY;
    for (const id of sent) {
      const w = this.waiters.get(id);
      if (!w) continue;
      this.waiters.delete(id);
      if (failed.has(id)) w.reject(failed.get(id));
      else w.resolve("sent");
    }
    this.opts.onWaiting?.(rest.length ? waitingEntries(rest) : 0);
  }

  private scheduleRetry(): void {
    if (this.stopped) return;
    const delay = this.retryDelay;
    this.retryDelay = Math.min(this.retryDelay * 2, MAX_RETRY);
    this.retryTimer = (this.opts.schedule ?? setTimeout)(() => {
      this.retryTimer = undefined;
      void this.flush();
    }, delay);
  }

  /** Stops sending for good (sign-out, tests). Saved changes stay saved. */
  stop(): void {
    this.stopped = true;
    if (this.retryTimer !== undefined) {
      (this.opts.cancel ?? clearTimeout)(this.retryTimer as ReturnType<typeof setTimeout>);
      this.retryTimer = undefined;
    }
    this.settleAll("queued");
  }
}
