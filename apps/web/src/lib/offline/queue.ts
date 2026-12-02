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
//
// Hidden feeds (ADR 0018): a session that has them locked leaves their
// entries out of a change, as it does entries that don't exist, and only
// says it is locked. A change made while they were unlocked (offline, or
// sent after the ten idle minutes) keeps the ids left out ("held"): not
// sent or counted as waiting until hidden feeds are unlocked again
// (`release`), then sent; an unlocked session that leaves them out means
// they are gone. Nothing new is learned about which entries are hidden.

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
  /** Made while hidden feeds were unlocked: entries a locked session leaves out are held. */
  unlocked?: boolean;
  /** Left out by a locked session: waits until hidden feeds are unlocked. */
  held?: boolean;
}

/** One request to send: entries that want the same flags. */
export interface Batch {
  ids: number[];
  patch: StatePatch;
  /** The queued changes that contributed to it. */
  sources: string[];
  /** Made while hidden feeds were unlocked. */
  unlocked?: boolean;
}

/** The server's answer to a change. */
export interface Sent {
  /** The entries it changed (those it can't see are left out). */
  ids: readonly number[];
  /** Hidden feeds were locked for the session, so their entries were left out too. */
  hiddenLocked: boolean;
}

/** The most entries in one request (the server takes up to 1000). */
const BATCH_SIZE = 500;
/** The most entries held for hidden feeds to unlock (the oldest go first). */
const MAX_HELD = 1000;

/** Merges changes so each entry's flags end at their latest value. */
export function coalesce(changes: readonly QueuedChange[]): Batch[] {
  const perEntry = new Map<number, { patch: StatePatch; sources: Set<string>; unlocked: boolean }>();
  for (const c of changes) {
    for (const id of c.ids) {
      let e = perEntry.get(id);
      if (!e) {
        e = { patch: {}, sources: new Set(), unlocked: false };
        perEntry.set(id, e);
      }
      for (const f of FLAGS) {
        const v = c.patch[f];
        if (v !== undefined) e.patch[f] = v;
      }
      e.sources.add(c.id);
      if (c.unlocked) e.unlocked = true;
    }
  }
  const groups = new Map<string, Batch>();
  for (const [id, e] of perEntry) {
    const keys = FLAGS.filter((f) => e.patch[f] !== undefined);
    if (keys.length === 0) continue;
    const key = keys.map((f) => `${f}=${e.patch[f]}`).join("&") + (e.unlocked ? "&unlocked" : "");
    let g = groups.get(key);
    if (!g) {
      g = { ids: [], patch: { ...e.patch }, sources: [], ...(e.unlocked ? { unlocked: true } : {}) };
      groups.set(key, g);
    }
    g.ids.push(id);
    for (const s of e.sources) if (!g.sources.includes(s)) g.sources.push(s);
  }
  const out: Batch[] = [];
  for (const g of groups.values()) {
    for (let i = 0; i < g.ids.length; i += BATCH_SIZE) {
      out.push({ ...g, ids: g.ids.slice(i, i + BATCH_SIZE) });
    }
  }
  return out;
}

/** How many entries have a change waiting (held ones don't count: they wait for an unlock). */
export function waitingEntries(changes: readonly QueuedChange[]): number {
  return coalesce(changes.filter((c) => !c.held)).reduce((n, b) => n + b.ids.length, 0);
}

/**
 * Takes the flags a newer change sets off the held changes of the same
 * entries, so a held change sent later can't undo it.
 */
function supersede(changes: QueuedChange[], ids: readonly number[], patch: StatePatch): QueuedChange[] {
  const newer = new Set(ids);
  const flags = FLAGS.filter((f) => patch[f] !== undefined);
  return changes.flatMap((c) => {
    if (!c.held || !c.ids.some((id) => newer.has(id))) return [c];
    const left: StatePatch = { ...c.patch };
    for (const f of flags) delete left[f];
    const out = [{ ...c, ids: c.ids.filter((id) => !newer.has(id)) }];
    if (FLAGS.some((f) => left[f] !== undefined))
      out.push({ ...c, id: `${c.id}-${randomId()}`, ids: c.ids.filter((id) => newer.has(id)), patch: left });
    return out.filter((x) => x.ids.length > 0);
  });
}

