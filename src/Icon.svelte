<script lang="ts">
  // 统一风格的线性图标（16×16，currentColor）。
  let { name, size = 14 }: { name: string; size?: number } = $props();

  const paths: Record<string, string> = {
    laptop: "M3 4.5h10v6.5H3zM1.5 12.5h13",
    router: "M2.5 9h11v3.5h-11zM5 10.75h.01M7.5 10.75h.01M5 9 3.5 4.5M11 9l1.5-4.5",
    shield: "M8 1.8 13 3.6v4c0 3-2.1 5.3-5 6.6-2.9-1.3-5-3.6-5-6.6v-4z",
    off: "M3 3l10 10M8 1.8 13 3.6v4c0 1.1-.3 2.2-.9 3.1M10.6 12.7c-.8.6-1.7 1.1-2.6 1.5-2.9-1.3-5-3.6-5-6.6V3.6",
    node: "M2.5 3h11v4h-11zM2.5 9h11v4h-11zM5 5h.01M5 11h.01",
    globe: "M8 1.8a6.2 6.2 0 1 0 0 12.4A6.2 6.2 0 0 0 8 1.8zM1.8 8h12.4M8 1.8c1.7 1.7 2.5 3.8 2.5 6.2S9.7 12.5 8 14.2C6.3 12.5 5.5 10.4 5.5 8S6.3 3.5 8 1.8z",
    check: "M3.5 8.5l3 3 6-7",
    alert: "M8 4v5M8 11.5h.01",
    cross: "M4.5 4.5l7 7M11.5 4.5l-7 7",
    question: "M6 6.2a2 2 0 1 1 2.8 1.8c-.5.3-.8.7-.8 1.3v.4M8 11.8h.01",
    refresh: "M13 3.5v3h-3M3 12.5v-3h3M12.4 6.5A4.8 4.8 0 0 0 3.8 5M3.6 9.5a4.8 4.8 0 0 0 8.6 1.5",
    pin: "M10.5 1.8l3.7 3.7-1.6.6-2.5 2.5.3 3.2-1.2 1.2-2.6-2.6-3.6 3.6-1-1 3.6-3.6-2.6-2.6 1.2-1.2 3.2.3 2.5-2.5z",
    copy: "M5.5 5.5h7v8h-7zM3.5 10.5v-8h7",
    bolt: "M9 1.8 3.5 9h4L7 14.2 12.5 7h-4z",
    pulse: "M1.5 8h3l1.5-4 3 8 1.5-4h4",
    external: "M9.5 2.5h4v4M13.5 2.5 7.5 8.5M12 9.5v4H2.5V4H6.5",
  };
</script>

<svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  <path d={paths[name] ?? ""} />
</svg>
