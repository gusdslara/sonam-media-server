# Andamento do plano de ação

Plano: [RELATORIO-E-PLANO-2026-12-14.md](RELATORIO-E-PLANO-2026-12-14.md). Cada fase registra o que foi feito, o teste que prova e o que ficou de fora.

## Fase 0: fundação (concluída em 2026-12-14)

- **Primeiro acesso no celular servidor:** o servidor ganhou `Options { trust_loopback, setup_token }` (`server/src/lib.rs`).
  - No desktop e no terminal, o 127.0.0.1 continua sendo o dono.
  - No app Android, `trust_loopback` é `false`: o app gera uma chave privada (SharedPreferences) e a entrega só à própria WebView, pelo hash `#setup=`, que a página apaga da barra de endereço.
  - Outros apps do celular não criam mais o administrador.
  - Testes: `loopback_creates_the_owner_only_when_trusted` e `phone_server_requires_the_setup_key_even_on_loopback`.
- **Migrations versionadas** (`server/src/migrations.rs`, `server/migrations/`):
  - tabela `schema_migrations` com checksum;
  - cada migration roda numa transação e é aplicada no boot antes de abrir a porta; se falhar, o servidor não sobe;
  - checksum alterado ou banco de uma versão mais nova também impedem o boot;
  - cópia `library.sqlite3.bak-vN` antes de migrar um banco com dados.
  - A baseline adota bancos da 0.1.x (as colunas que antes eram criadas na hora). `schema.sql`, `lib::migrate` e `cloud::migrate` foram removidos.
  - Seis testes cobrem: banco novo, banco antigo, checksum alterado, versão futura, rollback e backup.
- **Bun** no lugar do npm: `bun.lock`, CI, release, Dockerfile (`oven/bun`), scripts, `tauri.conf.json` e README. Vite foi para a 8 e o plugin Svelte para a 7. O TypeScript ficou na 5.9, porque a 7 ainda não é suportada pelo svelte-check.
- **Rust edition 2024** no servidor, no JNI Android e no Tauri.
- **Testes:**
  - Vitest em `src/**/*.test.ts`;
  - Playwright em `tests/e2e`, com servidor descartável e perfis desktop e Pixel 7;
  - os dois entram no CI, com o Playwright só no Linux.
- **axum com a feature `ws`**, base para o assistir junto (Fase 4).
- **STATUS.md:** a autoatualização deixou de constar como pendente.
- **Não feito nesta fase:** a refatoração hexagonal completa. O plano é extrair módulos aos poucos, a cada fase que tocar o código, e o primeiro já extraído é `migrations`.

## Fase 1: ganhos rápidos (concluída em 2026-12-15)

- **Baixar no aparelho:**
  - `GET /api/media/{id}/stream?download=1` responde com `Content-Disposition: attachment` e o nome original (RFC 6266/5987), mantendo o Range (download retomável).
  - Na interface: "Baixar neste aparelho" no menu do arquivo (admin) e ícone de baixar na lista e na grade para os outros perfis. Os itens do Google Drive usam a rota que já existia.
- **Aparelhos conectados** (migration `0002_devices_and_quotas`):
  - cada sessão guarda `id` público, nome do aparelho (derivado do User-Agent), criação e último uso (gravado no máximo a cada 5 min);
  - `GET/DELETE /api/me/devices` e `DELETE /api/me/devices/{id}`: um perfil só revoga as próprias sessões.
- **Senha:**
  - `POST /api/me/password` exige a senha atual e desconecta os outros aparelhos;
  - `PUT /api/users/{id}/password` (admin) redefine uma senha esquecida e desconecta o perfil de todos os aparelhos.
- **Espaço e cota:**
  - `users.quota_bytes` (vazio = sem limite);
  - `GET /api/me/storage`, `GET /api/storage/users` (admin) e `PUT /api/users/{id}/quota`;
  - o upload pela biblioteca e o PUT do WebDAV recusam o que passar da cota (413) ou deixar o disco do servidor com menos de 512 MB (507). O arquivo recusado não fica no disco.
