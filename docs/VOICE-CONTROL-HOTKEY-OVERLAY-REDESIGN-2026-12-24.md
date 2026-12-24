# 语音操控两键热键与桌面浮窗改造调研方案（2026-12-24）

> 状态：**调研 + 改造方案**；**阶段 A 已实施（2026-12-24）**：两键热键配置与设置页卡片、浮窗识别文字/动作字幕/流式回复投影、420×420 多屏锚定与固定回复区；**阶段 B 核心 + 波形 + 自动收起已实施（2026-12-24）**：macOS `NSPanel` 非激活/全屏覆盖、Windows `WS_EX_NOACTIVATE`（失败回退普通浮窗）、同热键停止当前语音回合、`vc-level` 实时波形、完成后 3 秒自动收起开关（默认关）；`vc-partial`、拖动/位置记忆未做。真机 macOS 验证记录与录音条宽度修复见 [VOICE-CONTROL-DEVPLAN-2026-12-24.md](./VOICE-CONTROL-DEVPLAN-2026-12-24.md) §7。工作区基线 `d6397178`（阶段 A 提交）。
> 范围：①按住说话热键能否改成两个按键、且不与 Windows / macOS 系统快捷键重复；②桌面独立浮窗借鉴大厂（重点 OpenAI Skydive）展示识别文字与机器人回复。
> 证据分级：**A** 官方公告 / 官方帮助 / 官方系统文档 / 本地依赖源码；**B** 开源项目代码或文档；**C** 第三方实测或转述；**D** 未核实。涉及 Skydive 内部实现的部分一律明确标注「未公开 / 推断」，不当作事实。

## 0. 一页结论

1. **热键可以改成两键，但形态受限**：现有 `tauri-plugin-global-shortcut 2.3.2`（底层 `global-hotkey 0.8.0`）只支持「可选修饰键 + 恰好一个主键」；macOS 走 Carbon `RegisterEventHotKey`，Windows 走 `RegisterHotKey`。因此「1 个修饰键 + 1 个键」的两键组合可行；**Fn / Globe 键、纯修饰键按住（如右 Ctrl）、两个普通键同时按（如 J+K）都不支持**，除非另写低层键盘监听（macOS CGEventTap 需输入监控/辅助功能权限，Windows 需低级键盘钩子），不推荐放进本轮。
2. **推荐两键默认**：macOS 用 `⌃V`（Control+V），Windows 用 `Ctrl+Q`。两者都不在 Apple / Microsoft 官方系统快捷键清单中；Windows 两键下 V 无法保留（`Ctrl+V` 粘贴、`Win+V` 剪贴板历史、`Alt+V` 菜单助记、`Shift+V` 只是打字），所以 Windows 换 `Ctrl+Q`。设置页提供可改键、预设、冲突检测和注册失败回滚；保留旧三键 `Ctrl+Alt+V` 作为兼容预设。
3. **Skydive 的回复呈现**：官方确认回复是**屏上文字**（并能在屏幕上叠加图形说明正在做什么、画简单示意、标注应用），未提语音播报；帮助中心确认顶部打开、可拖动、再按热键或点 X 最小化、可切 Voice/Typing、可 Stop、Esc 连按两次停止、移动鼠标或打字会暂停 [1][2]。媒体实测补充：顶部状态条 / 指示器 + 屏幕文字气泡 + 圈画下划线，基本静默 [3]。
4. **Skydive 回复的内部实现没有公开**：可确认的只有官方说法「整桌面实时视频流 + 麦克风音频 token 直送云端模型」[1]；透明浮窗是独立置顶窗口、原生面板还是其它方案，OpenAI 未公开。**合理推断**是：桌面端有一层覆盖全屏的透明文字/标注层，接收实时模型的文本与动作流并就地绘制；不能把推断写成事实。
5. **我们不复制 Skydive 的实时视频/云端模型路线**（已有 D-1 A：本地识别 + 按需截前台窗口 + 现有聊天模型循环；S-2 已拍板不做录屏）。可借鉴的是产品层交互：**静默、悬浮状态条、屏上文字气泡、动作字幕、可停可收起**。
6. **浮窗改造推荐**：保留现有右下角独立透明置顶窗，平时是 40×40 麦克风圆钮；录音时展开为录音条；识别完成后展开为文字卡片，按「录音 → 识别中 → 展示识别文字 → 机器人思考/操作字幕 → 流式回复 → 完成」投影。宽度上限从 360 提到 420、高度上限从 120 提到 420，卡片向上/左生长；长回复卡片内滚动，并提供「在主窗口查看 / 收起 / 停止」。不新增后端回复通道：浮窗直接复用已广播的 `bot-chat-delta` / 工具事件 / `bot-turn-status`，按会话号过滤；识别文字用现有 `vc-transcript-ready`（改为带 `turnId` 的结构）。
7. **分两阶段**：阶段 A 落两键热键配置 + 浮窗文字/回复投影 + 尺寸与多屏锚定（纯 Tauri 窗口，风险低）；阶段 B 做 macOS 非激活 `NSPanel`/全屏可见、Windows 非激活置顶、同热键停止、可选实时波形/临时识别。本轮先评审方案，确认后再按阶段提交。

---

## 1. 热键调研：两键可行性与无冲突键位

### 1.1 现状（代码事实）

- `src-tauri/src/startup/services.rs:105-131` 硬编码 `hotkey_mods`（macOS `SUPER | CONTROL`，其余 `CONTROL | ALT`），同组注册 `W / N / T / V` 四个键，其中 V 是「按住说话」。
- `src-tauri/src/lib.rs:377-415` 的事件处理器用 `shortcut.key == Code::KeyV` 识别 PTT，只对 V 分发 `Pressed` / `Released` 到 `voice::ptt_hotkey(app, pressed)`；W/N/T 只响应按下。
- **没有热键设置 UI、没有持久化配置、没有冲突检测/可改键**。设计文档 §4.7 要求「键位可改、与 W/N/T 不冲突」，错误码 `VcHotkeyTaken` 只在设计里规划、未落地。
- `src/components/VoiceControl/VoiceControlSection.tsx:141-145` 仍写死文案「默认 ⌘/Ctrl+Alt+V」。

### 1.2 底层能支持什么（A：本地 crate 源码）

`global-hotkey 0.8.0` 的 `HotKey` 定义是「optional modifiers + one key」（`hotkey.rs:48-59`）；字符串解析在 `hotkey.rs:168-200` 明确拒绝多个主键，`HotKey::new` 只接受 `ALT / SHIFT / CONTROL / SUPER(META)` 修饰位；`Code` 枚举里没有 Fn/Globe 键。

