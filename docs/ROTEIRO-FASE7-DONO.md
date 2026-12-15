# Fase 7: roteiro para o que só o dono pode fazer

Tudo o que dava para fazer sem aparelhos, sem auditor e sem contas de loja já está feito e testado (ver `PROGRESSO-PLANO.md`). Este roteiro transforma o que falta em passos marcáveis. Ao terminar cada bloco, anote a data e o resultado no fim de `PROGRESSO-PLANO.md`.

## 1. Testes em aparelhos de verdade

Prepare um servidor no computador da casa (`bun run build && cd server && cargo run --release`) com:

- 1 vídeo MP4 (H.264);
- 1 vídeo MKV (HEVC);
- 1 música;
- 20 fotos;
- 2 perfis: um admin e um "Crianças" com o gênero Terror bloqueado.

### TV com Android TV (app `clients/android-tv`)

- [ ] A tela inicial lista o servidor em "Conectar a …" (descoberta na rede).
- [ ] O pareamento por PIN funciona; o perfil "Crianças" não vê Terror.
- [ ] O MP4 toca direto; o MKV toca no modo Compatível.
- [ ] Assistir junto: crie a sala no celular, entre pela TV com o código, e play/pausa/busca ficam sincronizados.
- [ ] "Guardar neste aparelho" em um vídeo, desligar o Wi-Fi da TV e tocar a cópia (anote: o app abre sem rede?).

### Roku (`clients/roku`)

- [ ] Instalar por sideload, entrar com PIN, tocar o MP4 e retomar do ponto salvo.
- [ ] Anotar: assistir junto e offline não existem no Roku (decisão 7).

### Unidade de rede (WebDAV)

- [ ] Windows: mapear `\\sonam\dav` com o script da tela "Unidade de rede", copiar uma pasta de 2 GB e ver os arquivos na biblioteca.
- [ ] macOS Finder: Ir › Conectar ao servidor › `http://<ip>:8096/dav`, copiar e renomear um arquivo.
- [ ] Apagar pelo Explorer: o arquivo sai da biblioteca (não vai para a lixeira, como documentado).

### Android como servidor (`clients/android`)

- [ ] Instalar, criar o dono pela própria tela (sem chave) e deixar ligado 72 h carregando.
- [ ] Anotar a bateria, a temperatura e se o serviço continua vivo depois de 24/48/72 h.
- [ ] O endereço `.local` aparece em outro aparelho; o link fixo (túnel) responde fora de casa.
- [ ] Confirmar que a tela Torrents aparece como "não disponível" (desligado no celular).

### iOS (`clients/ios`)

- [ ] Abrir no Xcode, compilar e instalar no iPhone. `ServerDiscovery.swift` e `ConnectView.swift` nunca foram compilados aqui.
- [ ] "Encontrados na sua rede" lista o servidor; o login e o player funcionam.
- [ ] Guardar um vídeo, ativar o modo avião e tocar a cópia pelo app.

### Celular no navegador

- [ ] Upload de um vídeo de 1 GB pelo 4G, alternar Wi-Fi/4G no meio e ver o envio continuar sozinho.
- [ ] Pelo endereço HTTPS fixo: guardar um vídeo, fechar a aba, modo avião, abrir de novo e ver "Neste aparelho".

## 2. Auditoria de segurança externa

Entregar ao auditor:

- `SECURITY.md`;
- este repositório;
- `docs/PROGRESSO-PLANO.md`, na seção "Revisão de segurança local".

Pedir foco em:

- autenticação, sessões e limite de tentativas;
- pareamento por PIN e chave de primeiro acesso;
- Host/Origin (DNS rebinding e CSRF), inclusive o WebSocket `/api/party/{code}/ws`;
- WebDAV: travessia de caminho e arquivos HTML servidos com CSP `sandbox`;
- uploads retomáveis (`/api/uploads`): limites, cotas e arquivos parciais;
- torrents: entrada (só magnet ou `.torrent`), importação (`sniff`, symlinks) e uso de disco;
- túnel Cloudflare: token guardado no banco e nunca devolvido pela API;
- backup do banco: só para o admin, contém hashes de senha.

- [ ] Relatório recebido.
- [ ] Achados críticos e altos corrigidos, cada um com teste.

## 3. Lojas e release

Seguir o checklist do `CLAUDE.md` global:

- [ ] Keystore em `~/dev/keystores/sonam/release.jks` (DN `OU=gustavolara.pro, O=Gustavo Lara, C=BR`).
- [ ] Gerar os APKs assinados (servidor Android e Android TV) e o build desktop (Tauri) de release.
- [ ] Criar a release no GitHub (`gh release create`) com os binários.
- [ ] Publicar em `apps.gustavolara.pro` (`publish.py`) e sincronizar com `deployer upload`.
- [ ] Atualizar a landing `gustavolara.pro` (`projects.ts` e locales pt/en/es).
- [ ] Lojas: Play Store (ficha, classificação etiária, política de privacidade e a declaração sobre torrent, que fica de fora da versão Android), App Store (revisão do app iOS) e Roku Channel Store.
