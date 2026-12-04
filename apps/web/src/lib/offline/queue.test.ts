import { describe, expect, it, vi } from "vitest";
import { ApiError } from "../../api/client";
import {
  classify,
  coalesce,
  OfflineQueue,
  type QueuedChange,
  type StatePatch,
  waitingEntries,
} from "./queue";

function memory() {
  let value: string | null = null;
  return {
    read: () => value,
    write: (v: string | null) => {
      value = v;
    },
  };
}

const change = (id: string, ids: number[], patch: StatePatch): QueuedChange => ({ id, ids, patch, at: 0 });

/** A server we can switch between up, down and other answers. */
function server() {
  const calls: { ids: number[]; patch: StatePatch }[] = [];
  let fail: ((ids: number[]) => unknown) | undefined;
  const send = vi.fn(async (ids: number[], patch: StatePatch) => {
    const error = fail?.(ids);
    if (error) throw error;
    calls.push({ ids, patch });
  });
  return {
    calls,
    send,
    down: () => {
      fail = () => new ApiError(0, "network", "offline");
    },
    answer: (status: number, only?: number) => {
      fail = (ids) => (only === undefined || ids.includes(only) ? new ApiError(status, "x", "x") : undefined);
    },
    up: () => {
      fail = undefined;
    },
  };
}

function queue(s: ReturnType<typeof server>, storage = memory()) {
  const timers: (() => void)[] = [];
  const waiting: number[] = [];
  const dropped: number[][] = [];
  const q = new OfflineQueue({
    storage,
    send: s.send,
    onWaiting: (n) => waiting.push(n),
    onDropped: (b) => dropped.push(b.ids),
    schedule: (fn) => timers.push(fn),
    cancel: () => {},
    log: () => {},
  });
  return { q, storage, timers, waiting, dropped };
}

describe("coalescing", () => {
  it("keeps each flag's latest value per entry and groups equal changes", () => {
    const batches = coalesce([
      change("a", [1, 2], { read: true }),
      change("b", [1], { read: false }),
      change("c", [3], { starred: true }),
      change("d", [2], { starred: true }),
    ]);
    expect(batches).toEqual([
      { ids: [1], patch: { read: false }, sources: ["a", "b"] },
      { ids: [2], patch: { read: true, starred: true }, sources: ["a", "d"] },
      { ids: [3], patch: { starred: true }, sources: ["c"] },
    ]);
    expect(waitingEntries([change("a", [1, 2], { read: true }), change("b", [1], { read: false })])).toBe(2);
  });

  it("splits large groups", () => {
    const ids = Array.from({ length: 1200 }, (_, i) => i + 1);
    const batches = coalesce([change("a", ids, { read: true })]);
    expect(batches.map((b) => b.ids.length)).toEqual([500, 500, 200]);
  });
});

describe("classify", () => {
  it("drops only definitive refusals", () => {
    expect(classify(new ApiError(401, "unauthorized", ""))).toBe("auth");
    for (const s of [404, 409, 422]) expect(classify(new ApiError(s, "x", ""))).toBe("drop");
    for (const s of [0, 400, 403, 408, 429, 500, 502, 503])
      expect(classify(new ApiError(s, "x", ""))).toBe("retry");
    expect(classify(new TypeError("Failed to fetch"))).toBe("retry");
  });
});

