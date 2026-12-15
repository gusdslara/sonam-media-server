-- Fase 1: aparelhos conectados (revogação), troca de senha e cota por perfil.
ALTER TABLE sessions ADD COLUMN id TEXT;
ALTER TABLE sessions ADD COLUMN device TEXT NOT NULL DEFAULT '';
ALTER TABLE sessions ADD COLUMN created INTEGER NOT NULL DEFAULT 0;
ALTER TABLE sessions ADD COLUMN last_seen INTEGER NOT NULL DEFAULT 0;
UPDATE sessions SET id = lower(hex(randomblob(16))) WHERE id IS NULL;
CREATE UNIQUE INDEX sessions_id ON sessions(id);
CREATE INDEX sessions_user ON sessions(user_id);
-- NULL = sem limite. Conta o tamanho dos arquivos enviados pelo perfil.
ALTER TABLE users ADD COLUMN quota_bytes INTEGER;
CREATE INDEX media_owner ON media(owner);
