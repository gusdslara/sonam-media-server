/**
 * Files kept on this device ("Neste aparelho").
 *
 * - Bytes are downloaded in Range parts and stored in IndexedDB (works on the
 *   plain-HTTP home address too, where OPFS and Service Workers are not
 *   available). A dropped download continues from the last saved part.
 * - Playback uses the local copy when its `version` matches the server's
 *   (size + modification time); otherwise the stream is used.
 * - A device quota (default 5 GB) is enforced by removing the least recently
 *   played copies (LRU), never the one being downloaded or played.
 * - Copies of files this profile can no longer see are removed on sync.
 * - Positions watched offline are queued and sent later (last write wins on
 *   the server, by the time they were watched).
 */

export const PART = 8 * 1024 * 1024;
export const DEFAULT_QUOTA = 5 * 1024 ** 3;
const QUOTA_KEY = 'sonam.offline.quota';
const PROGRESS_KEY = 'sonam.offline.progress';

export type OfflineState = 'downloading' | 'paused' | 'ready' | 'error';

export type OfflineItem = {
  id: string;
  name: string;
  kind: 'video' | 'audio' | 'photo';
  mime: string;
  size: number;
  version: string;
  state: OfflineState;
  received: number;
  savedAt: number;
  lastPlayed: number;
  error: string;
};

export type Downloadable = Pick<OfflineItem, 'id' | 'name' | 'kind' | 'mime' | 'size' | 'version'>;

/** Storage side, replaceable in tests. */
export interface Backend {
  items(): Promise<OfflineItem[]>;
  saveItem(item: OfflineItem): Promise<void>;
  /** Removes the item and all its parts. */
  removeItem(id: string): Promise<void>;
  savePart(id: string, index: number, data: Blob): Promise<void>;
  parts(id: string): Promise<Blob[]>;
}

type Fetcher = (url: string, init: RequestInit) => Promise<Response>;
type Memory = Pick<Storage, 'getItem' | 'setItem'>;

export type QueuedPosition = { media_id: string; seconds: number; updated: number };

export class OfflineLibrary {
  items = $state<Record<string, OfflineItem>>({});
  quota = $state(DEFAULT_QUOTA);
  /** Device storage estimate, when the browser exposes it (secure contexts). */
  deviceFree = $state<number | null>(null);
  private controllers = new Map<string, AbortController>();
  private urls = new Map<string, string>();
  /** Ids that must not be evicted right now (being played). */
  private pinned = new Set<string>();

  constructor(
    private backend: Backend,
    private memory: Memory,
    private fetcher: Fetcher = (u, i) => fetch(u, i),
    private makeUrl: (b: Blob) => string = (b) => URL.createObjectURL(b),
    private dropUrl: (u: string) => void = (u) => URL.revokeObjectURL(u)
  ) {
    const q = Number(memory.getItem(QUOTA_KEY));
    if (q > 0) this.quota = q;
  }

  get list(): OfflineItem[] {
    return Object.values(this.items).sort((a, b) => b.savedAt - a.savedAt);
  }
  get used(): number {
    return Object.values(this.items).reduce((n, i) => n + i.received, 0);
  }
  /** Bytes that downloads in progress will still take. */
  get reserved(): number {
    return Object.values(this.items)
      .filter((i) => i.state !== 'ready')
      .reduce((n, i) => n + (i.size - i.received), 0);
  }

  async init() {
    for (const item of await this.backend.items()) {
      // A download cut by closing the tab resumes as paused.
      if (item.state === 'downloading') item.state = 'paused';
      this.items[item.id] = item;
    }
    await this.estimate();
  }

  async estimate() {
    const storage = typeof navigator !== 'undefined' ? navigator.storage : undefined;
    if (!storage?.estimate) return;
    const e = await storage.estimate().catch(() => null);
    if (e?.quota !== undefined && e.usage !== undefined) this.deviceFree = Math.max(0, e.quota - e.usage);
  }

  setQuota(bytes: number) {
    this.quota = Math.max(256 * 1024 ** 2, bytes);
    this.memory.setItem(QUOTA_KEY, String(this.quota));
    void this.evict(0);
  }

