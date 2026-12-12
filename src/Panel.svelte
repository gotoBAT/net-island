<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import Icon from "./Icon.svelte";
  import Sparkline from "./Sparkline.svelte";
  import { COLORS, clock, copyText, egressFull, egressParts, flag, hhmm, hint, latencyColor, modeLabel } from "./lib/format";
  import type { Color, Layout, Report, Status } from "./lib/types";

  let { report, status, now, layout, topInset = 0, onToast }: {
    report: Report | null;
    status: Status;
    now: number;
    layout: Layout;
    /** 面板上方留给刘海 / 菜单栏的高度，测量高度时要算进去。 */
    topInset?: number;
    onToast: (msg: string, ok?: boolean) => void;
  } = $props();

  let busy = $state("");
  let tab = $state<string | null>(null);
  let delays = $state<Record<string, Record<string, number>>>({});
  let confirmName = $state<string | null>(null);
  let confirmTimer: ReturnType<typeof setTimeout> | undefined;
  let root: HTMLDivElement;

  // 按内容高度调整窗口，避免面板里出现大块空白。
  onMount(() => {
    let last = 0;
    const ro = new ResizeObserver(() => {
      const h = Math.ceil(root.getBoundingClientRect().height + topInset);
      if (Math.abs(h - last) >= 2) {
        last = h;
        invoke("set_panel_height", { height: h });
      }
    });
    ro.observe(root);
    return () => ro.disconnect();
  });

  const eg = $derived(report?.egress ?? null);
  const place = $derived(egressParts(eg));
  const placeSub = $derived(
    [place.sub, eg?.region && eg.region !== place.main ? eg.region : ""].filter(Boolean).join(" · "),
  );
  const ms = $derived(status.code === "stale" ? null : (report?.foreign_ms ?? null));
  const sinceSecs = $derived(report ? Math.max(0, Math.floor((now - report.ts) / 1000)) : 0);
  const egressAge = $derived(report?.egress_age_secs != null ? report.egress_age_secs + sinceSecs : null);
  const sameEgress = $derived(!!eg && !!report?.domestic_ip && eg.ip === report.domestic_ip && report.mode !== "global");

  // 延迟统计：平均 / 峰值 / 丢包
  const stats = $derived.by(() => {
    const h = report?.history ?? [];
    if (!h.length) return null;
    const vals = h.map((t) => t.ms).filter((v): v is number => v != null);
    const avg = vals.length ? Math.round(vals.reduce((a, b) => a + b, 0) / vals.length) : null;
    const max = vals.length ? Math.max(...vals) : null;
    const loss = Math.round(((h.length - vals.length) / h.length) * 100);
    return { avg, max, loss, n: h.length };
  });

  const sourceLabel = $derived.by(() => {
    if (!report) return "";
    if (report.source === "router") return (report.controller ?? "").startsWith("lanekeep:") ? "LaneKeep" : "OpenClash";
    if (report.source === "none") return "无 controller";
    const c = report.controller ?? "";
    return c.startsWith("unix:") || c.startsWith("pipe:") ? "Clash Verge" : "本机 mihomo";
  });

  type Hop = { label: string; sub: string; state: "ok" | "bad" | "idle"; icon: string; flag?: string };
  const hops = $derived.by((): Hop[] => {
    const r = report;
    if (!r) return [];
    const local: Hop = { icon: "laptop", label: "本机", sub: r.gateway ?? "无网关", state: r.gateway ? "ok" : "bad" };
    let entry: Hop;
    if (r.via_router) entry = { icon: "router", label: "R76S", sub: r.router_api_ok ? sourceLabel : "API 不通", state: r.router_api_ok ? "ok" : "bad" };
    else if (r.local_tun) entry = { icon: "shield", label: "TUN", sub: sourceLabel, state: "ok" };
    else if (r.source === "local") entry = { icon: "off", label: "TUN 未开", sub: sourceLabel, state: "bad" };
    else entry = { icon: "off", label: "无代理", sub: "直连", state: "bad" };
    const last = r.chain[r.chain.length - 1];
    const node: Hop = {
      icon: "node",
      label: last ?? "—",
      sub: r.chain.length > 1 ? r.chain[r.chain.length - 2] : "节点",
      state: !last ? "idle" : r.foreign_ok ? "ok" : "bad",
    };
    const exit: Hop = {
      icon: "globe",
      flag: flag(eg?.country_code) || undefined,
      label: eg ? place.main : "出口",
      sub: eg ? place.sub || eg.ip : "未知",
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
      onToast(`测速完成：${Object.keys(r).length} 个可用`, true);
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

  function diagnostics(): string {
    const r = report;
    if (!r) return "NetIsland：还没有检测结果";
    const yes = (b: boolean | null) => (b == null ? "未知" : b ? "是" : "否");
    return [
      `NetIsland 诊断 · ${clock(r.ts)}`,
      `状态：${status.text}（${status.color}）`,
      `网关：${r.gateway ?? "—"} · 经 R76S：${yes(r.via_router)} · TUN：${yes(r.local_tun)} · 模式：${r.mode ?? "—"}`,
      `国外：${r.foreign_ok ? `通 ${r.foreign_ms}ms` : "不通"} · 国内：${r.domestic_ok ? "通" : "不通"}`,
      stats ? `延迟（近 ${stats.n} 轮）：均 ${stats.avg ?? "—"}ms · 峰 ${stats.max ?? "—"}ms · 丢包 ${stats.loss}%` : "",
      `出口：${eg ? `${eg.ip} ${egressFull(eg)}` : "—"} · 国内出口：${r.domestic_ip ?? "—"}`,
      `链路：${r.chain.join(" → ") || "—"}`,
      `Controller：${r.controller ?? "—"} · ${r.core_version ?? ""}`,
      `最近变化：${r.changes.map((c) => `${hhmm(c.ts)} ${c.text}`).join(" ← ")}`,
    ]
      .filter(Boolean)
      .join("\n");
  }

  async function copy(text: string, what: string) {
    await copyText(text);
    onToast(`已复制${what}`, true);
  }

  const badgeIcon: Record<Color, string> = { green: "check", blue: "check", yellow: "alert", red: "cross", gray: "question" };
</script>

<div class="panel" bind:this={root} style:--c={COLORS[status.color]}>
  <div class="glow"></div>

  <!-- 状态 -->
  <header>
    <div class="badge"><Icon name={badgeIcon[status.color]} size={17} /></div>
    <div class="head-text">
      <div class="title">{status.text}</div>
      <div class="hint">{hint(status.code)}</div>
    </div>
    <div class="head-tools">
      {#if modeLabel(report?.mode ?? null)}<span class="mode">{modeLabel(report?.mode ?? null)}模式</span>{/if}
      <button class="icon" class:on={layout.pinned} title={layout.pinned ? "取消固定" : "固定面板，不自动收起"} onclick={() => invoke("set_pinned", { pinned: !layout.pinned })}>
        <Icon name="pin" size={13} />
      </button>
    </div>
  </header>

  <!-- 链路 -->
  <div class="card path">
    {#each hops as h, i (i)}
      {#if i > 0}<div class="link {h.state}"><span></span></div>{/if}
      <div class="hop {h.state}" title={`${h.label}\n${h.sub}`}>
        <div class="hop-icon">
          {#if h.flag}<span class="hop-flag">{h.flag}</span>{:else}<Icon name={h.icon} size={14} />{/if}
        </div>
        <div class="hop-label">{h.label}</div>
        <div class="hop-sub">{h.sub}</div>
      </div>
    {/each}
  </div>

  <!-- 指标 -->
  <div class="tiles">
    <div class="card tile">
      <div class="k"><Icon name="pulse" size={11} />延迟</div>
      <div class="lat-row">
        <div class="v" style:color={latencyColor(ms)}>{ms != null ? ms : "超时"}{#if ms != null}<small>ms</small>{/if}</div>
        {#if stats}
          <div class="stats">
            <span>均 <b>{stats.avg ?? "—"}</b></span>
            <span>峰 <b>{stats.max ?? "—"}</b></span>
            <span>丢 <b style:color={stats.loss > 0 ? COLORS.red : undefined}>{stats.loss}%</b></span>
          </div>
        {/if}
      </div>
      <div class="spark"><Sparkline ticks={report?.history ?? []} width={190} height={22} /></div>
    </div>
    <div class="col">
      <button class="card tile click" disabled={!eg} onclick={() => eg && copy(eg.ip, "出口 IP")} title={`${egressFull(eg)}\n点击复制 IP`}>
        <div class="k"><Icon name="globe" size={11} />出口{egressAge != null ? ` · ${egressAge < 60 ? "刚刚" : `${Math.floor(egressAge / 60)} 分钟前`}` : ""}</div>
        <div class="place">
          {#if eg?.country_code}<span class="place-flag">{flag(eg.country_code)}</span>{/if}
          <span class="place-main">{eg ? place.main : "—"}</span>
          {#if placeSub}<span class="place-sub">{placeSub}</span>{/if}
        </div>
        <div class="mono">{eg?.ip ?? "—"}</div>
      </button>
      <button class="card tile click" disabled={!report?.domestic_ip} onclick={() => report?.domestic_ip && copy(report.domestic_ip, "国内出口 IP")} title="点击复制 IP">
        <div class="k">
          国内出口
          <span class="pill" style:color={sameEgress ? COLORS.red : eg && report?.domestic_ip ? COLORS.green : "#8e8e93"}>
            {sameEgress ? "与出口相同" : eg && report?.domestic_ip ? "已分流" : "—"}
          </span>
        </div>
        <div class="mono">{report?.domestic_ip ?? "—"}</div>
      </button>
    </div>
  </div>

  <!-- 节点 -->
  <section>
    <div class="sec-head">
      {#if groups.length > 1}
        <div class="tabs">
          {#each groups as g (g.name)}
            <button class="tab" class:active={g.name === group?.name} onclick={() => (tab = g.name)}>{g.name}</button>
          {/each}
        </div>
      {:else}
        <span class="sec">策略组 · {group?.name ?? "—"}</span>
      {/if}
      <button class="mini" disabled={!group || !!busy} onclick={testGroup}>
        <Icon name="bolt" size={11} />{busy === "测速" ? "测速中…" : "测速"}
      </button>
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
            title={o.name === group.now ? `${o.name}（当前）` : `${o.name}\n点两次切换`}
          >
            {#if o.name === group.now}<span class="tick"><Icon name="check" size={11} /></span>{/if}
            <span class="opt-name">{confirmName === o.name ? "再点一次切换" : o.name}</span>
            {#if o.delay != null}
              <span class="tag" style:color={o.delay < 0 ? COLORS.red : latencyColor(o.delay)}>{o.delay < 0 ? "超时" : o.delay}</span>
            {:else if o.count != null}
              <span class="tag dim">{o.count} 个</span>
            {/if}
          </button>
        {/each}
      {/if}
    </div>
  </section>

  <footer>
    <button class="btn" disabled={!!busy} onclick={() => run("检测", "check_now")} title="立即检测"><Icon name="refresh" size={12} />检测</button>
    <button class="btn" disabled={!!busy} onclick={() => run("出口", "retest_egress")} title="重新查询出口 IP"><Icon name="globe" size={12} />重测出口</button>
    <button class="btn" onclick={() => copy(diagnostics(), "诊断信息")} title="复制诊断信息"><Icon name="copy" size={12} />诊断</button>
    {#if report?.panel_url}<button class="btn" onclick={() => run("面板", "open_panel")}><Icon name="external" size={12} />面板</button>{/if}
    <div class="meta">
      {#if report?.changes.length}
        <span class="last-change" title={report.changes.map((c) => `${hhmm(c.ts)} ${c.text}`).join("\n")}>
          <i style:background={COLORS[report.changes[0].color]}></i>{hhmm(report.changes[0].ts)} 起保持
        </span>
      {/if}
      <span title={report?.controller ?? ""}>{sourceLabel} · {sinceSecs}s 前</span>
    </div>
  </footer>
</div>

<style>
  .panel {
    position: relative;
    flex: none; /* 不被窗口高度压缩，才能量出真实内容高度 */
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 8px 16px 14px;
    font-size: 12px;
    color: #f2f2f7;
    font-variant-numeric: tabular-nums;
  }
  /* 顶部随状态变色的微光 */
  .glow {
    position: absolute;
    inset: -40px 0 auto 0;
    height: 150px;
    background: radial-gradient(60% 100% at 25% 0%, color-mix(in srgb, var(--c) 20%, transparent), transparent 70%);
    pointer-events: none;
  }
  button { all: unset; box-sizing: border-box; cursor: pointer; }
  button:disabled { cursor: default; opacity: 0.45; }
  .card { background: rgba(255, 255, 255, 0.045); border: 1px solid rgba(255, 255, 255, 0.06); border-radius: 12px; }

  header { position: relative; display: flex; align-items: center; gap: 11px; padding: 2px 2px 0; }
  .badge {
    width: 34px;
    height: 34px;
    flex: none;
    border-radius: 11px;
    display: grid;
    place-items: center;
    color: var(--c);
    background: color-mix(in srgb, var(--c) 18%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--c) 40%, transparent);
  }
  .head-text { flex: 1; min-width: 0; }
  .title { font-size: 15px; font-weight: 700; color: var(--c); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .hint { color: #a1a1a6; font-size: 11.5px; margin-top: 2px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .head-tools { display: flex; align-items: center; gap: 4px; }
  .mode { font-size: 10.5px; padding: 2px 8px; border-radius: 999px; background: rgba(255, 255, 255, 0.07); color: #c7c7cc; }
  .icon { width: 26px; height: 26px; border-radius: 8px; display: grid; place-items: center; color: #8e8e93; }
  .icon:hover { background: rgba(255, 255, 255, 0.08); color: #f2f2f7; }
  .icon.on { color: #0a84ff; background: rgba(10, 132, 255, 0.16); }

  /* 链路 */
  .path { display: flex; align-items: flex-start; padding: 10px 8px 8px; }
  .hop { width: 88px; flex: none; display: flex; flex-direction: column; align-items: center; gap: 1px; min-width: 0; }
  .hop-icon {
    width: 30px;
    height: 30px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    color: #c7c7cc;
    background: #1c1c1e;
    box-shadow: inset 0 0 0 1.5px #3a3a3c;
    margin-bottom: 4px;
  }
  .hop-flag { font-size: 15px; line-height: 1; }
  .hop.ok .hop-icon { color: #30d158; box-shadow: inset 0 0 0 1.5px rgba(48, 209, 88, 0.65); background: rgba(48, 209, 88, 0.08); }
  .hop.bad .hop-icon { color: #ff453a; box-shadow: inset 0 0 0 1.5px rgba(255, 69, 58, 0.85); background: rgba(255, 69, 58, 0.12); }
  .hop-label, .hop-sub { max-width: 100%; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; text-align: center; }
  .hop-label { font-weight: 600; font-size: 11.5px; }
  .hop-sub { color: #8e8e93; font-size: 10px; }
  .hop.bad .hop-label { color: #ff453a; }
  .link { flex: 1; height: 30px; display: flex; align-items: center; margin: 0 -14px; }
  .link span { flex: 1; height: 2px; border-radius: 1px; background: #3a3a3c; }
  .link.ok span { background: linear-gradient(90deg, rgba(48, 209, 88, 0.3), rgba(48, 209, 88, 0.8)); }
  .link.bad span { background: repeating-linear-gradient(90deg, #ff453a 0 4px, transparent 4px 7px); }

  /* 指标 */
  .tiles { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  .col { display: flex; flex-direction: column; gap: 8px; min-width: 0; }
  .tile { padding: 8px 11px; min-width: 0; display: flex; flex-direction: column; gap: 3px; }
  .tile.click:hover:not(:disabled) { background: rgba(255, 255, 255, 0.075); }
  .col .tile { flex: 1; }
  .k { display: flex; align-items: center; gap: 4px; color: #8e8e93; font-size: 10.5px; white-space: nowrap; overflow: hidden; }
  .lat-row { display: flex; align-items: flex-end; justify-content: space-between; gap: 6px; }
  .v { font-size: 26px; font-weight: 700; line-height: 1.1; white-space: nowrap; }
  .v small { font-size: 11px; font-weight: 500; margin-left: 2px; opacity: 0.75; }
  .stats { display: flex; flex-direction: column; align-items: flex-end; font-size: 10px; color: #8e8e93; line-height: 1.35; }
  .stats b { color: #d1d1d6; font-weight: 600; }
  .spark { margin-top: 2px; }
  .place { display: flex; align-items: baseline; gap: 6px; min-width: 0; white-space: nowrap; overflow: hidden; }
  .place-flag { font-size: 14px; align-self: center; }
  .place-main { font-size: 15px; font-weight: 700; }
  .place-sub { font-size: 11px; color: #8e8e93; overflow: hidden; text-overflow: ellipsis; }
  .mono { font-family: ui-monospace, "SF Mono", Consolas, monospace; font-size: 11px; color: #aeaeb2; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .pill { margin-left: auto; font-weight: 600; font-size: 10.5px; }

  /* 节点 */
  section { display: flex; flex-direction: column; gap: 7px; }
  .sec-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .sec { color: #8e8e93; font-size: 11px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tabs { display: flex; gap: 4px; overflow-x: auto; }
  .tab { font-size: 11px; padding: 3px 9px; border-radius: 999px; color: #98989f; white-space: nowrap; }
  .tab.active { background: rgba(255, 255, 255, 0.1); color: #f2f2f7; }
  .mini { display: inline-flex; align-items: center; gap: 4px; font-size: 11px; padding: 3px 10px; border-radius: 999px; background: rgba(10, 132, 255, 0.14); color: #4ea3ff; flex: none; }
  .mini:hover:not(:disabled) { background: rgba(10, 132, 255, 0.24); }
  .list { max-height: 174px; overflow-y: auto; display: grid; grid-template-columns: 1fr 1fr; gap: 5px; align-content: start; }
  .list::-webkit-scrollbar { width: 0; }
  .opt {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 32px;
    padding: 0 10px;
    border-radius: 9px;
    background: rgba(255, 255, 255, 0.045);
    min-width: 0;
    transition: background 0.12s, box-shadow 0.12s;
  }
  .opt:hover:not(:disabled) { background: rgba(255, 255, 255, 0.085); }
  .opt.current { background: rgba(10, 132, 255, 0.16); box-shadow: inset 0 0 0 1px rgba(10, 132, 255, 0.6); }
  .opt.confirm { background: rgba(255, 159, 10, 0.16); box-shadow: inset 0 0 0 1px rgba(255, 159, 10, 0.75); color: #ffb340; }
  .tick { color: #4ea3ff; display: grid; place-items: center; flex: none; }
  .opt-name { flex: 1; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tag { font-size: 10.5px; font-weight: 600; flex: none; }
  .tag.dim { color: #6e6e73; font-weight: 500; }
  .empty { grid-column: 1 / -1; color: #8e8e93; padding: 10px 0; text-align: center; }

  footer { display: flex; align-items: center; gap: 6px; padding-top: 2px; }
  .btn { display: inline-flex; align-items: center; gap: 5px; padding: 6px 10px; border-radius: 9px; background: rgba(255, 255, 255, 0.06); font-size: 11.5px; white-space: nowrap; color: #e5e5ea; }
  .btn:hover:not(:disabled) { background: rgba(255, 255, 255, 0.11); }
  .meta { margin-left: auto; display: flex; flex-direction: column; align-items: flex-end; gap: 1px; color: #6e6e73; font-size: 10px; white-space: nowrap; min-width: 0; }
  .last-change { display: inline-flex; align-items: center; gap: 4px; color: #8e8e93; }
  .last-change i { width: 6px; height: 6px; border-radius: 50%; }
</style>
