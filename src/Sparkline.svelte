<script lang="ts">
  import { COLORS, latencyColor } from "./lib/format";
  import type { Tick } from "./lib/types";

  let { ticks, width = 120, height = 28, dots = true }: {
    ticks: Tick[];
    width?: number;
    height?: number;
    dots?: boolean;
  } = $props();

  const geo = $derived.by(() => {
    const n = ticks.length;
    const vals = ticks.map((t) => t.ms).filter((v): v is number => v != null);
    const max = Math.max(300, ...vals) * 1.1;
    const step = n > 1 ? width / (n - 1) : 0;
    const pts = ticks.map((t, i) => ({
      x: n > 1 ? i * step : width / 2,
      y: t.ms == null ? height - 1.5 : height - 2 - (t.ms / max) * (height - 4),
      t,
    }));
    // 超时处断开折线
    const segs: string[] = [];
    let cur: string[] = [];
    for (const p of pts) {
      if (p.t.ms == null) {
        if (cur.length) segs.push(cur.join(" "));
        cur = [];
      } else cur.push(`${p.x.toFixed(1)},${p.y.toFixed(1)}`);
    }
    if (cur.length) segs.push(cur.join(" "));
    const last = [...ticks].reverse().find((t) => t.ms != null);
    return { pts, segs, stroke: latencyColor(last?.ms ?? null) };
  });
</script>

<svg {width} {height} viewBox="0 0 {width} {height}" aria-hidden="true">
  {#each geo.segs as s, i (i)}
    <polyline points={s} fill="none" stroke={geo.stroke} stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round" />
  {/each}
  {#if dots}
    {#each geo.pts as p, i (i)}
      {#if p.t.ms == null}
        <circle cx={p.x} cy={p.y} r="1.8" fill={COLORS.red} />
      {:else if i === geo.pts.length - 1}
        <circle cx={p.x} cy={p.y} r="2.4" fill={geo.stroke} />
      {/if}
    {/each}
  {/if}
</svg>