| 形态 | 能否用现有依赖 | 证据 / 说明 |
|---|---|---|
| 1 个修饰键 + 1 个主键（两键） | ✅ 可以 | `HotKey::new(Some(mods), key)`；macOS Carbon / Windows `RegisterHotKey` 都支持 |
| 2 个修饰键 + 1 个主键（三键，现状） | ✅ 可以 | 现有 W/N/T/V 即此形态 |
| 无修饰单键（极特殊键如 F13） | ⚠️ 形式支持但不适合做按住说话 | 普通字母/数字单键会抢正常输入；笔记本无 F13 |
| Fn / Globe + 键 | ❌ 不支持 | `Code` 无 Fn；Carbon `RegisterEventHotKey` 不注册 Fn；系统本身用 Fn 做听写/输入法 |
| 纯修饰键按住（右 Ctrl / 双击 Ctrl） | ❌ 不支持 | 事件模型必须有一个非修饰主键；双击/长按需自己监听 |
| 两个普通键同时按（J+K 和弦） | ❌ 不支持 | 解析器只允许一个主键；`RegisterHotKey` 也以「修饰键 + VK」为单位 |
| macOS 低层 `CGEventTap` / Windows `WH_KEYBOARD_LL` | 技术上可做，但不在本轮 | macOS 需「输入监控」及/或辅助功能权限；Windows 需全局低级钩子；增加隐私面与稳定性风险。和设计 §4.7「不监听键盘」的边界冲突 |

**结论**：用户要的「两个按键」如果指**一个修饰键 + 一个普通键**（例如 `⌃V` / `Ctrl+Q`），用现有依赖就能做到，不需要新权限；如果指「两个普通键同时按」「Fn+键」「单按/双击修饰键」，则必须引入低层键盘监听，本轮不推荐，列为另议。

补充事实（影响按住说话体验）：
- macOS 侧 `kEventHotKeyPressed/Released` 由 Carbon 正常成对发出；Windows 侧 `WM_HOTKEY` 只有按下，`global-hotkey` 用 `GetAsyncKeyState` 每 50ms 轮询主键何时松开，再补发 `Released`（`platform_impl/windows/mod.rs:148-170`）。因此 Windows 的松手检测多出最多约 50ms，相对本地 ASR 延迟可接受；按住期间不会自动重复（`MOD_NOREPEAT`）。
- 注册冲突只能以 `register()` 的返回值为准：macOS 失败返回 `FailedToRegister`，Windows 已占用返回 `AlreadyRegistered`（错误码 `ERROR_HOTKEY_ALREADY_REGISTERED`）。没有任何跨平台 API 能在注册前查询「系统/其它应用是否占用」；预检只能查我们自己的黑名单与 W/N/T 表。

### 1.3 无冲突键位候选（A：Apple / Microsoft 官方清单）

官方快捷键清单核对（[4] Apple Mac keyboard shortcuts；[5] Microsoft Keyboard shortcuts in Windows）：

- **macOS 系统常见占用**：`⌘Space` Spotlight、`⌘Tab` 切应用、`⌘\`` 同应用窗口切换、`⌘Q/W/N/T/...` 应用通用键、`⇧⌘3/4/5` 截屏、`⌃Space` / `⌃⌥Space` 切换输入源、`⌃⌘Q` 锁屏、`⌥⌘Esc` 强制退出、Fn 组合（Fn-D 听写、Fn-Q 快速备忘录等）。Apple 文本编辑列表里 `⌃A/E/F/B/L/P/N/O/T/K/D/H/Y` 有 Emacs 绑定，**未列 `⌃V`、`⌃Q`**。
- **Windows 系统常见占用**：`Win+空格` 切输入语言、`Win+V` 剪贴板历史、`Win+L/E/D/I/S/Q/R/Tab/Shift+S/...`、`Alt+Tab/Esc/F4/Space`、`Alt+下划线字母`（菜单助记）、`Ctrl+Alt+Del`、`Ctrl+Shift+Esc`、`Ctrl+空格` 中英文输入法切换、`Ctrl+Shift` 切换键盘布局、`Ctrl+V` 粘贴、`Ctrl+Shift+V` 粘贴为纯文本。Microsoft 清单**未列 `Ctrl+Q`**（但个别应用可能把它当退出键，属应用级）。

推荐与备选：

| 平台 | 推荐默认（两键） | 理由 | 可选的备选 | 明确避开 |
|---|---|---|---|---|
| macOS | `⌃V`（Control+V） | 保留 V 的语音语义；Apple 官方清单未占用；不与 `⌘V` 粘贴冲突 | `⌃Q`（Control+Q）；`⌘` 不建议 | `⌘Space`、`⌃Space`、`⌘V`、`⌥Space`（ChatGPT/Raycast 常用 [C]；且 Option+字母会输入特殊字符，随键盘布局不同）、任何 `⌘+字母` 通用应用键 |
| Windows | `Ctrl+Q` | V 在 Windows 两键下四路全撞（见下表）；Microsoft 官方系统清单未占用 `Ctrl+Q` | 旧三键 `Ctrl+Alt+V`（兼容预设） | `Ctrl+V`、`Win+V`、`Alt+V`、`Shift+V`、`Ctrl+Space`、`Win+Space`、`Alt+Space` |

**为什么 Windows 不保留 V 的两键组合**：

| 候选 | 冲突 |
|---|---|
| `Ctrl+V` | 粘贴（系统文本编辑通用） |
| `Win+V` | Windows 剪贴板历史（Microsoft 官方） |
| `Alt+V` | Windows 菜单助记键（Microsoft 官方说明「Alt+下划线字母」）；多数应用 View 菜单 |
| `Shift+V` | 直接打字输入大写 V，不可做全局热键 |
| `Ctrl+Alt+V` | 现状三键；Office 等应用里是选择性粘贴（应用级） |

**诚实边界**：官方清单只能保证不撞**操作系统级**快捷键；应用级（终端、浏览器、IDE、Office 的退出/菜单/快捷键）无法穷举。全局热键注册成功后事件会被本应用截获，前台应用收不到；注册失败或被占用时则可能落回应用行为。因此必须做成**可改键 + 注册失败可读提示 + 失败保留旧键**，而不是另一个硬编码。上述默认键位在实现后仍需在 macOS / Windows 实机各注册一次验证（含中文输入法激活状态）。

### 1.4 改造方案

#### 数据与配置

