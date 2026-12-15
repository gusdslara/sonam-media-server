# Sonam: estado atual e plano de ação (2026-12-14)

Este documento junta duas análises independentes feitas só por leitura do código: o estado atual (Opus 5.5) e o plano de ação (Fable 5.2). Nada foi compilado nem executado nesta análise. A última validação registrada em `VALIDATION.md` é de 12/11/2026, no Windows.

**Repositório:** `main`, sincronizada com `origin` (github.com/gusdslara/sonam-media-server), árvore limpa, 6 commits, v0.1.1. O último commit, de 03/12, adiciona a atualização automática pelo apps.gustavolara.pro.

## Resumo

O Sonam já serve bem a biblioteca na rede de casa: direct play, perfis, pareamento de TV, WebDAV, backup no Google Drive, celular como servidor e autoatualização. As features pedidas agora **não existem**: assistir junto, torrent, gerenciador de downloads no aparelho e reprodução offline. Antes delas há uma fundação a acertar:
- migrations versionadas;
- HTTPS, que é pré-requisito do offline na web;
- canal em tempo real;
- Bun;
- testes de tela.

## Estado das features

| Feature | Status | Evidência e observação |
|---|---|---|
| URL em vez de IP | **Pronto na LAN** | mDNS `sonam.local`, allowlist de Host, QR por endereço e porta 80 no PC. Fora de casa: túnel rápido Cloudflare (a URL muda), Tailscale ou domínio próprio. Detalhes em `whatscenter/docs/ACESSO-POR-URL-PADRAO-SONAM-2026-12-14.md`. |
| Streaming direct play | **Pronto** | `ServeFile` com Range (`lib.rs:904-927`), testado no smoke. |
| Streaming compatível (FFmpeg) | **Parcial** | fMP4 com teste de GPU. **Só 1 conversão no servidor inteiro** (as outras recebem 503, `lib.rs:269`). Sem HLS e sem busca eficiente. Não existe no celular servidor. |
| Várias pessoas assistindo | **Parcial** | Direct play sem limite e progresso por usuário. `list_media` carrega tudo segurando um mutex único. Não há teste de carga. |
| Assistir junto (sincronizado) | **Não existe** | Não há WebSocket nem SSE: o axum está sem a feature `ws`. |
| Torrent direto no servidor | **Não existe** | Dá para reaproveitar `place_upload`, a pasta monitorada, `sniff`, `free_space` e o padrão de jobs do `cloud.rs`. |
| Upload | **Parcial** | Streaming até 64 GiB, arrastar e soltar, WebDAV, galeria no Android e tela bloqueada no iOS. **Não é retomável**: o `.partial` é apagado no boot. São 2 uploads por vez no servidor inteiro, e o terceiro recebe 429. |
| Download para o aparelho | **Parcial** | Funciona para fotos, para a tela Arquivos e para itens do Drive. **Não há botão de baixar vídeo ou música na biblioteca**, e o app Android servidor recusa downloads (`MainActivity.java:321`). |
| Controle de downloads e espaço no aparelho | **Não existe** | Não há cota, lista do que foi baixado nem espaço livre do cliente. |
| Usar o baixado em vez do streaming | **Não existe** | Não há Service Worker, IndexedDB nem OPFS, e as respostas saem com `Cache-Control: no-store`. O ponto único de escolha de fonte (`src/lib.ts:142`) facilita a implementação. |
| Perfis, pareamento de TV, Drive, releases e autoatualização | **Pronto** | `docs/STATUS.md` item 7 ainda dá a autoatualização como pendente: **está desatualizado**. |

## Riscos de segurança encontrados

1. **Tomada do servidor no celular.** O primeiro admin pode ser criado sem chave quando a requisição vem do loopback (`lib.rs:528`). No celular servidor, qualquer app instalado pode criar o admin antes do dono. Corrigir antes de qualquer release.
2. A sessão dura 30 dias, sem troca de senha, sem lista de dispositivos e sem revogação. A tabela `sessions` não tem coluna de dispositivo.
3. O túnel público usa rate limit só em memória. Sem o header `cf-connecting-ip`, todos os visitantes dividem o mesmo limite.
4. O app Android pede `usesCleartextTraffic` e `MANAGE_EXTERNAL_STORAGE`.
5. O cookie só leva `Secure` quando a origem é HTTPS.

## Dívida em relação ao padrão de engenharia

- **Sem migrations versionadas.** O banco é criado por `schema.sql` com `IF NOT EXISTS` mais `ALTER` condicional (`lib.rs:217-231`). Todas as features novas criam tabelas, então isso vem primeiro.
- `lib.rs` (1703 linhas) e `cloud.rs` (2460) misturam handler, SQL e regra de negócio, sem arquitetura hexagonal. O banco é um `Arc<Mutex<Connection>>` único.
- Usa npm (`package-lock.json`, CI com `npm ci`) em vez de Bun. O Rust está na edition 2021.
- Há 19 testes Rust e o smoke em Python. Não há Vitest nem Playwright.
- O padrão do dono é Postgres, mas aqui SQLite é justificado (app local e servidor no celular). Formalizar como exceção.

## Plano de ação faseado

