<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
  import { onMount } from "svelte";
  import Panel from "./Panel.svelte";
  import Sparkline from "./Sparkline.svelte";
  import { COLORS, egressFull, egressParts, flag, hint, latencyColor, shortText } from "./lib/format";
  import type { Layout, Mode, Report, Status } from "./lib/types";

  const isWindows = navigator.userAgent.includes("Windows");

  let report = $state<Report | null>(null);
  let layout = $state<Layout>({
    platform: isWindows ? "windows" : "macos",
    mode: "collapsed",
    pinned: false,
    has_notch: true,
    notch_width: 0,
    bar_height: 32,
    wing_left: 120,
    wing_right: 120,
  });
  let now = $state(Date.now());
  let toast = $state<{ text: string; ok: boolean } | null>(null);
  let flash = $state(false);
  let alertTimer: ReturnType<typeof setTimeout> | undefined;

  // 超过 stale_secs 没有新结果就变灰（后端卡住时不会再发事件，所以在前端判断）。
  const status = $derived.by((): Status => {
    if (!report) return { color: "gray", code: "loading", text: "检测中…" };
    if (now - report.ts > report.stale_secs * 1000) {
      return { color: "gray", code: "stale", text: report.stale_text };
    }
    return report.status;
  });

  const ok = $derived(status.color === "green" || status.color === "blue");
  const eg = $derived(report?.egress ?? null);
  // 收起态：城市大字 + 国家小号灰字。
  const parts = $derived(egressParts(eg));
  const short = $derived(ok ? parts.main || shortText(status.code, status.text) : shortText(status.code, status.text));
  const recent = $derived((report?.history ?? []).slice(-12));
  const ms = $derived(status.code === "stale" ? null : (report?.foreign_ms ?? null));

  // 刘海两侧宽度跟着内容走：取左右两侧内容较宽的一边。
  let leftEl = $state<HTMLElement>();
  let rightEl = $state<HTMLElement>();
  let lastL = 0;
  let lastR = 0;
  $effect(() => {
    if (layout.platform !== "macos" || !leftEl || !rightEl) return;
    const ro = new ResizeObserver(() => {
      if (!leftEl || !rightEl) return;
      const l = Math.ceil(leftEl.scrollWidth + 22);
      const r = Math.ceil(rightEl.scrollWidth + 22);
      if (Math.abs(l - lastL) >= 2 || Math.abs(r - lastR) >= 2) {
        lastL = l;
        lastR = r;
        invoke("set_wing", { left: l, right: r });
      }
    });
    ro.observe(leftEl);
    ro.observe(rightEl);
    return () => ro.disconnect();
  });

  // Windows 胶囊宽度跟着内容走，避免固定太宽遮挡任务栏图标。
  let pillEl = $state<HTMLElement>();
  let lastPillW = 0;
  function syncPillWidth() {
    if (!pillEl) return;
    const kids = Array.from(pillEl.children);
    const contentW = kids.reduce((sum, el) => sum + el.scrollWidth, 0) + Math.max(0, kids.length - 1) * 7;
    const w = Math.ceil(contentW + 26);
    if (Math.abs(w - lastPillW) >= 2) {
      lastPillW = w;
      invoke("set_wing", { left: w, right: 0 });
    }
  }
  $effect(() => {
    if (layout.platform !== "windows" || layout.mode === "expanded" || !pillEl) return;
    // 依赖文本和延迟变化，保证内容变长超过当前窗口宽度时也会重新测量。
    void [short, parts.sub, ms];
    const raf = requestAnimationFrame(syncPillWidth);
    const ro = new ResizeObserver(syncPillWidth);
    ro.observe(pillEl);
    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
    };
  });

  function setMode(mode: Mode) {
    invoke("set_mode", { mode });
  }

  function showToast(text: string, ok = false) {
    toast = { text, ok };
    setTimeout(() => (toast = null), 2600);
  }

  // 状态颜色变化：mac 弹出提醒，Windows 胶囊闪烁。
  function onChanged() {
    flash = true;
    setTimeout(() => (flash = false), 4500);
    if (layout.platform === "macos" && layout.mode === "collapsed") {
      setMode("alert");
      clearTimeout(alertTimer);
      alertTimer = setTimeout(() => {
        if (layout.mode === "alert") setMode("collapsed");
      }, 4500);
    }
  }

  onMount(() => {
    const t = setInterval(() => (now = Date.now()), 1000);
    const unlisten = [
      listen<Report>("report", (e) => {
        report = e.payload;
        if (e.payload.changed) onChanged();
      }),
      // 每块屏一个窗口：只收发给自己的布局事件（全局 listen 会收到所有窗口的）。
      getCurrentWebviewWindow().listen<Layout>("layout", (e) => (layout = e.payload)),
      listen<string>("toast", (e) => showToast(e.payload)),
    ];
    invoke<Report | null>("get_report").then((r) => r && (report = r));
    // 必须等监听注册完再请求布局，否则后端回发的 layout 事件会丢。
    Promise.all(unlisten).then(() => invoke("set_mode", { mode: null }));
    return () => {
      clearInterval(t);
      unlisten.forEach((p) => p.then((f) => f()));
    };
  });