- 新文件 `src-tauri/src/voice/hotkey.rs`（或 `vc/hotkey.rs`，随语音模块组织；文件 ≤1500 行）负责：
  - 平台默认值：macOS `Control+KeyV`；Windows `Control+KeyQ`；Linux 暂保留旧三键 `Control+Alt+KeyV`（本方案不针对 Linux 做两键优化）。
  - 解析/格式化：配置存 `Shortcut::into_string()` 的规范字符串（如 `control+KeyQ`、`super+KeyV`），读取用 `Shortcut::from_str` 校验；单测必须覆盖各平台默认值与自定义值的 into_string → from_str 往返，防大小写/别名漂移。UI 再格式化为 `⌃V` / `Ctrl+Q` 展示。
  - 校验：只允许「1 个修饰键 + 1 个主键」的两键组合（自定义）；Shift 不能作为唯一修饰键（否则抢大写字母/符号输入，实现时收紧为任何含 Shift 组合一律拒绝，旧三键兼容预设仅平台精确同值放行）；主键默认限制为字母/数字/F 键/标点中的非危险键，Escape/Tab 等纯控制键默认拒绝（确需时可放开为「警告」）；拒绝与 W/N/T 重复；拒绝系统保留清单。
  - **W/N/T 键位单源**：把 `startup/services.rs` 现有的 `hotkey_mods` 与 W/N/T 列表抽成唯一常量/函数，注册与热键校验共用，校验不得手抄第二份表。
  - 持久化：`data_dir/vc-settings.json`（`{ version, hotkey }`，临时文件 + rename 原子写；缺失/损坏回落平台默认并记日志）。不复用 `vc-enabled.flag`（那是开关标志），暂不改 `bot-config.json`（避免无关字段与 preserve 逻辑扩散）。
  - **升级行为**：现状没有持久化键位（硬编码三键），因此本次上线后所有用户默认直接切到新两键（macOS `⌃V` / Windows `Ctrl+Q`），不静默保留旧三键；设置页展示当前键位，并提供旧三键兼容预设（macOS `⌃⌘V` / Windows 与其它平台 `Ctrl+Alt+V`）供用户主动选择（选了就写入配置）。
  - 注册生命周期：见下。
- 错误码：新增 `VcHotkeyTaken`（现有设计 §6.4 已规划），组合非法用已有 `InvalidArgument`；同步 `src-tauri/src/error.rs` 的枚举/`ALL`/Display 与 `src/lib/errorHandler.ts` 联合类型、`hintForCode`（`audit_error_codes.py` 会拦）。
- 审计：修改热键写 `vc.hotkey_change`（只记格式化后的按键字符串），同步 `docs/acceptance/event-names.md` 白名单与相关验收卡。

#### 启动、开关与切换（事务式）

1. **启动**：W/N/T 仍按现有固定三键注册；PTT 独立读取 `vc-settings.json`，**仅当 `vc-enabled.flag` 存在时**注册（现在是无论开关都注册 V，关闭态也会抢键，应一并修正）。注册失败不阻塞启动：记日志 + 记录 `registered=false / error`，设置页与浮窗待命态显示「热键被占用」。如果未启用语音操控，则完全不注册 PTT。
2. **开启开关**：先校验配置并注册当前 PTT 热键，成功后再写 `vc-enabled.flag` 与同步浮窗；失败则返回 `VcHotkeyTaken`，不写 flag，开关保持关闭，设置页提示「按键被占用，请换一个」。
3. **关闭开关**：先取消进行中的录音/提示停止、注销 PTT 热键、销毁浮窗、删除 flag（顺序以失败可回滚为准：至少保证 flag 删除后热键不残留）。
4. **改键**：
   - 预检：格式、两键限制、系统黑名单、与 W/N/T 冲突（含大小写/修饰键归一）；应用级已知冲突给黄色警告不硬拦。
   - 注册新键（旧键仍在）→ 失败：返回 `VcHotkeyTaken`，旧键保持不变；成功：原子写配置 → 注销旧键。若写盘或注销旧键失败：回滚（注销新键、恢复旧配置）并上抛错误，保证任一时刻至少有一个可用热键或状态清晰一致。
   - 若旧键 == 新键：幂等成功，不发审计不改盘。
5. **事件分发**：`lib.rs` 不再用 `shortcut.key == KeyV`；改为比较「当前 PTT 快捷键」（或 id），命中则 `Pressed/Released` 送 `voice::ptt_hotkey`；W/N/T 分支保持不变。注意 Tauri 的 `Shortcut` id 由 modifiers + key 哈希生成，预检禁止与 W/N/T 同值，避免覆盖注册表。
6. **停止与取消**：
   - 录音中：松开热键 = 结束并识别（现状）；点浮窗取消按钮（或以后增加快捷键）调用 `vc_cancel`。
   - 进行中（思考/执行/回复）：点浮窗「停止」调用现有 `bot_stop { sessionId }`；**同热键按下即停止**（Skydive 式）需要后端知道当前语音 turn 是否在途，放在阶段 B，与浮窗状态绑定一起做，避免现在前端各自猜测。
   - 录音时如果上一轮语音 turn 还在跑：阶段 A 由 ChatPanel 的 busy 检查返回拒绝并让浮窗显示「上一轮还在进行中」；阶段 B 改为同热键停止，而不是开新录音。

#### 设置页 UI（`VoiceControlSection.tsx`）

- 新增「按住说话热键」卡片：
  - 当前平台键位展示 + 「修改」按钮进入录制态（按下组合键捕获；也给出预设按钮：`⌃V`/`⌃Q`（macOS）、`Ctrl+Q`/`Ctrl+Alt+V`（Windows））。
  - 冲突提示：红色错误（系统保留 / 与 W/N/T 重复 / 注册失败）；黄色警告（可能是应用快捷键，如 Windows Ctrl+Q、macOS ⌃V 在终端）；「恢复默认」。
  - 状态行：已注册 / 未注册（功能关闭）/ 被占用（启动注册失败，附原因）。
- 更新现有说明文案：去掉写死的「默认 ⌘/Ctrl+Alt+V」，改成读取后端当前键位；说明按住说话、松开识别发送、右下角浮窗行为。

---

## 2. 桌面独立浮窗调研：大厂与同类产品

### 2.1 OpenAI Skydive（A 官方 + C 媒体）

