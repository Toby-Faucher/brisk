<script lang="ts">
  // The 8BitDo Ultimate 2's extra buttons and battery (lib/padextras.ts): one click turns them on, then each button gets
  // something to do. Only shown with that pad in hand, or once it is on.
  import { batteryText, EXTRAS, padMode, type Extra } from '../../lib/pad8bitdo';
  import { EXTRA_ACTIONS, extrasSupported, padExtras, type ExtraAction } from '../../lib/padextras';
  import { errMsg } from '../../state/errMsg';
  import { settings } from '../../state/settings';
  import Dropdown from '../../ui/Dropdown.svelte';
  import { extrasLine } from './controllertest';

  let { pads }: { pads: { id: string; standard: boolean }[] } = $props();

  const NAME: Record<Extra, string> = { L4: 'L4', R4: 'R4', PL: 'PL, left paddle', PR: 'PR, right paddle' };
  const OPTIONS = EXTRA_ACTIONS.map(([v, l]): [ExtraAction, string] => [v, l]);
  const supported = extrasSupported();
  const { state: extras } = padExtras;
  const on = $derived($settings.padExtras);
  const modes = $derived(pads.map((p) => padMode(p.id)));
  const xbox = $derived(modes.includes('xbox') && !modes.includes('full'));
  const unmapped = $derived(pads.some((p) => padMode(p.id) === 'full' && !p.standard));
  const lost = $derived(on && ($extras.link === 'absent' || $extras.link === 'blocked'));
  let problem = $state('');

  $effect(() => {
    if (supported && on) return padExtras.start();
  });

  async function connect() {
    problem = '';
    try {
      if (await padExtras.allow()) settings.update((s) => ({ ...s, padExtras: true }));
      else if (xbox) problem = extrasLine($extras, true);
      else problem = 'No controller was picked, so nothing changed.';
    } catch (e) {
      problem = `The browser said no: ${errMsg(e)}`;
    }
  }
  const off = () => settings.update((s) => ({ ...s, padExtras: false }));
  const choose = (e: Extra, a: ExtraAction) => settings.update((s) => ({ ...s, padActions: { ...s.padActions, [e]: a } }));
</script>

{#if supported && (on || modes.some(Boolean))}
  <div class="block" role="group" aria-labelledby="px-title">
    <h4 id="px-title">Extra buttons and battery</h4>
    <p class="note">For the 8BitDo Ultimate 2: L4, R4 and the back paddles can each do something on the stream, and the battery level shows in its top bar. Games never see these buttons.</p>
    {#if unmapped}
      <p class="note warn">This browser does not know the pad's button layout in this mode, so its normal buttons do not reach a game. For playing, use the other mode.</p>
    {/if}
    <p class="state" role="status">{problem || (on ? extrasLine($extras, xbox) : '')}</p>
    {#if on}
      <ul>
        {#each EXTRAS as e, i (e)}
          {@const down = $extras.link === 'live' && !!($extras.held & (1 << i))}
          <li>
            <span class="name"><i class:down aria-hidden="true"></i>{NAME[e]}{#if down}{' '}<span class="lab">pressed</span>{/if}</span>
            <Dropdown value={$settings.padActions[e]} options={OPTIONS} label="{NAME[e]} does" onchange={(a) => choose(e, a)} />
          </li>
        {/each}
      </ul>
      {#if $extras.length}
        <p class="mono facts">Battery {$extras.battery ? batteryText($extras.battery) : 'not sent'} · report {$extras.length} bytes</p>
      {/if}
      {#if Object.values($settings.padActions).includes('fullscreen')}
        <p class="note">Fullscreen: the button always leaves it. Chrome lets a page enter it only just after a click or a key.</p>
      {/if}
    {/if}
    <div class="row">
      {#if !on || lost}<button class="btn" onclick={connect}>{on ? 'Connect' : 'Turn on'}</button>{/if}
      {#if on}<button class="btn ghost" onclick={off}>Turn off</button>{/if}
    </div>
  </div>
{/if}

<style>
  .block { margin-top: 18px; padding-top: 14px; border-top: 1px solid var(--line); }
  .note { margin: 8px 0 0; font-size: 12px; color: var(--muted); }
  .warn { color: var(--warn); }
  .state { margin: 10px 0 0; font-size: 13px; }
  .state:empty { margin: 0; }
  ul { list-style: none; margin: 12px 0 0; padding: 0; display: grid; gap: 8px; max-width: 420px; }
  li { display: flex; align-items: center; justify-content: space-between; gap: 12px; font-size: 13px; }
  .name { display: inline-flex; align-items: center; gap: 8px; }
  i { width: 10px; height: 10px; border-radius: 50%; border: 1.5px solid var(--dim); }
  i.down { background: var(--accent); border-color: var(--accent); }
  .facts { margin: 12px 0 0; font-size: 12.5px; }
  .row { display: flex; gap: 10px; margin-top: 12px; flex-wrap: wrap; }
</style>
