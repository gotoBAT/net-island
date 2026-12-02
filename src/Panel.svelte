<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import Sparkline from "./Sparkline.svelte";
  import { COLORS, clock, copyText, egressCountry, egressFull, egressPlace, flag, hhmm, hint, latencyColor, modeLabel } from "./lib/format";
  import type { Color, Layout, Report, Status } from "./lib/types";

  let { report, status, now, layout, onToast }: {
    report: Report | null;
    status: Status;
    now: number;
    layout: Layout;
    onToast: (msg: string, ok?: boolean) => void;
  } = $props();

  let busy = $state("");
  let tab = $state<string | null>(null);
  let delays = $state<Record<string, Record<string, number>>>({});
  let confirmName = $state<string | null>(null);
  let confirmTimer: ReturnType<typeof setTimeout> | undefined;

  const eg = $derived(report?.egress ?? null);
  const ms = $derived(status.code === "stale" ? null : (report?.foreign_ms ?? null));
  const sinceSecs = $derived(report ? Math.max(0, Math.floor((now - report.ts) / 1000)) : 0);
  const egressAge = $derived(report?.egress_age_secs != null ? report.egress_age_secs + sinceSecs : null);
  const sameEgress = $derived(!!eg && !!report?.domestic_ip && eg.ip === report.domestic_ip && report.mode !== "global");

  const sourceLabel = $derived.by(() => {
    if (!report) return "";
    if (report.source === "router") return "OpenClash";
    if (report.source === "none") return "无 controller";
    const c = report.controller ?? "";
    return c.startsWith("unix:") || c.startsWith("pipe:") ? "Clash Verge" : "本机 mihomo";
  });

  type Hop = { label: string; sub: string; state: "ok" | "bad" | "idle"; icon: string };
  const hops = $derived.by((): Hop[] => {
    const r = report;
    if (!r) return [];
    const local: Hop = { icon: "💻", label: "本机", sub: r.gateway ?? "无网关", state: r.gateway ? "ok" : "bad" };
    let entry: Hop;
    if (r.via_router) entry = { icon: "📡", label: "R76S", sub: r.router_api_ok ? "OpenClash" : "API 不通", state: r.router_api_ok ? "ok" : "bad" };
    else if (r.local_tun) entry = { icon: "🛡", label: "TUN", sub: sourceLabel, state: "ok" };
    else if (r.source === "local") entry = { icon: "🛡", label: "TUN 未开", sub: sourceLabel, state: "bad" };
    else entry = { icon: "↯", label: "无代理", sub: "直连", state: "bad" };
    const last = r.chain[r.chain.length - 1];
    const node: Hop = {
      icon: "◎",
      label: last ?? "—",
      sub: r.chain.length > 1 ? r.chain[r.chain.length - 2] : "节点",
      state: !last ? "idle" : r.foreign_ok ? "ok" : "bad",
    };
    const exit: Hop = {
      icon: flag(eg?.country_code) || "🌐",
      label: eg ? egressPlace(eg) : "出口",
      sub: eg?.ip ?? "未知",
      state: !eg ? "idle" : sameEgress ? "bad" : "ok",
    };
    return [local, entry, node, exit];
  });

  const groups = $derived(report?.groups ?? []);
  const group = $derived(groups.find((g) => g.name === tab) ?? groups[groups.length - 1] ?? null);
  const options = $derived.by(() => {
    if (!group) return [];
    const d = delays[group.name];
    const list = group.options.map((o) => ({ ...o, delay: d ? (d[o.name] ?? -1) : null }));
    if (d) list.sort((a, b) => (a.delay! < 0 ? 1e9 : a.delay!) - (b.delay! < 0 ? 1e9 : b.delay!));
    return list;
  });

  async function run(label: string, cmd: string, args?: Record<string, unknown>) {
    busy = label;
    try {
      await invoke(cmd, args);
      if (cmd === "select_proxy" || cmd === "retest_egress") await invoke("check_now");
      return true;
    } catch (e) {
      onToast(String(e));
      return false;
    } finally {
      setTimeout(() => (busy = ""), 500);
    }
  }

  async function testGroup() {
    if (!group) return;
    busy = "测速";
    try {
      const r = await invoke<Record<string, number>>("test_group", { group: group.name });
      delays = { ...delays, [group.name]: r };
      const okN = Object.keys(r).length;
      onToast(`测速完成：${okN} 个可用`, true);
    } catch (e) {
      onToast(String(e));
    } finally {
      busy = "";
    }
  }

  // 切换节点会改变真实网络，要点两次确认。
  async function pick(name: string) {
    if (!group || name === group.now || busy) return;
    if (confirmName !== name) {
      confirmName = name;
      clearTimeout(confirmTimer);
      confirmTimer = setTimeout(() => (confirmName = null), 2500);
      return;
    }
    confirmName = null;
    if (await run("切换", "select_proxy", { group: group.name, name })) onToast(`已切换到 ${name}`, true);
  }

  function togglePin() {
    invoke("set_pinned", { pinned: !layout.pinned });
  }

  function diagnostics(): string {
    const r = report;
    if (!r) return "NetIsland：还没有检测结果";
    const yes = (b: boolean | null) => (b == null ? "未知" : b ? "是" : "否");
    return [
      `NetIsland 诊断 · ${clock(r.ts)}`,
      `状态：${status.text}（${status.color}）`,
      `网关：${r.gateway ?? "—"} · 经 R76S：${yes(r.via_router)} · TUN：${yes(r.local_tun)} · 模式：${r.mode ?? "—"}`,
      `国外：${r.foreign_ok ? `通 ${r.foreign_ms}ms` : "不通"} · 国内：${r.domestic_ok ? "通" : "不通"}`,
      `出口：${eg ? `${eg.ip} ${egressFull(eg)}` : "—"} · 国内出口：${r.domestic_ip ?? "—"}`,
      `链路：${r.chain.join(" → ") || "—"}`,
      `Controller：${r.controller ?? "—"} · ${r.core_version ?? ""}`,
      `最近变化：${r.changes.map((c) => `${hhmm(c.ts)} ${c.text}`).join(" ← ")}`,
    ].join("\n");
  }

  async function copy(text: string, what: string) {
    await copyText(text);
    onToast(`已复制${what}`, true);
  }

  const glyph: Record<Color, string> = { green: "✓", blue: "✓", yellow: "!", red: "✕", gray: "?" };