| Fase | Conteúdo | Esforço | Depende de |
|---|---|---|---|
| **0. Fundação** | Corrigir o primeiro acesso pelo loopback. Migrations versionadas: baseline do schema atual mais `user_version`, aplicadas no boot (falhou, não sobe). Migrar para Bun. Vitest e Playwright no CI. Feature `ws` no axum. Extrair módulos de domínio aos poucos, por módulo tocado. Atualizar `STATUS.md`. | M | nenhuma |
| **1. Ganhos rápidos** | `?download=1` com `Content-Disposition: attachment` e botão "Baixar" na biblioteca. Descoberta automática do servidor (NSD no Android TV, Bonjour no iOS). Tabela `devices`, troca de senha e revogação de sessão. Espaço livre e cota por perfil. | P/M | 0 |
| **2. Upload retomável** | Subconjunto do tus 1.0 em `/api/uploads`, com tabela `uploads` e parciais preservados até expirar. Fila na web com 2 ou 3 envios paralelos, retry com backoff e deduplicação. Depois, WorkManager no Android e `URLSession` em background no iOS. | M (G com o nativo) | 0 |
| **3. URL fixa com HTTPS** | Túnel nomeado da Cloudflare (token em Configurações, `cloudflared tunnel run --token`) e/ou `tailscale serve`. Opcional: relay próprio `<id>.sonam.gustavolara.pro` no Caddy da VPS. | M | 1 (revogação antes de expor) |
| **4. Assistir junto** | Salas em memória, com o servidor como autoridade: `POST /api/party` devolve um código e `GET /api/party/{id}/ws` faz play, pause, seek e rate. O cliente corrige deriva acima de 0,5 s, com ping para medir o offset. As permissões são checadas por participante. Na v1, só direct play. Também: paginação de `list_media` e teste de carga. | M | 0 |
| **5. Offline e gerenciador local** | Servidor: `version` por mídia, `PUT /api/progress/batch` (last-write-wins, com clamp contra datas futuras) e `GET /api/sync?since=` para purgar o que foi revogado. Cliente: interface `LocalStore` com um adapter por plataforma.<br>• **Web:** OPFS, manifesto no IndexedDB e Service Worker servindo Range. Exige HTTPS.<br>• **Android e iOS:** armazenamento do app servido ao WebView.<br>A função `resolveSource(m)` usa a cópia local quando a versão confere. A tela "Neste aparelho" mostra a lista, o tamanho, o espaço livre e a cota, permite apagar e faz limpeza LRU. | G | 1, 3 |
| **6. Torrent** | Spike do librqbit (compilar em armv7/NDK e conferir a licença) contra adaptar qBittorrent ou Transmission. Port `TorrentEngine` e tabela `torrents`. Download em `DADOS/torrents/incomplete`. Ao concluir, só o que passar no `sniff` vai para `drive/Vídeos/` e é indexado. Checagem de espaço livre, sem seeding por padrão, com limites de banda. Restrito a admin ou à permissão `can_torrent`. Desligado por padrão no celular. | M (qBit) ou G (embutido) | 0, cotas da fase 1 |
| **7. Versão pública** | Auditoria de segurança, validação em aparelhos físicos (TVs, Roku, WebDAV no Windows e Finder, Android rodando por muito tempo), lixeira, backup guiado e lojas. HLS e legendas podem ficar para depois. | G | todas |

Cada fase entrega com um teste que falha sem ela. Exemplos:
- **Assistir junto:** Playwright com dois contextos; a diferença de `currentTime` fica abaixo de 1 s, e um perfil bloqueado recebe 403.
- **Offline:** Playwright com `setOffline(true)`; o vídeo baixado toca com seek, e o progresso sincroniza quando a rede volta.
- **Upload retomável:** a conexão cai no meio, o envio é retomado pelo offset do HEAD e o SHA confere.
- **Torrent:** com tracker e seed locais, o arquivo entra em `/api/media`; um nome com `..` e um executável são rejeitados.

## Decisões que são suas

1. **URL fixa fora de casa:** túnel nomeado da Cloudflare (precisa de domínio na Cloudflare; conferir os termos para vídeo), Tailscale ou relay na sua VPS (com custo e responsabilidade pelo tráfego).
2. **Torrent:** entra no produto ou fica como opção de build? Embutido (librqbit) ou via qBittorrent? Com ou sem seeding? E no celular servidor? Também a posição legal no README: sem indexador nem busca embutidos.
3. **Offline no celular:** criar um app cliente nativo ou ficar com PWA, que exige HTTPS? Abrir uma ponte JS↔nativo no WebView, hoje proibida pelo `SECURITY.md`?
4. **Banco:** manter rusqlite com um migrador próprio ou migrar para sqlx (`sqlx::migrate!`)?
5. **Permissões novas por perfil** (baixar, torrent, criar sala) ou só admin?
6. **Cota padrão** por perfil e por aparelho, e a política de limpeza.
7. **TVs e Roku** entram no assistir junto e no offline?
8. **Refatoração hexagonal:** completa na fase 0 ou aos poucos?

**Recomendação:** começar pela fase 0, com a correção do loopback e as migrations, e pela fase 1. São pequenas, destravam todo o resto e já entregam o botão "Baixar". Para a URL fixa, o Tailscale é o caminho de menor esforço: o WhatsCenter já o embute via tsnet, e o Sonam poderia seguir o mesmo modelo no celular servidor.