- **Interface:** tela "Aparelhos, senha e espaço" (`src/Security.svelte`) com skeleton, medidor de cota e foco visível. No formulário do perfil (admin), entraram cota em GB e nova senha.
- **Descoberta automática do servidor:**
  - Android TV (`clients/android-tv/.../Discovery.java`): NsdManager procura `_http._tcp` com TXT `app=sonam`, e a tela mostra um botão "Conectar a …" para cada servidor.
  - iOS (`clients/ios/Sonam/ServerDiscovery.swift`): NWBrowser com resolução para IPv4 e `NSBonjourServices` no Info.plist.
- **Correção encontrada pelos testes:** o `INSERT INTO users VALUES(...)` posicional quebrava com a coluna nova; agora nomeia as colunas.
- **Configurável:** `SONAM_LOGIN_ATTEMPTS` (padrão 8 por minuto), usado pelo Playwright.
- **Testes:**
  - `server/tests/phase1_accounts_storage.rs`: 6 testes de integração com o router real;
  - `tests/e2e/phase1-security.spec.ts`: Playwright desktop e Pixel 7, com revogar Roku, baixar arquivo com o nome certo e trocar senha;
  - `account::tests` e `storage::tests`.
- **Compilado:** APK do Android TV e APK do celular servidor (x86_64), com JDK 17.
- **Não validado:** o iOS não foi compilado nesta máquina (não há Xcode). A descoberta NSD e Bonjour e o primeiro acesso no celular precisam de teste em aparelho real. O emulador está sem KVM para este usuário.

## Fase 2: upload retomável (concluída em 2026-12-15)

- **Servidor** (`server/src/uploads.rs`, migration `0003_resumable_uploads`): subconjunto do tus 1.0 (core, creation e termination) em `/api/uploads`.
  - `POST` cria o envio. A cota conta também os envios em andamento do perfil.
  - `HEAD` informa o offset.
  - `PATCH` acrescenta bytes; um segundo PATCH simultâneo do mesmo envio recebe 423, e um offset divergente recebe 409 com o offset real.
  - `DELETE` desiste e apaga o parcial.
  - O offset é o tamanho do arquivo `DADOS/uploads/<id>.part`, então não existe contador que possa divergir.
  - Os envios sobrevivem a reinícios e expiram em 7 dias (varredura no boot e a cada novo envio).
  - Na conclusão, o arquivo passa pelo mesmo `sniff`, cota e `place_upload` do envio antigo e responde `Sonam-Media-Id`.
  - O envio multipart antigo (`POST /api/media`) continua funcionando para clientes antigos.
- **Cliente** (`src/uploads.svelte.ts` e `src/UploadTray.svelte`):
  - partes de 8 MB, 2 arquivos em paralelo;
  - nova tentativa com espera crescente (1 s a 60 s) para erro de rede, 5xx e 423, e retomada imediata quando a conexão volta (`online`);
  - erros de permissão, cota ou formato param só aquele arquivo, com a mensagem do servidor;
  - o endereço do envio fica salvo por arquivo (nome, tamanho e data) no localStorage: escolher o mesmo arquivo depois de fechar a aba continua de onde parou;
  - a bandeja mostra progresso por arquivo, com tentar de novo, cancelar e limpar;
  - aviso ao fechar a aba com envios em andamento.
- **Testes:**
  - `server/tests/phase2_resumable_uploads.rs` (6): reinício no meio do envio, offset desatualizado, outro perfil, permissão, cota com envio em andamento, bytes além do tamanho, executável recusado e desistência;
  - `src/uploads.test.ts` (7, Vitest): partes, conexão caindo, retomada entre sessões, erro definitivo, duplicado, arquivo vazio e cancelar;
  - `tests/e2e/phase2-uploads.spec.ts` (Playwright desktop e Pixel 7): o primeiro PATCH é derrubado e o envio termina sozinho; formato recusado mostra o erro.
- **Adiado, depende da sua decisão 3:** envio em segundo plano nativo (WorkManager no Android, `URLSession` no iOS). Ele exige uma ponte JS↔nativo nas WebViews, hoje proibida pelo `SECURITY.md`. A tela Arquivos continua enviando por WebDAV (PUT), agora com checagem de cota.

