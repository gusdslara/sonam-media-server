import { describe, expect, it } from 'vitest';
import { asMedia, clock, size, source, thumbnail, type CloudItem, type Media } from './lib';

const media = (over: Partial<Media> = {}): Media => ({
  id: 'm1',
  name: 'Filme',
  kind: 'video',
  mime: 'video/mp4',
  size: 1,
  version: '1-1',
  genre: '',
  created: 0,
  seconds: 0,
  collections: [],
  path: null,
  ...over
});

describe('source', () => {
  it('streams library items from the server', () => {
    expect(source(media())).toBe('/api/media/m1/stream');
    expect(thumbnail(media())).toBe('/api/media/m1/thumbnail');
  });
  it('streams Drive-only items through the cloud route', () => {
    expect(source(media({ remote: true }))).toBe('/api/cloud/items/m1/stream');
  });
});

describe('size', () => {
  it('formats in pt-BR units', () => {
    expect(size(0)).toBe('1 KB');
    expect(size(5 * 1024 ** 2)).toBe('5 MB');
    expect(size(1.5 * 1024 ** 3)).toBe('1,5 GB');
  });
});

describe('clock', () => {
  it('shows minutes:seconds', () => {
    expect(clock(0)).toBe('0:00');
    expect(clock(65.9)).toBe('1:05');
    expect(clock(Number.NaN)).toBe('0:00');
  });
});

describe('asMedia', () => {
  it('maps a Drive file to a playable remote item', () => {
    const c: CloudItem = {
      id: 'c1',
      media_id: null,
      name: 'doc.pdf',
      kind: 'file',
      mime: 'application/pdf',
      size: 10,
      genre: '',
      path: 'Arquivos/doc.pdf',
      created: 1,
      uploaded: 2,
      here: false,
      lost: false,
      collections: []
    };
    const m = asMedia(c);
    expect(m.remote).toBe(true);
    expect(m.kind).toBe('video');
    expect(source(m)).toBe('/api/cloud/items/c1/stream');
  });
});
