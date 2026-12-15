-- Fase 6: downloads por torrent feitos pelo próprio servidor.
ALTER TABLE users ADD COLUMN can_torrent INTEGER NOT NULL DEFAULT 0;
CREATE TABLE torrents(
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  -- Filled once the metadata is known (magnets need peers for it).
  info_hash TEXT,
  name TEXT NOT NULL DEFAULT '',
  -- 'magnet' (text in magnet) or 'file' (bytes in DADOS/torrents/<id>.torrent)
  source TEXT NOT NULL,
  magnet TEXT,
  -- metadata | downloading | paused | importing | done | error
  state TEXT NOT NULL,
  total INTEGER NOT NULL DEFAULT 0,
  done INTEGER NOT NULL DEFAULT 0,
  speed INTEGER NOT NULL DEFAULT 0,
  error TEXT NOT NULL DEFAULT '',
  imported INTEGER NOT NULL DEFAULT 0,
  skipped INTEGER NOT NULL DEFAULT 0,
  created INTEGER NOT NULL,
  finished INTEGER
) STRICT;
CREATE UNIQUE INDEX torrents_hash ON torrents(info_hash) WHERE info_hash IS NOT NULL;
CREATE INDEX torrents_user ON torrents(user_id);