| 维度 | 事实 | 级 | 来源 |
|---|---|---|---|
| 打开方式 | Mac 默认 `Control+Space`，在 ChatGPT `Settings > Keyboard shortcuts > Skydive > Open Skydive` 可改 | A | [2] |
| 初始位置与窗口控制 | 打开在屏幕顶部居中，可拖到左上/右上角；再按快捷键或悬停顶部条点 X 最小化（Mac 上 X 只最小化，退出走 Dock 右键 Quit） | A | [2] |
| 输入切换 | `Command + D` 在 Voice / Typing 间切换；展开文本框点麦克风图标可静音（静音后后台仍持续听也会计费） | A | [2] |
| 回复呈现 | 回复是屏上文字；能在屏幕叠加图形说明正在做什么、画简单示意、标注应用；官方未提语音播报 | A | [1] |
| 媒体实测 | 常驻顶部文字条（「Control computer」）；顶部指示器显示聆听/简述正在做什么；回复用屏幕文字气泡、会在元素上画圈/下划线；基本不语音回话，澄清也用气泡 | C | [3] |
| 停止/接管 | Stop 按钮停止当前任务；1 秒内连按两次 Esc 停止；光标在文本框闪烁时用 Stop；移动鼠标或打字可暂停（部分动作可能继续）；可让 Skydive 清除 pointer/drawing/note | A | [2] |
| 节奏设置 | Action speed：Deliberate / Balanced / Fast | A | [2] |
| 底层看/听 | 官方：发送整桌面实时视频流，麦克风音频作为 token 流直通模型；常还没说完就开始做第一步 | A | [1] |
| 速度 | 官方称比旧式电脑操作快 10 倍以上（第三方口径提到 Default 17× / Fastest 26×，OSWorld 2.1 单任务约 2 分钟；属 C） | A/C | [1][3] |

### 2.2 Skydive「机器人回复」的实现：哪些知道、哪些不知道

**能确认的部分（产品层）**
- 回复不是语音播报，而是**屏幕文字** + 可能的图形标注/圈画；输入语音只是驱动，输出仍是屏上视觉层 [1][3]。
- 顶部有常驻状态条/指示器，显示正在听、正在做；回复文字以气泡形式出现（媒体观察 [3]）。
- 控制面：Stop、Esc×2、可移动/最小化、Voice/Typing 切换；动作期间用户输入优先、动鼠标/打字暂停 [1][2]。

**未公开、只能推断的部分**
- OpenAI **没有公开** Skydive 浮窗的技术实现：是原生 `NSPanel`、普通置顶窗口、Electron/Chromium 层、还是注入目标应用，均无官方文档。
- **推断**（标注为推断）：桌面端有一层覆盖全屏的透明置顶 overlay，接收云端实时模型持续输出的文字/动作指令，将文字气泡绘制在指针或目标控件附近，并把圈画/下划线落到屏幕坐标；顶部条是同一 UI 层的控制面。具体窗口层级、点击穿透、焦点策略、气泡布局算法不可知。
- 我们能确认的架构事实只有官方那句「整桌面实时视频 + 音频 token 直通云端模型」[1]；因此 Skydive 的「边看边听边做、亚秒响应」依附于私有实时模型，第三方无法照搬（与 `docs/VOICE-CONTROL-SCREENCAST-RESEARCH-2026-12-24.md` 结论一致：不做录屏，维持 D-1 A + 截图路线）。

**对 wmessage 的直接含义**
- 我们的机器人回复**已经存在**：本地 ASR 把转录送进现有聊天链，后端通过 `bot-chat-delta` / `bot-tool*` / `bot-turn-status` / `bot-msg-upserted` 广播流式过程与终稿，主窗口 ChatPanel 已在投影。浮窗缺的不是「再实现一个机器人回复」，而是**把同一份回复投影到浮窗**。
- 所以不新增模型调用、不做 TTS（保持 D-14 不播报）、不改消息发送链；浮窗只是第二个投影面（`bot/stream_log.rs:255-264` 已说明事件是广播给多窗口、各自按 `sessionId` 收敛）。

### 2.3 同类产品 / 开源浮窗的成熟做法（B/C）

公开可核实的「语音 + 看屏并动手」大厂消费级产品目前主要是 OpenAI Skydive；微软 Copilot Vision 是只读看屏（用户主动开启共享、不能点击/输入，见 `docs/VOICE-CONTROL-RESEARCH-2026-12-23.md` §1、§3，A），Wispr Flow / Superwhisper 是垂直听写产品，开源项目补足了窗口实现细节。下表按「可借鉴的浮窗机制」整理：

| 产品 / 项目 | 浮窗做法 | 可借鉴 | 来源 |
|---|---|---|---|
| Microsoft Copilot Vision（Windows） | 语音提问、用户主动开启屏幕共享；只读，不能操作屏幕条目，不复用跨会话屏幕/摄像头 | 大厂在语音看屏上的边界：默认只读、显式开启共享 | `VOICE-CONTROL-RESEARCH-2026-12-23.md` §1/§3（A） |
| Wispr Flow（听写） | 紧凑深色浮动条/胶囊随激活出现（波形→成品文本）；无独立主窗口；Mac 默认按住 Fn（`Fn+Space` 免手持）；半秒内双击 PTT 切免手持；只允许 Caps Lock 作为单键 | 「日常态极小、激活态展开」；热键可改与设备级保存 | [7] C（第三方整理 docs.wisprflow.ai） |
| Superwhisper / OpenSuperWhisper | macOS 用无边框 `NSPanel` 出现在文本光标附近，约 200pt 宽、5 态（connecting/recording/decoding/busy/noMic）；插入完成即销毁；全屏应用上需把 panel level 提到 `.screenSaver`，并设 `.canJoinAllSpaces + .fullScreenAuxiliary` | 浮窗状态机宁少勿多；全屏覆盖需要原生层级设置；不激活当前应用 | [8] B |
| hands-free 听写胶囊 | 吸顶/吸光标透明浮窗，波形+文字；预览每 1.2s 显示最近 5 词；松手 Transcribing→终稿→2s 自动隐藏；generation 计数防旧 hide 定时器误关新会话；终稿宽度 280→最大 420 | 预览不触发窗口 resize；用 generation/turnId 丢弃迟到事件；宽度上限约 420 | [9] B |
| Open-Less 选区问答 | 胶囊只做临时状态 UI；**答案窗口与胶囊分离**，新开 Tauri 窗口锚在胶囊上方 8px，可滚动/复制，Esc/点外部/30s 超时关闭，可 Pin，Markdown 建议 ≤3 段约 200 字 | 临时态与阅读态分离；长内容不要硬塞进小胶囊；可固定/关闭 | [10] B（issue 设计） |
| Tauri 覆盖层实践 | 普通 Tauri `NSWindow` 点击/创建容易抢焦点；不抢焦点需子类/`nonactivatingPanel`；改尺寸+位置用一次 frame 更新更稳；透明 webview 有 GPU/耗电成本；Windows 用 `WS_EX_TOPMOST/NOACTIVATE/TOOLWINDOW/LAYERED/TRANSPARENT` | 阶段 B 的原生补丁清单；窗口始终贴合内容、不留大片透明可点区 | [11] B/C |

### 2.4 我们采纳与不采纳的