describe("offline queue", () => {
  it("sends at once when online and keeps nothing", async () => {
    const s = server();
    const { q, storage } = queue(s);
    await expect(q.enqueue([7], { read: true })).resolves.toBe("sent");
    expect(s.calls).toEqual([{ ids: [7], patch: { read: true } }]);
    expect(storage.read()).toBeNull();
  });

  it("keeps changes while offline and replays them in order when back", async () => {
    const s = server();
    s.down();
    const { q, storage, timers, waiting } = queue(s);
    await expect(q.enqueue([1], { read: true })).resolves.toBe("queued");
    await expect(q.enqueue([2], { starred: true })).resolves.toBe("queued");
    await expect(q.enqueue([1], { read: false })).resolves.toBe("queued");
    expect(q.state).toBe("retry");
    expect(q.load()).toHaveLength(3);
    expect(waiting.at(-1)).toBe(2);
    expect(timers.length).toBeGreaterThan(0);

    // A reload: a new queue on the same storage still has them.
    const again = queue(s, storage);
    s.up();
    await again.q.flush();
    expect(s.calls).toEqual([
      { ids: [1], patch: { read: false } },
      { ids: [2], patch: { starred: true } },
    ]);
    expect(storage.read()).toBeNull();
    expect(again.waiting.at(-1)).toBe(0);
  });

  it("settles once the running send is done, and never waits for a retry", async () => {
    const s = server();
    const { q } = queue(s);
    // Idle: nothing to wait for.
    await q.settled();
    // A change being sent: settled waits until the server has it.
    void q.enqueue([3], { starred: true });
    await q.settled();
    expect(s.calls).toEqual([{ ids: [3], patch: { starred: true } }]);
    // Offline: the failed round ends it; the retry later isn't awaited.
    s.down();
    void q.enqueue([4], { starred: true });
    await q.settled();
    expect(q.state).toBe("retry");
  });

  it("retries after transient errors instead of dropping", async () => {
    const s = server();
    const { q, timers } = queue(s);
    for (const status of [500, 503, 429, 408, 403, 400]) {
      s.answer(status);
      await expect(q.enqueue([status], { read: true })).resolves.toBe("queued");
    }
    expect(q.load()).toHaveLength(6);
    s.up();
    timers.at(-1)?.();
    await q.flush();
    expect(q.load()).toHaveLength(0);
    expect(s.calls.flatMap((c) => c.ids).sort()).toEqual([400, 403, 408, 429, 500, 503]);
  });

  it("keeps the queue on 401 until signed in again", async () => {
    const s = server();
    s.answer(401);
    const { q, storage, timers } = queue(s);
    await expect(q.enqueue([5], { read_later: true })).resolves.toBe("queued");
    expect(q.state).toBe("auth");
    expect(timers).toHaveLength(0);
    expect(q.load()).toHaveLength(1);
    // Signed in again: the app starts the queue, which sends it.
    s.up();
    const after = queue(s, storage);
    await after.q.flush();
    expect(s.calls).toEqual([{ ids: [5], patch: { read_later: true } }]);
    expect(after.q.load()).toHaveLength(0);
  });

  it("drops a change the server refuses for good, with a log, and sends the rest", async () => {
    const s = server();
    s.answer(422, 9);
    const { q, dropped } = queue(s);
    await expect(q.enqueue([9], { starred: true })).rejects.toMatchObject({ status: 422 });
    await expect(q.enqueue([10], { starred: false })).resolves.toBe("sent");
    expect(dropped).toEqual([[9]]);
    expect(q.load()).toHaveLength(0);
    for (const status of [404, 409]) {
      s.answer(status);
      await expect(q.enqueue([1], { read: true })).rejects.toMatchObject({ status });
    }
  });

  it("sends a change made during a send after it, in order", async () => {
    const s = server();
    let release: () => void = () => {};
    s.send.mockImplementationOnce(
      (ids, patch) =>
        new Promise<void>((resolve) => {
          release = () => {
            s.calls.push({ ids, patch });
            resolve();
          };
        }),
    );
    const { q } = queue(s);
    const first = q.enqueue([1], { read: true });
    const second = q.enqueue([1], { read: false });
    release();
    await expect(first).resolves.toBe("sent");
    await expect(second).resolves.toBe("sent");
    expect(s.calls).toEqual([
      { ids: [1], patch: { read: true } },
      { ids: [1], patch: { read: false } },
    ]);
  });

  it("survives broken storage", async () => {
    const s = server();
    const storage = memory();
    storage.write("{not json");
    const { q } = queue(s, storage);
    expect(q.load()).toEqual([]);
    await expect(q.enqueue([1], { read: true })).resolves.toBe("sent");
  });

  it("still sends a change when the device can't store it", async () => {
    const s = server();
    s.down();
    // Blocked site data: nothing can be written.
    const storage = { read: () => null, write: () => false };
    const { q, timers } = queue(s, storage);
    await expect(q.enqueue([1], { read: true })).resolves.toBe("queued");
    expect(q.load()).toHaveLength(1);
    s.up();
    timers.shift()?.();
    await q.flush();
    expect(s.calls).toEqual([{ ids: [1], patch: { read: true } }]);
    expect(q.load()).toEqual([]);
  });

  it("sends nothing more once stopped (signed out mid-send)", async () => {
    const s = server();
    let release: () => void = () => {};
    s.send.mockImplementationOnce(
      (ids, patch) =>
        new Promise<void>((resolve) => {
          release = () => {
            s.calls.push({ ids, patch });
            resolve();
          };
        }),
    );
    const { q, timers, storage } = queue(s);
    storage.write(JSON.stringify([change("a", [1], { read: true }), change("b", [2], { starred: true })]));
    const run = q.flush();
    q.stop();
    release();
    await run;
    // The request already on its way finishes; the other waits for its account.
    expect(s.calls).toEqual([{ ids: [1], patch: { read: true } }]);
    await q.flush();
    expect(s.calls).toHaveLength(1);
    expect(timers).toHaveLength(0);
    expect(q.load().length).toBeGreaterThan(0);
  });

  it("doesn't send a refused change again when a later one has to wait", async () => {
    const s = server();
    const { q, storage, dropped, timers } = queue(s);
    storage.write(JSON.stringify([change("a", [9], { starred: true }), change("b", [10], { read: true })]));
    // 9 is refused for good; then the connection drops before 10 is sent.
    s.send.mockImplementationOnce(async () => {
      throw new ApiError(422, "x", "x");
    });
    s.send.mockImplementationOnce(async () => {
      throw new ApiError(0, "network", "offline");
    });
    await q.flush();
    expect(dropped).toEqual([[9]]);
    expect(q.load().map((c) => c.id)).toEqual(["b"]);
    timers.shift()?.();
    await q.flush();
    expect(dropped).toEqual([[9]]);
    expect(s.calls).toEqual([{ ids: [10], patch: { read: true } }]);
  });

  it("runs each round through the exclusive lock when given one", async () => {
    const order: string[] = [];
    const q = new OfflineQueue({
      storage: memory(),
      send: async (ids) => {
        order.push(`send ${ids[0]}`);
      },
      exclusive: async (round) => {
        order.push("lock");
        await round();
        order.push("unlock");
      },
      log: () => {},
    });
    await q.enqueue([1], { read: true });
    await q.flush();
    expect(order.slice(0, 3)).toEqual(["lock", "send 1", "unlock"]);
  });

  it("settles the change that pushes the queue past its compaction limit", async () => {
    const s = server();
    const storage = memory();
    // 500 changes waiting (from a long time offline), then the server is back.
    storage.write(
      JSON.stringify(Array.from({ length: 500 }, (_, i) => change(`old-${i}`, [i + 1], { read: true }))),
    );
    const { q } = queue(s, storage);
    const outcome = q.enqueue([1000], { starred: true });
    // Compacted with the rest, it learns "queued" at once, like they do,
    // and is still sent with them.
    await q.settled();
    await expect(Promise.race([outcome, Promise.resolve("pending")])).resolves.toBe("queued");
    expect(s.calls).toEqual([
      { ids: Array.from({ length: 500 }, (_, i) => i + 1), patch: { read: true } },
      { ids: [1000], patch: { starred: true } },
    ]);
    expect(storage.read()).toBeNull();
  });
});

