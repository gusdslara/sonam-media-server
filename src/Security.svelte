<script lang="ts">
  import { onMount } from 'svelte';
  import { KeyRound, LogOut, MonitorSmartphone, HardDrive, Check } from '@lucide/svelte';
  import { api, size, type Device, type Storage } from './lib';

  let {
    notify,
    run,
    busy
  }: {
    notify: (text: string) => void;
    run: (fn: () => Promise<void>) => Promise<void>;
    busy: boolean;
  } = $props();

  let devices = $state<Device[] | null>(null),
    storage = $state<Storage | null>(null),
    current = $state(''),
    next = $state(''),
    loadError = $state('');

  async function load() {
    try {
      [devices, storage] = await Promise.all([
        api<Device[]>('/me/devices'),
        api<Storage>('/me/storage')
      ]);
      loadError = '';
    } catch (e) {
      loadError = (e as Error).message;
    }
  }
  onMount(load);

  const when = (t: number) =>
    t
      ? new Date(t * 1000).toLocaleString('pt-BR', { dateStyle: 'short', timeStyle: 'short' })
      : 'antes desta versão';
  const usedShare = $derived(
    storage?.quota ? Math.min(100, Math.round((storage.used / storage.quota) * 100)) : null
  );

  async function revoke(d: Device) {
    await run(async () => {
      await api(`/me/devices/${d.id}`, 'DELETE');
      notify(`${d.device} saiu do seu perfil`);
      await load();
    });
  }
  async function revokeOthers() {
    await run(async () => {
      const r = await api<{ removed: number }>('/me/devices', 'DELETE');
      notify(r.removed ? 'Os outros aparelhos saíram do seu perfil' : 'Nenhum outro aparelho');
      await load();
    });
  }
  async function changePassword() {
    await run(async () => {
      await api('/me/password', 'POST', { current, new: next });
      current = '';
      next = '';
      notify('Senha trocada. Os outros aparelhos precisam entrar de novo.');
      await load();
    });
  }
</script>

<span class="modal-icon"><MonitorSmartphone /></span><span class="eyebrow">SEGURANÇA</span>
<h2>Aparelhos e senha.</h2>

<section class="security-block" aria-labelledby="storage-title">
  <h3 id="storage-title" class="subheading"><HardDrive size={16} />Espaço</h3>
  {#if storage}
    <p class="small">
      Você enviou <strong>{size(storage.used)}</strong>{#if storage.quota}
        de <strong>{size(storage.quota)}</strong> da sua cota{/if}.
      {#if storage.free !== null}Livre no servidor: <strong>{size(storage.free)}</strong>.{/if}
    </p>
    {#if usedShare !== null}<div
        class="meter"
        role="meter"
        aria-label="Uso da cota"
        aria-valuemin="0"
        aria-valuemax="100"
        aria-valuenow={usedShare}
      >
        <span style:width="{usedShare}%" class:full={usedShare >= 90}></span>
      </div>{/if}
  {:else if !loadError}<div class="skeleton line"></div>{/if}
</section>

<section class="security-block" aria-labelledby="devices-title">
  <h3 id="devices-title" class="subheading"><MonitorSmartphone size={16} />Aparelhos conectados</h3>
  {#if loadError}<div class="error" role="alert">{loadError}</div>{/if}
  {#if devices === null && !loadError}
    <div class="skeleton line"></div>
    <div class="skeleton line"></div>
  {:else if devices}
    <ul class="device-list">
      {#each devices as d (d.id)}
        <li>
          <span
            ><strong>{d.device || 'Aparelho'}</strong>{#if d.current}<em class="pill">este</em
              >{/if}<small>Último uso: {when(d.last_seen)}</small></span
          >{#if !d.current}<button
              class="text-button danger"
              disabled={busy}
              aria-label={'Desconectar ' + d.device}
              onclick={() => revoke(d)}><LogOut size={16} />Desconectar</button
            >{/if}
        </li>
      {/each}
    </ul>
    {#if devices.length > 1}<button class="secondary" disabled={busy} onclick={revokeOthers}
        ><LogOut size={17} />Desconectar todos os outros</button
      >{/if}
  {/if}
</section>

<section class="security-block" aria-labelledby="password-title">
  <h3 id="password-title" class="subheading"><KeyRound size={16} />Trocar senha</h3>
  <form
    onsubmit={(e) => {
      e.preventDefault();
      void changePassword();
    }}
  >
    <label
      >Senha atual<input
        type="password"
        required
        autocomplete="current-password"
        bind:value={current}
      /></label
    ><label
      >Nova senha<input
        type="password"
        required
        minlength="10"
        maxlength="256"
        autocomplete="new-password"
        placeholder="Pelo menos 10 caracteres"
        bind:value={next}
      /><small>Os outros aparelhos saem do seu perfil e precisam entrar de novo.</small></label
    >
    <button class="primary" disabled={busy || !current || next.length < 10}
      >Trocar senha<Check size={17} /></button
    >
  </form>
</section>
