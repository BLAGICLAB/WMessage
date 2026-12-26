# 局域网协作实施方案：加密聊天/传文件 + 任务发布领取结算（2026-12-22）

> 状态：**方案，未实施**。代码现状按 2026-12-22 工作区（v0.6.5）核对；结论依据见调研文档 [LAN-COLLAB-RESEARCH-2026-12-22.md](./LAN-COLLAB-RESEARCH-2026-12-22.md)。
> 一句话：新开一个**默认关闭**的「局域网」模块——传输层用「公钥即身份」的 QUIC（iroh，不连任何外网服务），发现层用 mDNS（mdns-sd）；聊天与文件走点对点直投 + 发件箱补发；任务平台是「属主写的签名事件日志」做无主机复制；金币/银币是两个互不换算奖池的虚拟积分——一张任务挂一种币、发布人验收结算、年终按团队绩效总盘分别折算单价发奖金；**不放宽任何现有安全闸，不提供任何远端执行面**。
> 修订：2026-12-22 用户拍板 D-5（签名事件日志）与 D-6（两池虚拟积分、年终折算）；§4.6、§4.7 及相关清单随之改写——取消铸币与托管，新增年终结算，D-7 作废，新增 D-15～D-17。

术语约定（首次出现给中文解释，后文只用缩写）：

- **QUIC**（Quick UDP Internet Connections）：基于 UDP 的传输协议，内建 TLS 1.3 加密与多路复用。
- **公钥即身份**：每台设备一对密钥，公钥本身就是连接时的身份凭据，连接双方在握手阶段互相认证。
- **ALPN**（Application-Layer Protocol Negotiation）：握手时交换的协议标识，用来在同一条连接上区分聊天/文件/同步。
- **mDNS / DNS-SD**（多播 DNS / 基于 DNS 的服务发现）：局域网内不依赖服务器互相发现的广播协议。
- **HLC**（Hybrid Logical Clock，混合逻辑时钟）：物理时间 + 逻辑计数的排序戳，用来给全局事件定全序。
- **奖池**：本方案里指金币池与银币池两个独立的记账池。币只是虚拟积分，平时只累计；年终各自按团队绩效总盘折算成钱，两池之间没有换算。
- **单价**：年终结算时算出的「1 币 = 多少钱」= 该币当年总盘 ÷ 当年该币结算总量。
- **属主写**：每类记录只有一个有权签名的人，其他人只能读——用签名代替「选主」。
- **物化视图**：由事件日志折叠出来、随时可删可重建的表。
- **MotW**（Mark of the Web）：Windows 给「来自互联网」的文件打的标记，会让 Office 走受保护视图。

---

## 1. 目标与非目标

### 1.1 目标

- **G1 局域网聊天与传文件**：同一个局域网里的两台 wmessage 之间互发文字与文件；全程加密、不出局域网、无服务器、无账号。
- **G2 团队群**：创建团队、邀请、加入、移除成员；团队群聊；每个平台任务自带一条讨论流。
- **G3 任务平台**：发布（带金币或银币奖励——两个独立奖池的虚拟积分，成果产出型任务挂金币、事务性任务挂银币）→ 别人领取进本人任务池 → 完成后把任务卡快照 + 附件提交回平台 → 发布人验收结算；全程留痕，发布人与领取人逐条可查。
- **G4 平台无主机**：不依赖某一台机器常开；任意两台在线即可同步，离线成员上线后自动补齐。
- **G5 守住单机安全基线**：默认关闭；不放宽 API 回环红线、受管服务端口闸、机器人出网闸；不对对端开放任何执行面或文件读取面。
- **G6 年终折算**：金币、银币按年度分别累计；年终由创建者录入两个奖池的绩效总盘，系统算出各自的单价与各人奖金，签发一份人人可验算的年终结算单。

### 1.2 非目标（本期不做）

- 公网/跨网段穿透、中继服务器、NAT 打洞；账号体系与云端；移动端。
- 音视频通话、远程桌面、远程执行命令、浏览或拉取对方文件系统（与单机版加固方案「不做远端控制本应用」保持一致，见 §3.3）。
- 真实支付通道、法币兑换、区块链/智能合约；金币与银币不互兑、不预铸、不托管（币只是积分）；年终只生成结算单，奖金由团队线下发放。
- 与 LocalSend / IP Messenger / 飞鸽传书等既有协议互通。
- 消息与附件的静态加密（数据库落盘加密）。
- 大群优化（>50 人）、gossip 广播网、CRDT 协同编辑。
- 机器人自动发布/自动领取/自动结算（见 §12 D-13，留作后续评估）。
- 多人比稿（一张任务多人领取，`slots > 1`）——见 §12 D-9。

---

## 2. 现状约束（代码事实，设计必须遵守）

| 约束 | 位置/事实 | 对方案的影响 |
|---|---|---|
| 产品定位 | `SPEC.md:36`：单机个人 AI 任务助手，无账号体系，多人协作 = 任务 JSON 导出汇总导入 | 身份不建账号，用设备密钥 + 既有 `personId`；LAN 同步取代的是手工导出/导入这一步 |
| API 回环红线 | `api_server.rs:224-226`：「安全红线：只绑回环地址，绝不 0.0.0.0」；`API_PORT = 4763`（`api.rs:23`）；栈是 vendored `tiny_http`，无 TLS | 局域网监听必须是**新模块新端口**，不动 API 服务；4763 进不了 LAN 模块 |
| 受管服务端口闸 | `bot/services/gate.rs:17-53`：L1 非 loopback 监听即违规、L2 保留端口、L3 特权端口；保留端口集合 `static_reserved_ports()`（`gate.rs:163`） | LAN 默认端口登记进 `static_reserved_ports()`，防止机器人起的本地服务抢占；L1 闸本身不改 |
| 机器人出网闸 | `bot/mcp/config.rs:342-393` `http_parsed_is_public`：内网、链路本地、组播、`.local` 一律拦；`bot_web/destination.rs:193` `check_destination` 白名单 | **不改**。机器人（http_request / MCP / fetch_url）继续连不了内网地址——LAN 对端不能成为机器人的 SSRF（服务器端请求伪造）跳板；LAN 模块也不向任何工具暴露 |
| CSP | `tauri.conf.json`：`connect-src ipc: http://ipc.localhost`；`tests-audit/audit_csp_config.py` 锁定 | WebView 连不到对端；所有对端 I/O 必须在 Rust 侧，前端只走 invoke / listen |
| 无现成网络面 | 全仓非测试代码只有 `lib.rs:731` 一处 `TcpStream::connect` 探活；没有任何 UDP 套接字、组播、TLS 服务端 | 发现层与传输层都是从零接 |
| 可复用的密码学构建块 | `Cargo.lock`：rustls 0.23.43、quinn 0.11.11、ring 0.17.14、aws-lc-rs 1.18.0 已在依赖树（`reqwest` 的 HTTP/3 客户端带入）；`target/x86_64-pc-windows-gnu/release/deps/` 下有 `libring-*.rlib` 与 `libaws_lc_sys-*.rlib` | rustls/quinn/ring 已随 v0.6.5 的 Windows gnu 包验证可编译；新传输层若基于它们，不引入新的原生工具链 |
| Windows 交叉构建 | `scripts/stage-windows-bundle.sh:37-45`：`cargo check --target x86_64-pc-windows-gnu` + `tauri build --target x86_64-pc-windows-gnu --bundles nsis` | 新依赖必须纯 Rust 或已证可 gnu 交叉编译；Phase 0 先验 |
| 密钥纪律 | `bot/config/keyring.rs`：`KeySlot` 枚举 + 服务名 `KEYRING_SERVICE`；macOS 上钥匙串 I/O 必须走 `*_off_main`（`:598-652`，否则弹窗阻塞主线程白屏）；Linux 无 dbus 时 0600 明文降级 | 身份私钥进系统钥匙串，沿用同一套离主线程包装与降级口径 |
| 数据层 | SQLite WAL 单写者（`DB_WRITE_LOCK`）；schema 演进包进 `open_db` 单事务；`TauriStore` 在 tokio 运行时线程上 `block_on` 会 panic（`api.rs:118-141`） | 新表进同一事务；LAN 的 tokio 任务写库必须走 `spawn_blocking`，不能直接 `block_on` |
| 任务数据模型 | `db/tasks.rs:43-68` 25 列；`files` 是本机绝对路径引用（`TaskFile { path, is_dir }`，`MAX_TASK_FILES = 10`）；`owner_id` NULL = 本人；`expected_updated_at` 乐观并发 | 「任务卡 + 绑定附件」有现成结构，但文件本体从不跨机传输——附件传输必须新建；**不改 `tasks` 表结构**（见 §4.6.5） |
| 成员注册表 | `db/people.rs`：`people(id, name, avatar, is_self, updated_at)`；本人 `personId` 由 `profile::ensure_person_id` 生成（`profile.rs:211-235`）；头像只传预设 ID（`AVATAR_IDS`，`profile.rs:16`） | 对端成员直接落 `people` 表，任务归属与头像渲染零改动 |
| 导出/导入信封 v2 | `db/tasks_transfer.rs:103-111` `{version:2, exportedAt, profile, people, tasks}`；`check_export_path`（`:35`）；`MAX_IMPORT_BYTES = 64MB`（`:291`） | 提交快照沿用同款 camelCase 结构与「版本不符拒收」先例 |
| 通知中心 | `notifications.rs`：`kind` 列 + `payload` JSON + `status`；`insert_service_alert` 幂等；`task_question` 已是「待处理决策」先例 | 配对请求、文件请求、入队申请、待验收都是「待处理决策」行，复用通知中心 |
| 事件命名 | 前端事件 kebab-case（`tasks-changed` 等），经 `useTauriListen`（`src/lib/useTauriListen.ts`）；审计事件 dotted（`audit_event!` 宏，`audit.rs:702-716`），白名单在 `docs/acceptance/event-names.md` | LAN 事件两套命名各归各位；新审计事件名落地时进白名单 |
| 文件落盘口径 | `sanitize_save_name`（`bot/tools/http.rs:26-45`）；`atomic_write` 系列（`db/paths.rs`）；Windows 剥 MotW：`platform/zone_id.rs:57` | 收件文件名清洗沿用并**加强**；MotW 方向**相反**（见 §4.5） |
| 前端页面模式 | 导航 `RailView` 11 键（`src/App.tsx:65-76`）；带 tab 的页面样板是定时页 `SchedulePage`；毛玻璃浮窗样板 `TaskEditorOverlay` | 新增一个导航键「局域网」+ 四个 tab，不新增第二种页面范式 |
| 文档/门禁 | 改 SPEC 功能条目须同步验收矩阵与卡（`audit_acceptance_matrix.py`）；模块树与行数列受 `audit_module_map.py` 对拍；文件 ≤1500 行 | 落地清单见 §14 |

