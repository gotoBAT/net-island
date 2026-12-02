export type Color = "green" | "red" | "yellow" | "blue" | "gray";

export interface Status {
  color: Color;
  code: string;
  text: string;
}

export interface OptionView {
  name: string;
  count: number | null;
}

export interface GroupView {
  name: string;
  kind: string;
  now: string;
  options: OptionView[];
}

export interface Egress {
  ip: string;
  country: string;
  country_code: string;
  region: string;
  city: string;
}

export interface Report {
  status: Status;
  ts: number;
  source: "router" | "local" | "none";
  controller: string | null;
  core_version: string | null;
  gateway: string | null;
  via_router: boolean;
  local_tun: boolean | null;
  foreign_ok: boolean;
  foreign_ms: number | null;
  domestic_ok: boolean;
  egress: Egress | null;
  egress_age_secs: number | null;
  domestic_ip: string | null;
  mode: string | null;
  router_api_ok: boolean;
  chain: string[];
  groups: GroupView[];
  history: Tick[];
  changes: Change[];
  changed: boolean;
  rounds_ok: number;
  rounds_fail: number;
  panel_url: string;
  stale_secs: number;
  stale_text: string;
  interval_secs: number;
}

export interface Tick {
  color: Color;
  ms: number | null;
}

export interface Change {
  ts: number;
  color: Color;
  text: string;
}

export type Mode = "collapsed" | "alert" | "expanded";

export interface Layout {
  platform: "macos" | "windows" | "other";
  mode: Mode;
  pinned: boolean;
  has_notch: boolean;
  notch_width: number;
  bar_height: number;
  wing_left: number;
  wing_right: number;
}