## Fase 3: URL fixa com HTTPS (concluída em 2026-12-15)

- **Túnel Cloudflare com endereço fixo** (`server/src/net.rs`):
  - em Configurações, o dono informa o endereço público (`casa.seudominio.com.br`) e o token do túnel; pode colar o comando inteiro `cloudflared service install <token>`;
  - o servidor roda `cloudflared tunnel run` com o token **na variável de ambiente `TUNNEL_TOKEN`, nunca na linha de comando**, e escuta numa porta fixa de loopback (`SONAM_TUNNEL_PORT`, padrão 8097), que é o serviço `http://localhost:8097` configurado no painel da Cloudflare;
  - o estado fica "on" com `https://<endereço>` quando o cloudflared registra a conexão;
  - o token nunca volta pela API (`GET /api/settings` só informa `named: true`);
  - o host fixo entra na allowlist de Host;
  - sem token, continua o link rápido `trycloudflare.com`.
- **Proxy na mesma máquina não é o dono:**
  - `local_request` só trata como local (primeiro admin sem chave, `local: true`) uma conexão de loopback com Host de loopback e sem `X-Forwarded-*`, `Forwarded`, `X-Real-IP`, `cf-connecting-ip` ou `Tailscale-User-Login`;
  - fecha a brecha do `tailscale serve`, do Caddy e do nginx, que repassam visitantes remotos a partir do 127.0.0.1.
- **Tailscale:** passo a passo na tela de endereços, com `tailscale serve --bg http://127.0.0.1:<porta>` e o host `*.ts.net`, que já era aceito.
- **Interface:** bloco "Quero um endereço fixo" com os 3 passos, os campos e "Voltar ao link rápido", mais o bloco do Tailscale.
- **Testes:**
  - `server/tests/phase3_fixed_tunnel.rs`, com um cloudflared falso: confere o token no ambiente e fora do argv, a requisição pela porta fixa com o Host público e `local:false`, e a recusa de hostnames inválidos;
  - `proxies_on_the_same_machine_are_not_the_owner` e `fixed_tunnel_hostnames` (unitários);
  - `tests/e2e/phase3-fixed-address.spec.ts`: salvar o endereço fixo e confirmar que o token não volta.
- **Não feito, depende da sua decisão 1:** um relay próprio na VPS (`<id>.sonam.gustavolara.pro`), que implica custo e responsabilidade pelo tráfego de vídeo. Os termos da Cloudflare para vídeo em túnel gratuito também precisam ser conferidos por você.

## Fase 4: várias pessoas e assistir junto (concluída em 2026-12-15)

- **Salas** (`server/src/party.rs`, só em memória, sem tabela):
  - `POST /api/party` cria uma sala para um vídeo ou música e devolve um código de 6 caracteres sem ambiguidade (sem O/0 nem I/1);
  - `GET /api/party/{code}` dá as informações e checa a permissão;
  - `GET /api/party/{code}/ws` é o WebSocket.
- **O servidor é a autoridade:**
  - recebe `play`, `pause`, `seek`, `rate` e `ping`, e retransmite o estado com o relógio dele (`server_time`), quem fez a última mudança e a lista de quem está na sala;
  - valores inválidos (NaN, negativos, velocidade fora de 0,25–3) são ignorados.
- **Limites:** 30 pessoas por sala, 200 salas, sala vazia fecha em 10 min e mensagens de até 4 KB.
- **Permissão por participante:** quem tem o gênero ou a coleção bloqueados recebe 403 ao entrar, pela mesma regra da biblioteca.
- **Cliente** (`src/party.svelte.ts`):
  - mede o offset do relógio por ping/pong (vale a menor ida e volta) e corrige atrasos acima de 0,5 s, com checagem a cada segundo;
  - não ecoa o que ele mesmo aplicou: só envia quando o player discorda da sala;
  - reconecta com espera crescente;
  - mostra "Toque para sincronizar" quando o navegador bloqueia o autoplay.