---

## 3. 与既有安全边界的关系（新开闸口声明）

这一节回答「单机版产品为什么要开局域网面、开了以后旧红线还算不算数」。

### 3.1 新开，不放宽

| 既有边界 | 本方案的处理 |
|---|---|
| API 服务只绑 127.0.0.1 | 不动。LAN 模块独立端口、独立开关、独立审计前缀 |
| 受管服务 L1「非 loopback 即违规」 | 不动。LAN 端口登记为保留端口，机器人起的服务仍然不许碰 |
| 机器人出网闸拦内网地址 | 不动。机器人工具连不了内网；LAN 模块不是工具，模型调不到 |
| run_python 断网沙箱 | 不动 |
| CSP `connect-src` | 不动。不新增任何 `http:` 来源 |

### 3.2 LAN 模块自己的闸

- **默认关闭**：开关落 `runtime/flags/lan-enabled.flag`（0600，口径同 `services-expose-net.flag`，`bot/services.rs:343-350`）。
- **首次开启二次确认**：对话框写明后果（「同一局域网里的设备可以发现本机并请求连接；文件须经你确认才接收」），交互照 `useSettingsToggles.ts:160-184` 的非 loopback 暴露开关先例；审计 `lan.enable_toggle`。
- **局域网硬约束写在代码里**：拨号目标与准入时的远端地址必须是私有/链路本地/回环地址（判定口径复用 `bot/mcp/config.rs:411` 的保留地址表，取其补集）；非私网地址直接拒并审计。「不出局域网」不是文案，是判定。
- **准入白名单**：握手后只放行「已配对联系人 ∪ 同团队成员」，其余拒绝并审计 `lan.conn_rejected`。
- **入站可触发的效果是封闭清单**（见 §3.3），清单之外一律没有对应代码路径。

### 3.3 与「不做远端控制本应用」的关系

`docs/SINGLE-BOX-HARDENING-PLAN-2026-12-10.md:21` 把「从别的设备或远端控制本应用」列为非目标。本方案遵守它，办法是把对端能触发的事限定成下面这张表：

| 对端可以触发 | 对端不能触发 |
|---|---|
| 往收件箱写一条消息（落库 + 通知） | 创建、修改、删除我的任何任务卡（领取、提交都是我自己的点击） |
| 请求发文件（我确认后才落盘） | 读取我磁盘上的任何文件（传输是**推送模型**：只有我主动发的东西才出门，没有「列出/拉取」接口） |
| 送来团队日志事件（验签通过后进我的日志表、重算看板视图） | 调用命令、执行脚本、操控界面、触发机器人 |
| 送来回执（已送达/已读） | 让我的设备主动连往非私网地址 |
| 申请配对 / 申请入队（等我批准） | 获取我的姓名头像（资料只在双向认证后的 `hello` 帧里交换，广播里没有） |

一句话：对端进来的只有「数据」，出去的只有「我授权的数据」。落地时需在单机版加固方案的「不做」条目旁加一句限定（「不含局域网消息与平台同步，见本方案 §3.3」），避免两份文档读起来打架。

---

## 4. 总体架构

```
┌───────────────────────── 前端（React） ─────────────────────────┐
│ LanPage：消息 / 团队 / 任务广场 / 传输 四 tab（导航新增一项）      │
│ SettingsPage › LanSection：开关、身份卡、可信设备、目录与限额、诊断 │
│ TaskEditorOverlay「发布到团队」入口；任务池条目「团队/待验收」徽标 │
└──────────────┬──────────────────────────────▲───────────────────┘
     invoke 命令 │                      listen("lan-*")
                ▼                              │
┌───────────────────────── 后端（Rust） ───────┴───────────────────┐
│ lan/mod.rs        LanService：生命周期（启停/退出排空）、事件发射   │
│ lan/config.rs     LanConfig + 标志文件 + 开关审计                 │
│ lan/identity.rs   身份密钥（钥匙串）、身份卡签发与验证             │
│ lan/transport.rs  iroh Endpoint 装配、准入钩子、地址簿、拨号策略   │
│ lan/discovery.rs  mDNS 注册/浏览（mdns-sd），TXT 编解码           │
│ lan/pairing.rs    联系人配对状态机、信任等级                      │
│ lan/chat.rs       消息、发件箱、回执                              │
│ lan/file.rs       文件请求/确认/推流/收流/校验/落盘/MotW           │
│ lan/team.rs       团队、成员证签发/验证/吊销                       │
│ lan/board/        任务平台：event / hlc / log / sync / fold /     │
│                   task_state / claim / coin                      │
│ lan/db.rs         新表 DDL 与读写内核（进 open_db 单事务）         │
│ lan/diag.rs       诊断探针                                        │
│ lan/commands.rs   Tauri 命令薄层                                  │
└──────────────────────────────────────────────────────────────────┘
          │ QUIC（公钥即身份，ALPN 三条：chat / file / sync）
          ▼
     局域网内的其他 wmessage 实例
```

### 4.1 身份

- **身份密钥**：iroh `SecretKey`（Ed25519，32 字节），公钥即 `EndpointId`。首次开启 LAN 时生成；私钥 base64 进系统钥匙串（服务名 `wmessage.lan.v1`、账户名 `identity`），读写一律经离主线程包装。它不是 API key，所以**不进 `KeySlot` 枚举**——另写一对 `identity_load_off_main` / `identity_create_off_main`，复用 keyring.rs 的降级与错误映射。
- **身份卡**：`{ personId, name, avatarId, endpointId, issuedAt }` + 身份密钥签名。`personId` 复用 `profile::ensure_person_id`，头像只传预设 ID。
- **对端进 `people` 表**：对方身份卡验签通过后 `people_upsert_entry`（`db/people.rs`），其任务归属与头像走既有渲染链。
- **密钥丢失**（重装、换机、整库备份恢复到新机器）：钥匙串不在备份包里（备份清单已注明「密钥不含」），此时生成新身份、重新配对入队；旧身份由创建者移除。`lan_*` 数据仍可读——验签用的是**对方**公钥，不依赖自己的私钥。

### 4.2 传输层

