<script lang="ts">
  import {
    Play,
    Pause,
    Trash2,
    RotateCw,
    HardDriveDownload,
    CircleAlert,
    LoaderCircle,
    WifiOff,
    X
  } from '@lucide/svelte';
  import { size } from './lib';
  import type { OfflineItem, OfflineLibrary } from './offline.svelte';

  let {
    lib,
    versions,
    onplay,
    standalone = false
  }: {
    lib: OfflineLibrary;
    /** Server versions by id (empty when offline). */
    versions: Record<string, string>;
    /** Play inside the main app; standalone mode (offline) uses its own player. */
    onplay?: (item: OfflineItem) => void;
    standalone?: boolean;
  } = $props();

  const GB = 1024 ** 3;
  const choices = [1, 2, 5, 10, 20, 50, 100];
  const list = $derived(lib.list);
  const share = $derived(Math.min(100, Math.round(((lib.used + lib.reserved) / lib.quota) * 100)));
  let confirmClear = $state(false),
    playing = $state<{ item: OfflineItem; url: string } | null>(null),
    problem = $state('');

  const label = (i: OfflineItem) => {
    const st = lib.state(i.id, versions[i.id]);
    if (st === 'ready') return `Pronto · ${size(i.size)}`;
    if (st === 'stale') return 'Mudou no servidor · baixe de novo';
    if (st === 'downloading') return `Baixando ${size(i.received)} de ${size(i.size)}`;
    if (st === 'paused') return `Pausado · ${size(i.received)} de ${size(i.size)}`;
    return i.error || 'O download falhou';
  };

  async function play(i: OfflineItem) {
    problem = '';
    if (!standalone && onplay) return onplay(i);
    const url = await lib.url(i.id);
    if (!url) {
      problem = 'Não foi possível abrir a cópia local.';
      return;
    }
    if (playing) lib.release(playing.item.id);
    playing = { item: i, url };
  }
  function stop(el?: HTMLMediaElement) {
    if (!playing) return;
    if (el && Number.isFinite(el.currentTime)) lib.queuePosition(playing.item.id, el.currentTime);
    lib.release(playing.item.id);
    playing = null;
  }
</script>

<div class="page-heading">
  <div>
    <span class="eyebrow">{standalone ? 'SEM CONEXÃO COM A CASA' : 'PARA LEVAR'}</span>
    <h1>Neste aparelho</h1>
    <p>
      {#if standalone}<WifiOff size={14} class="inline-icon" /> O servidor não está acessível agora.
        Os arquivos baixados continuam tocando; a posição é enviada quando a conexão voltar.{:else}Arquivos
        guardados neste navegador para assistir sem internet. Quando existe uma cópia aqui, ela é usada
        no lugar do streaming.{/if}
    </p>
  </div>
</div>

<section class="device-storage" aria-labelledby="device-storage-title">
  <h2 id="device-storage-title" class="sr-only">Espaço neste aparelho</h2>
  <div class="meter" role="meter" aria-label="Espaço usado" aria-valuemin="0" aria-valuemax="100" aria-valuenow={share}>
    <span style:width="{share}%" class:full={share >= 90}></span>
  </div>
  <p class="small">
    <strong>{size(lib.used)}</strong> usados de <strong>{size(lib.quota)}</strong> reservados{#if lib.deviceFree !== null}{' '}· o navegador ainda permite {size(lib.deviceFree)}{/if}.
  </p>
  {#if !standalone}<label class="inline-select"
      >Limite para downloads <select
        value={choices.find((c) => c * GB === lib.quota) ?? ''}
        onchange={(e) => lib.setQuota(Number(e.currentTarget.value) * GB)}
      >
        {#each choices as c}<option value={c}>{c} GB</option>{/each}
        {#if !choices.some((c) => c * GB === lib.quota)}<option value="" disabled
            >{size(lib.quota)}</option
          >{/if}
      </select></label
    ><small class="muted"
      >Ao passar do limite, os downloads tocados há mais tempo são apagados primeiro.</small
    >{/if}
</section>

{#if problem}<div class="error" role="alert">{problem}</div>{/if}

{#if playing}
  <div class="offline-player">
    <header>
      <strong>{playing.item.name}</strong>
      <button class="icon-button" aria-label="Fechar" onclick={(e) => stop(e.currentTarget.closest('.offline-player')?.querySelector('video, audio') ?? undefined)}
        ><X size={20} /></button
      >
    </header>
    {#if playing.item.kind === 'video'}<!-- svelte-ignore a11y_media_has_caption --><video
        src={playing.url}
        controls
        autoplay
        playsinline
        onpause={(e) => lib.queuePosition(playing!.item.id, e.currentTarget.currentTime)}
      ></video>{:else if playing.item.kind === 'audio'}<audio
        src={playing.url}
        controls
        autoplay
        onpause={(e) => lib.queuePosition(playing!.item.id, e.currentTarget.currentTime)}
      ></audio>{:else}<img src={playing.url} alt={playing.item.name} />{/if}
  </div>
{/if}

{#if list.length}
  <ul class="device-list offline-list">
    {#each list as i (i.id)}
      {@const st = lib.state(i.id, versions[i.id])}
      <li>
        <span
          ><strong>{i.name}</strong><small class:danger={st === 'error' || st === 'stale'}
            >{label(i)}</small
          >{#if st === 'downloading' || st === 'paused'}<progress
              max={i.size}
              value={i.received}
              aria-label={'Download de ' + i.name}
            ></progress>{/if}</span
        >
        <span class="offline-actions">
          {#if st === 'ready'}<button class="secondary" onclick={() => play(i)}
              ><Play size={16} />Abrir</button
            >{:else if st === 'downloading'}<LoaderCircle class="spin" size={16} /><button
              class="icon-button"
              aria-label={'Pausar ' + i.name}
              onclick={() => lib.pause(i.id)}><Pause size={16} /></button
            >{:else if (st === 'paused' || st === 'error') && !standalone}<button
              class="icon-button"
              aria-label={'Continuar ' + i.name}
              onclick={() => lib.resume(i.id)}><RotateCw size={16} /></button
            >{:else if st === 'error'}<CircleAlert size={16} />{/if}
          <button
            class="icon-button"
            aria-label={'Apagar deste aparelho ' + i.name}
            onclick={() => lib.remove(i.id)}><Trash2 size={16} /></button
          >
        </span>
      </li>
    {/each}
  </ul>
  {#if confirmClear}<div class="info-box warning-box">
      <p>Apagar todos os downloads deste aparelho? Os arquivos continuam no servidor.</p>
      <button
        class="text-button danger"
        onclick={async () => {
          await lib.clear();
          confirmClear = false;
        }}>Apagar tudo</button
      ><button class="text-button" onclick={() => (confirmClear = false)}>Cancelar</button>
    </div>{:else}<button class="text-button danger" onclick={() => (confirmClear = true)}
      ><Trash2 size={16} />Apagar todos os downloads</button
    >{/if}
{:else}
  <div class="empty-state">
    <span class="empty-icon"><HardDriveDownload size={30} /></span>
    <h3>Nada guardado neste aparelho ainda.</h3>
    <p>
      {standalone
        ? 'Conecte-se à rede da sua casa para baixar vídeos e músicas.'
        : 'No menu de um vídeo ou música, escolha “Guardar neste aparelho” para assistir sem internet.'}
    </p>
  </div>
{/if}