</script>

<div class="panel" style:--c={COLORS[status.color]}>
  <!-- 状态 -->
  <header>
    <div class="badge">{glyph[status.color]}</div>
    <div class="head-text">
      <div class="title">{status.text}</div>
      <div class="hint">{hint(status.code)}</div>
    </div>
    <div class="head-tools">
      {#if modeLabel(report?.mode ?? null)}<span class="mode">{modeLabel(report?.mode ?? null)}</span>{/if}
      <button class="icon" class:on={layout.pinned} title={layout.pinned ? "取消固定" : "固定面板"} onclick={togglePin}>
        <svg width="13" height="13" viewBox="0 0 16 16"><path fill="currentColor" d="M10.5 1.5 14.5 5.5 12.6 6.2 9.9 8.9 10.2 12.3 8.9 13.6 6.2 10.9 2.4 14.7 1.3 13.6 5.1 9.8 2.4 7.1 3.7 5.8 7.1 6.1 9.8 3.4z"/></svg>
      </button>
    </div>
  </header>

  <!-- 链路 -->
  <div class="path">
    {#each hops as h, i (i)}
      {#if i > 0}<div class="link {h.state}"></div>{/if}
      <div class="hop {h.state}" title="{h.label}\n{h.sub}">
        <div class="hop-icon">{h.icon}</div>
        <div class="hop-label">{h.label}</div>
        <div class="hop-sub">{h.sub}</div>
      </div>
    {/each}
  </div>

  <!-- 指标 -->
  <div class="tiles">
    <div class="tile">
      <div class="k">延迟</div>
      <div class="v" style:color={latencyColor(ms)}>{ms != null ? ms : "超时"}{#if ms != null}<small>ms</small>{/if}</div>
      <div class="spark"><Sparkline ticks={report?.history ?? []} width={118} height={22} /></div>
    </div>
    <button class="tile click" disabled={!eg} onclick={() => eg && copy(eg.ip, "出口 IP")} title="点击复制">
      <div class="k">出口 {egressAge != null ? `· ${egressAge < 60 ? "刚刚" : `${Math.floor(egressAge / 60)} 分钟前`}` : ""}</div>
      <div class="v sm" title={egressFull(eg)}>{flag(eg?.country_code)} {eg ? egressPlace(eg) : "—"}</div>
      <div class="sub">{eg ? [egressCountry(eg), eg.region].filter((x, i, a) => x && x !== egressPlace(eg) && a.indexOf(x) === i).join(" · ") || " " : " "}</div>
      <div class="mono">{eg?.ip ?? "—"}</div>
    </button>
    <button class="tile click" disabled={!report?.domestic_ip} onclick={() => report?.domestic_ip && copy(report.domestic_ip, "国内出口 IP")} title="点击复制">
      <div class="k">国内出口</div>
      <div class="v sm" style:color={sameEgress ? COLORS.red : eg && report?.domestic_ip ? COLORS.green : "#8e8e93"}>
        {sameEgress ? "与出口相同" : eg && report?.domestic_ip ? "已分流" : "—"}
      </div>
      <div class="sub">{sameEgress ? "国外流量没走代理" : eg && report?.domestic_ip ? "国内外走不同线路" : " "}</div>
      <div class="mono">{report?.domestic_ip ?? "—"}</div>
    </button>
  </div>

  <!-- 节点 -->
  <section class="nodes">
    <div class="nodes-head">
      {#if groups.length > 1}
        <div class="tabs">
          {#each groups as g (g.name)}
            <button class="tab" class:active={g.name === group?.name} onclick={() => (tab = g.name)}>{g.name}</button>
          {/each}
        </div>
      {:else}
        <span class="sec">节点 · {group?.name ?? "—"}</span>
      {/if}
      <button class="mini" disabled={!group || !!busy} onclick={testGroup}>{busy === "测速" ? "测速中…" : "测速"}</button>
    </div>
    <div class="list">
      {#if !group}
        <div class="empty">{report?.source === "none" ? "没找到 mihomo controller（Clash Verge / OpenClash）" : "链路上没有可切换的策略组"}</div>
      {:else}
        {#each options as o (o.name)}
          <button
            class="opt"
            class:current={o.name === group.now}
            class:confirm={confirmName === o.name}
            disabled={!!busy && busy !== "测速"}
            onclick={() => pick(o.name)}
            title={o.name}
          >
            <span class="opt-name">{confirmName === o.name ? "再点一次切换" : o.name}</span>
            {#if o.delay != null}
              <span class="tag" style:color={o.delay < 0 ? COLORS.red : latencyColor(o.delay)}>{o.delay < 0 ? "超时" : o.delay}</span>
            {:else if o.count != null}
              <span class="tag dim">{o.count}</span>
            {/if}
          </button>
        {/each}
      {/if}
    </div>
  </section>

  <!-- 最近变化 -->
  {#if report?.changes.length}
    <div class="changes">
      {#each report.changes.slice(0, 3) as c, i (c.ts)}
        {#if i > 0}<span class="arrow">←</span>{/if}
        <span class="chg" class:old={i > 0}><i style:background={COLORS[c.color]}></i>{hhmm(c.ts)} {c.text}</span>
      {/each}
    </div>
  {/if}

  <footer>
    <button class="btn" disabled={!!busy} onclick={() => run("检测", "check_now")}>立即检测</button>
    <button class="btn" disabled={!!busy} onclick={() => run("出口", "retest_egress")}>重测出口</button>
    <button class="btn" onclick={() => copy(diagnostics(), "诊断信息")}>复制诊断</button>
    {#if report?.panel_url}<button class="btn" onclick={() => run("面板", "open_panel")}>面板</button>{/if}
    <span class="meta" title={report?.controller ?? ""}>
      {sourceLabel}{report?.core_version ? ` ${report.core_version}` : ""} · {sinceSecs}s 前
    </span>
  </footer>
</div>

<style>
  .panel {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 6px 18px 14px;
    font-size: 12px;
    color: #f2f2f7;
  }
  button { all: unset; box-sizing: border-box; cursor: pointer; }
  button:disabled { cursor: default; opacity: 0.45; }

  header { display: flex; align-items: center; gap: 11px; }
  .badge {
    width: 34px;
    height: 34px;
    flex: none;
    border-radius: 11px;
    display: grid;
    place-items: center;
    font-weight: 800;
    font-size: 16px;
    color: var(--c);
    background: color-mix(in srgb, var(--c) 18%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--c) 35%, transparent);
  }
  .head-text { flex: 1; min-width: 0; }
  .title { font-size: 15px; font-weight: 700; color: var(--c); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .hint { color: #98989f; font-size: 11.5px; margin-top: 1px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .head-tools { display: flex; align-items: center; gap: 6px; }
  .mode { font-size: 10.5px; padding: 2px 7px; border-radius: 999px; background: #1c1c1e; color: #c7c7cc; }
  .icon { width: 24px; height: 24px; border-radius: 7px; display: grid; place-items: center; color: #8e8e93; }
  .icon:hover { background: #1c1c1e; color: #f2f2f7; }
  .icon.on { color: #0a84ff; background: rgba(10, 132, 255, 0.15); }

  .path { display: flex; align-items: center; padding: 8px 10px; border-radius: 12px; background: #121214; }
  .hop { width: 82px; flex: none; display: flex; flex-direction: column; align-items: center; gap: 1px; min-width: 0; }
  .hop-icon {
    width: 26px;
    height: 26px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    font-size: 13px;
    background: #1c1c1e;
    box-shadow: inset 0 0 0 1.5px #3a3a3c;
    margin-bottom: 3px;
  }
  .hop.ok .hop-icon { box-shadow: inset 0 0 0 1.5px rgba(48, 209, 88, 0.7); }
  .hop.bad .hop-icon { box-shadow: inset 0 0 0 1.5px rgba(255, 69, 58, 0.85); background: rgba(255, 69, 58, 0.12); }
  .hop-label, .hop-sub { max-width: 100%; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; text-align: center; }
  .hop-label { font-weight: 600; font-size: 11.5px; }
  .hop-sub { color: #8e8e93; font-size: 10px; font-variant-numeric: tabular-nums; }
  .hop.bad .hop-label { color: #ff453a; }
  .link { flex: 1; height: 2px; border-radius: 1px; margin: 0 -10px 30px; background: #3a3a3c; }
  .link.ok { background: linear-gradient(90deg, rgba(48, 209, 88, 0.25), rgba(48, 209, 88, 0.75)); }
  .link.bad { background: repeating-linear-gradient(90deg, #ff453a 0 4px, transparent 4px 7px); }

  .tiles { display: grid; grid-template-columns: 1.15fr 1fr 1fr; gap: 8px; }
  .tile { background: #121214; border-radius: 12px; padding: 8px 10px; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .tile.click:hover:not(:disabled) { background: #1a1a1d; }
  .k { color: #8e8e93; font-size: 10.5px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .v { font-size: 20px; font-weight: 700; font-variant-numeric: tabular-nums; line-height: 1.15; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .v small { font-size: 11px; font-weight: 500; margin-left: 2px; opacity: 0.75; }
  .v.sm { font-size: 14px; line-height: 1.5; }
  .sub { color: #8e8e93; font-size: 10.5px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .mono { font-family: ui-monospace, "SF Mono", Consolas, monospace; font-size: 11px; color: #c7c7cc; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .spark { margin-top: 1px; }

  .nodes { flex: 1; min-height: 0; display: flex; flex-direction: column; gap: 6px; }
  .nodes-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .sec { color: #8e8e93; font-size: 11px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tabs { display: flex; gap: 4px; overflow-x: auto; }
  .tab { font-size: 11px; padding: 3px 9px; border-radius: 999px; color: #98989f; white-space: nowrap; }
  .tab.active { background: #2c2c2e; color: #f2f2f7; }
  .mini { font-size: 11px; padding: 3px 10px; border-radius: 999px; background: #1c1c1e; color: #0a84ff; flex: none; }
  .mini:hover:not(:disabled) { background: #2c2c2e; }
  .list { flex: 1; min-height: 0; overflow-y: auto; display: grid; grid-template-columns: 1fr 1fr; gap: 5px; align-content: start; }
  .list::-webkit-scrollbar { width: 0; }
  .opt {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 9px;
    border-radius: 9px;
    background: #141416;
    min-width: 0;
    transition: background 0.12s;
  }
  .opt:hover:not(:disabled) { background: #1f1f22; }
  .opt.current { background: rgba(10, 132, 255, 0.18); box-shadow: inset 0 0 0 1px rgba(10, 132, 255, 0.55); }
  .opt.confirm { background: rgba(255, 159, 10, 0.18); box-shadow: inset 0 0 0 1px rgba(255, 159, 10, 0.7); color: #ffb340; }
  .opt-name { flex: 1; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tag { font-size: 10.5px; font-variant-numeric: tabular-nums; font-weight: 600; flex: none; }
  .tag.dim { color: #6e6e73; font-weight: 500; }
  .empty { grid-column: 1 / -1; color: #8e8e93; padding: 10px 0; text-align: center; }

  .changes { display: flex; align-items: center; gap: 6px; font-size: 10.5px; color: #c7c7cc; white-space: nowrap; overflow: hidden; }
  .chg { display: inline-flex; align-items: center; gap: 5px; overflow: hidden; text-overflow: ellipsis; }
  .chg.old { color: #6e6e73; }
  .chg i { width: 6px; height: 6px; border-radius: 50%; flex: none; }
  .arrow { color: #48484a; }

  footer { display: flex; align-items: center; gap: 6px; }
  .btn { padding: 5px 10px; border-radius: 8px; background: #1c1c1e; font-size: 11.5px; white-space: nowrap; }
  .btn:hover:not(:disabled) { background: #2c2c2e; }
  .meta { margin-left: auto; color: #6e6e73; font-size: 10.5px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; min-width: 0; }
</style>