- **Interface:**
  - "Assistir junto" no player de vídeo;
  - barra da sala com código, pessoas, último comando, "Copiar link" e "Sair";
  - entrada pelo link `/?party=CÓDIGO` ou pelo código em Conta › "Entrar numa sala";
  - durante a sala, o modo compatível e o "Próximo" ficam ocultos (v1 só com reprodução direta).
- **Várias pessoas:** `list_media` deixou de fazer uma consulta por arquivo (N+1) e ganhou paginação opcional (`limit`/`offset`, cabeçalho `X-Total-Count`). Sem `limit` continua devolvendo tudo, para os clientes antigos.
- **Testes:**
  - `server/tests/phase4_watch_party.rs`, com WebSocket real: dois perfis, entrar e sair, play, seek, pong, perfil bloqueado 403, sem login 401 e sala inexistente 404;
  - `server/tests/phase4_load_and_pages.rs`: 40 espectadores com 200 leituras com Range e 200 gravações de progresso em paralelo (≈0,25 s no debug), mais a paginação;
  - `party::tests` (4) e `src/party.test.ts` (6, Vitest);
  - `tests/e2e/phase4-watch-party.spec.ts`: dois navegadores, seek, play (diferença menor que 1 s) e pause propagados, saída da sala, no desktop e no Pixel 7.
- **Fora da v1:** salas no Roku e no Android TV nativo (o Android TV usa a WebView, então funciona pelo link), e assistir junto no modo compatível (FFmpeg).

## Fase 5: baixar para o aparelho e usar a cópia local (concluída em 2026-12-15, versão web)

- **Servidor:**
  - cada arquivo tem `version` (tamanho + data de modificação) e `progress_updated`;
  - `PUT /api/progress/batch` recebe as posições salvas sem conexão. Por arquivo vence a mais recente; datas no futuro (relógio errado) são limitadas ao "agora"; empate vai para a que chegou depois;
  - arquivos inexistentes ou bloqueados para o perfil são ignorados;
  - limite de 1000 itens por envio.
- **Cliente web** (`src/offline.svelte.ts`, `OfflineLibrary` com backend IndexedDB):
  - baixa em partes de 8 MB com Range;
  - continua de onde parou depois de cair a rede ou fechar a aba;
  - para sem insistir quando perde o acesso (401/403/404).
- **Decisão (padrão conservador):** IndexedDB em vez de OPFS, porque funciona no endereço HTTP da casa, onde OPFS e Service Worker não estão disponíveis. O `Backend` é uma interface, então um adaptador OPFS ou nativo (decisão 3 do plano) entra sem mexer no resto.
- **Cópia local no lugar do streaming:**
  - o player usa `blob:` quando existe cópia com a mesma `version`;
  - se o arquivo mudou no servidor, a tela mostra "Mudou no servidor · baixe de novo" e usa o streaming.
- **Espaço:**
  - limite próprio por aparelho (1 a 100 GB, padrão 5 GB);
  - ao passar do limite, apaga primeiro os tocados há mais tempo (LRU), nunca o que está tocando ou baixando;
  - mostra quanto o navegador ainda permite (`navigator.storage.estimate`) e pede armazenamento persistente.
- **Revogação:** a cada sincronização, as cópias de arquivos que o perfil não vê mais são apagadas.
- **Sem conexão:**
  - `public/sw.js` guarda só o app (HTML/JS/CSS, com a rede primeiro), em HTTPS ou localhost;
  - se o servidor não responde e há downloads, o app abre direto em "Neste aparelho" com player próprio;
  - as posições ficam na fila e são enviadas quando a conexão volta (`online` ou próxima sincronização).
- **Interface:**
  - página "Neste aparelho" na navegação (no celular, rótulos curtos: Início, Vídeos, …, Offline, Drive);
  - botão "Guardar neste aparelho" no player de vídeo e na barra de música, para todos os perfis, e no menu de edição;
  - o link de download do arquivo passou a se chamar "Baixar como arquivo".