  state(id: string, version?: string): OfflineState | 'stale' | null {
    const i = this.items[id];
    if (!i) return null;
    if (i.state === 'ready' && version && i.version !== version) return 'stale';
    return i.state;
  }

  /** Remove least recently played copies until `incoming` more bytes fit. */
  private async evict(incoming: number): Promise<boolean> {
    const candidates = Object.values(this.items)
      .filter((i) => i.state === 'ready' && !this.pinned.has(i.id) && !this.controllers.has(i.id))
      .sort((a, b) => (a.lastPlayed || a.savedAt) - (b.lastPlayed || b.savedAt));
    while (this.used + this.reserved + incoming > this.quota && candidates.length) {
      await this.remove(candidates.shift()!.id);
    }
    return this.used + this.reserved + incoming <= this.quota;
  }

  async download(m: Downloadable) {
    const existing = this.items[m.id];
    if (existing && existing.version !== m.version) await this.remove(m.id);
    let item = this.items[m.id];
    if (item?.state === 'ready' || this.controllers.has(m.id)) return;
    if (!item) {
      if (!(await this.evict(m.size))) {
        throw new Error(
          'Sem espaço reservado neste aparelho. Aumente o limite ou apague outros downloads.'
        );
      }
      item = {
        ...m,
        state: 'downloading',
        received: 0,
        savedAt: Date.now(),
        lastPlayed: 0,
        error: ''
      };
      this.items[m.id] = item;
      await this.backend.saveItem($state.snapshot(item) as OfflineItem);
      const storage = typeof navigator !== 'undefined' ? navigator.storage : undefined;
      void storage?.persist?.().catch(() => false);
    }
    await this.run(this.items[m.id]);
  }

  resume(id: string) {
    const item = this.items[id];
    if (item && (item.state === 'paused' || item.state === 'error')) void this.run(item);
  }

  pause(id: string) {
    this.controllers.get(id)?.abort();
  }

  private async run(item: OfflineItem) {
    const ctrl = new AbortController();
    this.controllers.set(item.id, ctrl);
    item.state = 'downloading';
    item.error = '';
    let failures = 0;
    try {
      while (item.received < item.size) {
        const index = Math.floor(item.received / PART);
        const start = index * PART;
        const end = Math.min(item.size, start + PART) - 1;
        try {
          const r = await this.fetcher(`/api/media/${item.id}/stream`, {
            headers: { Range: `bytes=${start}-${end}` },
            credentials: 'same-origin',
            signal: ctrl.signal
          });
          if (r.status === 401 || r.status === 403 || r.status === 404) {
            throw Object.assign(new Error('Sem acesso a este arquivo'), { final: true });
          }
          if (r.status !== 206 && r.status !== 200) throw new Error(`Erro ${r.status}`);
          let blob = await r.blob();
          // A server that ignored Range sent the whole file: keep our part.
          if (r.status === 200 && blob.size > end - start + 1) blob = blob.slice(start, end + 1);
          if (blob.size !== end - start + 1) throw new Error('Parte incompleta');
          await this.backend.savePart(item.id, index, blob);
          item.received = end + 1;
          failures = 0;
          await this.backend.saveItem($state.snapshot(item) as OfflineItem);
        } catch (e) {
          if (ctrl.signal.aborted) throw e;
          if ((e as { final?: boolean }).final || ++failures > 5) throw e;
          await new Promise((r) => setTimeout(r, 500 * 2 ** failures));
        }
      }
      item.state = 'ready';
    } catch (e) {
      item.state = ctrl.signal.aborted ? 'paused' : 'error';
      item.error = ctrl.signal.aborted ? '' : (e as Error).message || 'O download falhou';
    } finally {
      this.controllers.delete(item.id);
      if (this.items[item.id]) await this.backend.saveItem($state.snapshot(item) as OfflineItem);
      void this.estimate();
    }
  }