**采纳**
- 极简待命态 + 激活时展开（Wispr / OpenSuperWhisper）。
- 静默文字回复 + 状态指示（Skydive + 现有 D-14）。
- 浮窗中显示「你说的」+「机器人正在做什么」+「机器人回复」；支持 Stop（Skydive）。
- 长回复滚动、可收起/回主窗口（Open-Less「临时胶囊 vs 阅读态」）；不把 3 行长回复硬压成一行标题。
- 用 turnId/sessionId 过滤迟到事件，避免旧回复串进新会话（hands-free generation 思路）。
- 阶段 B 非激活 / 全屏覆盖（Skydive 式常驻感；macOS 原生补丁清单）。

**不采纳（本轮）**
- 整桌面录屏/持续听、常开计费（隐私与既有拍板冲突）。
- 屏幕上画圈/画箭头标注：目前动作面是 AX 树触发而不是坐标定位，没有稳定的控件屏幕矩形可标注；等 `context` 截图/控件 bounds 体系成熟后另议。
- 全局监听 Esc / 打字抢占 / 双击热键：需要输入监控或低级钩子权限，设计 §4.7 已明确不做。
- 顶部居中常驻长条：Skydive 顶部条占满屏幕宽度，容易盖住标签栏/工具栏；我们保持右下角胶囊，展开卡片向上生长，不挡当前操作区。
- 语音播报（保持 D-14/D-15 不做）。

---

## 3. 浮窗改造方案

### 3.1 目标与边界

**本轮范围**
- 浮窗能在识别完成后显示识别文字；在机器人回复期间显示动作字幕/流式回复/终稿；支持停止、收起、打开主窗口；错误态和拒绝原因可见。
- 状态机与现有设计 §4.3 / §6.2 对齐（idle / 聆听 / 思考 / 执行 / 待确认 / 暂停；本轮落前四类，confirm/paused 保留）。
- 尺寸/位置适配：更高更宽、按内容收拢、多显示器跟随、避免流式时反复抖动。
- 不改浮窗协议 / 聊天消息发送语义（仍是当前会话普通消息）；不引入实时视频、不新增模型调用；屏幕上下文生产接入见设计 §4.2 / §4.4（2026-12-24 完成，不再依赖旧 `run_vc_turn`）。

**阶段 B（不在第一批代码内）**
- macOS 非激活 `NSPanel`（不抢焦点）+ `fullScreenAuxiliary` + 提高 window level；Windows `WS_EX_NOACTIVATE` 等；支持在全屏应用之上可见；点击停止/收起不激活主窗口。
- 同热键停止当前 turn（需要后端 voice turn 状态）、可选波形（`vc-level`）、临时识别 `vc-partial`（SenseVoice 非真流式，需分块重识别，先测 CPU/闪烁再决定）。

**明确不做**
- 不做常听/唤醒词、不做语音播报、不做屏幕标注绘制、不做悬浮窗内编辑发送（保持「浮窗展示 + 主窗口交互」分工）。

### 3.2 浮窗状态与视觉

现有 `VcPill` 只有 idle / recording / finalizing / error 四态，且后端只发 `vc-state` 与 `vc-transcript-ready`（`voice/mod.rs:233`）。改造后：

| 状态 | 触发 | 浮窗展示 | 尺寸（逻辑 px，内容决定） |
|---|---|---|---|
| 待命 idle | 无录音 / 无进行中 turn；或用户收起回复 | 40×40 圆形麦克风按钮；hover title 显示「按住 ⌃V 说话 · 点按打开设置」；热键未注册时带黄点 | 40×40（含外边距 52 左右，沿用现有） |
| 录音 recording | 热键按下 / `vc_press` | 红点脉冲 + 「录音中 0:03」+「松开发送」+ 取消 ×（点按 `vc_cancel`） | 高约 40，宽随文案 180–260 |
| 识别中 finalizing | 松开热键，VAD/ASR 中 | 转圈 + 「识别中…」；可保留一句「正在整理你的话」 | 高约 40，宽约 160–220 |
| 展示识别文字 / 提交 sending | `vc-transcript-ready` 到达 | 小卡片：标题「你说」+ 识别文本（最多 3 行，超出省略/滚动）；状态「发送中…」 | 宽 300–360，高约 100–180 |
| 思考 / 执行 working | `vc-turn-accepted` 收到 sessionId；`bot-*` 事件流开始 | 卡片上半：识别文本（可折叠为一行）；中部状态行「正在看屏幕… / 正在点击「发送」…」；下半：流式回复（若已有）；右上停止按钮；底部「在主窗口查看」 | 宽 360（最大 420），高 120–320 |
| 回复中 / 完成 done | `bot-chat-delta` 累积；`bot-chat-report`/`bot-msg-upserted` 终稿；`bot-turn-status` 终态 | 识别文本（灰底引用块）+ 回复正文（流式追加，最多卡片高度内滚动）；底部「已停止」/「完成」+「在主窗口查看」+「收起」；长回复（> 约 800 字/超过高度）提示「内容较长，已在主窗口完整显示」 | 宽 360–420，高 180–420，内部滚动 |
| 需确认（保留） | 后续接到确认事件 | 状态提示「需要你在主窗口确认」+ 前置主窗口 | 同 working |
| 错误 error | 前置失败 / ASR 失败 / 无会话 / busy / 热键占用 | 警示图标 + 可读原因（如「先在主窗口打开一个聊天会话」「当前对话正在回复中」）+「打开设置 / 打开主窗口 / 重试 / 收起」；语音未开启时点按打开设置在现有行为保留 | 宽 280–360，高 64–140 |

视觉骨架（右下角，卡片向左上展开）：

```text
待命（40×40 圆钮）
      ┌────┐
      │ 🎤 │
      └────┘

录音中（≈ 220×40）
┌──────────────────────────────┐
│ ● 录音中 00:03      松开发送 × │
└──────────────────────────────┘

执行/回复（≈ 380×220，固定阅读区，内部滚动）
┌──────────────────────────────────────┐
│ 你说                                  │
│ “把这段文字发给张三”                    │
│ ──────────────────────────────────── │
│ ● 正在操作屏幕：点击「发送」…      ■   │
│ 好的，已经为你发送了……（流式追加）        │
│                                        │
│ [在主窗口查看]                    [收起] │
└──────────────────────────────────────┘
```