- **端点装配**：`Endpoint::builder(presets::Minimal)`——`Minimal` 预设只设密码学提供者，不装 DNS/Pkarr 查询、不连中继（iroh `endpoint/presets.rs:45-64`）；builder 默认无地址查询服务、`RelayMode::Disabled`（`endpoint.rs:193`）。
- **加密与认证**：QUIC 内建 TLS 1.3，每个端点的公钥就是它的 TLS 身份，握手即双向认证，公钥无法被冒充（iroh README）。默认特性 `tls-ring-ml-kem` 使用 X25519MLKEM768 混合后量子密钥交换。
- **ALPN 三条**：`wmessage/chat/1`、`wmessage/file/1`、`wmessage/sync/1`。协议版本进 ALPN，不匹配即握手失败——不做降级协商（KDE Connect 对已信任设备拒绝协议降级是同一思路，调研文档 §1.3）。
- **准入**：`EndpointHooks::after_handshake` 对 `remote EndpointId` 做白名单判定，第一个 Reject 即中止（iroh `endpoint/hooks.rs:18-58`）；`IncomingFilter` 要求直连包先过 QUIC 地址验证，防伪造源地址的拒绝服务（iroh `examples/incoming-filter.rs:51-54`）。
- **连接方向自适应**：双方都监听，谁先拨通谁算。Windows 上入站受防火墙限制而出站默认放行，所以「A 连不上 B」时往往是「B 能连上 A」；每对联系人记住上次成功的方向。LocalSend「协议只需要一方起 HTTP 服务」是同一个道理（调研文档 §1.1）。
- **端口**：默认 `LAN_PORT = 4764/udp`（紧挨 API 端口好记，避开 LocalSend 53317、KDE Connect 1716–1764、mDNS 5353），被占则随机端口并经 mDNS 通告实际端口；默认端口登记进 `static_reserved_ports()`。
- **为什么是这条路**（完整对比见调研文档 §3，决策见 D-1）：
  - *HTTPS REST + 自签证书*（LocalSend 式）：本仓的 `tiny_http` 没有 TLS，要另起一套 TLS HTTP 服务端栈 + 证书生成 + 自定义证书校验器；聊天还得再搭 SSE/WebSocket 或轮询。
  - *TCP + Noise 自研*：依赖最少，但握手、分帧、心跳、续传全部手写，安全审查面最大。
  - *iroh*：把「公钥认证的 QUIC」整包做好，纯 Rust、ring 后端已随本仓 Windows gnu 构建验证；代价是新增依赖较多，且它会带来第二个 QUIC 实现（`noq`，与 `reqwest` 带入的 `quinn` 并存）。Phase 0 先量化代价。

### 4.3 发现

- **主路：mDNS/DNS-SD**（`mdns-sd`：纯 Rust、不依赖异步运行时、支持 macOS/Linux/Windows，mdns-sd README）。注册 `_wmessage._udp.local.`，TXT 只放 `id=<EndpointId>`、`port=`、`v=1`、`teams=<团队标签哈希>`。
- **广播里没有姓名和头像**：同网段任何人都能嗅探组播，所以资料只在双向认证后的 `hello` 帧里交换；「发现设备」列表里显示的是指纹短码，配对完成后才显示名字。
- **兜底：地址码**。身份卡页可复制/扫码「地址码」（`EndpointId` + IP:端口），手动添加后跳过发现直接拨号。不做子网 HTTP 扫描（慢且吵）。
- **已知会失效的场景**（诊断页逐条给出出路，依据见调研文档 §1.4）：无线 AP 隔离（LocalSend README 明示需关闭，访客网络常开）、企业无线屏蔽组播、VPN/虚拟网卡（utun、Docker、Parallels）抢路由、系统拒绝本地网络权限（macOS 15+）。

### 4.4 信任与配对

- **联系人配对**（单聊与传文件的前提），三种入口：
  1. 面对面：双方在「发现设备」里看到对方 → 点「配对」→ 对方弹确认，双方界面各显示指纹短码供肉眼比对 → 双向信任。
  2. 地址码：粘贴或扫码对方的地址码 → 发起配对 → 对方确认。
  3. 加入团队自动配对（见下）。
- **信任等级**：`blocked` / `paired` / `trusted`。`trusted`（可信设备）需逐个显式开启，开启后该对端发文件免确认自动收进**专用目录**，且每笔照常审计。默认一律 `paired`，文件逐次确认——IP Messenger 的「先确认后接收」、AirDrop 与 Windows 近享的逐次 Accept/Decline 都是这个口径（调研文档 §1.1、§1.5）。
- **团队 = 创建者签名的成员证**（小范围证书体系：创建者是根，成员证是叶子）：
  - 成员证 `{ teamId, endpointId, personId, name, avatarId, role, issuedAt }`，由创建者私钥签名，任何人可离线验证。
  - 角色：`owner`（创建者）、`admin`（可邀请）、`treasurer`（可签发年终结算单，可兼）、`member`。
  - 移除成员 = 创建者签一条 `team.member_revoke` 事件进团队日志；成员同步到后立即断开与该端点的连接、停止共享新事件。已收到的内容无法收回——与任何群聊的退出语义相同。
- **加入流程**：持邀请码（含 `teamId` + 创建者 `EndpointId` + 一次性 nonce）→ 向任一在线成员发 `join_request` → 转交创建者 → 创建者批准并签发成员证 → 回传 → 入队并全量回放团队日志。**v1 要求创建者在线批准**；邀请码只用于「找到团队 + 防骚扰」，不是信任凭据。
- **为什么不用共享团队密钥**（D-3）：任一成员都能伪造他人身份与消息；移除成员必须全组换钥。本方案传输已是点到点认证加密，团队内容只经认证连接点对点同步，不需要共享组密钥，也就用不着 MLS 这类组密钥协商协议。

### 4.5 消息与文件

- **消息类型**：文本（≤64KB）、文件（每条 ≤10 个附件，口径同 `MAX_TASK_FILES`）、平台事件卡（发布/领取/提交/结算，自动进任务讨论流）。
- **会话三类**：单聊、团队群聊、任务流（每个平台任务一条，领取者提问、发布者答复、系统状态卡都在这里——「提交-验收」的沟通证据自然沉淀在任务旁边）。
- **投递**：单聊点对点直投；对端离线则进本机发件箱（`lan_messages.state = queued`），对端上线即补发。团队群聊消息走团队日志（§4.6），发送者只需交给**任一**在线成员，其余由成员间同步补齐——这就是局域网里的「存储转发」，不必再设常驻邮箱节点。
- **回执**：`delivered`（对端已落盘）、`read`（对端已读）两级，都是对端签名的事件；「已读回执」可关。
- **文件是推送模型，只推不拉**：
  1. 发送方 `file_offer`（文件名、大小、MIME、SHA-256）→ 接收方 `accept / decline`（可信设备按设置自动接受）。
  2. 接受后发送方经 QUIC 双向流推流，接收方边收边算 SHA-256，先写 `.part` 临时文件 → 校验通过 → 原子改名（口径同 `atomic_write`：tmp + rename）→ 记入 `lan_files`。
  3. 中断后续传：接收方保留 `.part` 与已收偏移，重连时请求「从偏移 N 继续」，发送方 seek 后接着推；接收方恢复时先重读 `.part` 重建哈希状态。内网大文件的断网续传是刚需（飞鸽传书 9.2 把它当核心卖点，调研文档 §1.2），所以进首版。
- **文件名清洗**：沿用 `sanitize_save_name`（拒空、超长、路径分隔符、`..`、控制字符），并补 Windows 专项：保留设备名（CON/PRN/AUX/NUL/COM1-9/LPT1-9）、尾随点与空格、冒号（NTFS 备用数据流语法 `名:流`）。清洗后落 `lan/inbox/<对端短码>/`，重名加时间戳后缀，**不覆盖**。
- **收到的文件是不可信外来物**：
  - Windows 上写入 `Zone.Identifier`（MotW 标记）——与本仓「交付产物剥标记」（`platform/zone_id.rs:57`）方向相反，原因正相反：那是交给用户的成品，这是别人送来的东西。
  - 不自动打开；打开须确认后经 `open_file_path`（`bot_skills/files.rs:178`）。
- **限额**：单文件默认上限 2 GiB（可调）；收件目录体积在设置页按「数据目录占用展示」同口径只读展示，不自动删；每对端并发 1 路；未配对连接直接拒。
- **大文件分块传输库**（iroh-blobs，BLAKE3 分块、可并行可续传）暂不引入，等实测证明单流不够再说（D-4）。

### 4.6 任务平台

#### 4.6.1 数据模型

新表全部进 `open_db` 的单事务建表序列（口径同现有表）；字段清单以落地提交为准，下面是骨架：