- **Testes:**
  - `server/tests/phase5_offline_sync.rs` (3);
  - `src/offline.test.ts` (9): partes, cópia idêntica, versão nova, rede caindo, retomada depois de reiniciar, perda de acesso, LRU, não apagar o que toca, revogação, fila de posições;
  - `tests/e2e/phase5-offline.spec.ts`: guardar pelo player, tocar `blob:`, abrir o app sem rede, tocar e enviar a posição ao voltar, no desktop e no Pixel 7 (rodado três vezes seguidas sem falha).
- **Clientes nativos:** Android (servidor), Android TV e iOS são WebViews com armazenamento persistente (`setDomStorageEnabled(true)`; `WKWebsiteDataStore.default()`), então usam este mesmo adaptador IndexedDB: guardar, tocar a cópia local, LRU e fila de posições funcionam neles sem código nativo novo. O Roku (BrightScript, sem armazenamento útil) fica sem offline.
- **Limite conhecido:** em endereço HTTP puro (rede da casa), sem Service Worker, o app só abre sem conexão se já estava aberto. Pelo endereço HTTPS (túnel com endereço fixo) ele abre sem rede. Um cache nativo do app nas WebViews seria a próxima melhoria, e não foi validado em aparelho físico.

## Fase 6: torrent direto no servidor (concluída em 2026-12-15)

- **Decisão 2 (padrão adotado, revisável):**
  - motor **embutido com librqbit 9.1** (Apache-2.0, rustls, compila em cerca de 40 s), atrás da feature `torrent` do Cargo: ligada no servidor e no desktop (Tauri), desligada no app do celular (`default-features = false` em `clients/android/rust`); `SONAM_TORRENTS=off` também desliga;
  - **sem seeding:** o envio fica limitado a 4 KB/s enquanto baixa e o torrent sai da sessão ao terminar;
  - **sem porta de entrada nem UPnP;**
  - permissão por perfil (`can_torrent`, só o admin concede).
- **Port `torrent::Engine`** (resolve, start, progress, pause, resume, remove), com o adaptador `RqbitEngine`. Trocar por qBittorrent ou Transmission é só outro adaptador.
- **Migração `0004_torrents`:** tabela `torrents` (STRICT) e `users.can_torrent`.
- **Rotas:** `GET`/`POST /api/torrents` (magnet em JSON ou `.torrent` multipart), `POST /api/torrents/{id}/pause|resume` e `DELETE /api/torrents/{id}`.
- **Entrada:**
  - só links `magnet:` com `xt` ou arquivos `.torrent` (até 8 MB); o servidor nunca busca URL (sem SSRF);
  - peers `x.pe=` (BEP 9) do magnet são usados.
- **Antes de baixar:**
  - a metadata é lida (`list_only`), com 3 minutos de limite para magnets;
  - torrent repetido é recusado;
  - checa a cota do perfil e o disco livre com a reserva de 512 MB.
- **Download e importação:**
  - o download vai para `DADOS/torrents/incomplete/<id>/`;
  - ao concluir, só o que passa no `sniff` (foto, música, vídeo) vai para `Vídeos|Músicas|Fotos/<nome do torrent>/…`, com subpastas preservadas e nomes saneados;
  - links simbólicos e arquivos ocultos são ignorados; o resto é descartado;
  - a biblioteca é indexada na hora, com o dono certo, e a pasta temporária é apagada.
- **Reinício:** downloads em andamento ou pausados voltam sozinhos, com o `.torrent` guardado e as peças já baixadas conferidas. Um magnet sem metadata vira erro com "Adicione de novo".
- **Interface:**
  - página "Torrents" (admin ou perfil com permissão): aviso legal, campo magnet, botão `.torrent`, lista com progresso, velocidade, pausar, continuar, cancelar/tirar da lista e o resultado ("N entraram, M ignorados");
  - checkbox "Permitir downloads por torrent" no perfil.
- **README:**
  - seção sobre assistir junto, offline e torrents, com a posição legal: sem busca nem indexador;
  - novas variáveis de ambiente.
