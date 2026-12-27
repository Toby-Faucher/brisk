<!-- A page longer than the screen, for the controller and the update notice. -->
{#each Array.from({ length: 12 }, (_, i) => i + 1) as n (n)}
  <div style="padding: 24px 0"><button class="btn">Row {n}</button></div>
{/each}