```sql
CREATE TABLE IF NOT EXISTS lan_peers (            -- 联系人
  endpoint_id TEXT PRIMARY KEY, person_id TEXT, name TEXT, avatar_id TEXT,
  trust TEXT NOT NULL, team_ids TEXT, last_seen_at INTEGER, last_addrs TEXT);
CREATE TABLE IF NOT EXISTS lan_teams (            -- 我加入的团队
  team_id TEXT PRIMARY KEY, name TEXT NOT NULL, founder_endpoint_id TEXT NOT NULL,
  my_role TEXT NOT NULL, created_at INTEGER, joined_at INTEGER);
CREATE TABLE IF NOT EXISTS lan_team_members (     -- 成员证缓存
  team_id TEXT NOT NULL, endpoint_id TEXT NOT NULL, person_id TEXT, name TEXT, avatar_id TEXT,
  role TEXT NOT NULL, member_cert TEXT NOT NULL, revoked INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (team_id, endpoint_id));
CREATE TABLE IF NOT EXISTS lan_events (           -- 团队日志（只追加）
  team_id TEXT NOT NULL, author_id TEXT NOT NULL, seq INTEGER NOT NULL, hlc INTEGER NOT NULL,
  kind TEXT NOT NULL, record_id TEXT NOT NULL, payload TEXT NOT NULL, sig TEXT NOT NULL,
  received_from TEXT, received_at INTEGER,
  PRIMARY KEY (team_id, author_id, seq));
CREATE TABLE IF NOT EXISTS lan_board_tasks (      -- 物化视图，可由 lan_events 重建
  board_task_id TEXT PRIMARY KEY, team_id TEXT NOT NULL,
  publisher_id TEXT NOT NULL, publisher_person_id TEXT,
  title TEXT, reward_currency TEXT NOT NULL,               -- gold | silver，发布后不可改
  reward_floor INTEGER NOT NULL, reward_cap INTEGER NOT NULL,
  claim_policy TEXT NOT NULL, state TEXT NOT NULL,
  claimer_id TEXT, claimer_person_id TEXT,
  published_at INTEGER, deadline INTEGER, claimed_at INTEGER, submitted_at INTEGER, settled_at INTEGER,
  coins_paid INTEGER, head_hlc INTEGER, head_seq INTEGER);
CREATE TABLE IF NOT EXISTS lan_coin_totals (      -- 物化视图：年度累计
  team_id TEXT NOT NULL, year INTEGER NOT NULL, endpoint_id TEXT NOT NULL,
  currency TEXT NOT NULL, coins INTEGER NOT NULL,
  PRIMARY KEY (team_id, year, endpoint_id, currency));
CREATE TABLE IF NOT EXISTS lan_task_links (      -- 平台任务 ↔ 本机任务卡
  board_task_id TEXT PRIMARY KEY, team_id TEXT NOT NULL, task_id TEXT NOT NULL UNIQUE,
  side TEXT NOT NULL,                            -- publisher | claimer
  submit_state TEXT);                            -- none | submitted | accepted | rejected
CREATE TABLE IF NOT EXISTS lan_messages (
  message_id TEXT PRIMARY KEY, team_id TEXT, peer_id TEXT NOT NULL,
  thread_kind TEXT NOT NULL, thread_id TEXT, dir TEXT NOT NULL, kind TEXT NOT NULL,
  body TEXT, attachments TEXT, state TEXT NOT NULL,
  created_at INTEGER, delivered_at INTEGER, read_at INTEGER);
CREATE TABLE IF NOT EXISTS lan_files (
  sha256 TEXT NOT NULL, peer_id TEXT NOT NULL, name TEXT, size INTEGER,
  stored_path TEXT NOT NULL, kind TEXT NOT NULL, thread_id TEXT,
  received_at INTEGER, PRIMARY KEY (sha256, stored_path));
```

**不改 `tasks` 表**：领取来的任务就是一张普通的本人卡（`owner_id` 为 NULL），与平台任务的关联放在 `lan_task_links`。这样 `Task` 类型、两套卡片渲染器、`task_patch` 白名单、导出信封都不用动，爆炸半径最小。

#### 4.6.2 事件与签名

- 每条事件 = `{ teamId, authorId, seq, hlc, kind, recordId, payload }` 的规范化 JSON（键序固定）→ 作者身份密钥 Ed25519 签名；签名内容带域分隔前缀 `wmessage-lan-event-v1`，防跨团队、跨协议重放。
- **写权限（属主写）**：

| 事件 | 谁有权签 |
|---|---|
| `team.member_add` / `team.member_revoke` / `team.rename` | 仅创建者 |
| `team.pool_close`（年终结算单） | 仅创建者（或 `treasurer`） |
| `task.publish` / `task.amend` / `task.cancel` / `task.settle` / `task.reject` / `task.revoke_claim` | 仅该任务的发布人 |
| `task.claim` / `task.unclaim` / `task.submit` | 仅领取人（`claim` 还要过领取仲裁） |
| `chat.msg` | 任一成员（自己的消息） |

- 非属主签名、验签失败、seq 不连续 → 丢弃并审计 `lan.event_rejected`（带原因码），不中断同步。

#### 4.6.3 任务状态机

```
 open ──claim──▶ claimed ──submit──▶ submitted ──settle──▶ accepted（终态）
  ▲               │  ▲                  │
  │  unclaim /    │  └── reject(理由) ──┘   （回到 claimed 继续做）
  │  revoke_claim │
  ├──── cancel ─────────────────────────▶ cancelled（终态）
  └──── expire（到期无人领）────────────▶ expired（终态）
```

| 迁移 | 签名方 | 对记账的影响 | 对领取人本机卡的影响 |
|---|---|---|---|
| publish | 发布人 | 声明奖励（币种 + 下限/上限），不扣任何余额 | 发布人的源卡自动归档（离开本人任务池，归档页留痕） |
| claim | 领取人 | — | 新建一张本人卡进任务池 |
| submit | 领取人 | — | 卡上「待验收」徽标 |
| settle | 发布人 | 按币种记入领取人**当年累计** | 卡归档，记「已结算 +N 金币」或「+N 银币」 |
| reject | 发布人 | — | 回到进行中，附理由 |
| unclaim / revoke_claim | 领取人 / 发布人 | — | 关联解除，领取人卡进回收站（可恢复） |
| cancel / expire | 发布人 / 预授权规则 | — | 关联解除 |

状态迁移合法性集中在 `transition_allowed(from, event, role)` 一个纯函数里（口径同 `db/subagents.rs` 的六态状态机），折叠器只认它。

#### 4.6.4 领取仲裁

- `claim_policy` 两档：`first_come`（先到先得，**发布人不需要在线**）/ `publisher_approve`（发布人批准后生效）。
- `first_come` 的并发裁决：所有合法 claim 按全序 `(hlc, author_id, seq)` 排，最小者胜，其余自动作废并通知「已被 X 领取」。HLC 保证「看到过别人领取的人再领，时间戳必然更晚」，所以只有真正同时发生（谁也没看见谁）的领取才需要靠全序裁决，而全序对所有节点一致。
- 领取成功后：领取人本机 `tasks` 表新建一张本人卡（标题/备注/标签/截止取自平台任务），写 `lan_task_links(side = claimer)`，卡片立刻出现在任务池，可以照常拖进周网格排期。

#### 4.6.5 发布、提交、结算

- **发布入口**：任务编辑浮窗或卡详情的「发布到团队」，或任务广场的「发布」。以本机卡为蓝本时，发布成功后本机卡自动归档（`archived = 1`），平台任务成为唯一活体，「我发布的」列表里可看状态。奖励校验：币种二选一（界面按任务类型预填——成果产出型默认金币、事务性默认银币），`cap ≥ floor ≥ 0` 且为整数；币种发布后不可改（`task.amend` 只能改金额）。
- **提交验收**：预览窗列出将发送的**任务卡快照**（标题、备注、标签、子任务完成态、完成时间、交付说明）+ 附件清单 → 确认 → 生成 `task.submit` 事件。
  - 快照结构沿用 `Task` 的 camelCase 序列化，剔除本机专属字段（排期 `planStart/planEnd`、本机路径 `files`、`expectedUpdatedAt`）；`files` 换成附件清单 `[{ name, size, sha256 }]`。
  - 附件经推送模型送达：发布人上线时领取人设备自动推送；附件未齐时发布人端显示「等待附件（对方离线）」，验收按钮禁用，发布人可显式选择「无附件验收」。
  - 每次 submit 都是新事件，历史提交全部保留。
- **验收结算**：发布人 `task.settle { coins, comment, belowFloorReason? }`。
  - 约束 `floor ≤ coins ≤ cap`；要给得比下限还少，必须填理由，事件里留痕（Bugcrowd 的「超出建议区间必须附说明」是同一做法，调研文档 §2.3）。
  - 币种是任务发布时定好的那一种，结算只是把 `coins` 记入领取人**当年累计**。事件本身就是双方各存一份的回执，「发布人 / 领取人 / 币种 / 数量 / 时间」逐条可查（对应需求里的「额外记录发布人和领取人」）。
- **拒绝**：`task.reject { reason }` 回到 `claimed`，领取人改完可再次提交。
- **预授权自动规则**（发布时声明，写进 publish 事件，任何人可据此触发衍生事件——规则是发布人事先签名的授权，不破坏属主写）：`auto_accept_days`（提交后 N 天未处理 → 按下限结算，防发布人拖着不验收）、`expire_at`（到期无人领 → 任务作废）。众包与外包平台普遍有自动通过期：MTurk 自动批准延迟默认 14 天、Upwork 提交后 14 天未处理自动放款且「要求修改」会重开窗口（调研文档 §2.2），所以 `reject` 之后重新提交，倒计时重新开始。默认值见 D-10。

#### 4.6.6 同步（无主机）

