<script lang="ts">
  let { tool, command }: { tool: string; command: string } = $props();
</script>

<div>
  <p>{tool}</p>
  <pre>{command}</pre>
</div>

<style>
  p {
    margin: 0 0 4px;
    color: var(--ink-soft);
    font-size: 12px;
  }
  pre {
    margin: 0;
    max-height: 180px;
    padding: 9px 12px;
    overflow: auto;
    font: 12.5px/1.6 var(--fixed);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    background: var(--sky-sink);
    border-radius: 6px;
  }
</style>
