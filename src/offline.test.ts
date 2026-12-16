import { describe, expect, it } from 'vitest';
import { OfflineLibrary, PART, type Backend, type OfflineItem } from './offline.svelte';

class MemoryStore {
  data = new Map<string, string>();
  getItem(k: string) {
    return this.data.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    this.data.set(k, v);
  }
}

function memoryBackend() {
  const items = new Map<string, OfflineItem>();
  const parts = new Map<string, Blob>();
  const b: Backend & { items_: typeof items; parts_: typeof parts } = {
    items_: items,
    parts_: parts,
    items: async () => [...items.values()].map((i) => ({ ...i })),
    saveItem: async (i) => void items.set(i.id, { ...i }),
    removeItem: async (id) => {
      items.delete(id);
      for (const k of [...parts.keys()]) if (k.startsWith(id + '#')) parts.delete(k);
    },
    savePart: async (id, n, d) => void parts.set(`${id}#${String(n).padStart(6, '0')}`, d),
    parts: async (id) =>
      [...parts.entries()]
        .filter(([k]) => k.startsWith(id + '#'))
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([, v]) => v)
  };
  return b;
}

/** Server with files of given sizes; supports Range and scripted failures. */
function fakeServer(files: Record<string, Uint8Array>) {
  const fail: (number | 'network')[] = [];
  let calls = 0;
  const fetcher = async (url: string, init: RequestInit) => {
    calls++;
    const id = url.split('/')[3];
    const f = fail.shift();
    if (f === 'network') throw new TypeError('Failed to fetch');
    if (typeof f === 'number') return new Response('{}', { status: f });
    const body = files[id];
    if (!body) return new Response('{}', { status: 404 });
    const m = /bytes=(\d+)-(\d+)/.exec(new Headers(init.headers).get('Range') || '');
    const [s, e] = m ? [Number(m[1]), Number(m[2])] : [0, body.length - 1];
    return new Response(body.slice(s, e + 1), { status: 206 });
  };
  return { fetcher, fail, calls: () => calls };
}

const bytes = (n: number) => {
  const out = new Uint8Array(n);
  for (let i = 0; i < n; i++) out[i] = i % 251;
  return out;
};
const media = (id: string, size: number, version = 'v1') => ({
  id,
  name: id + '.mp4',
  kind: 'video' as const,
  mime: 'video/mp4',
  size,
  version
});

function library(files: Record<string, Uint8Array>, backend = memoryBackend()) {
  const server = fakeServer(files);
  let n = 0;
  const lib = new OfflineLibrary(backend, new MemoryStore(), server.fetcher, () => `blob:${++n}`, () => {});
  return { lib, server, backend };
}

describe('OfflineLibrary', () => {
  it('downloads in parts and plays the identical local copy', async () => {
    const data = bytes(PART * 2 + 123);
    const { lib } = library({ a: data });
    await lib.download(media('a', data.length));
    expect(lib.items.a.state).toBe('ready');
    expect(await lib.url('a', 'v1')).toBe('blob:1');
    const parts = await (lib as unknown as { backend: Backend }).backend.parts('a');
    const joined = new Uint8Array(await new Blob(parts).arrayBuffer());
    expect(joined.length).toBe(data.length);
    // toEqual walks 16 million elements one by one; this is the same check, natively.
    expect(Buffer.compare(joined, data)).toBe(0);
  });

  it('uses the stream when the server has a newer version', async () => {
    const { lib } = library({ a: bytes(100) });
    await lib.download(media('a', 100, 'v1'));
    expect(await lib.url('a', 'v2')).toBeNull();
    expect(lib.state('a', 'v2')).toBe('stale');
  });

  it('survives a dropped connection mid-download', async () => {
    const data = bytes(PART + 10);
    const { lib, server } = library({ a: data });
    server.fail.push('network', 503);
    await lib.download(media('a', data.length));
    expect(lib.items.a.state).toBe('ready');
  }, 10_000);

  it('continues a paused download from the saved part after a restart', async () => {
    const data = bytes(PART * 3);
    const backend = memoryBackend();
    const first = library({ a: data }, backend);
    first.server.fail.push(403);
    await first.lib.download(media('a', data.length)).catch(() => {});
    // Simulate one part saved before the tab closed.
    await backend.savePart('a', 0, new Blob([data.slice(0, PART)]));
    await backend.saveItem({ ...backend.items_.get('a')!, state: 'downloading', received: PART });
    const second = library({ a: data }, backend);
    await second.lib.init();
    expect(second.lib.items.a.state).toBe('paused');
    second.lib.resume('a');
    await expect.poll(() => second.lib.items.a.state).toBe('ready');
    expect(second.server.calls()).toBe(2);
  });

  it('stops without retrying when access is lost', async () => {
    const { lib, server } = library({ a: bytes(100) });
    server.fail.push(403);
    await lib.download(media('a', 100));
    expect(lib.items.a.state).toBe('error');
    expect(server.calls()).toBe(1);
  });

  it('frees room by removing the least recently played copy', async () => {
    const { lib } = library({ a: bytes(400), b: bytes(400), c: bytes(400) });
    lib.quota = 900;
    await lib.download(media('a', 400));
    await lib.download(media('b', 400));
    await lib.url('a');
    lib.release('a');
    lib.items.a.lastPlayed = Date.now() + 1000; // played after b was saved
    await lib.download(media('c', 400));
    expect(Object.keys(lib.items).sort()).toEqual(['a', 'c']);
  });

  it('never evicts what is playing and refuses when nothing fits', async () => {
    const { lib } = library({ a: bytes(500), b: bytes(600) });
    lib.quota = 1000;
    await lib.download(media('a', 500));
    await lib.url('a'); // playing now
    await expect(lib.download(media('b', 600))).rejects.toThrow(/Sem espaço/);
    expect(lib.items.a.state).toBe('ready');
  });

  it('removes copies the profile can no longer see', async () => {
    const { lib } = library({ a: bytes(10), b: bytes(10) });
    await lib.download(media('a', 10));
    await lib.download(media('b', 10));
    await lib.purge(new Set(['b']));
    expect(Object.keys(lib.items)).toEqual(['b']);
  });

  it('queues positions offline and sends them later', async () => {
    const sent: unknown[] = [];
    const memory = new MemoryStore();
    let online = false;
    const lib = new OfflineLibrary(memoryBackend(), memory, async (_u, init) => {
      if (!online) throw new TypeError('offline');
      sent.push(JSON.parse(String(init.body)));
      return new Response('{}', { status: 200 });
    });
    lib.queuePosition('a', 10);
    lib.queuePosition('a', 42);
    await expect(lib.flushPositions()).rejects.toThrow();
    expect(lib.queued()).toHaveLength(1);
    online = true;
    expect(await lib.flushPositions()).toBe(1);
    expect((sent[0] as { seconds: number }[])[0].seconds).toBe(42);
    expect(lib.queued()).toEqual([]);
  });
});