- **Testes:**
  - `torrent::tests` (2): magnet, `x.pe`, `dn` e importação que só deixa mídia (`.exe`, `.txt`, `.mp4` falso, symlink e pasta oculta ficam de fora), com o dono certo;
  - `server/tests/phase6_torrents.rs` (2, **seed local real** com outro cliente librqbit em 127.0.0.1, sem DHT):
    - o magnet com `x.pe` chega à biblioteca sem o executável, a pasta temporária é limpa e o repetido é recusado;
    - permissão 403, URL e `file://` recusados (400), cota estourada para antes do primeiro byte, cada perfil só vê os seus;
  - `tests/e2e/phase6-torrents.spec.ts` (desktop e Pixel 7): magnet inválido, `.torrent` sem seed (tamanho lido, pausar, continuar, cancelar) e perfil sem permissão sem o item no menu e com 403.
- **Não verificado aqui:** a compilação do librqbit para armv7/aarch64 Android não importa, porque está desligado no celular. Também não foi testado um download real pela internet.

## Fase 7: versão pública (parte local concluída em 2026-12-15)

- **Lixeira** (`server/src/trash.rs`, migração `0005_trash`):
  - excluir pelo app move o arquivo para `DADOS/lixeira/<id>` por 30 dias;
  - restaura com o mesmo id, coleções e progresso de cada perfil, de volta ao mesmo lugar ou ao lado se o nome já estiver em uso (nunca sobrescreve);
  - apagar de vez, esvaziar e expiração automática (no boot e ao abrir a lixeira); a varredura do drive não "ressuscita" nem perde itens;
  - modal Conta › Lixeira.
- **Backup guiado:**
  - `GET /api/backup` (o que copiar, tamanhos e data da última cópia);
  - `GET /api/backup/database` (cópia consistente do banco com `VACUUM INTO`, sem parar o servidor, baixada como `sonam-banco-AAAA-MM-DD.sqlite3`);
  - modal Conta › Backup guiado em três passos (banco, pasta `drive`, Google Drive opcional) com as instruções de restauração;
  - README atualizado.
- **Testes:**
  - `server/tests/phase7_trash_backup.rs` (3) e `trash::tests` (1);
  - `tests/e2e/phase7-trash-backup.spec.ts` (desktop e Pixel 7).
- **Verificação final:**
  - Rust: 39 de unidade + 26 de integração;
  - build sem torrent;
  - crate Android;
  - `cargo fmt`;
  - Vitest 27;
  - svelte-check 0 erros;
  - Playwright 30/30;
  - smoke.py PASS.

### Fica com o dono (não dá para fazer daqui)

- Auditoria de segurança externa (pentest) antes de abrir ao público.
- Validação em aparelhos físicos: TVs e Android TV, Roku, WebDAV no Explorer do Windows e no Finder, Android servidor ligado por dias, iOS compilado no Xcode.
- Publicação nas lojas (Play Store, App Store, Roku Channel Store) e o checklist de release (GitHub Releases, apps.gustavolara.pro, landing page).
- HLS e legendas ficaram para depois, como o plano permitia.
- Decisões revisáveis:
  - 2: torrent embutido, sem seeding, desligado no celular;
  - 3: offline na web com IndexedDB; adaptadores nativos pendentes;
  - 7: TVs e Roku no assistir junto e no offline, hoje só pela WebView do Android TV.

### Revisão de segurança local (2026-12-15)

- Rotas novas (sala do assistir junto e seu WebSocket, posições offline, torrents, backup e lixeira):
  - recusam `Origin` de outro site e `Sec-Fetch-Site: cross-site` com 403, o que impede sequestro do WebSocket e CSRF;
  - o cookie de sessão é `SameSite=Strict`;
  - teste: `server/tests/phase7_cross_site.rs`.
- Torrent: só magnet ou `.torrent` (sem URL buscada pelo servidor), só mídia reconhecida pelo conteúdo entra no drive, links simbólicos e ocultos são ignorados.
- Backup e lixeira: só para o admin.
- Isto **não substitui** a auditoria externa, que continua pendente com o dono.