- 每个成员保存团队**全量日志**。连接建立后交换水位表（`authorId → 已有最大 seq`），算出对方有我没有的区间去拉；拿到后依次验签、查写权限、进日志表、重放折叠。
- 新成员入队 = 全量回放。日志是纯 JSON 事件，体量小；附件不进日志，按哈希单独推送。
- **折叠必须确定**：相同事件集合 → 任何节点得到相同视图。单测用乱序、重复、并发投递做属性测试。
- **自己的历史事件会被同伴回灌**（本机从旧备份恢复后会缺自己签过的事件）：接受条件是签名匹配自己的公钥、seq 连续、不与已有事件冲突。
- **为什么不用 CRDT**（D-5）：CRDT（无冲突复制数据类型）能保证收敛，但保证不了「一张任务只被一人领取」「一张任务只能结算一次」这类不变量。这里的不变量靠「属主签名 + 全序重放」保证。Loro / Automerge 这类库留给将来真正的协同编辑场景。

### 4.7 金币与银币：两个独立奖池的虚拟积分

口径（2026-12-22 拍板，D-6）：金币和银币**只是虚拟积分**，分属两个**互相独立、没有换算**的奖池。平时只累计，不发钱；年终看团队当年绩效总盘子，分别定出「1 金币 = 多少钱」「1 银币 = 多少钱」，按个人累计发放奖金。平台只算账不付钱。

- **一张任务挂一种币**：成果产出型任务挂金币，事务性任务挂银币（发布人选，界面按任务类型预填）。一个活既产出成果又含事务，就拆成两张任务发。
- **奖励区间**：`reward { currency, floor, cap }`。`floor` 是验收即得的保底，`cap` 是发布人按质量裁量能到的封顶；两者相等就是固定额（区间定价的做法来自漏洞赏金平台，调研文档 §2.3）。
- **不预铸、不托管、没有余额**：币是凭任务「挣」出来的积分，不是先充再花的资产。总盘固定，所以无论全年发出多少币，年终总付出恒等于总盘——多发只会稀释单价，不会超支。铸币、冻结、退款这一整套因此不需要（原托管方案随 D-6 作废，D-7 撤销）。
- **年度归属**：币的年度 = 结算事件落在哪一年，界线是该年度结算单里记下的**水位**（结算时各作者的最大事件序号，见下）。结算单签发之后才同步到的上一年度结算，对任务本身仍然有效，但归入下一年度并标注「上年补结」——水位写在结算单里、随日志同步，所以每个节点算出的归属一致。
- **跨年未结**：年终还没结的任务（待领取 / 进行中 / 待验收）不进本年度累计，在年度结算页单列「跨年未结清单」，由创建者决定赶在结算前处理掉，还是留到下一年。v1 只列清单，不自动结转（D-16）。
- **事件**：

| 事件 | 作用 |
|---|---|
| `task.publish` | 声明奖励（币种、下限、上限） |
| `task.settle` | 领取人当年该币累计 +`coins` |
| `task.cancel` / `expire` | 无记账动作 |
| `team.pool_close { year, goldUnitFen, silverUnitFen, watermark }` | 年终结算单：两种币各自的单价 + 计算所依据的事件水位（创建者或司库签发） |

- **年终结算流程**：
  1. 创建者打开「年度结算」，选年度。系统列出该年度两种币的结算总量、各人累计、跨年未结清单。
  2. 创建者填两个总盘（金额，单位：分）。系统当场算出单价与各人奖金——只是预览，不产生事件。
  3. 确认后签发 `team.pool_close`。每个成员用同一份日志重算，结果必须一致；该年度的币标记为「已结算」。
- **算账规则**（纯函数，单测必测）：
  - 单价 = 该币总盘 ÷ 该币当年结算总量，以分为单位保留 6 位小数。
  - 个人奖金 = 个人累计 × 单价，取整到分；取整余数按最大余数法分摊，保证 Σ个人奖金 ≡ 总盘，分毫不差。
  - 结算单只含**单价、总量、水位**，不含总盘金额——总盘只留在创建者本机，是否公开由创建者自己决定。各人的累计本来就在日志里（结算事件全员可见），有了单价，谁都能算出自己的奖金，也都能验算别人的（D-15）。
- **不变量**（折叠器每步断言）：个人当年某币累计 = 该人名下、归属该年度的 `settle` 事件 `coins` 之和；一张任务最多结算一次；每个 `settle` 满足该任务当时的 `floor ≤ coins ≤ cap`（低于下限必带理由）；同一团队的每个年度最多一张结算单。
- **防稀释（首版不做，D-17）**：既然总付出恒等于总盘，超发只是分配问题，不是财务风险。是否要给「单任务上限」「发布人月度上限」，等实际跑一年再看。

---

## 5. 模块与文件清单

### 5.1 后端（Rust，均在 `src-tauri/src/lan/`，每个文件 ≤1500 行，测试按惯例放同级 `tests.rs`）

| 文件 | 职责 |
|---|---|
| `mod.rs` | `LanService`（端点句柄、后台任务、停机排空 `lan_stop_for_exit`）、Tauri 事件发射 |
| `config.rs` | `LanConfig`（开关、收件目录、单文件上限、可信设备、回执开关）、标志文件读写、开关审计 |
| `identity.rs` | 身份密钥装载/生成（钥匙串，离主线程）、身份卡签发与验证、指纹短码 |
| `transport.rs` | 端点装配、`EndpointHooks` 准入、`IncomingFilter`、地址簿、拨号方向策略、私网地址判定 |
| `discovery.rs` | mdns-sd 注册/浏览、TXT 编解码、对端上线/下线事件 |
| `pairing.rs` | 配对请求/确认/拒绝状态机、信任等级变更 |
| `peers.rs` | `lan_peers` 读写 + `people` 表 upsert |
| `chat.rs` | 消息编解码、发件箱与补发、回执 |
| `file.rs` | offer/accept/decline、推流/收流、校验、续传、落盘、MotW 写入 |
| `team.rs` | 团队创建/邀请/加入/移除、成员证签发/验证/吊销 |
| `board/mod.rs` | 平台服务编排（发布/领取/提交/结算的入口与校验顺序） |
| `board/event.rs` | 事件规范化、签名、验签、域分隔 |
| `board/hlc.rs` | 混合逻辑时钟 |
| `board/log.rs` | `lan_events` 追加、水位表、缺失区间计算 |
| `board/sync.rs` | 同步协议（水位交换、拉取、推送、回灌接受规则） |
| `board/fold.rs` | 确定性折叠 → `lan_board_tasks` 与 `lan_coin_totals` |
| `board/task_state.rs` | `transition_allowed` 状态机 |
| `board/claim.rs` | 领取仲裁（全序裁决、作废通知） |
| `board/coin.rs` | 奖励记账、年度累计、年终算账（单价、最大余数法分摊）与不变量断言 |
| `db.rs` | 九张表 DDL 与读写内核（挂进 `open_db` 单事务） |
| `diag.rs` | 诊断探针（§8.2） |
| `commands.rs` | Tauri 命令薄层，全部委托给上述内核 |

需要改动的既有文件：`startup/commands.rs`（注册命令）、`startup/services.rs`（`app.manage(LanService)` + 按 `lan-enabled.flag` 自启）、`startup/background.rs`（启动后台自检）、`lib.rs`（退出排空链挂 `lan_stop_for_exit`）、`bot/services/gate.rs`（`static_reserved_ports()` 加 `LAN_PORT`）、`bot/config/types.rs` 与 `commands.rs`（`BotConfig.lan` 块并加入 `preserve_non_ui_fields`）、`src-tauri/Info.plist`（新增）+ `tauri.conf.json`（`bundle.macOS.infoPlist`）。

### 5.2 前端（TypeScript/React）

| 文件 | 新增/修改 | 职责 |
|---|---|---|
| `src/components/LanPage/LanPage.tsx` | 新增 | 页面壳 + 四 tab（消息 / 团队 / 任务广场 / 传输） |
| `src/components/LanPage/MessagesTab.tsx`、`ThreadView.tsx` | 新增 | 会话列表、消息流、输入区；气泡样式与窄栏换行口径沿用 ChatPanel |
| `src/components/LanPage/TeamsTab.tsx` | 新增 | 我的团队、成员、邀请码、加入、移除 |
| `src/components/LanPage/BoardTab.tsx` | 新增 | 任务广场（按团队/状态筛选；我发布的 / 我领取的；右上「年度累计」入口——按年、按币种看各人累计） |
| `src/components/LanPage/PublishDialog.tsx` | 新增 | 发布：选币种（按任务类型预填）、奖励下限/上限、领取策略、自动规则 |
| `src/components/LanPage/SubmitDialog.tsx` | 新增 | 提交验收预览（快照 + 附件清单） |
| `src/components/LanPage/SettleDialog.tsx` | 新增 | 验收结算：只读任务卡 + 附件列表 + 给多少币（下限保底、上限封顶，低于下限须填理由） |
| `src/components/LanPage/YearCloseDialog.tsx` | 新增 | 年度结算：选年度、看两种币的累计与跨年未结清单、填总盘、预览单价与各人奖金、签发结算单 |
| `src/components/LanPage/TransfersTab.tsx` | 新增 | 进行中/已完成传输、续传、取消 |
| `src/components/LanPage/PeerPicker.tsx` | 新增 | 发现设备 / 联系人选择（发文件、邀请共用） |
| `src/components/LanPage/types.ts` | 新增 | 前端类型 |
| `src/components/SettingsPage/LanSection.tsx` | 新增 | 设置分区：开关（二次确认）、身份卡（地址码/二维码）、可信设备、目录与限额 |
| `src/components/SettingsPage/LanDiagnostics.tsx` | 新增 | 诊断结果与出路（§8.2） |
| `src/components/SettingsPage/types.ts`、`SettingsPage.tsx` | 修改 | `SectionKey` 加 `lan`、SECTIONS 加一项 |
| `src/App.tsx` | 修改 | `RailView` 与 `AGENT_ITEMS` 加 `lan`（带未读角标）、switch 分支 |
| `src/components/TaskTimeline/TaskEditorOverlay.tsx` | 修改 | 详情加「发布到团队」入口 |
| `src/components/TaskTimeline/TaskPool.tsx` | 修改 | 关联了平台任务的条目加「团队 / 待验收 / 已结算」徽标（数据来自 `lan_links_overview`） |

