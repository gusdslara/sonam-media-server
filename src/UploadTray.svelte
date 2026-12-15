<script lang="ts">
  import { CircleCheck, CircleAlert, LoaderCircle, RotateCw, X, ChevronDown } from '@lucide/svelte';
  import { size } from './lib';
  import type { UploadQueue } from './uploads.svelte';

  let { queue }: { queue: UploadQueue } = $props();
  let open = $state(true);

  const visible = $derived(queue.items.filter((i) => i.state !== 'cancelled'));
  const active = $derived(queue.active.length);
  const failed = $derived(visible.filter((i) => i.state === 'error').length);
  const pct = (sent: number, total: number) => (total ? Math.round((sent / total) * 100) : 0);
</script>

{#if visible.length}
  <section class="upload-tray" aria-label="Envios" aria-live="polite">
    <header>
      {#if active}<LoaderCircle class="spin" size={18} />{:else if failed}<CircleAlert
          size={18}
        />{:else}<CircleCheck size={18} />{/if}
      <strong
        >{active
          ? `Enviando ${active} arquivo${active > 1 ? 's' : ''} · ${Math.round(queue.progress)}%`
          : failed
            ? `${failed} envio${failed > 1 ? 's' : ''} com problema`
            : 'Tudo guardado na sua biblioteca'}</strong
      >
      <button
        class="icon-button"
        aria-expanded={open}
        aria-label={open ? 'Recolher lista de envios' : 'Mostrar lista de envios'}
        onclick={() => (open = !open)}><ChevronDown size={17} class={open ? 'flip' : ''} /></button
      >{#if !active}<button
          class="icon-button"
          aria-label="Limpar envios concluídos"
          onclick={() => queue.clearFinished()}><X size={17} /></button
        >{/if}
    </header>
    {#if open}
      <ul>
        {#each visible as item (item.key)}
          <li class:error={item.state === 'error'}>
            <span class="upload-name"
              ><strong title={item.name}>{item.name}</strong><small
                >{#if item.state === 'done'}Guardado · {size(item.size)}{:else if item.state === 'error'}{item.error}{:else if item.state === 'retrying'}Sem conexão, tentando de
                  novo…{:else if item.state === 'queued'}Na fila · {size(item.size)}{:else}{size(
                    item.sent
                  )} de {size(item.size)}{item.resumed ? ' · retomado' : ''}{/if}</small
              ></span
            >
            {#if item.state === 'sending' || item.state === 'retrying' || item.state === 'queued'}<progress
                max="100"
                value={pct(item.sent, item.size)}
                aria-label={'Progresso de ' + item.name}
              ></progress>{/if}
            {#if item.state === 'error' || item.state === 'retrying'}<button
                class="icon-button"
                aria-label={'Tentar de novo ' + item.name}
                onclick={() => queue.retryNow(item)}><RotateCw size={16} /></button
              >{/if}
            {#if item.state !== 'done'}<button
                class="icon-button"
                aria-label={'Cancelar envio de ' + item.name}
                onclick={() => queue.cancel(item)}><X size={16} /></button
              >{/if}
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}
