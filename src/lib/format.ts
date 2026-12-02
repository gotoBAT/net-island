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

export function hhmm(ts: number): string {
  const d = new Date(ts);
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** 每种状态的“下一步该做什么”。 */
export function hint(code: string): string {
  const m: Record<string, string> = {
    ok_router: "流量经 R76S 代理出国，一切正常",
    backup_tun: "未经软路由，本机 TUN 正在接管流量",
    router_direct: "国外流量没走代理：看看 OpenClash 是否在运行、本机是否被加入了绕过名单",
    not_via_router: "网关不是 R76S，本机也没开 TUN：打开 Clash Verge 的 TUN 模式",
    tun_direct: "TUN 开着但国外走了直连：检查规则或模式设置",
    proxy_down: "国外不通、国内正常：节点可能失效了，测速后换一个",
    router_unreachable: "连不上 R76S 上的 mihomo：检查路由器是否在线、controller 地址和密钥",
    offline: "国内外都不通：检查 Wi‑Fi 或网线",
    check_error: "检测本身出错：试试立即检测，或重启小组件",
    loading: "正在检测当前网络状态…",
    stale: "检测停滞：试试立即检测，或重启小组件",
  };
  return m[code] ?? "";
}

export function modeLabel(mode: string | null): string {
  return ({ rule: "规则", global: "全局", direct: "直连" } as Record<string, string>)[mode ?? ""] ?? "";
}

export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    return;
  } catch {
    const ta = document.createElement("textarea");
    ta.value = text;
    document.body.appendChild(ta);
    ta.select();
    document.execCommand("copy");
    ta.remove();
  }
}

const hasCJK = (s: string) => /[\u4e00-\u9fff]/.test(s);

/** 出口所在国家的中文名：数据源已给中文就直接用，否则按国家代码翻译。 */
export function egressCountry(eg: { country: string; country_code: string } | null): string {
  if (!eg) return "";
  if (eg.country && hasCJK(eg.country)) return eg.country;
  return countryName(eg.country_code, eg.country);
}

/** 最具体的地点：城市 > 州/省 > 国家。 */
export function egressPlace(eg: { country: string; country_code: string; region: string; city: string } | null): string {
  if (!eg) return "";
  return eg.city || eg.region || egressCountry(eg);
}

/** 完整地区：“美国 · 加州 · 洛杉矶”（相同的层级去重）。 */
export function egressFull(eg: { country: string; country_code: string; region: string; city: string } | null): string {
  if (!eg) return "";
  const parts = [egressCountry(eg), eg.region, eg.city].filter(Boolean);
  return parts.filter((p, i) => parts.indexOf(p) === i).join(" · ");
}

/** 国家·城市，如“美国·洛杉矶”；没有城市时用州/省，都没有就只显示国家。 */
export function egressShort(eg: { country: string; country_code: string; region: string; city: string } | null): string {
  if (!eg) return "";
  const c = egressCountry(eg);
  const local = eg.city || eg.region;
  return local && local !== c ? `${c}·${local}` : c;
}

type Geo = { country: string; country_code: string; region: string; city: string };

/** 分层地点：主（城市，没有就州/省、国家）+ 次（国家，和主相同时为空）。 */
export function egressParts(eg: Geo | null): { main: string; sub: string } {
  if (!eg) return { main: "", sub: "" };
  const country = egressCountry(eg);
  const main = eg.city || eg.region || country;
  return { main, sub: main === country ? "" : country };
}