### 5.3 依赖

| 依赖 | 用途 | 一行理由（stdlib / 现有依赖为何不行） |
|---|---|---|
| `iroh` 1.7 | 传输 + 认证 | 现有 `quinn` 只是 `reqwest` 带入的 HTTP/3 客户端；「公钥认证的 QUIC 服务端」自己做要写证书生成、自定义校验器、ALPN 路由，iroh 是维护中的成品。特性：关默认（去 `portmapper` / `metrics` / `fast-apple-datapath`），只开 `tls-ring-ml-kem` |
| `mdns-sd` 0.23 | 发现 | std 没有多播 DNS；iroh 1.x 核心已不含 mDNS 模块（源码树核实），`mdns-sd` 纯 Rust、无运行时依赖、三平台 |
| `ed25519-dalek` 3 | 事件与成员证签名 | iroh 已把它编进来；这里只升为直接依赖，用于域分隔签名。现有 `sha2` 只管哈希 |
| `tokio`（加 `io-util` 特性） | 流读写 | 本仓直接依赖只开了 `sync/time/rt`；读写 QUIC 流的 `AsyncReadExt`/`AsyncWriteExt` 需要 `io-util`。套接字由 iroh 自己管，本仓不需要 `net` |
| `qrcode`（npm，前端） | 地址码/邀请码二维码 | 手抄 64 位公钥易错；纯 JS 无原生依赖 |

文件完整性校验用现有 `sha2`（SHA-256），与 LocalSend 的清单字段同口径，不引 BLAKE3。`blake3`/`noq`/`netwatch` 等会作为 iroh 的传递依赖进树，Phase 0 量化。

---

## 6. 接口契约

### 6.1 Tauri 命令（薄层，全部返回 `CommandResult`，错误码见 6.4）

```text
lan_enable() / lan_disable() / lan_status() -> LanStatus
lan_identity_get() -> { endpointId, fingerprint, addressCode, name, avatarId }
lan_discovery_list() -> Vec<DiscoveredPeer>            // 仅指纹短码，不含资料
lan_pair_request(endpointId, addr?) / lan_pair_decide(requestId, accept)
lan_peers_list() / lan_peer_set_trust(endpointId, trust)
lan_msg_send(peerId | teamId, threadId, kind, body, attachments) -> messageId
lan_msg_list(threadKind, threadId, cursor?) / lan_msg_mark_read(threadId)
lan_file_offer(peerId, paths) / lan_file_decide(requestId, accept, dir?)
lan_file_open(sha256, storedPath)                      // 确认后打开
lan_team_create(name) / lan_team_invite(teamId) -> inviteCode
lan_team_join(inviteCode) / lan_team_decide(requestId, accept)
lan_team_revoke(teamId, endpointId) / lan_team_list() / lan_team_members(teamId)
lan_board_publish(fromTaskId | draft, teamId, reward, claimPolicy, autoRules) -> boardTaskId
                       // reward = { currency: "gold" | "silver", floor, cap }
lan_board_list(teamId, filter) / lan_board_get(boardTaskId)
lan_board_claim(boardTaskId) / lan_board_unclaim(boardTaskId)
lan_board_submit(boardTaskId, note, attachments)
lan_board_settle(boardTaskId, coins, comment, belowFloorReason?)
lan_board_reject(boardTaskId, reason) / lan_board_cancel(boardTaskId)
lan_coin_totals(teamId, year)                          // 各人各币种年度累计
lan_pool_preview(teamId, year, goldFen, silverFen)     // 本地试算单价与各人奖金，不产生事件
lan_pool_close(teamId, year, goldFen, silverFen)       // 签发 team.pool_close
lan_pool_closes(teamId)                                // 历年结算单
lan_links_overview()                                   // 供任务池徽标
lan_settings_get() / lan_settings_set(patch)
lan_diag_run() -> DiagReport
```

### 6.2 事件（前端，kebab-case，经 `app.emit` + `useTauriListen`）

`lan-status`（启停与端点地址）、`lan-peers-changed`、`lan-message`、`lan-file-request`、`lan-file-progress`、`lan-team-changed`、`lan-board-changed`、`lan-coins-changed`、`lan-pool-changed`、`lan-pair-request`、`lan-team-join-request`。

### 6.3 审计事件（dotted，经 `audit_event!`，落地时进 `docs/acceptance/event-names.md` 白名单）

`lan.enable_toggle`、`lan.identity_created`、`lan.pair_request`、`lan.pair_decided`、`lan.conn_rejected`、`lan.msg_sent`、`lan.file_sent`、`lan.file_received`、`lan.file_rejected`、`lan.team_join`、`lan.team_member_revoked`、`lan.event_rejected`、`lan.board_publish`、`lan.board_claim`、`lan.board_submit`、`lan.board_settle`、`lan.pool_close`。审计只记元数据：对端短码、字节数、哈希、原因码——**不记消息正文与文件名**。

### 6.4 错误码（进 `CommandErrorCode` 枚举，文案集中单源）

`LanDisabled`、`LanIdentityUnavailable`、`PeerUnpaired`、`PeerBlocked`、`PeerOffline`、`FileTooLarge`、`FileNameRejected`、`InsufficientDisk`、`ChecksumMismatch`、`NotTeamMember`、`NotRecordOwner`、`RewardInvalid`、`AlreadyClaimed`、`InvalidStateTransition`、`EventVerifyFailed`、`NonPrivateAddress`、`PortUnavailable`、`PoolAlreadyClosed`。

---

## 7. 前端交互

### 7.1 信息架构

- 左导航新增「局域网」，归入 Agent 能力组，带未读角标（口径同通知）。
- 四个 tab：**消息**（单聊 + 群聊 + 任务流，左侧会话列表、右侧消息流）、**团队**（我加入的团队与成员；创建/邀请/加入/移除）、**任务广场**（顶部筛选：团队 / 全部·待领取·进行中·待验收·已结算；分区：待领取 / 我领取的 / 我发布的；右上「年度累计」入口）、**传输**（进行中与已完成、进度、续传、取消）。
- 设置页新增「局域网」分区：总开关（首开二次确认）、身份卡（我的指纹短码、地址码、二维码）、可信设备列表、收件目录与单文件上限、已读回执开关、诊断入口。
- 窄宽度降级沿用既定偏好：控件真放不下才逐个图标化，不换行、不用 ⋯ 收纳。

### 7.2 关键流程

1. **首次开启**：设置 › 局域网 › 打开开关 › 二次确认（写明局域网可见性与文件需确认）→ 身份卡出现 → 系统若弹防火墙/本地网络授权，诊断卡同步给出「去哪里点允许」。
2. **配对**：消息 tab「添加联系人」→ PeerPicker 列出发现到的设备（指纹短码）→ 点选 → 对方弹确认（双方显示短码）→ 成为联系人，出现在会话列表。
3. **发文件**：会话输入区附件按钮 → 选文件 → 发出 → 对方收到 `lan-file-request` 通知 → 接受/拒绝 → 双方传输 tab 出现进度 → 接收方完成后在消息流里得到文件条目（点开需确认）。
4. **发布**：任务卡详情「发布到团队」或任务广场「发布」→ PublishDialog（选团队、选币种（按任务类型预填）、填奖励下限与上限、领取策略、自动规则）→ 发布 → 本机卡归档。
5. **领取**：任务广场「待领取」看到任务 → 「领取」→ 立即生成一张本人卡进任务池 → 任务流打开。
6. **提交**：卡详情或任务流「提交验收」→ SubmitDialog 预览快照与附件 → 确认 → 卡上「待验收」。
7. **结算**：发布人在「我发布的 › 待验收」→ SettleDialog（只读任务卡快照 + 附件；给多少币——下限保底、上限封顶，低于下限时出现必填的理由框）→ 结算 → 领取人年度累计增加、双方收到通知、领取人卡归档带结算徽标。
8. **年终结算**（创建者）：任务广场 › 年度累计 › 年度结算 → 选年度 → 看两种币的累计与跨年未结清单 → 填两个总盘 → 预览单价与各人奖金 → 签发 → 全员收到结算单，各自可验算。

