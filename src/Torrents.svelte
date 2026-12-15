<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import {
    Magnet,
    FileUp,
    Pause,
    Play,
    Trash2,
    CircleCheck,
    CircleAlert,
    LoaderCircle,
    ShieldAlert
  } from '@lucide/svelte';
  import { api, size } from './lib';

  type Torrent = {
    id: string;
    user: string;
    name: string;
    state: 'metadata' | 'downloading' | 'paused' | 'importing' | 'done' | 'error';
    total: number;
    done: number;
    speed: number;
    error: string;
    imported: number;
    skipped: number;
    created: number;
  };
  type Reply = { available: boolean; allowed: boolean; items: Torrent[] };

  let {
    admin,
    notify,
    onimported
  }: { admin: boolean; notify: (m: string) => void; onimported: () => void } = $props();

  let data = $state<Reply | null>(null),
    magnet = $state(''),
    busy = $state(false),
    problem = $state(''),
    timer: ReturnType<typeof setTimeout> | undefined;
  const active = $derived(
    data?.items.some((t) => ['metadata', 'downloading', 'importing'].includes(t.state)) ?? false
  );

  async function load() {
    clearTimeout(timer);
    try {
      const before = new Set(data?.items.filter((t) => t.state === 'done').map((t) => t.id));
      data = await api<Reply>('/torrents');
      if (data.items.some((t) => t.state === 'done' && !before.has(t.id))) onimported();
    } catch (e) {
      problem = (e as Error).message;
    }
    timer = setTimeout(load, active ? 1500 : 8000);
  }
  onMount(load);
  onDestroy(() => clearTimeout(timer));

  async function run(fn: () => Promise<unknown>) {
    busy = true;
    problem = '';
    try {
      await fn();
      await load();
    } catch (e) {
      problem = (e as Error).message;
    } finally {
      busy = false;
    }
  }
  const addMagnet = () =>
    run(async () => {
      await api('/torrents', 'POST', { magnet: magnet.trim() });
      magnet = '';
      notify('Torrent adicionado. Primeiro o Sonam confere o tamanho e o espaço.');
    });
  async function addFile(e: Event & { currentTarget: HTMLInputElement }) {
    const file = e.currentTarget.files?.[0];
    e.currentTarget.value = '';
    if (!file) return;
    await run(async () => {
      const form = new FormData();
      form.append('file', file);
      const r = await fetch('/api/torrents', {
        method: 'POST',
        body: form,
        credentials: 'same-origin'
      });
      if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error || `Erro ${r.status}`);
      notify(`${file.name} adicionado`);
    });
  }

  const got = (t: Torrent) => (t.done ? size(t.done) : '0 KB');
  const label = (t: Torrent) =>
    ({
      metadata: 'Buscando informações do torrent…',
      downloading: `${got(t)} de ${size(t.total)}${t.speed ? ` · ${size(t.speed)}/s` : ''}`,
      paused: `Pausado · ${got(t)} de ${size(t.total)}`,
      importing: 'Guardando na biblioteca…',
      done: `${t.imported} ${t.imported === 1 ? 'arquivo entrou' : 'arquivos entraram'} na biblioteca${t.skipped ? ` · ${t.skipped} ignorado${t.skipped === 1 ? '' : 's'} (não é foto, música ou vídeo)` : ''}`,
      error: t.error || 'O download falhou'
    })[t.state];
</script>

<div class="page-heading">
  <div>
    <span class="eyebrow">DIRETO PARA O SERVIDOR</span>
    <h1>Torrents</h1>
    <p>
      O próprio servidor baixa. Quando termina, fotos, músicas e vídeos entram na biblioteca; o
      resto é descartado.
    </p>
  </div>
</div>

{#if !data}
  <div class="device-list"><div class="skeleton" style="height: 64px"></div></div>
{:else if !data.available}
  <div class="empty-state">
    <span class="empty-icon"><CircleAlert size={30} /></span>
    <h3>Torrents não estão disponíveis neste servidor.</h3>
    <p>A versão para celular não inclui downloads por torrent, para poupar bateria e dados.</p>
  </div>
{:else if !data.allowed}
  <div class="empty-state">
    <span class="empty-icon"><ShieldAlert size={30} /></span>
    <h3>Este perfil não pode baixar torrents.</h3>
    <p>Peça ao administrador para liberar em Perfis.</p>
  </div>
{:else}
  <div class="info-box legal-note">
    <ShieldAlert size={18} />
    <p>
      Baixe só o que você tem direito de baixar. O Sonam não busca nem indexa torrents: você traz o
      link ou o arquivo. Os downloads não ficam compartilhando (seeding) depois de concluídos.
    </p>
  </div>
  <form
    class="torrent-add"
    onsubmit={(e) => {
      e.preventDefault();
      void addMagnet();
    }}
  >
    <label
      >Link magnet<input
        bind:value={magnet}
        placeholder="magnet:?xt=urn:btih:…"
        autocomplete="off"
        spellcheck="false"
      /></label
    >
    <div class="torrent-actions">
      <button class="primary" disabled={busy || !magnet.trim().startsWith('magnet:')}
        ><Magnet size={17} />Baixar</button
      ><label class="secondary file-button"
        ><FileUp size={17} />Arquivo .torrent<input
          type="file"
          accept=".torrent,application/x-bittorrent"
          class="sr-only"
          onchange={addFile}
        /></label
      >
    </div>
  </form>
  {#if problem}<div class="error" role="alert">{problem}</div>{/if}

  {#if data.items.length}
    <ul class="device-list torrent-list" aria-live="polite">
      {#each data.items as t (t.id)}
        <li>
          <span
            ><strong>{t.name || 'Torrent sem nome'}</strong><small
              class:danger={t.state === 'error'}
              >{label(t)}{#if admin && t.user}{' '}· {t.user}{/if}</small
            >{#if t.state === 'downloading' || t.state === 'paused'}<progress
                max={t.total || 1}
                value={t.done}
                aria-label={'Progresso de ' + t.name}
              ></progress>{/if}</span
          >
          <span class="offline-actions">
            {#if t.state === 'done'}<CircleCheck size={18} class="ok-icon" />{:else if t.state === 'metadata' || t.state === 'importing'}<LoaderCircle
                size={18}
                class="spin"
              />{:else if t.state === 'downloading'}<button
                class="icon-button"
                aria-label={'Pausar ' + t.name}
                disabled={busy}
                onclick={() => run(() => api(`/torrents/${t.id}/pause`, 'POST'))}
                ><Pause size={16} /></button
              >{:else if t.state === 'paused'}<button
                class="icon-button"
                aria-label={'Continuar ' + t.name}
                disabled={busy}
                onclick={() => run(() => api(`/torrents/${t.id}/resume`, 'POST'))}
                ><Play size={16} /></button
              >{/if}
            <button
              class="icon-button"
              aria-label={(t.state === 'done' || t.state === 'error' ? 'Tirar da lista ' : 'Cancelar e apagar ') +
                t.name}
              disabled={busy}
              onclick={() => run(() => api(`/torrents/${t.id}`, 'DELETE'))}><Trash2 size={16} /></button
            >
          </span>
        </li>
      {/each}
    </ul>
  {:else}
    <div class="empty-state">
      <span class="empty-icon"><Magnet size={30} /></span>
      <h3>Nenhum torrent ainda.</h3>
      <p>Cole um link magnet ou escolha um arquivo .torrent acima.</p>
    </div>
  {/if}
{/if}
