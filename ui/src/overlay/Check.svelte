<script lang="ts"></script>

<svg width="19" height="19" viewBox="0 0 20 20" aria-hidden="true">
  <path pathLength="1" d="M3.2 11.2c1.6 1 2.9 2.5 3.9 4.6C9 10.6 12 6.7 17 3.4" />
</svg>

<style>
  svg {
    display: block;
    flex: none;
  }
  path {
    fill: none;
    stroke: var(--chosen);
    stroke-width: 3;
    stroke-linecap: round;
    stroke-linejoin: round;
    stroke-dasharray: 1;
    animation: draw calc(var(--t) * 220ms) var(--glide);
  }
  @keyframes draw {
    from {
      stroke-dashoffset: 1;
    }
  }
</style>