---

## 8. 安全与隐私

### 8.1 威胁与对策

| 威胁 | 对策 |
|---|---|
| 局域网里的陌生设备连上来 | 握手即需有效公钥；`after_handshake` 白名单只放已配对/同团队；拒绝审计 |
| 中间人 | 公钥即 TLS 身份，地址码/二维码里带的就是公钥，拨号时按公钥钉住 |
| 伪造事件（冒充发布人结算） | 每条事件属主签名；非属主签名丢弃 + 审计 |
| 重放、乱序、重复 | `(author, seq)` 主键去重；seq 连续性校验；HLC 定全序 |
| 恶意文件名/超大文件/磁盘写满 | 文件名清洗 + 专用目录 + 不覆盖；大小与磁盘余量预检；`.part` + 原子改名 |
| 收到的文件带毒 | 不自动打开；Windows 写 MotW；打开须确认 |
| 骚扰（反复配对/发文件请求） | 每对端请求速率上限；`blocked` 等级；未配对不进通知中心 |
| 设备丢失/成员离职 | 创建者签吊销事件；各成员断连并停止共享新事件 |
| 机器人被诱导去连内网 | 出网闸不变；LAN 模块不暴露任何工具；消息里的链接照旧过 `open_url` 闸且内网地址被拦 |
| 对端消息内容进模型上下文 | 不自动进；聊天消息是「人」的数据，不是机器人的输入 |
| 本机被从旧备份恢复 | 日志回灌规则（§4.6.6）；身份密钥丢失按 §4.1 重新配对 |
| 年终总盘金额外泄 | 结算单事件只含单价、总量、水位，不含总盘金额；总盘只留创建者本机 |

### 8.2 诊断探针（`lan_diag_run`）

每项给出「状态 + 人话解释 + 出路」，这是局域网功能体验好坏的分水岭：

| 探针 | 判定 | 依据 |
|---|---|---|
| 私网地址列举 | 列出每张网卡及其私网地址，标出 VPN/虚拟网卡 | 多网卡环境下用户得知道把哪个地址告诉对方 |
| mDNS 自检 | 能否注册并收到自己的应答；收到其他 wmessage 的通告 | 组播被屏蔽时第一手信号 |
| 出站连通 | 向最近成功联系过的对端发探测 | macOS 15+ 本地网络权限被拒时，**入站能收、出站全断**（TN3179：主动连接与发送组播需授权，被动监听不需要） |
| 监听可达 | 端口是否被占、是否回退到随机端口 | 端口冲突 |
| 防火墙 | Windows：引导查看「允许应用通过防火墙」与是否存在**阻止规则** | Microsoft 文档：首次联网弹窗点「取消」或用户非管理员时系统会建阻止规则，且阻止规则优先于允许规则 |
| 本地网络权限 | macOS 15+：引导到「系统设置 › 隐私与安全性 › 本地网络」 | 同上 TN3179 |
| 开发环境提醒 | 从终端启动的子进程自动放行 | TN3179：命令行工具及其子进程自动拥有权限——`tauri dev` 正常不代表打包版正常 |

---

## 9. 测试与验收

### 9.1 自动化（L0/L1）

- **纯函数单测**：`transition_allowed` 全迁移矩阵；文件名清洗（路径穿越、保留设备名、尾随点空格、冒号、Unicode）；地址码/邀请码编解码；HLC 单调性与因果；事件规范化字节稳定性。
- **折叠属性测试**：随机生成事件集合 → 乱序、重复、并发投递 → 断言各序折叠结果相等；个人累计、单任务单次结算、奖励区间三条不变量逐前缀断言。
- **结算边界**：`coins > cap` 拒；`coins < floor` 且无理由拒；`coins < floor` 带理由通过且事件留痕。
- **年终算账**：Σ个人奖金 ≡ 总盘（最大余数法，含除不尽的构造用例）；单价保留位数；结算单水位前后到达的 settle 归属年度正确；金币与银币互不影响；结算单不含总盘金额。
- **领取竞争**：两份并发 claim 在所有节点裁决出同一赢家；晚到者作废并通知。
- **验签**：篡改 payload、换作者、换团队、跨域重放全部拒绝。
- **回灌**：删掉自己若干条事件后从对端同步恢复，视图不变。
- **集成（回环）**：两个端点绑 `127.0.0.1:0`，关发现、直接地址互联——发消息、发文件、中断后续传、校验和不符拒收。
- **私网约束**：对非私网地址的拨号请求被拒并审计。

### 9.2 变异注入锚点（方案；落地后写进变异测试清单）

| 变异 | 期望被杀 |
|---|---|
| 去掉 `after_handshake` 白名单判定 | 未配对连接被建立的测试失败 |
| 去掉事件验签 | 伪造发布人结算被接受 → 折叠不变量测试失败 |
| `settle` 允许 `coins > cap` | 奖励区间测试失败 |
| 年终算账去掉最大余数法分摊 | Σ奖金 ≡ 总盘测试失败 |
| 年度归属不看结算单水位 | 迟到结算的年度归属测试失败 |
| 去掉「低于下限必须带理由」的校验 | 结算边界测试失败 |
| 领取仲裁改成「后到先得」 | 并发裁决一致性测试失败 |
| 私网判定恒真 | 非私网拨号被拒测试失败 |
| 收到的文件不写 MotW | Windows MotW 测试失败 |
| 文件名清洗删掉 `..` 分支 | 路径穿越测试失败 |

### 9.3 实机验收卡（方案；落地后写入 `docs/acceptance/`）

卡号接续现行队列，落地时分配。至少覆盖：

1. 两台真机（macOS + Windows）开启、发现、配对、互发消息与文件。
2. macOS 打包版首次开启弹本地网络授权；拒绝后入站可用出站不可用，诊断卡给出出路。
3. Windows 首次监听弹防火墙提示；点取消后入站被阻，**方向自适应**下仍能由另一端拨入建立通信；诊断卡指明阻止规则位置。
4. 无线 AP 隔离场景：发现不到对方，地址码兜底也不通 → 诊断卡明确说「路由器开启了客户端隔离」。
5. 发布人离线时两人同时领取 → 一人成功一人收到「已被领取」。
6. 发布人离线时领取人提交 → 发布人上线后收到待验收；附件随后自动补齐。
7. 结算时奖励在 `[floor, cap]` 内取值 → 领取人年度累计、回执、本机卡徽标一致；尝试低于下限且不填理由被拒；金币任务与银币任务各自累计、互不影响。
8. 从旧整库备份恢复后同步补齐（含自己签的事件）。
9. 成员被移除后：断连、不再收到新事件、历史仍可读。
10. 零外联：抓包确认 LAN 开启期间无任何非私网目标流量（见 §11 风险 R6）。
11. 年终结算：三人、两种币、含跨年未结与除不尽的总盘 → 各端算出的单价与各人奖金一致，Σ奖金 ≡ 总盘；结算后才补同步到的一笔上年度结算被标「上年补结」归入下一年；结算单里没有总盘金额。

---

## 10. 分期计划

| 期 | 内容 | 出口判据 |
|---|---|---|
| **Phase 0 探针** | iroh + mdns-sd 交叉编译与代价量化（新增 crate 数、编译时长、包体增量）；两机 hello；抓包证零外联；macOS 打包版本地网络授权行为（对照 `tauri dev`）；Windows 防火墙提示与方向自适应；tokio 任务写库走 `spawn_blocking` 验证 | 全部有实测记录；代价可接受才进 Phase 1，否则回 D-1 重选 |
| **Phase 1 聊天与传文件** | 身份、开关与二次确认、发现、配对、单聊、文件（确认/续传/校验/落盘/MotW）、收件箱、通知、设置分区、诊断 | §9.3 卡 1–4 |
| **Phase 2 团队** | 团队创建/邀请/加入/移除、成员证、团队群聊、任务流雏形、同步协议骨架（水位表 + 全量回放） | 卡 9 |
| **Phase 3 任务平台 + 奖池** | 日志折叠、任务状态机、领取仲裁、发布/领取/提交/结算/拒绝、奖励记账与年度累计、任务池徽标 | 卡 5–8 |
| **Phase 4 收口** | 预授权自动规则、年终结算单（录总盘、单价、分摊、签发）、实机验收全量回填、文档同步（§14） | 验收矩阵新行全绿（含卡 11） |
| **后续评估** | 机器人接入（查询/发布工具，走确认闸）、iroh-blobs、可信设备免确认增强、多人比稿（落选者给银币层安慰）、历史通过率作领取门槛、创建者调解争议的界面 | 另立方案 |

---

## 11. 风险与对策

