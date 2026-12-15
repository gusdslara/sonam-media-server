-- Fase 2: envios retomáveis (tus). Os bytes ficam em DADOS/uploads/<id>.part;
-- o tamanho do arquivo parcial é o offset.
CREATE TABLE uploads(
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    size INTEGER NOT NULL,
    created INTEGER NOT NULL,
    expires INTEGER NOT NULL
);
CREATE INDEX uploads_user ON uploads(user_id);