const randomId = () => Math.random().toString(36).slice(2, 8);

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
  /** Sends a change; the server's answer, when it gives one, says what it left out. */
  send: (ids: number[], patch: StatePatch) => Promise<Sent> | Promise<void>;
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
  /** How many times hidden feeds were unlocked (`release`): a round sees one that came while it sent. */
  private unlocks = 0;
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
   * for good. `unlocked`: made while hidden feeds were unlocked.
   */
  enqueue(ids: readonly number[], patch: StatePatch, options: { unlocked?: boolean } = {}): Promise<Outcome> {
    const now = (this.opts.now ?? Date.now)();
    const id = `${now.toString(36)}-${(this.counter++).toString(36)}-${randomId()}`;
    // Waiting before a compaction, which re-ids the changes: this one then
    // learns "queued" with the others instead of never settling.
    const done = new Promise<Outcome>((resolve, reject) => this.waiters.set(id, { resolve, reject }));
    let changes = supersede(this.load(), ids, patch);
    changes.push({
      id,
      ids: [...ids],
      patch: { ...patch },
      at: now,
      ...(options.unlocked ? { unlocked: true } : {}),
    });
    if (changes.filter((c) => !c.held).length > COMPACT_AT) changes = this.compact(changes);
    this.save(changes);
    void this.flush();
    return done;
  }

  /** Changes made from a batch: coalesced, re-ided, made now. */
  private fromBatches(batches: Batch[], tag: string, extra: Partial<QueuedChange> = {}): QueuedChange[] {
    const now = (this.opts.now ?? Date.now)();
    return batches.map((b, i) => ({
      id: `${now.toString(36)}-${tag}${i}-${randomId()}`,
      ids: b.ids,
      patch: b.patch,
      at: now,
      ...(b.unlocked ? { unlocked: true } : {}),
      ...extra,
    }));
  }

  /** Coalesces stored changes (held ones stay as they are); their waiters learn "queued". */
  private compact(changes: QueuedChange[]): QueuedChange[] {
    const kept = this.fromBatches(coalesce(changes.filter((c) => !c.held)), "c");
    this.settleAll("queued");
    return [...changes.filter((c) => c.held), ...kept];
  }

  /**
   * Adds entries a locked session left out to the held changes, coalesced
   * and at most `MAX_HELD` entries (the oldest go). Held changes come
   * before the rest: they are older.
   */
  private withHeld(rest: QueuedChange[], left: Batch[]): QueuedChange[] {
    if (left.length === 0) return rest;
    const held = [...rest.filter((c) => c.held), ...this.fromBatches(left, "n")];
    let batches = coalesce(held);
    const count = batches.reduce((n, b) => n + b.ids.length, 0);
    if (count > MAX_HELD) {
      (this.opts.log ?? console.warn)(
        "Lumen: too many changes wait for hidden feeds; the oldest were dropped",
        {
          dropped: count - MAX_HELD,
        },
      );
      // Oldest first (in the order the entries were first changed).
      const order = [...new Set(held.flatMap((c) => c.ids))];
      const drop = new Set(order.slice(0, count - MAX_HELD));
      batches = batches
        .map((b) => ({ ...b, ids: b.ids.filter((id) => !drop.has(id)) }))
        .filter((b) => b.ids.length);
    }
    return [
      ...this.fromBatches(batches, "h", { unlocked: true, held: true }),
      ...rest.filter((c) => !c.held),
    ];
  }

  /** Hidden feeds were unlocked: held changes are sent now. */
  release(): void {
    this.unlocks++;
    const changes = this.load();
    if (!changes.some((c) => c.held)) return;
    this.save(changes.map(({ held: _, ...c }) => c));
    void this.flush();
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
    const unlocks = this.unlocks;
    const snapshot = this.load().filter((c) => !c.held);
    if (snapshot.length === 0) {
      this.blocked = undefined;
      this.opts.onWaiting?.(0);
      this.settleAll("sent");
      return;
    }
    const failed = new Map<string, unknown>();
    // What a locked session left out of changes made while unlocked.
    const left: Batch[] = [];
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
        const sent = (await this.opts.send(batch.ids, batch.patch)) as Sent | undefined;
        if (batch.unlocked && sent?.hiddenLocked) {
          const changed = new Set(sent.ids);
          const ids = batch.ids.filter((id) => !changed.has(id));
          if (ids.length > 0) left.push({ ...batch, ids });
        }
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
        if (done.size > 0 || left.length > 0)
          this.save(
            this.withHeld(
              this.load().filter((c) => !done.has(c.id)),
              left,
            ),
          );
        this.blocked = verdict;
        this.opts.onWaiting?.(waitingEntries(this.load()));
        for (const src of done) this.settle(src, failed, left);
        this.settleAll("queued");
        if (verdict === "retry") this.scheduleRetry();
        this.releaseIfUnlockedSince(unlocks, left);
        return;
      }
    }
    // Everything in the snapshot reached the server (or was refused for good).
    const sent = new Set(snapshot.map((c) => c.id));
    const rest = this.withHeld(
      this.load().filter((c) => !sent.has(c.id)),
      left,
    );
    this.save(rest);
    this.blocked = undefined;
    this.retryDelay = MIN_RETRY;
    for (const id of sent) this.settle(id, failed, left);
    this.opts.onWaiting?.(waitingEntries(rest));
    this.releaseIfUnlockedSince(unlocks, left);
  }

  /**
   * Hidden feeds were unlocked while a round was sending: the release found
   * nothing held then, so what the round held goes out now rather than at
   * the next unlock. Only for an unlock during the round, so a session the
   * page wrongly thinks unlocked can't make it send in a loop.
   */
  private releaseIfUnlockedSince(unlocks: number, left: readonly Batch[]): void {
    if (left.length > 0 && this.unlocks !== unlocks && !this.stopped) this.release();
  }

  /** Tells a sent change's waiter how it went: refused, held for hidden feeds ("queued"), or sent. */
  private settle(id: string, failed: Map<string, unknown>, left: Batch[]): void {
    const w = this.waiters.get(id);
    if (!w) return;
    this.waiters.delete(id);
    if (failed.has(id)) w.reject(failed.get(id));
    else w.resolve(left.some((b) => b.sources.includes(id)) ? "queued" : "sent");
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
