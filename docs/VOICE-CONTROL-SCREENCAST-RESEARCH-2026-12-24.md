# 录屏 vs 截图调研：语音操控的看屏方式对比（2026-12-24）

> 问题：有的 computer use 产品用**录屏**（连续画面流），有的用**截图**（逐步单帧）。语音操控该走哪条？先调研对比，再决定要不要做录屏。
> 范围：只裁决「录屏作为**模型的看屏输入**（grounding）」这一层。用户口中的「录屏」另有两层——留痕回放（审计）与演示录制——不在本篇：留痕已在方案 D-10 拍板（逐动作截图 + 一键清除），连续视频留痕的隐私面更大且无必要。
> 检索日期：2026-12-24。证据分级：**A** 官方原文 / 官方文档（2026-12-23 调研已直取）；**B** 官方仓库；**C** 第三方；**D** 未核实。
> 结论依赖的既有拍板：D-1 路线 A（本地识别 + 按需截前台窗口 + 现有模型循环），D-4 只看前台窗口，D-10 留痕截图落盘 + 一键清除、上下文截图只进内存。

## 0. 一屏结论

1. **录屏 vs 截图不是采集技术之争，是模型接口形态之争**。采集形态跟着消费方走：我们的消费方是**现有聊天模型循环**（HTTP 请求-响应，图片按消息附带）——在这个接口下「录屏」没有消费者：连续帧没有去处，堆进下一条请求就是成本爆炸加大量冗余帧。连续视频流的消费方是 **realtime 全双工会话**（GLM-Realtime 的屏幕共享视频流 + 函数调用 [3]、Qwen-Omni-Realtime、Gemini Live 的 ≤1 FPS 图像流 [4]）——那正是 D-1 拍板「另立评估」的 B 路线，不是本切片的选项。
2. **Skydive 快的原因拆开看，第三方复制不了**：持续视频流 + 专为视频训练的私有全能模型（GPT-6.1 Terra，不开放）+ 长会话免去每步请求往返 [1]。三者缺一，录屏本身不产生速度。业界第三方 computer use——OpenAI / Anthropic / Gemini 的 API 派——全是**逐步截图**（每次响应至多一个动作，截图在动作结果里回传）[5][6][7]；Anthropic 官方自己写着电脑操作「延迟可能过于缓慢，建议用于速度并非关键的场景」[6]。
3. **2026 年末的榜单没有被打破**：OSWorld-Verified 榜首（85.96）仍是纯截图、不用无障碍树的智能体；人类基线 72.36 也已被截图智能体超过 [8]。第三方综述同样指认：截图逐步是主流架构，连续流主要供**人看**（监督台 / 接管台），不是喂模型 [9]。
4. **成本差 30–100 倍，而瓶颈不在感知**（§3 数学）：一轮语音指令录屏（GLM-Realtime Flash，音频 + 视频 60 秒）≈ ¥1.38，截图路线 ≈ ¥0.01–0.04。更硬的约束是执行端：确认弹窗（人工）、无障碍触发、60 秒无响应默认拒绝——这些决定了我们跑不到 Skydive 的亚秒级，录屏买来的「亚秒级感知」在执行端排队堵死。
5. **录屏思想里有两块真的可取，成本近乎零**：①**变化触发**——画面没变就不重截（帧差门控，业界参考循环靠机械 sleep(1) 顶，没人发布过实现 [5][7]，属应用侧优化）；②**动作后等画面稳定取终帧**——单帧可能抓到动画中间态，动作后短间隔两帧、变了再等到稳定（上限 1 秒），只附终帧：token 不变，鲁棒性变好。建议吸收进切片 2 的窗口截图设计。
6. **待拍板**：S-1 是否采纳这两个思想（推荐采纳）；S-2 维持「不做录屏、B 路线另立评估」不变（推荐维持）。

---

## 1. 谁在用什么（业界证据）