设计细节：
- 用现有 `nm-card` / CSS 变量（`--t2`、`--t5`、`--brand`、`--dur-chip` 等），不引入新视觉体系；动效仅做透明度/高度展开（约 160–200ms ease-out），遵守 `prefers-reduced-motion`。
- 识别文字在 ASR 完成时立即显示（不等回复）；长识别文本最多显示 3 行（可用 `title` 看全文），避免卡片一开始就占满屏。
- 动作字幕从工具事件映射为人话（`ui_inspect`→「正在查看界面」、`ui_click`→「正在点击控件」、`ui_type`→「正在输入文字」、`ui_key`→「正在按键」、`ui_scroll`→「正在滚动」、`screenshot`→「正在看屏幕」等）；不展示模型思考链（`bot-think-delta` 不投影正文，避免泄露内部推理与界面噪声）。
- **流式期间不随每个 token 改窗口高度**：回复区固定高度（如 120px）内部滚动，只在阶段切换（idle/录音/卡片/错误）时通过 `vc_pill_resize` 改一次窗口；否则每来一行就 `ResizeObserver` → IPC 改尺寸会造成抖动和大量调用。
- 回复完成不强制自动隐藏：保持展开直到用户「收起」、再次按住热键或点开主窗口；这样「识别后显示文字」不会一闪而过。若后续觉得占地，可在设置里加「完成后自动收起」开关（不在本轮）。
- 单击待命圆钮沿用现有 `vc_pill_open_settings`（唤回主窗口并深链设置）；卡片上的「在主窗口查看」也走类似命令，但只聚焦主窗口/对应会话，不打开设置。卡片「停止」调用 `bot_stop { sessionId }`；录音取消调用 `vc_cancel`。

### 3.3 窗口、定位与多屏

- **保持右下角锚定，向上/左生长**，不改到顶部居中：机器人正在操作屏幕上方/中部，顶部条容易挡住标签栏或菜单；右下角是既有用户预期。
- **尺寸上限调整**：`src-tauri/src/voice/pill.rs` 当前 `MAX_W=360、MAX_H=120`，需放宽到 `MAX_W=420、MAX_H=420`；`MIN` 不变。`vc_pill_resize` 的去重（`LAST_SIZE`）保留，并让前端只在阶段切换时上报；卡片内部滚动区域自身不触发窗口 resize。注意：`vc_pill_resize` 在尺寸与上次相同时会提前返回（`pill.rs:137`），所以锚定屏切换必须走单独的重定位逻辑并重置 `LAST_SIZE`，不能只靠尺寸变化触发移动。
- **多显示器**：当前 `bottom_right_position` 只看 `primary_monitor()`（`pill.rs:106-122`）。改为：
  - 在按下热键开始录音（或 `vc_press`）时读取 `app.cursor_position()`（Tauri 返回物理像素 `PhysicalPosition<f64>`）→ `app.monitor_from_point(x, y)`（同样按物理点传入），得到当前光标所在显示器并记为 anchor monitor（`cursor_position` 与 `work_area` 都是物理像素，另存 `scale_factor` 用于换算逻辑尺寸，沿用现有代码「物理坐标 ÷ scale_factor = 逻辑坐标」的口径，不能混用）；拿不到就回落 primary。
  - 整个录音/回复期间始终相对该 anchor 的 work area 右下角定位；鼠标移走不会让浮窗跳屏。
  - 窗口创建（开关打开）时可先用 primary；开始录音时若发现锚定屏变化，**强制把窗口移到当前屏右下角并重置 `LAST_SIZE`**，保证同尺寸换屏也会重定位。
  - 纯计算函数 `anchor_bottom_right(work_area, scale, w, h, margin)` 抽出来单测；单测覆盖「同尺寸换屏仍重定位」；用 mock runtime 测无显示器时回落 `(20, 20)` 不 panic（保留现有守卫）。
- **避免透明区域挡点击**：窗口尺寸贴合内容（现有 ResizeObserver 机制），不整屏铺透明窗；卡片内空白区不额外扩大。
- **抢焦点**：阶段 A 仍是普通 Tauri 窗口（`.focused(false)` 创建），点击按钮可能把本应用带到前台——录音取消/主窗口查看可以接受；但若用户点「停止」时机器人正在操作别的应用，前台切换可能导致后续动作被前台闸拒绝（这是安全设计，但体验会中断）。因此阶段 B 优先做非激活面板：macOS `NSPanel`（`nonactivatingPanel`）+ `fullScreenAuxiliary` + 合适 window level（参考 [8][11]），Windows `WS_EX_NOACTIVATE`/`focusable(false)` 并实测点击不激活；若现有 `objc2` 足够则不加依赖，否则评估 `tauri-nspanel` 并写一行依赖理由。
- **全屏**：现有 Tauri 窗口在 macOS 上盖不住全屏应用（设计 §4.11 已知）；阶段 B 一并设 `fullScreenAuxiliary` 与更高 level，并用全屏 Safari/全屏播放器实机验证。Windows 在 `always_on_top` 下验证普通最大化与全屏应用（exclusive fullscreen 游戏不做承诺）。

### 3.4 事件与数据流（复用现有广播，不双写回复）

现状：
- 后端 `vc-state` 携带 phase（idle/recording/finalizing/error/cancelled）；`vc-transcript-ready` 携带**单个字符串**（`voice/mod.rs:224-239`），ChatPanel 收到后经 `sendTextRef` 发送（`ChatPanel.tsx:313-315`）。
- 聊天流式事件由 `bot/stream_log.rs:emit_recorded` **广播到所有窗口**并盖 `sessionId`/`seq` 信封；主窗口按当前会话过滤（`useChatStream.ts:124+`）。`sendText` 有三个早退拒绝分支（围观会话 / 本会话在途 / 无会话，`useChatSend.ts:391-419`），目前在主窗口只显示 hint，浮窗看不到。

改造后的事件链（最小改动）：

1. **识别完成**：`voice::release_sync` 生成 `turnId`（uuid 或单调 id），发 `vc-transcript-ready`，payload 从 `string` 改为 `{ turnId, text }`（同步修改 `ChatPanel.tsx` 与 `ChatPanel.voice.test.tsx`）。浮窗收到即进入「展示识别文字 / 发送中」，`vc-state idle` 仅在当前无活跃 turn 时才回待命（避免紧随其后的 idle 把文字清掉）。
2. **绑定会话**：ChatPanel 的 `sendText` 接收 `{ turnId, text }`，并把 `voiceTurnId` 透传给 `runChat`（新增可选参数；普通打字发送不传，行为不变）：
   - `sendText` 命中三个预检拒绝分支（围观会话 / 本会话在途 / 无会话）时发 `vc-turn-rejected { turnId, reason, message }`（reason：`exec_watch` / `busy` / `no_session`），浮窗显示可读原因与「打开主窗口」。
   - `runChat` 入口还有一层静默返回守卫（`!sid || isInflight(sid)`，`useChatSessionActions.ts:255-257`）；带 `voiceTurnId` 进入时若命中，同样发 `vc-turn-rejected`（`no_session` / `busy`），避免浮窗永远停在「发送中」。
   - 守卫通过后、`invoke("bot_chat")` 之前发 `vc-turn-accepted { turnId, sessionId, text }`（浮窗据此绑定本 turn 的 `sessionId`）。如果后端返回 `full.busy=true`（会话锁被其它实例占用，`useChatSessionActions.ts:290-302`），再发一条 `vc-turn-rejected { reason: "busy", ... }`；浮窗 reducer 允许 accepted 后的 rejected 覆盖为错误终态。
   - `invoke("bot_chat")` 抛错进入 `catch` 且已经 accepted 时，发 `vc-turn-failed { turnId, message }`；浮窗保留已收到的部分回复，追加失败提示并结束「进行中」。这样无论哪条失败路径，浮窗都有终态，不会挂起。
   - 以上 `vc-turn-*` 是主窗口发、浮窗监听的桥事件（前端 `emitTo("vc-pill", ...)`，`turnId` 用于丢弃迟到旧事件）。权限已核对：`src-tauri/capabilities/default.json` 的 `core:default` 包含 `core:event:default`（`listen`/`unlisten`/`emit`/`emit-to`），无需新增 capability；实施后用单测模拟事件并在实机验证主窗口隐藏时浮窗仍能收到。
   - 浮窗 reducer 另设握手超时（例如收到 `vc-transcript-ready` 后 8 秒内既无 accepted 也无 rejected → 错误卡片「发送状态未确认，请到主窗口查看」），作为事件丢失兜底；打字发送与正常回复不受影响。
   - 生产接入已改为 `bot_chat(voiceTurnId)`（2026-12-24）：主窗口发送链仍负责 `vc-turn-accepted/rejected/failed` 回执，后端在 `bot_chat_entry` 里经 `begin_vc_turn` 登记语音会话、装配屏幕上下文并暂存到内存槽，guard Drop 兜底清理；浮窗协议不变。
