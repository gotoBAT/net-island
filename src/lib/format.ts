import type { Color } from "./types";

export const COLORS: Record<Color, string> = {
  green: "#34c759",
  red: "#ff3b30",
  yellow: "#ffcc00",
  blue: "#0a84ff",
  gray: "#8e8e93",
};

const isWindows = navigator.userAgent.includes("Windows");

/** 国家代码转国旗 emoji；Windows 不渲染国旗 emoji，返回空串由调用方改显示代码。 */
export function flag(code?: string | null): string {
  if (!code || code.length !== 2 || isWindows) return "";
  const A = 0x1f1e6;
  return String.fromCodePoint(...[...code.toUpperCase()].map((c) => A + c.charCodeAt(0) - 65));
}

let regionNames: Intl.DisplayNames | null = null;
try {
  regionNames = new Intl.DisplayNames(["zh-CN"], { type: "region" });
} catch {
  regionNames = null;
}

export function countryName(code?: string | null, fallback = ""): string {
  if (!code) return fallback;
  try {
    return regionNames?.of(code.toUpperCase()) ?? fallback;
  } catch {
    return fallback;
  }
}

export function latencyColor(ms: number | null): string {
  if (ms == null) return COLORS.gray;
  if (ms < 300) return COLORS.green;
  if (ms < 800) return COLORS.yellow;
  return "#ff9f0a";
}

export function ago(secs: number): string {
  if (secs < 60) return "刚刚";
  if (secs < 3600) return `${Math.floor(secs / 60)} 分钟前`;
  return `${Math.floor(secs / 3600)} 小时前`;
}

export function clock(ts: number): string {
  const d = new Date(ts);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

/** 刘海两侧空间很窄，用短文案。 */
export function shortText(code: string, fallback: string): string {
  const m: Record<string, string> = {
    router_direct: "可能直连",
    not_via_router: "可能直连",
    tun_direct: "出口直连",
    proxy_down: "代理不通",
    router_unreachable: "路由器连不上",
    offline: "网络不通",
    check_error: "检查出错",
    stale: "无新结果",
  };
  return m[code] ?? fallback;
}
