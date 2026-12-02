<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { COLORS, ago, clock, countryName, flag, latencyColor } from "./lib/format";
  import type { Color, Report, Status } from "./lib/types";

  let { report, status, now, onError }: {
    report: Report | null;
    status: Status;
    now: number;
    onError: (msg: string) => void;
  } = $props();

  let busy = $state("");
  let nodeListOpen = $state(false);

  const eg = $derived(report?.egress ?? null);
  const title = $derived.by(() => {
    if (!eg) return report?.foreign_ok === false ? "国外不通" : "出口未知";
    const c = countryName(eg.country_code, eg.country);
    return eg.city ? `${c} · ${eg.city}` : c;
  });
  const egressAge = $derived(
    report?.egress_age_secs != null ? report.egress_age_secs + Math.floor((now - report.ts) / 1000) : null,
  );
  const history = $derived.by(() => {
    const h = report?.history ?? [];
    const pad: (Color | null)[] = Array(Math.max(0, 12 - h.length)).fill(null);
    return [...pad, ...h];
  });

  async function run(label: string, cmd: string, args?: Record<string, unknown>) {
    busy = label;
    try {
      await invoke(cmd, args);
      if (cmd === "select_proxy" || cmd === "retest_egress") await invoke("check_now");
    } catch (e) {
      onError(String(e));
    } finally {
      setTimeout(() => (busy = ""), 600);
    }
  }

  function pick(group: string, name: string) {
    nodeListOpen = false;
    run(`选 ${name}`, "select_proxy", { group, name });
  }
</script>

<div class="panel">
  <div class="head">
    <div class="title">
      {#if eg?.country_code}<span class="flag">{flag(eg.country_code) || eg.country_code}</span>{/if}
      <span>{title}</span>
    </div>
    <div class="ms" style:color={latencyColor(report?.foreign_ms ?? null)}>
      {report?.foreign_ms != null ? `${report.foreign_ms} ms` : "超时"}
    </div>
  </div>

  {#if report?.chain.length}
    <div class="chain" title={report.chain.join(" → ")}>{report.chain.join(" → ")}</div>
  {:else}
    <div class="chain muted">
      {report?.source === "none" ? "没找到 mihomo controller（Clash Verge / OpenClash）" : "—"}
    </div>
  {/if}

  <div class="line">
    出口 {eg?.ip ?? "—"}{egressAge != null ? ` · ${ago(egressAge)}` : ""}
    {#if report?.domestic_ip}<span class="muted"> · 国内出口 {report.domestic_ip}</span>{/if}
  </div>

  <div class="status" style:color={COLORS[status.color]}>
    <span class="dot" style:background={COLORS[status.color]}></span>{status.text}
  </div>

  <div class="bars">
    {#each history as c, i (i)}
      <span class="bar" style:background={c ? COLORS[c] : "#2c2c2e"}></span>
    {/each}
  </div>

  {#if report}
    <div class="line muted">
      上一轮 {clock(report.ts)} · 成功 {report.rounds_ok} · 失败 {report.rounds_fail}
      {#if report.gateway}· 网关 {report.gateway}{/if}
      {#if report.local_tun != null}· TUN {report.local_tun ? "开" : "关"}{/if}
    </div>
  {/if}

  <div class="scroll">
    {#if report?.chips}
      <div class="chips">
        {#each report.chips.options as o (o.name)}
          <button
            class="chip"
            class:active={o.name === report.chips.now}
            disabled={!!busy}
            onclick={() => o.name !== report?.chips?.now && pick(report!.chips!.name, o.name)}
          >
            {o.name}{#if o.count != null}<span class="count">{o.count}</span>{/if}
          </button>
        {/each}
      </div>
    {/if}
  </div>

  <div class="actions">
    {#if report?.nodes}
      <div class="select">
        <button class="btn node" disabled={!!busy} onclick={() => (nodeListOpen = !nodeListOpen)} title={report.nodes.now}>
          <span class="node-name">{report.nodes.now}</span><span class="caret">⌃⌄</span>
        </button>
        {#if nodeListOpen}
          <div class="list">
            {#each report.nodes.options as o (o.name)}
              <button class="item" class:active={o.name === report.nodes.now} onclick={() => pick(report!.nodes!.name, o.name)}>
                {o.name}
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {/if}
    <button class="btn" disabled={!!busy} onclick={() => run("重测出口", "retest_egress")}>重测出口</button>
    <button class="btn" disabled={!!busy} onclick={() => run("立即检测", "check_now")}>立即检测</button>
    <button class="btn" disabled={!report?.panel_url} onclick={() => run("状态页", "open_panel")}>状态页</button>
  </div>
</div>

<style>
  .panel { flex: 1; min-height: 0; display: flex; flex-direction: column; gap: 6px; padding: 8px 22px 14px; font-size: 12.5px; }
  .head { display: flex; justify-content: space-between; align-items: baseline; }
  .title { font-size: 18px; font-weight: 700; display: flex; gap: 8px; align-items: center; min-width: 0; }
  .title span:last-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .flag { font-size: 18px; }
  .ms { font-size: 15px; font-weight: 700; font-variant-numeric: tabular-nums; flex: none; }
  .chain, .line { color: #c7c7cc; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .muted { color: #8e8e93; }
  .status { display: flex; align-items: center; gap: 6px; font-weight: 600; }
  .dot { width: 8px; height: 8px; border-radius: 50%; }
  .bars { display: grid; grid-template-columns: repeat(12, 1fr); gap: 4px; margin: 2px 0; }
  .bar { height: 6px; border-radius: 3px; }
  .scroll { flex: 1; min-height: 0; overflow-y: auto; }
  .chips { display: flex; flex-wrap: wrap; gap: 6px; }
  .chip, .btn, .item {
    all: unset;
    box-sizing: border-box;
    background: #1c1c1e;
    color: #f2f2f7;
    border-radius: 8px;
    padding: 5px 10px;
    font-size: 12.5px;
    cursor: pointer;
    white-space: nowrap;
  }
  .chip:hover, .btn:hover, .item:hover { background: #2c2c2e; }
  .chip.active { background: #0a84ff; }
  .chip:disabled, .btn:disabled { opacity: 0.45; cursor: default; }
  .count { margin-left: 5px; opacity: 0.8; }
  .actions { display: flex; gap: 6px; align-items: center; }
  .select { position: relative; flex: 1; min-width: 0; }
  .node { width: 100%; display: flex; justify-content: space-between; gap: 4px; }
  .node-name { overflow: hidden; text-overflow: ellipsis; }
  .caret { font-size: 9px; opacity: 0.7; }
  .list {
    position: absolute;
    bottom: 110%;
    left: 0;
    width: 260px;
    max-height: 180px;
    overflow-y: auto;
    background: #1c1c1e;
    border: 1px solid #3a3a3c;
    border-radius: 10px;
    padding: 4px;
    display: flex;
    flex-direction: column;
    z-index: 10;
  }
  .item { border-radius: 6px; background: transparent; overflow: hidden; text-overflow: ellipsis; }
  .item.active { background: #0a84ff; }
</style>