3. **机器人阶段**：浮窗订阅既有广播事件并按 `sessionId` 过滤（只认当前 turn 绑定的会话）：
   - `bot-tool` / `bot-tool-done` / `bot-tool-running` → 映射成状态字幕「正在…」，记录当前工具名；不展示参数里的敏感内容（只显示动作类别）。
   - `bot-chat-delta` → 追加流式回复正文（按 `seq` 去重；若发现 seq 跳号只影响实时预览，最终以终稿为准）。
   - `bot-turn-status` → `running`/`settling` 显示进行中；非 running/settling 为终态 → 结束「进行中」状态，显示完成/停止/失败。
   - `bot-chat-report` / `bot-msg-upserted` → 用终稿全文替换流式拼出的正文，避免漏事件或尾字缺失。
4. **停止/收起**：
   - 进行中点「停止」：`invoke("bot_stop", { sessionId })`；终态事件到达后浮窗显示「已停止」并保留已生成内容。
   - 待命或完成点「收起」：仅切浮窗前端状态回 idle（后端 turn 若已完成无副作用；若在途则先停止或不给收起按钮）。
   - 点「在主窗口查看」：调用新命令（例如 `vc_pill_open_main { sessionId? }`，或复用现有主窗口聚焦入口）把主窗口带到前台；若主窗口当前会话不是本 turn 的 session，可发事件让 ChatPanel 切到该会话（可选，先做只聚焦主窗口也可）。
5. **`vc-caption` / `vc-partial` 与既有设计的关系**：
   - 设计 §6.2 规划了 `vc-partial`（临时识别文字）与 `vc-caption`（动作字幕/最终汇报）。本方案阶段 A 的识别文字用终稿 `vc-transcript-ready`，**不实现 `vc-partial`**（SenseVoice 非真流式，分块重识别先测成本，放阶段 B 评估）；动作字幕由浮窗从既有 `bot-tool*` 投影得到，不新增后端 `vc-caption` 双源。屏幕上下文生产链路已于 2026-12-24 经 `begin_vc_turn` 接通；`ui_batch` 逐步进度由后端 `bot-ui-step` 投影到同一浮窗 reducer，仍不新增 `vc-caption`。

边界情况：

| 情况 | 浮窗表现 | 处理 |
|---|---|---|
| 主窗口没有活动会话 | 错误卡片「先在主窗口打开一个聊天会话」+ 打开主窗口 | `vc-turn-rejected` reason=`no_session` |
| 当前会话正在回复 | 错误卡片「当前对话正在回复中」+ 打开主窗口/停止 | reason=`busy`（`bot_stop` 可停当前会话上一轮） |
| `runChat` 入口守卫/后端 `full.busy` | 同上，结束「发送中」到错误态，不挂起 | `vc-turn-rejected`（允许 accepted 后补发） |
| 后端请求抛错（已 accepted） | 保留已流出内容，追加失败提示 | `vc-turn-failed` |
| 主窗口/浮窗桥事件丢失 | 8 秒握手超时 → 错误卡片「发送状态未确认，请到主窗口查看」 | reducer 定时器 + 测试 |
| 围观执行会话 | reason=`exec_watch` 文案 | 沿用 sendText 的提示 |
| 识别为空/模型未下载/麦克风未授权 | 沿用现有 `vc-state error` 错误卡片（点按设置） | 现有链路 |
| 浮窗重建/重载后旧 turn 已结束 | 回到待命 + 读 `vc_state` 兜底 | 阶段 A 不持久化 turn；阶段 B 可加 snapshot 命令 |
| 切到其它聊天会话 | 浮窗仍显示本 turn 绑定会话的回复（不串台）；活动会话的其它流不显示 | 按 turn 的 sessionId 过滤 |
| 回复超长 | 卡片固定高度内部滚动，底部「在主窗口查看」；不截断终稿，只截断可见区 | CSS overflow + 高度上限 |
| 停止后迟到 delta | `turnId`/终态标记后忽略新 delta 或仅保留终稿 | reducer 守卫 |

### 3.5 涉及文件（提议，非本次修改）

**Rust**
- 新增 `src-tauri/src/voice/hotkey.rs`：默认键位、解析/校验/黑名单、`vc-settings.json` 读写、注册/事务切换、状态查询。
- 改 `src-tauri/src/voice/pill.rs`：`MAX_W/MAX_H`、anchor monitor 计算与调用、命令（如 `vc_pill_open_main`）、阶段 B 原生窗口设置入口。
- 改 `src-tauri/src/voice/mod.rs`：`vc-transcript-ready` 带 `turnId`；考虑把 `vc_press` 与锚定屏联动；阶段 B 的 turn 状态。
- 改 `src-tauri/src/startup/services.rs`：W/N/T 与 PTT 注册分离；PTT 随开关注册；启动失败不阻塞。
- 改 `src-tauri/src/lib.rs`：按当前 PTT 快捷键分发 `Pressed/Released`，去掉硬编码 `KeyV`。
- 改 `src-tauri/src/startup/commands.rs`：注册 `vc_hotkey_get/set`（名字可定）等命令；`pill.rs` 新命令。
- 改 `src-tauri/src/error.rs`：`VcHotkeyTaken`。