describe("changes to hidden feeds' entries (ADR 0018)", () => {
  /**
   * A server whose session is locked or not: locked, it leaves out the
   * entries of hidden feeds (`hidden`) with the ones that don't exist.
   */
  function sessionServer(hidden: number[], gone: number[] = []) {
    let locked = true;
    const calls: { ids: number[]; patch: StatePatch; locked: boolean }[] = [];
    const send = vi.fn(async (ids: number[], patch: StatePatch) => {
      calls.push({ ids, patch, locked });
      return {
        ids: ids.filter((id) => !gone.includes(id) && (!locked || !hidden.includes(id))),
        hiddenLocked: locked,
      };
    });
    return {
      calls,
      send,
      unlock: () => {
        locked = false;
      },
    };
  }

  function sessionQueue(s: ReturnType<typeof sessionServer>, storage = memory()) {
    const waiting: number[] = [];
    const q = new OfflineQueue({
      storage,
      send: s.send,
      onWaiting: (n) => waiting.push(n),
      schedule: () => undefined,
      cancel: () => {},
      log: () => {},
    });
    return { q, storage, waiting };
  }

  it("keeps a change made while unlocked that a locked session left out, until they are unlocked", async () => {
    const s = sessionServer([2]);
    const { q, storage, waiting } = sessionQueue(s);
    // Read offline in the Hidden tab; sent once the session had locked.
    await expect(q.enqueue([1, 2], { read: true }, { unlocked: true })).resolves.toBe("queued");
    expect(s.calls).toEqual([{ ids: [1, 2], patch: { read: true }, locked: true }]);
    // Kept, but not counted as waiting, and not sent again while locked.
    expect(q.load().flatMap((c) => c.ids)).toEqual([2]);
    expect(waiting.at(-1)).toBe(0);
    await q.flush();
    expect(s.calls).toHaveLength(1);

    // A reload keeps it too; unlocking sends it.
    const again = sessionQueue(s, storage);
    s.unlock();
    again.q.release();
    await again.q.settled();
    expect(s.calls.at(-1)).toEqual({ ids: [2], patch: { read: true }, locked: false });
    expect(storage.read()).toBeNull();
  });

  it("sends what it held at once when hidden feeds were unlocked while it was sending (lu-7ir follow-up)", async () => {
    const s = sessionServer([2]);
    let answered: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      answered = resolve;
    });
    const send = s.send.getMockImplementation();
    if (!send) throw new Error("no server");
    s.send.mockImplementationOnce(async (ids, patch) => {
      // The answer is the locked session's; it arrives after the unlock.
      const answer = await send(ids, patch);
      await gate;
      return answer;
    });
    const { q, storage } = sessionQueue(s);
    const done = q.enqueue([1, 2], { read: true }, { unlocked: true });
    await vi.waitFor(() => expect(s.calls).toHaveLength(1));
    // Unlocked mid-send: nothing is held yet, so this release finds nothing.
    s.unlock();
    q.release();
    answered();
    await done;
    await q.settled();
    expect(s.calls).toEqual([
      { ids: [1, 2], patch: { read: true }, locked: true },
      { ids: [2], patch: { read: true }, locked: false },
    ]);
    expect(storage.read()).toBeNull();
  });

  it("holds without sending again when nothing was unlocked meanwhile", async () => {
    const s = sessionServer([2]);
    const { q } = sessionQueue(s);
    await q.enqueue([1, 2], { read: true }, { unlocked: true });
    await q.settled();
    expect(s.calls).toHaveLength(1);
    expect(q.load().flatMap((c) => c.ids)).toEqual([2]);
  });

  it("keeps it again when the session is still locked, and drops ids an unlocked one leaves out", async () => {
    const s = sessionServer([2], [3]);
    const { q, storage } = sessionQueue(s);
    await q.enqueue([2, 3], { starred: true }, { unlocked: true });
    q.release();
    await q.settled();
    expect(q.load().flatMap((c) => c.ids)).toEqual([2, 3]);
    s.unlock();
    q.release();
    await q.settled();
    // 3 doesn't exist: gone for good.
    expect(storage.read()).toBeNull();
  });

  it("keeps nothing for a change made while locked", async () => {
    const s = sessionServer([2]);
    const { q, storage } = sessionQueue(s);
    await expect(q.enqueue([1, 2], { read: true })).resolves.toBe("sent");
    expect(storage.read()).toBeNull();
  });

  it("doesn't send a kept flag over a newer change of the same entry", async () => {
    const s = sessionServer([2]);
    const { q } = sessionQueue(s);
    await q.enqueue([2], { read: true, starred: true }, { unlocked: true });
    s.unlock();
    // Changed again (unlocked) before the kept change went out.
    await q.enqueue([2], { read: false }, { unlocked: true });
    q.release();
    await q.settled();
    expect(s.calls.slice(1)).toEqual([
      { ids: [2], patch: { read: false }, locked: false },
      { ids: [2], patch: { starred: true }, locked: false },
    ]);
    expect(q.load()).toEqual([]);
  });

  it("keeps at most 1,000 entries, the newest", async () => {
    const ids = Array.from({ length: 1200 }, (_, i) => i + 1);
    const s = sessionServer(ids);
    const { q } = sessionQueue(s);
    for (let i = 0; i < ids.length; i += 400)
      await q.enqueue(ids.slice(i, i + 400), { read: true }, { unlocked: true });
    const kept = q.load().flatMap((c) => c.ids);
    expect(kept).toHaveLength(1000);
    expect(kept).toContain(1200);
    expect(kept).not.toContain(1);
  });

  it("leaves kept changes out of a compaction", async () => {
    const s = sessionServer([9]);
    const storage = memory();
    const { q } = sessionQueue(s, storage);
    await q.enqueue([9], { read: true }, { unlocked: true });
    const held = q.load();
    storage.write(
      JSON.stringify([
        ...held,
        ...Array.from({ length: 500 }, (_, i) => change(`old-${i}`, [i + 1], { read: true })),
      ]),
    );
    void q.enqueue([1000], { starred: true });
    await q.settled();
    expect(q.load()).toEqual(held);
  });
});
