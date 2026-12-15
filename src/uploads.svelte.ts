/**
 * Upload queue with resumable transfers (tus 1.0 subset on /api/uploads).
 *
 * - Files go in parts of CHUNK bytes; a dropped connection only repeats the
 *   current part. Several files are sent in parallel (PARALLEL).
 * - Network errors and 5xx/423 retry with backoff; a 409 resyncs the offset
 *   from the server. Permission, quota and format errors stop that file.
 * - The upload address is remembered per file (name + size + date) in
 *   localStorage: choosing the same file again after closing the tab, or after
 *   the server restarted, continues where it stopped.
 */

export const CHUNK = 8 * 1024 * 1024;
export const PARALLEL = 2;
export const BACKOFF = [1, 2, 4, 8, 15, 30, 30, 60];

export class HttpError extends Error {
  constructor(
    public status: number,
    message: string,
    public offset: number | null = null
  ) {
    super(message);
  }
}

/** Network side, replaceable in tests. */
export interface Transport {
  create(name: string, size: number): Promise<string>;
  /** Bytes the server already has, or null when the upload no longer exists. */
  offset(url: string): Promise<number | null>;
  patch(
    url: string,
    offset: number,
    part: Blob,
    progress: (sent: number) => void
  ): Promise<{ offset: number; mediaId: string | null }>;
  remove(url: string): Promise<void>;
}

export type UploadState = 'queued' | 'sending' | 'retrying' | 'done' | 'error' | 'cancelled';

export type UploadItem = {
  key: string;
  file: File;
  name: string;
  size: number;
  sent: number;
  state: UploadState;
  error: string;
  attempt: number;
  /** Continued from an earlier session. */
  resumed: boolean;
  mediaId: string | null;
};

export const fingerprint = (f: File) => `${f.name}|${f.size}|${f.lastModified}`;

const STORE = 'sonam.uploads';
type Memory = Pick<Storage, 'getItem' | 'setItem'>;
function readMemory(m: Memory): Record<string, string> {
  try {
    return JSON.parse(m.getItem(STORE) || '{}');
  } catch {
    return {};
  }
}
function remember(m: Memory, key: string, url: string | null) {
  const all = readMemory(m);
  if (url) all[key] = url;
  else delete all[key];
  try {
    m.setItem(STORE, JSON.stringify(all));
  } catch {
    // Private mode / full storage: uploads still work, without resuming.
  }
}

const sleep = (s: number, signal: AbortSignal) =>
  new Promise<void>((resolve) => {
    const t = setTimeout(resolve, s * 1000);
    signal.addEventListener('abort', () => {
      clearTimeout(t);
      resolve();
    });
  });

const retryable = (e: unknown) =>
  !(e instanceof HttpError) || e.status >= 500 || e.status === 423 || e.status === 408;

export class UploadQueue {
  items = $state<UploadItem[]>([]);
  /** Bumped by "try now" (back online) to cut backoff waits short. */
  private wake = new AbortController();
  private running = 0;

  constructor(
    private transport: Transport,
    private memory: Memory,
    private onDone: (item: UploadItem) => void = () => {},
    private delays: number[] = BACKOFF
  ) {}

  get active() {
    return this.items.filter((i) => i.state === 'queued' || i.state === 'sending' || i.state === 'retrying');
  }
  get progress() {
    const list = this.items.filter((i) => i.state !== 'cancelled');
    const total = list.reduce((n, i) => n + i.size, 0);
    return total ? (list.reduce((n, i) => n + i.sent, 0) / total) * 100 : 0;
  }

  add(files: Iterable<File>) {
    for (const file of files) {
      const key = fingerprint(file);
      const existing = this.items.find((i) => i.key === key);
      if (existing && existing.state !== 'cancelled' && existing.state !== 'error') continue;
      if (existing) this.items.splice(this.items.indexOf(existing), 1);
      const empty = file.size === 0;
      this.items.push({
        key,
        file,
        name: file.name,
        size: file.size,
        sent: 0,
        state: empty ? 'error' : 'queued',
        error: empty ? 'Arquivo vazio' : '',
        attempt: 0,
        resumed: false,
        mediaId: null
      });
    }
    this.pump();
  }

  /** Back online, or the user pressed "try again". */
  retryNow(item?: UploadItem) {
    if (item && (item.state === 'error' || item.state === 'cancelled')) {
      item.state = 'queued';
      item.error = '';
      item.attempt = 0;
    }
    this.wake.abort();
    this.wake = new AbortController();
    this.pump();
  }

  async cancel(item: UploadItem) {
    const url = readMemory(this.memory)[item.key];
    item.state = 'cancelled';
    remember(this.memory, item.key, null);
    if (url) await this.transport.remove(url).catch(() => {});
  }

