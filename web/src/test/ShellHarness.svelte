<script lang="ts">
  // One page in the real Shell, as the .astro pages have it.
  import type { Component } from 'svelte';
  import Shell from '../shell/Shell.svelte';
  let { path, page: Page }: { path: string; page?: Component } = $props();
</script>

<Shell {path}>{#if Page}<Page />{/if}</Shell>