  /** Object URL of the local copy, or null when there is no usable copy. */
  async url(id: string, version?: string): Promise<string | null> {
    const item = this.items[id];
    if (!item || item.state !== 'ready' || (version && item.version !== version)) return null;
    const cached = this.urls.get(id);
    if (cached) return cached;
    const parts = await this.backend.parts(id);
    const blob = new Blob(parts, { type: item.mime });
    if (blob.size !== item.size) {
      item.state = 'error';
      item.error = 'Cópia local incompleta. Baixe de novo.';
      return null;
    }
    const url = this.makeUrl(blob);
    this.urls.set(id, url);
    this.pinned.add(id);
    item.lastPlayed = Date.now();
    await this.backend.saveItem($state.snapshot(item) as OfflineItem);
    return url;
  }

  /** The player closed: the copy may be evicted again and its URL freed. */
  release(id: string) {
    const u = this.urls.get(id);
    if (u) this.dropUrl(u);
    this.urls.delete(id);
    this.pinned.delete(id);
  }

  async remove(id: string) {
    this.pause(id);
    this.release(id);
    delete this.items[id];
    await this.backend.removeItem(id);
  }

  async clear() {
    for (const id of Object.keys(this.items)) await this.remove(id);
  }

  /** Drop copies the profile can no longer see (deleted, blocked, revoked). */
  async purge(visible: Set<string>) {
    for (const id of Object.keys(this.items)) if (!visible.has(id)) await this.remove(id);
  }

  queuePosition(media_id: string, seconds: number) {
    const queue: QueuedPosition[] = this.queued().filter((p) => p.media_id !== media_id);
    queue.push({ media_id, seconds, updated: Math.floor(Date.now() / 1000) });
    this.memory.setItem(PROGRESS_KEY, JSON.stringify(queue.slice(-500)));
  }

  queued(): QueuedPosition[] {
    try {
      return JSON.parse(this.memory.getItem(PROGRESS_KEY) || '[]');
    } catch {
      return [];
    }
  }

  /** Send positions saved offline; keeps them when the server is unreachable. */
  async flushPositions(): Promise<number> {
    const queue = this.queued();
    if (!queue.length) return 0;
    const r = await this.fetcher('/api/progress/batch', {
      method: 'PUT',
      credentials: 'same-origin',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(queue)
    });
    if (!r.ok) throw new Error(`Erro ${r.status}`);
    this.memory.setItem(PROGRESS_KEY, '[]');
    return queue.length;
  }
}

/** IndexedDB backend: one store for item metadata, one for parts. */
export function indexedDbBackend(name = 'sonam-offline'): Backend {
  let db: Promise<IDBDatabase> | null = null;
  const open = () =>
    (db ??= new Promise((resolve, reject) => {
      const r = indexedDB.open(name, 1);
      r.onupgradeneeded = () => {
        r.result.createObjectStore('items', { keyPath: 'id' });
        r.result.createObjectStore('parts');
      };
      r.onsuccess = () => resolve(r.result);
      r.onerror = () => reject(r.error);
    }));
  const tx = async <T>(
    stores: string[],
    mode: IDBTransactionMode,
    fn: (t: IDBTransaction) => IDBRequest<T> | void
  ): Promise<T> => {
    const d = await open();
    return new Promise((resolve, reject) => {
      const t = d.transaction(stores, mode);
      const req = fn(t);
      t.oncomplete = () => resolve(req ? req.result : (undefined as T));
      t.onerror = () => reject(t.error);
      t.onabort = () => reject(t.error ?? new Error('Sem espaço no aparelho'));
    });
  };
  const range = (id: string) => IDBKeyRange.bound([id, 0], [id, Number.MAX_SAFE_INTEGER]);
  return {
    items: () => tx<OfflineItem[]>(['items'], 'readonly', (t) => t.objectStore('items').getAll()),
    saveItem: (item) => tx(['items'], 'readwrite', (t) => void t.objectStore('items').put(item)),
    removeItem: (id) =>
      tx(['items', 'parts'], 'readwrite', (t) => {
        t.objectStore('items').delete(id);
        t.objectStore('parts').delete(range(id));
      }),
    savePart: (id, index, data) =>
      tx(['parts'], 'readwrite', (t) => void t.objectStore('parts').put(data, [id, index])),
    parts: (id) => tx<Blob[]>(['parts'], 'readonly', (t) => t.objectStore('parts').getAll(range(id)))
  };
}
