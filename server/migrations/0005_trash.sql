-- Fase 7: lixeira. O arquivo vai para DADOS/lixeira/<id> e a linha guarda o
-- necessário para restaurar com o mesmo id (coleções e progresso incluídos).
CREATE TABLE trash(
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  mime TEXT NOT NULL,
  size INTEGER NOT NULL,
  genre TEXT NOT NULL,
  created INTEGER NOT NULL,
  owner TEXT NOT NULL,
  path TEXT,
  mtime INTEGER NOT NULL DEFAULT 0,
  cloud_only INTEGER NOT NULL DEFAULT 0,
  -- JSON: [[collection_id, position], ...]
  collections TEXT NOT NULL DEFAULT '[]',
  -- JSON: [[user_id, seconds, updated], ...]
  progress TEXT NOT NULL DEFAULT '[]',
  trashed INTEGER NOT NULL,
  trashed_by TEXT NOT NULL
) STRICT;