</script>

{#snippet dot(pulse: boolean)}
  <span class="dot" class:pulse style:--c={COLORS[status.color]}></span>
{/snippet}

{#if layout.platform === "macos"}
  <div class="mac {layout.mode}" style:--bar="{layout.bar_height}px" style:--c={COLORS[status.color]}>
    {#if layout.mode === "expanded"}
      <div class="mac-panel">
        <div class="spacer"></div>
        <Panel {report} {status} {now} {layout} topInset={layout.bar_height - 4} onToast={showToast} />
      </div>
    {:else}
      <div
        class="wings"
        style:grid-template-columns={layout.mode === "collapsed" ? `${layout.wing_left}px ${layout.notch_width}px ${layout.wing_right}px` : `1fr ${layout.notch_width}px 1fr`}
      >
        <div class="wing left">
          <div class="measure" bind:this={leftEl}>
            {@render dot(!ok)}
            {#if ok && eg?.country_code}<span class="flag">{flag(eg.country_code)}</span>{/if}
            <span class="short" style:color={ok ? "#f2f2f7" : COLORS[status.color]} title={egressFull(eg)}>{short}{#if ok && parts.sub}<span class="short-sub">{parts.sub}</span>{/if}</span>
          </div>
        </div>
        <div></div>
        <div class="wing right">
          <div class="measure" bind:this={rightEl}>
            {#if recent.length > 1}<Sparkline ticks={recent} width={30} height={14} dots={false} />{/if}
            <span class="ms" style:color={latencyColor(ms)}>{ms != null ? `${ms}` : "—"}<small>ms</small></span>
          </div>
        </div>
      </div>
      {#if layout.mode === "alert"}
        <div class="alert">
          <span class="alert-text" style:color={COLORS[status.color]}>{status.text}</span>
          <span class="alert-hint">{hint(status.code)}</span>
        </div>
      {/if}
    {/if}
  </div>
{:else}
  <div class="win {layout.mode}">
    {#if layout.mode === "expanded"}
      <div class="win-panel">
        <Panel {report} {status} {now} {layout} topInset={2} onToast={showToast} />
      </div>
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div class="win-gap" style:height="{layout.notch_width}px" onclick={() => setMode("collapsed")}></div>
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div class="win-dock" style:height="{layout.bar_height}px" style:padding-right="{layout.wing_right}px" onclick={() => setMode("collapsed")}>
        <button
          class="pill active"
          class:flash
          style:--c={COLORS[status.color]}
          style:width="{layout.wing_left}px"
          onclick={(e) => { e.stopPropagation(); setMode("collapsed"); }}
          title={[status.text, hint(status.code)].filter(Boolean).join("\n")}
        >
          <span class="pill-inner">
            {@render dot(!ok)}
            <span class="pill-text" style:color={ok ? "#f2f2f7" : COLORS[status.color]}>{short}{#if ok && parts.sub}<span class="short-sub">{parts.sub}</span>{/if}</span>
            {#if ms != null}<span class="pill-ms" style:color={latencyColor(ms)}>{ms}<small>ms</small></span>{/if}
          </span>
        </button>
      </div>
    {:else}
      <button
        class="pill"
        class:flash
        style:--c={COLORS[status.color]}
        onclick={() => setMode("expanded")}
        title={[status.text, hint(status.code)].filter(Boolean).join("\n")}
      >
        <span class="pill-inner" bind:this={pillEl}>
          {@render dot(!ok)}
          <span class="pill-text" style:color={ok ? "#f2f2f7" : COLORS[status.color]}>{short}{#if ok && parts.sub}<span class="short-sub">{parts.sub}</span>{/if}</span>
          {#if ms != null}<span class="pill-ms" style:color={latencyColor(ms)}>{ms}<small>ms</small></span>{/if}
        </span>
      </button>
    {/if}
  </div>
{/if}

{#if toast}<div class="toast" class:ok={toast.ok} style:bottom={layout.platform === "windows" && layout.mode === "expanded" ? `${layout.bar_height + layout.notch_width + 12}px` : undefined}>{toast.text}</div>{/if}

<style>
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex: none;
    background: var(--c);
    box-shadow: 0 0 0 2.5px color-mix(in srgb, var(--c) 28%, transparent);
  }
  .dot.pulse { animation: pulse 1.6s ease-in-out infinite; }
  @keyframes pulse {
    0%, 100% { box-shadow: 0 0 0 2px color-mix(in srgb, var(--c) 35%, transparent); }
    50% { box-shadow: 0 0 0 5px color-mix(in srgb, var(--c) 0%, transparent); }
  }

  /* ---------- macOS 刘海 ---------- */
  .mac {
    height: 100vh;
    width: 100vw;
    background: #000;
    border-radius: 0 0 14px 14px;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }
  .mac.alert { border-radius: 0 0 22px 22px; animation: grow 0.28s cubic-bezier(0.2, 0.9, 0.3, 1.15); }
  .mac.expanded { border-radius: 0 0 28px 28px; animation: grow 0.28s cubic-bezier(0.2, 0.9, 0.3, 1.1); }
  @keyframes grow {
    from { clip-path: inset(0 12% 40% 12% round 0 0 28px 28px); opacity: 0.4; }
    to { clip-path: inset(0 0 0 0 round 0 0 28px 28px); opacity: 1; }
  }
  .mac-panel { height: 100%; display: flex; flex-direction: column; }
  .spacer { height: calc(var(--bar) - 4px); flex: none; }
  .wings { display: grid; height: var(--bar); flex: none; align-items: center; }
  .wing { display: flex; align-items: center; gap: 7px; padding: 0 11px; white-space: nowrap; overflow: hidden; font-size: 13px; font-weight: 600; }
  .wing.right { justify-content: flex-end; }
  .measure { display: flex; align-items: center; gap: 7px; width: max-content; flex: none; }
  .wing.right .measure { gap: 7px; }
  .flag { font-size: 14px; }
  .short { overflow: hidden; text-overflow: ellipsis; letter-spacing: 0.2px; }
  .short-sub { margin-left: 5px; font-size: 11px; font-weight: 500; color: #8e8e93; }
  .ms { font-variant-numeric: tabular-nums; font-weight: 650; }
  .ms small { font-size: 10px; margin-left: 2px; opacity: 0.75; font-weight: 500; }
  .alert {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    padding: 0 18px 6px;
    text-align: center;
    animation: fade 0.35s ease 0.08s both;
  }
  .alert-text { font-size: 14px; font-weight: 700; }
  .alert-hint { font-size: 11px; color: #98989f; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 100%; }
  @keyframes fade { from { opacity: 0; transform: translateY(-4px); } to { opacity: 1; transform: none; } }

  /* ---------- Windows 任务栏 ---------- */
  .win { height: 100vh; width: 100vw; display: flex; flex-direction: column; justify-content: flex-end; }
  .win-gap { width: 100%; flex: none; }
  .win-dock { width: 100%; flex: none; display: flex; justify-content: flex-end; box-sizing: border-box; }
  .pill {
    all: unset;
    box-sizing: border-box;
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0 11px;
    border-radius: 999px;
    background: rgba(28, 28, 30, 0.9);
    border: 1px solid rgba(255, 255, 255, 0.09);
    font-size: 12.5px;
    font-weight: 600;
    cursor: pointer;
    overflow: hidden;
    transition: background 0.15s, border-color 0.3s;
  }
  .pill:hover { background: rgba(44, 44, 46, 0.95); }
  .pill.active { background: rgba(44, 44, 46, 0.96); border-color: rgba(255, 255, 255, 0.22); }
  .pill.flash { animation: flashb 0.9s ease-in-out 5; }
  @keyframes flashb { 50% { border-color: var(--c); box-shadow: inset 0 0 0 1px var(--c); } }
  .pill-inner { display: inline-flex; align-items: center; gap: 7px; width: max-content; max-width: 100%; min-width: 0; }
  .pill-text { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .pill-ms { font-variant-numeric: tabular-nums; font-weight: 650; font-size: 12px; flex: none; }
  .pill-ms small { font-size: 10px; margin-left: 1px; opacity: 0.75; font-weight: 500; }
  .win-panel {
    width: 100%;
    flex: 1;
    min-height: 0;
    background: #0b0b0c;
    border-radius: 18px;
    border: 1px solid rgba(255, 255, 255, 0.1);
    box-sizing: border-box;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    animation: fade 0.2s ease;
  }

  .toast {
    position: fixed;
    left: 50%;
    bottom: 12px;
    transform: translateX(-50%);
    background: rgba(255, 69, 58, 0.95);
    color: #fff;
    font-size: 12px;
    padding: 6px 12px;
    border-radius: 999px;
    max-width: 88%;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    animation: fade 0.2s ease;
    z-index: 50;
  }
  .toast.ok { background: rgba(48, 209, 88, 0.95); color: #04210d; }
</style>
