/**
 * "Assistir junto" client. The server owns the room state; this keeps one
 * media element in step with it:
 * - local play/pause/seek/rate that differ from the room are sent;
 * - room changes are applied, and drift over DRIFT seconds is corrected;
 * - the server clock offset is measured with ping/pong (lowest round trip wins);
 * - the socket reconnects with backoff.
 * Changes this client applies itself are not echoed back: an event is only
 * sent when the element's state disagrees with the room.
 */

export const DRIFT = 0.5;

export type RoomState = {
  paused: boolean;
  position: number;
  rate: number;
  /** Server clock (ms) when `position` was true. */
  updated: number;
  server_time: number;
  by: string;
  members: number;
  names: string[];
};

/** The parts of HTMLMediaElement used here (fake in tests). */
export interface Player {
  currentTime: number;
  paused: boolean;
  playbackRate: number;
  play(): Promise<void>;
  pause(): void;
  addEventListener(type: string, fn: () => void): void;
  removeEventListener(type: string, fn: () => void): void;
}

export interface SocketLike {
  send(data: string): void;
  close(): void;
  onopen: (() => void) | null;
  onmessage: ((e: { data: string }) => void) | null;
  onclose: (() => void) | null;
}

export class PartyClient {
  connected = $state(false);
  members = $state(0);
  names = $state<string[]>([]);
  lastBy = $state('');
  /** The browser blocked autoplay: the user must tap once. */
  needsGesture = $state(false);
  closed = $state(false);

  room: RoomState | null = null;
  /** server clock − local clock, in ms. */
  offset = 0;
  private bestRtt = Infinity;
  private socket: SocketLike | null = null;
  private player: Player | null = null;
  private timers: ReturnType<typeof setInterval>[] = [];
  private retry = 0;
  private pings = new Map<number, number>();
  private pingId = 0;
  private listeners: [string, () => void][] = [];

  constructor(
    public code: string,
    private open: (url: string) => SocketLike = (url) => new WebSocket(url) as unknown as SocketLike,
    private now: () => number = () => Date.now()
  ) {}

  static url(code: string, loc: Pick<Location, 'protocol' | 'host'>) {
    return `${loc.protocol === 'https:' ? 'wss' : 'ws'}://${loc.host}/api/party/${encodeURIComponent(code)}/ws`;
  }

  connect() {
    this.closed = false;
    const here = typeof location === 'undefined' ? { protocol: 'http:', host: 'localhost' } : location;
    const s = this.open(PartyClient.url(this.code, here));
    this.socket = s;
    s.onopen = () => {
      this.connected = true;
      this.retry = 0;
      this.ping();
    };
    s.onmessage = (e) => this.receive(e.data);
    s.onclose = () => {
      this.connected = false;
      if (this.closed) return;
      const wait = Math.min(30, 2 ** this.retry++) * 1000;
      this.timers.push(setTimeout(() => !this.closed && this.connect(), wait));
    };
    if (!this.timers.length) {
      this.timers.push(setInterval(() => this.ping(), 5000));
      this.timers.push(setInterval(() => this.correct(), 1000));
    }
  }

  attach(player: Player) {
    this.detach();
    this.player = player;
    const on = (type: string, fn: () => void) => {
      player.addEventListener(type, fn);
      this.listeners.push([type, fn]);
    };
    on('play', () => {
      this.needsGesture = false;
      if (this.room?.paused !== false) this.send({ t: 'play', position: player.currentTime });
    });
    on('pause', () => {
      if (this.room && !this.room.paused) this.send({ t: 'pause', position: player.currentTime });
    });
    on('seeked', () => {
      if (Math.abs(player.currentTime - this.target()) > DRIFT * 2)
        this.send({ t: 'seek', position: player.currentTime });
    });
    on('ratechange', () => {
      if (this.room && Math.abs(player.playbackRate - this.room.rate) > 0.01)
        this.send({ t: 'rate', rate: player.playbackRate });
    });
    if (this.room) this.apply();
  }

  detach() {
    for (const [type, fn] of this.listeners) this.player?.removeEventListener(type, fn);
    this.listeners = [];
    this.player = null;
  }

  close() {
    this.closed = true;
    this.detach();
    this.timers.forEach((t) => clearInterval(t));
    this.timers = [];
    this.socket?.close();
    this.connected = false;
  }

  /** Room position now, by the local clock corrected to the server's. */
  target(): number {
    const r = this.room;
    if (!r) return this.player?.currentTime ?? 0;
    if (r.paused) return r.position;
    const serverNow = this.now() + this.offset;
    return r.position + (Math.max(0, serverNow - r.updated) / 1000) * r.rate;
  }

  receive(raw: string) {
    let msg: { t: string } & Partial<RoomState> & { id?: number };
    try {
      msg = JSON.parse(raw);
    } catch {
      return;
    }
    if (msg.t === 'pong' && msg.id !== undefined && msg.server_time !== undefined) {
      const sent = this.pings.get(msg.id);
      this.pings.delete(msg.id);
      if (sent === undefined) return;
      const rtt = this.now() - sent;
      if (rtt <= this.bestRtt) {
        this.bestRtt = rtt;
        this.offset = msg.server_time - (sent + rtt / 2);
      }
      return;
    }
    if (msg.t !== 'state') return;
    const state = msg as RoomState;
    if (this.bestRtt === Infinity) this.offset = state.server_time - this.now();
    this.room = state;
    this.members = state.members;
    this.names = state.names;
    this.lastBy = state.by;
    this.apply();
  }

  private apply() {
    const p = this.player;
    const r = this.room;
    if (!p || !r) return;
    if (Math.abs(p.playbackRate - r.rate) > 0.01) p.playbackRate = r.rate;
    const target = this.target();
    if (Math.abs(p.currentTime - target) > DRIFT) p.currentTime = target;
    if (r.paused && !p.paused) p.pause();
    if (!r.paused && p.paused) {
      p.play().catch(() => (this.needsGesture = true));
    }
  }

  /** While playing, small drifts accumulate (buffering, clock): fix them. */
  private correct() {
    const p = this.player;
    if (!p || !this.room || this.room.paused || p.paused) return;
    if (Math.abs(p.currentTime - this.target()) > DRIFT) p.currentTime = this.target();
  }

  private ping() {
    if (!this.connected) return;
    const id = ++this.pingId;
    this.pings.set(id, this.now());
    this.send({ t: 'ping', id });
  }

  private send(msg: object) {
    if (this.connected) this.socket?.send(JSON.stringify(msg));
  }
}