**前端**
- 改 `src/components/VoiceControl/VcPill.tsx`：待命/录音/识别/执行/回复/完成/错误各态与卡片 UI。
- 新增 `src/components/VoiceControl/useVcPillState.ts`：事件 reducer（`vc-state`、`vc-transcript-ready`、`vc-turn-accepted/rejected/failed`、`bot-*` 投影、turnId/sessionId 守卫、握手超时）。
- 改 `src/components/VoiceControl/VcPillWindow.tsx`：ResizeObserver 节流（仅阶段切换）、滚动区、按钮、命令调用。
- 改 `src/components/VoiceControl/VoiceControlSection.tsx`：热键卡片、预设/录制、错误提示。
- 改 `src/components/ChatPanel/ChatPanel.tsx`、`useChatSend.ts` 与 `useChatSessionActions.ts`：`vc-transcript-ready` 结构、`vc-turn-accepted/rejected/failed` 桥接（`sendText`/`runChat` 的守卫与 `full.busy`/catch 分支）；同步测试。
- 改 `src/lib/errorHandler.ts`：新错误码映射。
- 改 `src/ui/main.css`：`vc-pill-window` 卡片尺寸/滚动/动效/减少动效。
- 测试：`VcPill.test.tsx`、`VcPillWindow.test.tsx`、新增 reducer 单测、`ChatPanel.voice.test.tsx`、`VoiceControlSection.test.tsx`。

**文档同步（实施时）**
- `docs/VOICE-CONTROL-DESIGN-2026-12-23.md`：§4.3 状态、§4.7 热键、§4.8 反馈、§4.11 悬浮窗、§6.2 事件、§7.1 交互。
- `docs/VOICE-CONTROL-DEVPLAN-2026-12-24.md`：新增批次与验收项。
- `docs/rust-bot-architecture.md`：新增 Rust 文件与行数（`audit_module_map` 对拍）。
- `docs/acceptance/event-names.md`：新增审计事件 `vc.hotkey_change`（如实施审计）。
- 如新增事件/错误码：`audit_error_codes.py` 对应的 TS/Rust parity，必要验收卡同步。

### 3.6 分批实施建议

**阶段 A（建议先做，一次提交或按下面 3 个 commit）**
1. **热键可配置**：`voice/hotkey.rs` + 配置 + 事务切换 + 启动/开关生命周期 + 设置页热键卡片 + `VcHotkeyTaken` + 测试/文档。
2. **浮窗文字展示**：`turnId` 与 `vc-transcript-ready` 结构、ChatPanel 桥接事件、`useVcPillState`、卡片 UI（识别文字 / 思考 / 执行 / 回复 / 完成 / 错误）、停止与主窗口按钮、测试。
3. **尺寸与多屏**：`MAX_W/MAX_H`、anchor monitor、流式固定高度与 resize 节流、ResizeObserver 整合与测试。

**阶段 B（实机验证后，按需）**
4. **原生非激活/全屏覆盖**：macOS NSPanel 或 objc2 窗口层级改造、Windows noactivate、全屏/多屏/点击不抢焦点验证；失败要能回退普通浮窗。
5. **体验增强**：同热键停止（后端 turn 状态）、真实音量波形（`vc-level`）、可选 `vc-partial` 分块预览（先测 CPU/时延，超预算就不做）、完成后自动收起开关、拖动/位置记忆。

**验收与实机检查（实施后必须跑）**
- 自动：`bash scripts/test-fast.sh`、`bash scripts/test-all.sh`（Rust nextest + vitest + tests-audit 70 项）；新增测试覆盖：热键字符串/平台默认值 round-trip、W/N/T 单源冲突校验、同尺寸换屏重定位、reducer 事件乱序、`runChat` 入口守卫与后端 `full.busy` 拒绝、8 秒握手超时、迟到 delta、停止、长文本、旧 turn 过滤。
- 实机 macOS：默认 `⌃V` 在中文输入法激活、Terminal、浏览器、全屏应用下注册与按键行为；与 W/N/T 注册无冲突；改键失败回滚；开关关闭后热键释放；右下角浮窗多屏/缩放/长回复滚动/停止；阶段 B 验证点「停止按钮不抢前台」。
- 实机 Windows：默认 `Ctrl+Q` 在中文输入法、Edge/Chrome、Office 下注册；松手检测（约 50ms 轮询）是否跟手；`Alt+V/Win+V/Ctrl+V` 被拒或警告；改键与回滚；置顶/无任务栏/多屏/DPI；阶段 B 验证非激活点击。
- 诚实说明：Windows 实机本轮未在本机验证；两键候选只能保证官方系统快捷键清单不冲突，应用级冲突不可避免，所以改键/回退是方案的一部分。

---

## 4. 来源

- [1] OpenAI, *Meet Skydive*（官方公告，A）：https://openai.com/index/meet-skydive/
- [2] OpenAI Help Center, *Using Skydive on Mac and Windows*（官方帮助，A）：https://help.openai.com/en/articles/20001745-using-skydive-on-mac-and-windows
- [3] The Verge, *ChatGPT Skydive voice control hands-on*（第三方实测，C）：https://www.theverge.com/ai-artificial-intelligence/1056919/chatgpt-skydive-voice-control-hands-on
- [4] Apple Support, *Mac keyboard shortcuts*（官方，A）：https://support.apple.com/en-us/102650
- [5] Microsoft Support, *Keyboard shortcuts in Windows*（官方，A）：https://support.microsoft.com/en-us/accessibility/windows/keyboard-shortcuts-in-windows
- [6] 本地依赖源码（A）：`global-hotkey 0.8.0` 的 `src/hotkey.rs`、`src/platform_impl/macos/mod.rs`、`src/platform_impl/windows/mod.rs`；`tauri-plugin-global-shortcut 2.3.2/src/lib.rs`（`~/.cargo/registry/src/...`）
- [7] Wispr Flow 快捷键整理（C，转述 docs.wisprflow.ai）：https://yaptotext.com/zh-tw/wispr-flow-keyboard-shortcuts
- [8] OpenSuperWhisper 指示窗分析与全屏修复（B）：https://zread.ai/Starmel/OpenSuperWhisper/18-indicator-window-and-floating-overlay ；https://github.com/Starmel/OpenSuperWhisper/pull/175
- [9] hands-free 听写胶囊设计（B）：https://github.com/luigisoares/hands-free/blob/main/docs/dictation-pill.md
- [10] Open-Less 选区语音问答 #118（B）：https://github.com/Open-Less/openless/issues/118
- [11] Tauri 覆盖层实践（B/C）：https://unwait.ai/blog/macos-overlay-that-never-steals-focus ；https://github.com/JayDev-27/Hikari/blob/main/docs/research/01-shell-prior-art.md
