<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import Panel from "./Panel.svelte";
  import { COLORS, countryName, flag, latencyColor, shortText } from "./lib/format";
  import type { Layout, Report, Status } from "./lib/types";

  const isWindows = navigator.userAgent.includes("Windows");

  let report = $state<Report | null>(null);
  let layout = $state<Layout>({
    platform: isWindows ? "windows" : "macos",
    expanded: false,
    has_notch: true,
    notch_width: 0,
    bar_height: 32,
  });
  let now = $state(Date.now());
  let toast = $state("");

  // 超过 stale_secs 没有新结果就变灰（后端卡住时不会再发事件，所以在前端判断）。
  const status = $derived.by((): Status => {
    if (!report) return { color: "gray", code: "stale", text: "检测中…" };
    if (now - report.ts > report.stale_secs * 1000) {
      return { color: "gray", code: "stale", text: report.stale_text };
    }
    return report.status;
  });

  const ok = $derived(status.color === "green" || status.color === "blue");
  const eg = $derived(report?.egress ?? null);
  const country = $derived(countryName(eg?.country_code, eg?.country ?? ""));
  const short = $derived(ok ? country || shortText(status.code, status.text) : shortText(status.code, status.text));

  function showToast(msg: string) {
    toast = msg;
    setTimeout(() => (toast = ""), 3000);
  }

  onMount(() => {
    const t = setInterval(() => (now = Date.now()), 1000);
    const unlisten = [
      listen<Report>("report", (e) => (report = e.payload)),
      listen<Layout>("layout", (e) => (layout = e.payload)),
      listen<string>("toast", (e) => showToast(e.payload)),
    ];
    invoke<Report | null>("get_report").then((r) => r && (report = r));
    // 让后端按当前状态再算一次布局并发事件。
    invoke("set_expanded", { expanded: false });
    return () => {
      clearInterval(t);
      unlisten.forEach((p) => p.then((f) => f()));
    };
  });

  function toggle() {
    if (layout.platform === "windows") invoke("set_expanded", { expanded: !layout.expanded });
  }
</script>

{#if layout.platform === "macos"}
  <div class="mac" class:expanded={layout.expanded} style:--bar="{layout.bar_height}px">
    {#if layout.expanded}
      <div class="mac-panel">
        <div class="spacer"></div>
        <Panel {report} {status} {now} onError={showToast} />
      </div>
    {:else}
      <div class="wings" style:grid-template-columns="1fr {layout.notch_width}px 1fr">
        <div class="wing left">
          <span class="dot" style:background={COLORS[status.color]}></span>
          {#if ok && eg?.country_code}<span class="flag">{flag(eg.country_code)}</span>{/if}
          <span class="short" style:color={ok ? "#f2f2f7" : COLORS[status.color]}>{short}</span>
        </div>
        <div></div>
        <div class="wing right">
          {#if report?.foreign_ms != null && status.code !== "stale"}
            <span class="ms" style:color={latencyColor(report.foreign_ms)}>{report.foreign_ms} ms</span>
          {:else}
            <span class="ms" style:color={COLORS.gray}>—</span>
          {/if}
        </div>
      </div>
    {/if}
  </div>
{:else}
  <div class="win" class:expanded={layout.expanded}>
    {#if layout.expanded}
      <div class="win-panel">
        <Panel {report} {status} {now} onError={showToast} />
      </div>
    {:else}
      <button class="pill" onclick={toggle} title={status.text}>
        <span class="dot" style:background={COLORS[status.color]}></span>
        <span class="pill-text">{status.text}</span>
      </button>
    {/if}
  </div>
{/if}

{#if toast}<div class="toast">{toast}</div>{/if}

<style>
  .mac {
    height: 100vh;
    width: 100vw;
    background: #000;
    border-radius: 0 0 12px 12px;
    overflow: hidden;
  }
  .mac.expanded {
    border-radius: 0 0 26px 26px;
    animation: drop 0.22s cubic-bezier(0.2, 0.9, 0.3, 1.2);
  }
  @keyframes drop {
    from { transform: scaleY(0.6); transform-origin: top; opacity: 0.6; }
    to { transform: scaleY(1); opacity: 1; }
  }
  .mac-panel { height: 100%; display: flex; flex-direction: column; }
  .spacer { height: calc(var(--bar) - 6px); flex: none; }
  .wings { display: grid; height: 100%; align-items: center; }
  .wing { display: flex; align-items: center; gap: 6px; padding: 0 12px; white-space: nowrap; overflow: hidden; font-size: 13px; font-weight: 600; }
  .wing.right { justify-content: flex-end; }
  .dot { width: 9px; height: 9px; border-radius: 50%; flex: none; box-shadow: 0 0 6px currentColor; }
  .flag { font-size: 14px; }
  .short { overflow: hidden; text-overflow: ellipsis; }
  .ms { font-variant-numeric: tabular-nums; }

  .win { height: 100vh; width: 100vw; display: flex; align-items: flex-end; }
  .pill {
    all: unset;
    box-sizing: border-box;
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 12px;
    border-radius: 999px;
    background: rgba(32, 32, 32, 0.88);
    border: 1px solid rgba(255, 255, 255, 0.08);
    font-size: 12.5px;
    cursor: pointer;
  }
  .pill:hover { background: rgba(48, 48, 48, 0.92); }
  .pill-text { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .win-panel {
    width: 100%;
    height: 100%;
    background: #000;
    border-radius: 16px;
    border: 1px solid rgba(255, 255, 255, 0.1);
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
  }
  .toast {
    position: fixed;
    left: 50%;
    bottom: 10px;
    transform: translateX(-50%);
    background: rgba(255, 59, 48, 0.95);
    color: #fff;
    font-size: 12px;
    padding: 5px 10px;
    border-radius: 8px;
    max-width: 90%;
  }
</style>