| 产品 / 接口 | 看屏方式 | 消费方接口 | 级 |
|---|---|---|---|
| OpenAI Skydive | 整桌面**直播流** + 麦克风音频流 | ChatGPT 桌面应用内私有实时会话，GPT-6.1 Terra（不开放） | A [1] |
| OpenAI computer use（API） | **逐步截图**（调用方每步传截图，`pending_safety_checks` 回传） | Responses API 请求-响应，「每次响应至多期望一个 computer 调用」 | A [5] |
| Anthropic computer use（API） | **逐步截图**（`screenshot` 是动作之一，模型要新画面就再调） | Messages API 请求-响应 | A [6] |
| Gemini computer use（API） | **逐步截图**（`function_result` = 文本 + base64 PNG；有 `wait` 动作） | API 请求-响应，归一化 1000×1000 坐标 | A [7] |
| Gemini Live API | 图像流 **≤ 1 FPS**（JPEG）+ 音频流 | WebSocket 全双工会话，可打断 | A [4] |
| 智谱 GLM-Realtime | `append_video_frame` 画面帧 + 音频流，官方场景即「共享电脑屏幕读页面信息」；支持函数调用 | WebSocket 全双工会话；Flash 档音频 ¥0.18/分钟 + 视频 ¥1.2/分钟 | A [3] |
| 阿里 Qwen3.8-Omni-Flash-Realtime | 文本 / 图片 / 流式音视频输入，`semantic_vad`，可挂函数调用 | WebSocket / WebRTC | A [10] |
| Microsoft Copilot Vision | 用户主动开启的屏幕共享（连续） | 只读——「不能操作屏幕上的条目」，**不动手** | A [11] |
| OSWorld-Verified 榜首（2026 末） | 纯截图（`Additional a11y tree used: No`） | 逐步回路 | A [8] |
| **MiniMax Code · Computer Use** | **无障碍树（主）+ 截图（辅）**；报告全篇无录屏 / 视频流。特色三件：动作后**树语义差分**（自动重读窗口，只回传新增 / 移除 / 变更元素，基于快照而非像素）、`computer_batch` 动作批处理（一次请求连发多动作 + 等待，首个失败即停）、`computer_zoom` 局部放大 + 窗口级缓存（不再重复全屏截图）。OSWorld 2.1：原始接口 62.8 分 / 64.6M token / 299 请求 → 优化后 **69.2 分 / 31.5M token（-51%）/ 165 请求（-45%）** | harness 请求-响应（与本文同族） | A [15] |
| 智谱 GLM-PC / AutoGLM（操作线） | 截图定位（CogAgent 系）——**操作产品线与 GLM-Realtime（通话线）分属两套** | 产品级 | C [12] |

**读法（2026-12-24 补强）**：动手的 API 派全部截图逐步；全双工视频流只存在于「通话型」接口里，而通话型接口里真正动手的消费级产品目前只核实到 Skydive 一家。MiniMax Code 给了更硬的旁证：**业界把 token 效率做上去的路线恰恰是「树为主 + 按需截图 + 减少请求数」，方向与录屏相反**——OSWorld 2.1 上得分还涨了 6.4 分。注意区分两个「MiniMax」：通用模型 MiniMax M3 跑 OSWorld 榜单时标注「未用无障碍树」（纯截图回路，A [8] 数据列）；自家 harness（MiniMax Code）则是树 + 截图——同一家的模型，配不同 harness，观测形态不同，说明**观测形态是 harness 的工程选择，不是模型约束**。

## 2. 为什么「录屏」必须绑定 realtime 接口

三条链路对比：

```
截图路线（现方案，D-1 A）：        录屏路线（D-1 B）：
  识别(≤0.7s)                        识别 → realtime 会话（常驻 WS）
  → 截前台窗(≤0.5s)                  → 模型边看画面流边听
  → 模型调用(2–5s) ← 每步往返        → 函数调用下发动作
  → 动作(≤1s)                        → 亚秒级感知成为可能
  → 重复…
```

