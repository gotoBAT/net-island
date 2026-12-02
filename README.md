# NetIsland

桌面网络状态小组件：一眼看出现在网络走的是 R76S 软路由代理、本机备用 TUN，还是意外直连了。

- **macOS**：**每块屏幕都显示**。有刘海的屏贴在刘海两侧；外接显示器等没刘海的屏放在菜单栏正中。鼠标移上去会向下展开详情，插拔显示器时自动增减。可以用配置 `display` 改成 `"notch"`（只在刘海屏）或 `"main"`（只在主屏）。
- **菜单栏文字**：状态圆点旁显示“美国 189ms”，异常时显示“代理不通”等。可以用配置 `tray_text: false` 关掉。
- **Windows**：任务栏托盘左边的小胶囊，点一下展开详情，点别处就收起。
- **状态变化提醒**：状态颜色一变，mac 刘海会向下弹出 4 秒提醒（附下一步建议），Windows 胶囊边框会闪烁。
- **展开面板**：
  - 状态和下一步建议；
  - 链路图（本机 → R76S/TUN → 节点 → 出口），断的那段标红；
  - 延迟走势、出口 IP 和国内出口 IP（点击复制，两者相同时标红）；
  - 节点列表：一键测速、按延迟排序；切换节点要**连点两次确认**，避免误切；
  - 最近的状态变化、复制诊断信息、📌 固定面板不收起。
- 两个平台都有托盘/菜单栏图标，圆点颜色和状态一致。右键菜单里有：立即检测、重测出口、打开配置文件、重新加载配置、开机自启、退出。

## 状态

| 颜色 | 文案 | 含义 |
|---|---|---|
| 绿 | `{组名} · 代理正常` | 经 R76S，代理正常，国外出口和国内出口不同 |
| 红 | 可能直连 / 入口不通 · 看面板 | 经 R76S，但国外流量走了直连，或者国内外都不通 |
| 红 | 没经 R76S · 可能直连 | 网关不是 R76S，本机也没开 TUN |
| 红 | TUN 已开 · 但出口是直连 | 本机开了 TUN，但国外流量的出口就是本地 IP |
| 蓝 | 备用 TUN · 代理正常 | 不经 R76S，用本机 Clash Verge / v2rayN(mihomo) 的 TUN |
| 黄 | 代理不通 | 国外不通，国内通（按规则直连的国内网站可能还能用） |
| 灰 | 路由器连不上 / 检查出错 / 网络不通 / 超过 45 秒没有新结果 | — |

## 每轮检测做什么（默认每 10 秒一轮，全部是只读操作）

1. 读物理网卡的默认网关，和 `router_ip` 比较，判断是否经过 R76S。
2. 连接 mihomo controller，读取版本、TUN 开关和策略组链路。
   - 经 R76S 时连 `router_controller`。
   - 否则自动找本机 Clash Verge：mac 上是服务模式的 socket `/var/run/clash-verge-service/users/<uid>/verge-mihomo.sock`，Windows 上是命名管道 `\\.\pipe\verge-mihomo`；也会读 Verge 配置里的 HTTP controller。
3. 不走代理、直接按系统路由访问 `generate_204`（国外）和百度（国内），得到连通性和延迟。
4. 每 5 分钟查一次出口 IP，节点变化时或点“重测出口”时也会重查：同时查国外视角的出口（ip.sb）和国内视角的出口（ipw.cn）。两者相同，就说明国外流量其实走了直连。

只有在面板上**点策略组按钮或节点**时，才会调用 `PUT /proxies/{group}` 切换节点。

## 配置

第一次运行会自动生成 `config.json`，从托盘菜单“打开配置文件…”打开，改完点“重新加载配置”。

- macOS：`~/Library/Application Support/dev.netisland.widget/config.json`
- Windows：`%APPDATA%\dev.netisland.widget\config.json`

R76S 装好后，一般改这几项就够了：

```json
{
  "router_ip": "192.168.1.1",
  "router_controller": { "kind": "http", "address": "http://192.168.1.1:9090", "secret": "OpenClash 里的密钥" },
  "entry_group": "电脑组",
  "panel_url": "http://192.168.1.1:9090/ui/"
}
```

其他配置项：`interval_secs`、`stale_secs`、`egress_refresh_secs`、`foreign_probe`、`domestic_probe`、`notch_wing`（刘海两侧露出的宽度）、`labels`（所有文案）。`local_controller` 默认是 `{"kind":"auto"}`；也可以手动填 `http` / `unix` / `pipe`，比如接 v2rayN 的 mihomo 内核。

## 开发

预览状态变化提醒：`NETISLAND_DEMO_ALERT=1` 启动，第 2 轮会假装状态变化（不影响网络）。

```bash
npm install
npm run tauri dev                          # 开发运行
cargo test --manifest-path src-tauri/Cargo.toml
npm run tauri build                        # 打包当前平台
```

Windows 安装包用 GitHub Actions 构建（`.github/workflows/build.yml`，手动触发或推 `v*` tag 触发），产物是 `.msi` / `.exe`。

## 已知限制

- macOS 没有原生“灵动岛”API，这里用的是置顶的黑色窗口盖在刘海上。全屏应用里也会显示。
- Windows 不显示国旗 emoji，所以出口国家会显示成两位代码（如 `JP`）。
- Windows 11 的任务栏没有开放的嵌入接口，胶囊是一个置顶小窗口，每 2 秒重新置顶一次。

## License

MIT