  clearFinished() {
    this.items = this.items.filter((i) => i.state !== 'done' && i.state !== 'cancelled');
  }

  private pump() {
    while (this.running < PARALLEL) {
      const next = this.items.find((i) => i.state === 'queued');
      if (!next) return;
      next.state = 'sending';
      this.running++;
      void this.send(next).finally(() => {
        this.running--;
        this.pump();
      });
    }
  }

  private async locate(item: UploadItem): Promise<string> {
    const saved = readMemory(this.memory)[item.key];
    if (saved) {
      const at = await this.transport.offset(saved);
      if (at !== null) {
        item.sent = at;
        item.resumed = at > 0;
        return saved;
      }
      remember(this.memory, item.key, null);
    }
    const url = await this.transport.create(item.name, item.size);
    remember(this.memory, item.key, url);
    item.sent = 0;
    return url;
  }

  private async send(item: UploadItem) {
    for (;;) {
      if (item.state === 'cancelled') return;
      try {
        const url = await this.locate(item);
        while (item.sent < item.size) {
          if ((item.state as UploadState) === 'cancelled') return;
          item.state = 'sending';
          const start = item.sent;
          const part = item.file.slice(start, Math.min(item.size, start + CHUNK));
          try {
            const r = await this.transport.patch(url, start, part, (n) => {
              item.sent = Math.min(item.size, start + n);
            });
            item.sent = r.offset;
            item.attempt = 0;
            if (r.mediaId || r.offset >= item.size) {
              item.mediaId = r.mediaId;
              item.state = 'done';
              remember(this.memory, item.key, null);
              this.onDone(item);
              return;
            }
          } catch (e) {
            if (e instanceof HttpError && e.status === 409 && e.offset !== null) {
              item.sent = e.offset;
              continue;
            }
            throw e;
          }
        }
      } catch (e) {
        if ((item.state as UploadState) === 'cancelled') return;
        if (e instanceof HttpError && e.status === 404) {
          // Expired on the server: start over with a new upload.
          remember(this.memory, item.key, null);
        }
        if ((!retryable(e) && !(e instanceof HttpError && e.status === 404)) || item.attempt >= this.delays.length) {
          item.state = 'error';
          item.error = (e as Error).message || 'O envio falhou';
          return;
        }
        item.state = 'retrying';
        item.error = (e as Error).message;
        await sleep(this.delays[item.attempt++], this.wake.signal);
      }
    }
  }
}

async function message(r: Response | XMLHttpRequest, fallback: string) {
  try {
    const text = r instanceof Response ? await r.text() : r.responseText;
    return JSON.parse(text).error || fallback;
  } catch {
    return fallback;
  }
}

const tus = { 'Tus-Resumable': '1.0.0' };

/** Real network: fetch for control requests, XHR for upload progress. */
export const httpTransport: Transport = {
  async create(name, size) {
    const r = await fetch('/api/uploads', {
      method: 'POST',
      credentials: 'same-origin',
      headers: {
        ...tus,
        'Upload-Length': String(size),
        'Upload-Metadata': `filename ${btoa(String.fromCharCode(...new TextEncoder().encode(name)))}`
      }
    });
    if (r.status !== 201) throw new HttpError(r.status, await message(r, 'Não foi possível iniciar o envio'));
    return r.headers.get('Location')!;
  },
  async offset(url) {
    const r = await fetch(url, { method: 'HEAD', credentials: 'same-origin', headers: tus });
    if (r.status === 404) return null;
    if (!r.ok) throw new HttpError(r.status, 'O servidor não respondeu');
    return Number(r.headers.get('Upload-Offset') || 0);
  },
  patch(url, offset, part, progress) {
    return new Promise((resolve, reject) => {
      const xhr = new XMLHttpRequest();
      xhr.open('PATCH', url);
      xhr.setRequestHeader('Tus-Resumable', '1.0.0');
      xhr.setRequestHeader('Upload-Offset', String(offset));
      xhr.setRequestHeader('Content-Type', 'application/offset+octet-stream');
      xhr.upload.onprogress = (e) => progress(e.loaded);
      xhr.onerror = () => reject(new Error('Conexão interrompida. Tentando de novo…'));
      xhr.ontimeout = xhr.onerror;
      xhr.onload = async () => {
        const at = xhr.getResponseHeader('Upload-Offset');
        if (xhr.status === 204) {
          resolve({ offset: Number(at), mediaId: xhr.getResponseHeader('Sonam-Media-Id') });
        } else {
          reject(
            new HttpError(
              xhr.status,
              await message(xhr, `O envio falhou (${xhr.status})`),
              at === null ? null : Number(at)
            )
          );
        }
      };
      xhr.send(part);
    });
  },
  async remove(url) {
    await fetch(url, { method: 'DELETE', credentials: 'same-origin', headers: tus });
  }
};