- 截图路线的每一步都带着「这一步看到的画面」——画面在动作结果里回传，上下文永不过期，代价是每步一次请求往返。
- 录屏路线把「看」从步进循环里拆出来变成常驻流——省掉的是往返与「画面可能已变」的担忧，换来的是一条常驻 WebSocket、持续上行的画面数据、按分钟的计费，和一个能同时消化音频 + 视频 + 工具调用的 omni 模型。
- **判定**：这不是给现有循环「换个采集方式」能享受的东西。做录屏 = 改投 B 路线 = 新协议 + 画面持续上云 + 按分钟计费——与已拍板的「本地识别、隐私做减法、按需付费」正面冲突。维持 D-1 的处置：另立评估，不混进当前切片。

## 3. 成本与延迟的数学（估算，Phase 0 实测替换）

**图像 token**：1280×800 截图 ≈ 1.4K token（OpenAI 式 patch 估算；各家 tokenizer 不同，按同数量级处理）。

| 维度 | 截图路线（现方案） | 变化触发（吸收后） | 录屏 1 FPS（GLM-Realtime Flash 例） |
|---|---|---|---|
| 一轮画面帧数 | 1（上下文）+ ≤12（动作后） | 动作后 ≤2（settle，只附终帧） | 60 秒 × 60 = 60 帧（连续上行） |
| 一轮图像 token | ≈ 18K | ≈ 18K（不变——仍只附单帧） | ≈ 84K（帧帧都在会话里） |
| 音频/会话费 | 无 | 无 | 音频 ¥0.18/min + 视频 ¥1.2/min ≈ ¥1.38/轮 |
| 一轮总成本（GLM-4.6V 档） | ≈ ¥0.01–0.04 [13] | 同左 | ≈ ¥1.4 起 |
| 隐私面 | 动作时按需进消息，只在内存 | 同左 | 画面持续上行云端（常开） |
| 协议改动 | 无（现有 chat 链） | 无 | 新增 WS 会话栈 + 断线恢复 + 会话生命周期 |

**延迟结构**（一轮里各段）：识别 ≤0.7s、上下文 ≤0.5s、**每步模型调用 2–5s（大头）**、动作 ≤1s、确认（人工，无上限）。采集在其中的占比：

| 采集方式 | 单帧耗时 | 来源 |
|---|---|---|
| `screencapture` 进程外（现状） | 约 200–500ms（进程 spawn） | C，待实测 |
| PowerShell 进程外（Windows 现状） | 约 1–2s | C，待实测 |
| 进程内 GDI BitBlt（Windows） | 约 10–50ms | C |
| 进程内 ScreenCaptureKit（macOS） | 帧级（显示刷新率） | C |

**两个无争议的工程结论**（与录不录屏无关）：①切片 2 的窗口截图必须**进程内取**（Windows GDI / macOS 系统接口），进程外 spawn 是现在六件套留痕截图慢的主因；②对「动作后画面在变」的场景，settle 终帧比机械 sleep 或单帧都好。

## 4. 决策建议

> ✅ **已拍板（2026-12-24，用户确认按推荐执行）**：S-1 采纳——变化触发 + 动作后 settle 终帧，并纳入 §4.1 的「树语义差分」增强；S-2 不做录屏，维持 D-1 A + 截图路线，B 路线维持另立评估。

| # | 决策 | 选项 | 推荐 | 理由 |
|---|---|---|---|---|
| S-1 | 录屏思想吸收 | 不吸收 / **采纳两个思想**：①变化触发（帧差门控，画面没变不重截）②动作后 settle 终帧（两帧比对，稳定即附，上限 1s） | **采纳** | token 零增量、协议零改动、直接治「动作后单帧抓到动画中间态」与「无谓重复截」两个真实问题；实现都在切片 2 的窗口截图路径里，边际成本低 |
| S-2 | 是否做录屏 | **不做**（维持 D-1 A + 截图路线）/ 做切「固定抽帧」/ 做真录屏（转 D-1 B realtime） | **不做** | 录屏的收益（亚秒级感知 / 边看边做）绑定 realtime 接口，与执行端瓶颈、隐私拍板、成本拍板三头相抵；OSWorld 榜首与全部 API 派产品证明截图路线没有能力上限问题；B 路线维持「另立评估」，触发条件不变——出现实机证据表明截图往返是体验的主要瓶颈时再立项 |

