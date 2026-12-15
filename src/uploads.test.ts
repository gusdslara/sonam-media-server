import { describe, expect, it, vi } from 'vitest';
import { CHUNK, HttpError, UploadQueue, fingerprint, type Transport } from './uploads.svelte';

class MemoryStore {
  data = new Map<string, string>();
  getItem(k: string) {
    return this.data.get(k) ?? null;
  }
  setItem(k: string, v: string) {
    this.data.set(k, v);
  }
}

/** In-memory tus server with scripted failures. */
function fakeServer() {
  const uploads = new Map<string, { size: number; bytes: number }>();
  let n = 0;
  const failures: (number | 'network')[] = [];
  const t: Transport & { uploads: typeof uploads; fail: (...f: (number | 'network')[]) => void } = {
    uploads,
    fail: (...f) => failures.push(...f),
    async create(_name, size) {
      const url = `/api/uploads/u${++n}`;
      uploads.set(url, { size, bytes: 0 });
      return url;
    },
    async offset(url) {
      return uploads.get(url)?.bytes ?? null;
    },
    async patch(url, offset, part, progress) {
      const u = uploads.get(url);
      if (!u) throw new HttpError(404, 'gone');
      const f = failures.shift();
      if (f === 'network') {
        // Half the part arrived before the connection dropped.
        u.bytes += Math.floor(part.size / 2);
        throw new Error('network');
      }
      if (typeof f === 'number') throw new HttpError(f, `http ${f}`);
      if (offset !== u.bytes) throw new HttpError(409, 'conflict', u.bytes);
      progress(part.size);
      u.bytes += part.size;
      return { offset: u.bytes, mediaId: u.bytes >= u.size ? 'media-1' : null };
    },
    async remove(url) {
      uploads.delete(url);
    }
  };
  return t;
}

const file = (size: number, name = 'video.mp4') =>
  new File([new Uint8Array(size)], name, { lastModified: 1700000000000 });

const settle = () => vi.waitFor(() => undefined);
async function until(q: UploadQueue, done: () => boolean) {
  await vi.waitFor(
    () => {
      if (!done()) throw new Error('waiting');
    },
    { timeout: 3000, interval: 5 }
  );
  await settle();
}

describe('UploadQueue', () => {
  it('sends a big file in parts and reports the new library item', async () => {
    const server = fakeServer();
    const done = vi.fn();
    const q = new UploadQueue(server, new MemoryStore(), done, [0]);
    q.add([file(CHUNK * 2 + 10)]);
    await until(q, () => q.items[0].state === 'done');
    expect(q.items[0].sent).toBe(CHUNK * 2 + 10);
    expect(q.items[0].mediaId).toBe('media-1');
    expect(done).toHaveBeenCalledOnce();
    expect(q.progress).toBe(100);
  });

  it('retries after a dropped connection and continues from the server offset', async () => {
    const server = fakeServer();
    server.fail('network', 503);
    const q = new UploadQueue(server, new MemoryStore(), () => {}, [0, 0, 0]);
    q.add([file(CHUNK + 100)]);
    await until(q, () => q.items[0].state === 'done');
    const [u] = server.uploads.values();
    expect(u.bytes).toBe(CHUNK + 100);
  });

  it('resumes the same file chosen again in a new session', async () => {
    const server = fakeServer();
    const memory = new MemoryStore();
    const f = file(CHUNK * 3);
    // First session: one part arrived, then the tab was closed.
    const url = await server.create(f.name, f.size);
    server.uploads.get(url)!.bytes = CHUNK;
    memory.setItem('sonam.uploads', JSON.stringify({ [fingerprint(f)]: url }));
    const q = new UploadQueue(server, memory, () => {}, [0]);
    const patch = vi.spyOn(server, 'patch');
    q.add([f]);
    await until(q, () => q.items[0].state === 'done');
    expect(q.items[0].resumed).toBe(true);
    expect(patch.mock.calls[0][1]).toBe(CHUNK);
    expect(server.uploads.size).toBe(1);
    expect(memory.getItem('sonam.uploads')).toBe('{}');
  });

  it('stops on quota, permission or format errors without retrying', async () => {
    const server = fakeServer();
    server.fail(413);
    const q = new UploadQueue(server, new MemoryStore(), () => {}, [0, 0, 0]);
    q.add([file(100)]);
    await until(q, () => q.items[0].state === 'error');
    expect(q.items[0].error).toBe('http 413');
  });

  it('ignores the same file added twice while it is being sent', async () => {
    const q = new UploadQueue(fakeServer(), new MemoryStore(), () => {}, [0]);
    const f = file(100);
    q.add([f]);
    q.add([f]);
    expect(q.items.length).toBe(1);
  });

  it('marks empty files as errors', () => {
    const q = new UploadQueue(fakeServer(), new MemoryStore(), () => {}, [0]);
    q.add([file(0)]);
    expect(q.items[0].state).toBe('error');
  });

  it('cancelling removes the upload on the server', async () => {
    const server = fakeServer();
    server.fail('network');
    const q = new UploadQueue(server, new MemoryStore(), () => {}, [30]);
    q.add([file(CHUNK * 2)]);
    await until(q, () => q.items[0].state === 'retrying');
    await q.cancel(q.items[0]);
    expect(server.uploads.size).toBe(0);
    expect(q.items[0].state).toBe('cancelled');
  });
});
