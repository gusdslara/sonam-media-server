<script lang="ts">
  import { onMount } from 'svelte';
  import { DatabaseBackup, Download, FolderOpen, Cloud, CircleCheck, Copy } from '@lucide/svelte';
  import { api, copyText, size } from './lib';

  type Status = {
    data_dir: string;
    drive_dir: string;
    files: number;
    bytes: number;
    database_bytes: number;
    last_backup: number | null;
  };
  let { notify, oncloud }: { notify: (m: string) => void; oncloud: () => void } = $props();
  let status = $state<Status | null>(null),
    problem = $state('');
  const load = async () => (status = await api<Status>('/backup'));
  onMount(() => void load().catch((e) => (problem = (e as Error).message)));
  const when = (t: number) =>
    new Date(t * 1000).toLocaleString('pt-BR', { dateStyle: 'short', timeStyle: 'short' });
</script>

<span class="modal-icon"><DatabaseBackup /></span><span class="eyebrow">BACKUP GUIADO</span>
<h2>Uma cópia de tudo, em três passos.</h2>
{#if problem}<div class="error" role="alert">{problem}</div>{/if}
{#if status}
  <ol class="backup-steps">
    <li>
      <strong>Baixe a cópia do banco.</strong>
      <span
        >Perfis, senhas (protegidas), coleções, onde cada um parou e configurações. {size(
          status.database_bytes
        )}, feita sem parar o servidor.</span
      >
      <a
        class="secondary download-link"
        href="/api/backup/database"
        download
        onclick={() => setTimeout(() => void load(), 1500)}><Download size={17} />Baixar cópia do banco</a
      >
      {#if status.last_backup}<small class="ok-line"
          ><CircleCheck size={14} /> Última cópia: {when(status.last_backup)}</small
        >{:else}<small>Nenhuma cópia baixada ainda.</small>{/if}
    </li>
    <li>
      <strong>Copie a pasta dos arquivos.</strong>
      <span
        >{status.files} arquivos, {size(status.bytes)}. Copie a pasta inteira para um HD externo ou
        outro computador. Também dá pela unidade de rede.</span
      >
      <code class="path-line"
        ><FolderOpen size={15} />{status.drive_dir}<button
          class="icon-button"
          aria-label="Copiar caminho da pasta"
          onclick={async () => {
            await copyText(status!.drive_dir);
            notify('Caminho copiado');
          }}><Copy size={15} /></button
        ></code
      >
    </li>
    <li>
      <strong>Opcional: cópia fora de casa.</strong>
      <span>O backup no Google Drive envia os arquivos sozinho, sem você lembrar.</span>
      <button class="secondary" onclick={oncloud}><Cloud size={17} />Backup no Google Drive</button>
    </li>
  </ol>
  <p class="small muted">
    Para voltar: instale o Sonam, pare o servidor, coloque o banco baixado como
    <code>library.sqlite3</code> e a pasta copiada como <code>drive</code> dentro de
    <code>{status.data_dir}</code>, e ligue de novo.
  </p>
{:else if !problem}<div class="skeleton" style="height: 120px"></div>{/if}