### 4.1 S-1 的可选增强（MiniMax Code 启示，2026-12-24 补）

MiniMax Code 的「动作后**树语义差分**」比「动作后 settle 截图」更省：动作后进程内重读无障碍树（几十毫秒级），与动作前快照做 diff，回传**新增 / 移除 / 变更的控件行**（文本几百 token，而一张截图 ≈ 1.4K 图像 token）——模型直接拿到「点了之后界面上什么变了」，截图只在树看不出变化时才需要。这是 settle 终帧的**树版替代**，两者可并存：树有变化附差分文本，树没变化再补截图（多半是纯视觉变化）。是否纳入切片 2，随 S-1 一并拍板（推荐纳入——我们 `vc/context` 已有树装配，diff 是自然扩展；MiniMax 的 OSWorld 数据支持这个方向：请求数 -45% 的主要来源就是「不再重复读取」）。

## 5. 参考来源

1. [A] OpenAI《Meet Skydive》（2026-12-14）：https://openai.com/index/meet-skydive/ （2026-12-23 直取原文）
2. [C] The Verge（2026-12-18）：https://www.theverge.com/ai-artificial-intelligence/1059712/openai-chatgpt-skydive-windows-voice-control
3. [A] 智谱 GLM-Realtime 文档（屏幕共享视频帧 + 函数调用；定价页）：https://docs.bigmodel.cn/cn/guide/models/sound-and-video/glm-realtime （2026-12-23 直取；2026-12-24 检索佐证）
4. [A] Gemini Live API（图像流 ≤1 FPS、barge-in）：https://ai.google.dev/gemini-api/docs/live （2026-12-23 直取）
5. [A] OpenAI computer use 指南：https://platform.openai.com/docs/guides/tools-computer-use （2026-12-23 经阅读代理直取）
6. [A] Anthropic computer use tool 文档（「延迟可能过于缓慢」）：https://docs.claude.com/en/docs/agents-and-tools/tool-use/computer-use-tool （2026-12-23 经阅读代理直取）
7. [A] Gemini computer use（截图 + wait 动作 + 1000×1000 坐标）：https://ai.google.dev/gemini-api/docs/computer-use （2026-12-23 直取）
8. [A] OSWorld-Verified 官方榜单数据（2026-12-23 直取数据文件）；ScreenSpot 系榜单
9. [C] 第三方综述：截图逐步为主流、流式用于监督（Skillveris《Desktop vs Browser Computer-Use Agents》等）：https://www.skillveris.com/blog/desktop-vs-browser-computer-use-agents
10. [A] 阿里云百炼实时音视频（Qwen3.8-Omni-Flash-Realtime）：https://help.aliyun.com/zh/model-studio/realtime （2026-12-23 直取）
11. [A] Microsoft《How Vision works》（只读定位）：https://support.microsoft.com/en-us/microsoft-365-copilot/how-vision-microsoft-365-works （2026-12-23 直取）
12. [C] GLM-PC / AutoGLM（CogAgent 系操作线，与 GLM-Realtime 通话线分立）：https://www.zhipuai.cn/zh/news/68
13. [A] 智谱定价页（GLM-4.6V 输入 ¥1/M token）：https://docs.bigmodel.cn/cn/guide/start/pricing （2026-12-23 直取）
14. [C] 爱范儿 Skydive 实测（2026-12，中文口径参照）：https://www.ifanr.com/1703167
15. [A] MiniMax Code 技术报告 §3.6「回合内桌面与浏览器操作的高效感知」（2026-12-24 经 GitHub API 直取原文 PDF，亲读 p.16–20；含图 14–17、表 7）：仓库 `MiniMax-AI/minimax-code` `docs/MiniMax_Code_Technical_Report_ZH.pdf`；另见其 `docs/architecture.md`（CLI 源码边界，与观测面无关）