| # | 风险 | 对策 |
|---|---|---|
| R1 | macOS 本地网络权限被拒后表现为「别人能连我、我连不出别人」，且 `tauri dev` 下永远复现不了 | Info.plist 加 `NSLocalNetworkUsageDescription`（及 `NSBonjourServices`）；诊断探针「出站连通」专门识别该状态；实机卡 2 用打包版 |
| R2 | Windows 首次联网弹窗点取消 → 系统建阻止规则且优先于允许规则 | 方向自适应让出站仍可用；诊断指明阻止规则位置；实机卡 3 |
| R3 | 无线 AP 隔离 / 组播被屏蔽 / UDP 被拦 | 地址码兜底；诊断卡明说原因；QUIC 不可用时不在首版做 TCP 回退（D-1 记录） |
| R4 | iroh 依赖重：新增 crate 多、带来第二个 QUIC 实现（`noq`） | Phase 0 量化；关默认特性只留 `tls-ring-ml-kem`；不可接受则回 D-1 |
| R5 | iroh 1.x API 仍在演进 | 传输细节收口在 `transport.rs` 一个文件，协议语义全部在自己的事件层 |
| R6 | 「零外联」被依赖的默认行为破坏 | 用 `presets::Minimal` 且不装任何地址查询服务；L0 测试 + 实机卡 10 抓包双重证明 |
| R7 | tokio 任务里写库 panic（`block_on` 在运行时线程） | LAN 所有库写入经 `spawn_blocking`，与 `TauriStore` 的告警注释同口径 |
| R8 | 钥匙串弹窗阻塞主线程 | 身份密钥 I/O 全走离主线程包装 |
| R9 | 日志与附件无限增长 | 日志是纯 JSON（小）；附件体积只读展示 + 用户手动清理；不自动删用户收到的文件 |
| R10 | 恶意/离线成员拖延（不验收、不交付） | `auto_accept_days` 预授权；`revoke_claim`；全程留痕供创建者对账 |
| R11 | 整库备份恢复后状态回退 | 日志回灌规则；身份密钥不在备份里，按 §4.1 重新配对 |
| R12 | 年终总盘录错，或年度归属有争议（按发布年还是结算年、结算后才补到的旧结算） | 签发前有预览可反复试算；年度归属以结算单水位为界，迟到的标「上年补结」归下一年（D-16） |
| R14 | 币超发稀释单价 | 总盘固定，总付出恒等于总盘、不会超支；稀释只是分配问题，靠创建者治理，上限机制等跑过一年再评估（D-17） |
| R13 | 包体与启动耗时增加 | LAN 默认关闭时不初始化端点、不起后台任务；Phase 0 量包体 |

---

## 12. 待拍板

> ✅ = 已拍板（2026-12-22，用户决定，方案已按此改写）；✕ = 已作废；其余仍待拍板，表里给的是推荐默认值。

| 编号 | 决策 | 选项 | 推荐 | 理由 |
|---|---|---|---|---|
| D-1 | 传输层 | A iroh（QUIC + 公钥即身份）/ B HTTPS REST + 自签证书 / C TCP + Noise 自研 | **A** | 认证与加密成品、纯 Rust、构建块已验证可 gnu 交叉编译；B 要新起 TLS 服务端栈，C 手写面最大。Phase 0 量化 R4 后定案 |
| D-2 | 局域网面默认状态 | 默认关 / 默认开 | **默认关** | 与 API 服务、受管服务暴露开关同一姿态；首开二次确认 |
| D-3 | 团队信任模型 | A 创建者签名成员证 / B 共享团队密钥 / C 只做两两配对不建团队 | **A** | 可离线验证、可移除、无人能冒充；B 无法安全移除；C 撑不起任务平台 |
| D-4 | 大文件传输 | A 单流顺序 + 偏移续传 / B iroh-blobs 分块 | **A 起步** | 够用且依赖少；实测不够再升 B |
| D-5 ✅ | 平台状态复制 | A 属主写签名日志 / B 创建者设备做主机 / C CRDT | **A** | 无单点；不变量靠签名与全序；B 创建者离线即停摆，C 保不了「只被一人领取」 |
| D-6 ✅ | 金币/银币的玩法 | A 一张任务两层都挂 / B 两个独立奖池，一张任务挂一种币，年终折算 | **B** | 金币、银币都只是虚拟积分，互相独立、没有换算；平时只累计，年终按团队绩效总盘分别算出单价发奖金；金币主要挂成果产出型任务，银币挂事务性任务（见 §4.7） |
| D-7 ✕ | 币从哪来 | 铸币 + 发布即托管 / 记账制 | **作废（随 D-6）** | 币是凭任务挣出来的积分；总盘固定、总付出恒等于总盘，不需要铸币、冻结和余额 |
| D-8 | 创建者离线时的入队审批 | 必须在线批准 / 邀请码即凭据 | **必须在线** | 简单可审计；邀请码泄露不至于放人进队 |
| D-9 | 多人比稿（`slots > 1`） | 首版支持 / 首版固定 1 人 | **固定 1 人** | 竞赛式结算规则复杂，先跑通单人闭环 |
| D-10 | 自动规则默认值 | 全关 / 默认开 | **默认关，可开**；开启时的预填值建议 `auto_accept_days = 14` | 不替团队定制度；14 天有先例——MTurk 自动批准延迟默认 14 天、Upwork 提交后 14 天未处理自动放款（调研文档 §2.2） |
| D-11 | 发布后本机源卡 | 自动归档 / 保留在池 | **自动归档** | 平台任务成为唯一活体，避免双改 |
| D-12 | 发现层 | mdns-sd + 地址码兜底 / 只做地址码 | **mdns-sd + 兜底** | 开箱即用，同时有确定的兜底路径 |
| D-13 | 机器人接入时机 | 首版就接 / 后续评估 | **后续评估** | 发布要花币、领取要担责，都得过确认闸，先把人工闭环做扎实 |
| D-14 | 二维码 | 首版加 / 用文本地址码 | **首版加** | 新增一个纯 JS 依赖，换取配对与邀请的可用性 |
| D-15 | 年终各人奖金明细的可见性 | 全员可见 / 各人只见自己的 | **全员可见** | 累计本来就在日志里全员可见，奖励公开才有激励作用；总盘金额默认不出创建者本机 |
| D-16 | 跨年未结任务 | 留到下一年（标「上年补结」）/ 要求年终前一律结清 | **留到下一年** | 不逼人年底草率验收；结算单带水位，归属确定、各端一致 |
| D-17 | 防稀释上限 | 不设 / 创建者设单任务与月度上限 | **首版不设** | 总盘固定不会超支，稀释是管理问题；等实际跑一年再看 |

---

## 13. 不做清单

- 不做公网穿透、中继、NAT 打洞；不做账号与云端。
- 不做远端执行、远程桌面、对端文件浏览或拉取。
- 不做真实支付、法币兑换；金币与银币不互兑、不预铸、不托管。
- 不与 LocalSend / IP Messenger 等协议互通。
- 不做消息与附件静态加密。
- 不做 gossip 广播网、CRDT、MLS 组密钥。
- 不做子网 HTTP 扫描发现。
- 不做 QUIC 不可用时的 TCP 回退（Phase 0 评估后若必须，另立条目）。
- 不放宽任何现有安全闸（§3.1）。

---

## 14. 关联文档与落地同步清单

**关联**：调研文档 [LAN-COLLAB-RESEARCH-2026-12-22.md](./LAN-COLLAB-RESEARCH-2026-12-22.md)；[SINGLE-BOX-HARDENING-PLAN-2026-12-10.md](./SINGLE-BOX-HARDENING-PLAN-2026-12-10.md)（「不做远端控制」条目需加限定，见 §3.3）；[archive/TASK-GRAPH-DESIGN-2026-10-05.md](./archive/TASK-GRAPH-DESIGN-2026-10-05.md)（§1 数据模型：people 表、owner 盖章、信封 v2——本方案沿用并取代其「手工导出/导入」这一步）；[MANAGED-SERVICE-DESIGN-2026-10-21.md](./MANAGED-SERVICE-DESIGN-2026-10-21.md)（loopback 端口闸）；[VOICE-INPUT-DESIGN-2026-12-17.md](./VOICE-INPUT-DESIGN-2026-12-17.md)（Info.plist 与平台权限的同款处理方式）；[APPS-PACKAGE-SHARE-DESIGN-2026-12-09.md](./APPS-PACKAGE-SHARE-DESIGN-2026-12-09.md)（跨机分发 + 两段式确认的先例）。

**落地时须同步**：

1. `SPEC.md`「6. 数据、集成与平台」新增功能条目，每条对应一张验收卡；`docs/acceptance/matrix.csv` 加行；新卡文件。
2. `docs/acceptance/event-names.md` 增 §6.3 的审计事件白名单。
3. `docs/rust-bot-architecture.md` 模块树加 `lan/`，行数列同步（`audit_module_map.py` 对拍）。
4. `AGENTS.md` 地图加本方案与调研文档两行（方案标「未实施」，实施后去掉）。
5. 挂账只进 `docs/OUTSTANDING-LEDGER-2026-11-21.md` §二，本方案不另立台账。
6. 整库备份的覆盖面标注补一行：`lan/` 目录（收件箱与附件）不在备份包内。
