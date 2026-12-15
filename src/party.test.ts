import { describe, expect, it } from 'vitest';
import { DRIFT, PartyClient, type Player, type SocketLike } from './party.svelte';

class FakePlayer implements Player {
  currentTime = 0;
  paused = true;
  playbackRate = 1;
  blockAutoplay = false;
  private fns = new Map<string, Set<() => void>>();
  async play() {
    if (this.blockAutoplay) throw new Error('NotAllowedError');
    this.paused = false;
    this.emit('play');
  }
  pause() {
    this.paused = true;
    this.emit('pause');
  }
  seek(t: number) {
    this.currentTime = t;
    this.emit('seeked');
  }
  addEventListener(t: string, f: () => void) {
    if (!this.fns.has(t)) this.fns.set(t, new Set());
    this.fns.get(t)!.add(f);
  }
  removeEventListener(t: string, f: () => void) {
    this.fns.get(t)?.delete(f);
  }
  emit(t: string) {
    this.fns.get(t)?.forEach((f) => f());
  }
}

function setup(clock = { t: 1_000_000 }) {
  const sent: Record<string, unknown>[] = [];
  const sock: SocketLike = {
    send: (d) => sent.push(JSON.parse(d)),
    close: () => {},
    onopen: null,
    onmessage: null,
    onclose: null
  };
  const client = new PartyClient('ABC234', () => sock, () => clock.t);
  client.connect();
  sock.onopen!();
  sent.length = 0;
  const player = new FakePlayer();
  client.attach(player);
  const state = (s: Partial<{ paused: boolean; position: number; rate: number; updated: number }>) =>
    client.receive(
      JSON.stringify({
        t: 'state',
        paused: true,
        position: 0,
        rate: 1,
        updated: clock.t + client.offset,
        server_time: clock.t + client.offset,
        by: 'Ana',
        members: 2,
        names: ['Ana', 'Beto'],
        ...s
      })
    );
  return { client, player, sent, state, clock };
}

describe('PartyClient', () => {
  it('follows the room: seek and play', async () => {
    const { player, state, sent } = setup();
    state({ paused: false, position: 42 });
    await Promise.resolve();
    expect(player.currentTime).toBe(42);
    expect(player.paused).toBe(false);
    expect(sent, 'applying the room is not echoed back').toEqual([]);
  });

  it('sends what the person did when it differs from the room', () => {
    const { player, state, sent } = setup();
    state({ paused: true, position: 10 });
    player.seek(10.2);
    expect(sent).toEqual([]);
    player.seek(80);
    expect(sent).toEqual([{ t: 'seek', position: 80 }]);
    void player.play();
    expect(sent.at(-1)).toEqual({ t: 'play', position: 80 });
  });

  it('accounts for time passing while playing, using the server clock offset', () => {
    const { client, state, clock } = setup();
    // Server clock is 3 s ahead of this device.
    client.receive(JSON.stringify({ t: 'pong', id: 999, server_time: 0 }));
    client.offset = 3000;
    state({ paused: false, position: 100, updated: clock.t + 3000 });
    clock.t += 10_000;
    expect(client.target()).toBeCloseTo(110, 5);
  });

  it('corrects drift beyond the threshold only', () => {
    const { player, state } = setup();
    state({ paused: false, position: 50 });
    player.currentTime = 50 + DRIFT / 2;
    state({ paused: false, position: 50 });
    expect(player.currentTime).toBe(50 + DRIFT / 2);
    player.currentTime = 50 + DRIFT * 3;
    state({ paused: false, position: 50 });
    expect(player.currentTime).toBe(50);
  });

  it('reports when the browser blocks autoplay', async () => {
    const { player, state, client } = setup();
    player.blockAutoplay = true;
    state({ paused: false, position: 5 });
    await new Promise((r) => setTimeout(r, 0));
    expect(client.needsGesture).toBe(true);
  });

  it('builds ws and wss addresses', () => {
    expect(PartyClient.url('ABC', { protocol: 'https:', host: 'casa.x.com' })).toBe(
      'wss://casa.x.com/api/party/ABC/ws'
    );
    expect(PartyClient.url('ABC', { protocol: 'http:', host: '192.168.0.2:8096' })).toBe(
      'ws://192.168.0.2:8096/api/party/ABC/ws'
    );
  });
});
