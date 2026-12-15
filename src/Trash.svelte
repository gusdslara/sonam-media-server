<script lang="ts">
  import { onMount } from 'svelte';
  import { Trash2, Undo2, Film, Music2, Image } from '@lucide/svelte';
  import { api, size } from './lib';

  type Item = {
    id: string;
    name: string;
    kind: 'video' | 'audio' | 'photo';
    size: number;
    path: string | null;
    trashed: number;
    days_left: number;
  };
  let { notify, onrestored }: { notify: (m: string) => void; onrestored: () => void } = $props();
  let data = $state<{ keep_days: number; bytes: number; items: Item[] } | null>(null),
    busy = $state(false),
    problem = $state(''),
    confirmEmpty = $state(false);

  const load = async () => (data = await api('/trash'));
  onMount(() => void load().catch((e) => (problem = (e as Error).message)));
  async function run(fn: () => Promise<unknown>, done: string) {
    busy = true;
    problem = '';
    try {
      await fn();
      await load();
      notify(done);
    } catch (e) {
      problem = (e as Error).message;
    } finally {
      busy = false;
    }
  }
  const icons = { video: Film, audio: Music2, photo: Image };
</script>

<span class="modal-icon"><Trash2 /></span><span class="eyebrow">LIXEIRA</span>
<h2>Arquivos excluídos.</h2>
<p>
  Ficam aqui por {data?.keep_days ?? 30} dias e voltam com as mesmas coleções e o ponto onde cada
  perfil parou. Depois disso são apagados de vez.{#if data?.bytes}{' '}Ocupando {size(data.bytes)}.{/if}
</p>
{#if problem}<div class="error" role="alert">{problem}</div>{/if}
{#if !data}
  <div class="skeleton" style="height: 56px"></div>
{:else if data.items.length}
  <ul class="device-list trash-list">
    {#each data.items as t (t.id)}
      {@const Icon = icons[t.kind] ?? Film}
      <li>
        <span class="trash-name"
          ><Icon size={18} /><span
            ><strong>{t.name}</strong><small
              >{size(t.size)} · {t.days_left === 0
                ? 'apagado hoje'
                : `${t.days_left} ${t.days_left === 1 ? 'dia' : 'dias'} para apagar`}</small
            ></span
          ></span
        >
        <span class="offline-actions"
          ><button
            class="secondary"
            disabled={busy}
            onclick={() =>
              run(() => api(`/trash/${t.id}/restore`, 'POST').then(onrestored), `${t.name} voltou para a biblioteca`)}
            ><Undo2 size={16} />Restaurar</button
          ><button
            class="icon-button"
            aria-label={'Apagar de vez ' + t.name}
            disabled={busy}
            onclick={() => run(() => api(`/trash/${t.id}`, 'DELETE'), `${t.name} apagado de vez`)}
            ><Trash2 size={16} /></button
          ></span
        >
      </li>
    {/each}
  </ul>
  {#if confirmEmpty}<div class="info-box warning-box">
      <p>Apagar de vez os {data.items.length} itens da lixeira? Não dá para desfazer.</p>
      <button
        class="text-button danger"
        disabled={busy}
        onclick={() =>
          run(async () => {
            await api('/trash', 'DELETE');
            confirmEmpty = false;
          }, 'Lixeira esvaziada')}>Esvaziar lixeira</button
      ><button class="text-button" onclick={() => (confirmEmpty = false)}>Cancelar</button>
    </div>{:else}<button class="text-button danger" onclick={() => (confirmEmpty = true)}
      ><Trash2 size={16} />Esvaziar lixeira</button
    >{/if}
{:else}
  <div class="empty-state compact">
    <span class="empty-icon"><Trash2 size={26} /></span>
    <h3>A lixeira está vazia.</h3>
  </div>
{/if}
