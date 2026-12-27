<script lang="ts">
  import { host } from '../../state/host';
  import { hubDown } from '../../state/machines';
  import Card from '../../ui/Card.svelte';
  import Icon from '../../ui/Icon.svelte';
  import { count } from '../../ui/motion';
  import { DASH, fmtUptime } from '../../ui/format';

  const ring = (v: number) => `${Math.round(v)}°`;
  const SUN = { ready: 'Sunshine ready', busy: 'Sunshine streaming', down: 'Sunshine down' } as const;
  const temps = $derived([
    ['GPU', $host?.gpuTempC ?? null],
    ['CPU', $host?.cpuTempC ?? null],
  ] as const);
  const path = $derived($host?.path === 'relay' ? `Relay${$host.relay ? ` · ${$host.relay}` : ''}` : $host?.path === 'direct' ? 'Direct' : DASH);
</script>

<Card cols={3} rows={2}>
  <h4><Icon name="host" color="var(--c-host)" size={16} /> {$host?.name ?? 'Host'} <span class="dot {$host?.sunshine ?? ($hubDown ? 'down' : 'off')}"></span></h4>
  <div class="big" class:fade-in={$host}>{$host ? 'Online' : $hubDown ? 'Not answering' : DASH}</div>
  <div class="lab" class:fade-in={$host}>{$host ? `${SUN[$host.sunshine]} · up ${fmtUptime($host.uptimeS)}` : $hubDown ? 'The machine may be off, or this device is not on the tailnet.' : 'Host status is not available here'}</div>
  {#if $host || !$hubDown}
  <div class="stats" class:fade-in={$host}>
    {#each temps as [k, c]}
      <!-- numbers roll on later polls (count); Svelte still renders the value -->
      <div class="gauge">
        <div class="ring" {@attach count(c, String, '--p')}><b {@attach count(c, ring)}>{c == null ? DASH : ring(c)}</b></div>
        <span class="lab">{k}</span>
      </div>
    {/each}
    <div class="net"><div class="lab">Network</div><b class="mono">{path}</b></div>
  </div>
  {/if}
</Card>

<style>
  .big { font-size: 30px; font-weight: 700; /* rendered as 700 with the old static fonts; 650 would be a new, lighter weight */ letter-spacing: -.03em; margin-top: 6px; }
  .stats { display: flex; gap: 16px; margin-top: 26px; align-items: center; flex-wrap: wrap; }
  .gauge { display: flex; align-items: center; gap: 10px; }
  .ring { width: 52px; height: 52px; border-radius: 50%; background: conic-gradient(var(--accent) calc(var(--p, 0) * 1%), color-mix(in srgb, #fff 18%, transparent) 0); display: grid; place-items: center; }
  .ring b { width: 40px; height: 40px; border-radius: 50%; background: #0f1116; display: grid; place-items: center; font-size: 12px; font-family: var(--mono); font-variant-numeric: tabular-nums; }
</style>
