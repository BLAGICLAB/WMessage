# 语音模块·本地朗读回答调研（大厂做法与落地路线，2026-12-31）

> 范围：为 wmessage 语音模块增加「把回答本地朗读出来（TTS）」做的前期调研——先看大厂怎么做，再对照本仓约束给出落地路线。只调研、不改代码；不含产品交互定稿，也不含实施排期。
> 检索日期：2026-12-31（工作区版本 v0.8.3）。证据分级：**A** 官方文档 / 官方仓库 / 本机实测；**B** 官方开源仓库源码或 README、官方包页；**C** 第三方实测或媒体转述；**D** 未核实（只作线索）。
> 相关文档：[VOICE-CONTROL-RESEARCH-2026-12-23.md](./VOICE-CONTROL-RESEARCH-2026-12-23.md)、[VOICE-CONTROL-DESIGN-2026-12-23.md](./VOICE-CONTROL-DESIGN-2026-12-23.md)、[VOICE-INPUT-DESIGN-2026-12-17.md](./VOICE-INPUT-DESIGN-2026-12-17.md)。
> 现行方案原定「不做语音播报（VOICE-CONTROL-DESIGN D-15）」；本文只回答「如果要做，本地怎么实现」。

## 0. 一屏结论

1. **大厂的做法：操作系统厂商把「本地朗读」做成系统语音引擎，第三方 App 只拿公开 voice API。** Apple 是 `AVSpeechSynthesizer`（系统 voice，增强/高级音色用户自行下载），Microsoft 是 SAPI 5 + WinRT OneCore 两套（中文语音随语言包），Google 是 Android 系统 TTS 引擎 + 离线语音包 [1][5][6][9]。
2. **两家最自然的语音都被大厂藏着**：Apple 的 Siri / Gryphon 神经中文语音不对第三方开放（第三方签名 App 实测被系统过滤，只能回退 `.premium → .enhanced → 紧凑版婷婷`）[2]；Windows 11 的 Narrator 自然 / HD 语音是嵌入式 Azure 语音，微软没有文档化的第三方接口，Microsoft 嵌入式语音还需走受限访问审批 [6]。所以「系统本地朗读」的音质天花板就是公开的紧凑/增强系统音色。
3. **模型厂商不提供端侧 TTS**：OpenAI / Anthropic 的语音模式走云端实时接口，桌面端不自带本地 TTS（前期 Skydive 调研也确认它不说话）[17]。国内大厂的离线 TTS 是**商业 SDK**：讯飞 `msc.dll` + `.jet` 发音人按应用购买、默认只有小燕/小峰且不支持高品质离线 [14]；火山引擎离线合成需要资源文件 + 证书，授权要联系售后，模型/证书联网下载续期 [15]——都不适配本仓 macOS + Windows gnu 交叉构建、开源分发。
4. **可进仓的开源本地神经模型都不是「塞进来就能用」**：
   - **Kokoro-82M v1.1-zh**：Apache-2.0，339 MB fp32 ONNX（另有 int8/fp16 等 8 个变体），100+ 中文音色 + 中英混读 [10]；**真正成本在中文 G2P**（misaki.zh = jieba 分词 + pypinyin 注音 + cn2an + 约 200–300 MB 级词典，可裁剪）[11]，Rust 侧要自维护前端。适合做**阶段 2 可选下载**。
   - **Piper**：zh_CN-huayan-medium 仅 63 MB、CPU 快 [12]，但旧仓 MIT 已归档，继任仓 `piper1-gpl` 是 **GPL-3.0-or-later** 且内嵌 espeak-ng（GPL）[12]；中文音色极少、音色授权逐 voice 核对（huayan 来自 HuaYan TTS 数据，HF 标 `other`）[12]；C++ 二进制又与 MinGW 冲突 → **不优先**。
   - **CosyVoice 2**：阿里 Apache-2.0、0.5B、中文强、GPU 流式首包约 150 ms [13]，但需 6–8 GB 显存 + PyTorch 栈 [13]，桌面默认带不动 → 只适合外部服务，不进客户端。
5. **本仓推荐路线（阶段 1）**：系统引擎，Rust 侧封装在语音模块内——macOS `AVSpeechSynthesizer`（`objc2-avf-audio` 或 `avspeechsynthesizer-rs`）[4]，Windows WinRT `Windows.Media.SpeechSynthesis`（复用现有 `windows` crate）或 SAPI `SpVoice`[5][7]；**零模型下载、零新权限、不抬 macOS 10.15 门槛**。前端按句消费现有 `bot-chat-delta`（`src-tauri/src/bot_model_loop/sse.rs`）做**边流边读**，遇到新消息/按住说话立刻停播（防 TTS 回声进麦）。
6. **本机实测（macOS 26.7.3，2026-12-31）**：`say -v '?'` 共 184 个 voice，中文 19 条 = 婷婷（zh_CN）+ 美佳（zh_TW）+ 善怡（zh_HK）+ 8 个趣味音色（Eddy / Flo / Grandma / Grandpa / Reed / Rocko / Sandy / Shelley，各 zh_CN 与 zh_TW 两份）[3]；`say -v Tingting` 合成 2.57 秒音频耗时 0.63 秒（含进程启动），22050 Hz 单声道 16 bit [3]。本机**未装**增强/高级中文音色，公开 audios 只有紧凑版。
7. **两个硬约束要先知道**：macOS 上 `AVSpeechSynthesizer` 必须主线程调用并跑主线程 run loop 才能收 delegate 事件（对象 `!Send/!Sync`）[4]；Windows 英文系统默认可能没有中文 voice（随语言包安装），必须运行时检测并给安装指引，不能静默失败 [5][6]。
8. **「声音不太机械」可以作为可选第二档，但不改默认**：默认仍用系统引擎；「自然音色」档由用户显式下载并选中本地模型后启用，失败/关闭自动回退系统引擎。首选 **MOSS-TTS-Nano-100M-ONNX**（Apache-2.0、官方 CPU ONNX 版、无外部拼音 G2P、约 400 MB 级权重），**Kokoro-82M v1.1-zh** 作备选；代价是第三方实测内存 0.8–1.2 GB 级、低配 CPU 可能达不到实时，需 Phase 0 盲听与实测后再做（§0.2、§4）。

## 0.1 按优先级的最终推荐（2026-12-31 补充口径）

优先级：**内存占用少 > 实时首声快 > 不出本机 > 音色**。据此重排候选：

| 候选 | 额外磁盘 / 内存 | 首声延迟 | 不出本机 | 音色 | 判定 |
|---|---|---|---|---|---|
| **系统引擎**（macOS AVSpeechSynthesizer / Windows SAPI SpVoice） | 不下载模型；引擎与句子缓冲仅 KB–MB 级，语音服务在系统侧 | 系统引擎无模型加载；本机 `say` 含进程启动 0.63 s，进程内常驻引擎预期更低（待 Phase 0 实测） | 是 | 紧凑/经典音色偏机械，增强音色按用户是否下载而定 | **唯一首选** |
| Kokoro-82M v1.1-zh ONNX | 模型 339 MB + 词表数百 MB（可裁剪）+ 常驻内存 300–500 MB 级（第三方估算）[10][11] | 需模型加载（第三方服务器实测 2–5 s 级）后才首声 [11] | 是 | 好（100+ 中文音色） | 与「内存少、首声快」冲突；不进默认路线 |
| Piper zh huayan | 模型 63 MB；espeak-ng 依赖 [12] | 需加载模型；第三方实测首句含加载约 4.8 s [12] | 是 | 一般，中文音色少 | GPL/许可/工程问题叠加，排除 |
| CosyVoice 2 | GB 级权重与 PyTorch 运行时，GPU 6–8 GB [13] | GPU 流式可到 150 ms [13] | 是（但需 GPU 服务） | 强 | 桌面默认排除 |
| 云 TTS | 无本地模型 | 网络往返 + 首包 | **否** | 强 | 违反「不出本机」，排除 |

**最终推荐**：阶段 1 的系统引擎不再是「先起步」，而是**正式方案**——
- **macOS**：`AVSpeechSynthesizer` 单例、启动后预热一次；默认自动挑已装的最高 quality 中文音色（premium → enhanced → compact 婷婷），不强制用户下载增强音色（音色次要）。
- **Windows（目标机为 Win10）**：Win10 同时带 **SAPI 5 桌面版**与 **OneCore（WinRT）**两套语音 [20]；简体中文系统语音为 Kangkang / Huihui / Yaoyao [18]。Win10 **没有** Narrator 自然/HD 语音（那是 Win11 的能力），所以不存在「更好系统音色被藏着」的问题，系统侧能用的就是这三条经典音色——正好符合「音色次要」。实现上优先 **SAPI 5 `SpVoice`**（进程内 COM 直接出声，链路最短、无音频流/播放器中间层）；WinRT `SpeechSynthesizer`（Win10 build 10240+ 可用，但产物是音频流，要再经播放器播放 [19]）作备选。Phase 0 在目标 Win10 机上枚举两套语音列表并用真实首声延迟与进程内存二选一：能找到中文 SAPI 音色（如 Huihui Desktop）就 SAPI；SAPI 无中文而 OneCore 有则走 WinRT。
- **Win10 中文语音的安装路径**：设置 › 时间和语言 › 语音 › 添加语音（中文(简体)），或在「语言和区域 › 中文 › 选项」里下载「语音 / 文本转语音」功能 [18]；控制面板 › 语音 › 文本到语音 可看桌面 SAPI 音色列表。
- **不为阶段 2 预留引擎 trait/开关**：阶段 1 只写系统引擎；「自然音色」档作为用户显式选择的可选项是允许的（§0.2），等第二个后端真的进入实现再抽公共接口。
- **延迟与内存的做法**：单例复用引擎（不按句重建）；`bot-chat-delta` 按句增量入队（add 队列），第一句成句即读；句子缓冲存短串、不进整篇回答；不落盘缓存音频；新消息/录音立即 `stop` 并清队列。

## 0.2 「自然音色」可选档（模型选型，2026-12-31 补充）

问题：「声音不太机械」能否作为选项、用什么模型。结论：**可以，但只作为用户显式选择的第二档**——默认仍系统引擎；自然档按需下载、懒加载、失败自动回退系统引擎、切回即释放，不改变 §0.1 的默认优先级。以下首选（MOSS）以现代 CPU 为前提；**2015 年前后的双核 4 线程 + 8GB 老办公机先看 §0.3**（系统引擎默认，自然档只勉强可选 Kokoro 或不开）。

| 档位 | 引擎 | 额外磁盘 | 常驻内存 | 首声 | 默认 |
|---|---|---|---|---|---|
| **标准（系统音色）** | AVSpeechSynthesizer / SAPI SpVoice | 0 | KB–MB 级（系统侧） | 进程内最快 | 是 |
| **自然（本地模型）** | MOSS-TTS-Nano-100M-ONNX（首选） | 约 400 MB 级（第三方线索，HF 精确清单未取到）[24] | 0.8–1.2 GB 级（第三方 Python 运行时）[23]；Rust ONNX 实际峰值待测 | 模型加载数秒 + 首块；流式输出 | 否：用户下载并选中后启用 |

**首选 MOSS-TTS-Nano-100M-ONNX（Apache-2.0）**：
- 100M 多语言 TTS，2026-04-10 发布；2026-04-17 官方发布 ONNX CPU 版（`MOSS-TTS-Nano-100M-ONNX` + `MOSS-Audio-Tokenizer-Nano-ONNX`），推理期不依赖 PyTorch、保留音色克隆；48 kHz 立体声、约 20 语言、流式；官方称 4 核 CPU 可实时、MacBook Air M4 单核流畅 [21]。
- **选它而非 Kokoro 的首要原因**：LLM 自回归直接出音频 token，**不需要 Kokoro 那套 jieba/pypinyin/cn2an 中文 G2P 词典**，Rust 侧前端最轻 [21][22]。
- 速度线索（C）：OddTTS 实测极速模式（禁用文本规范化）RTF≈0.5、标准模式 RTF≈1.15 [22]；AXERA 移植报告 4 线程 x86 LLM≈12 帧/秒、实时线 12.5 帧/秒，自回归每帧 18 步串行 [23] → **低配 Win10 笔记本可能慢于实时**，需实测后定门槛或默认极速模式。
- 内存线索（C）：Python+torch 运行时约 0.8–1.2 GB [23]；Clore.ai 指南建议 4+ 物理核、首次推理加载约 400 MB 权重 [24]；Argusic 无 GPU 干净机 3/3 跑通（安装约 1.5 分钟）[25]。
- 质量风险（C）：100M 表达力/长文稳定性弱于大模型；第三方固定种子样本情绪句尾部重复、无第三方硬件基准 [26] → 盲听必验。
- 许可：根 LICENSE 为 Apache-2.0；README 中「未获重新发布许可」的提示只适用于根 LICENSE 出现前 [21][26]；权重卡另行声明 Apache-2.0，**tokenizer 独立仓与默认参考音色（内置音色需参考音频）须逐项核对** [26]。
- 内置默认音色而非开放克隆：只用一条随模型许可的自带参考音色；不做用户上传克隆（声纹/同意问题，且不在「音色次要」诉求里）。

**备选 Kokoro-82M v1.1-zh ONNX**：Apache-2.0，339 MB fp32 模型、100+ 中文音色、CPU RTF 更低（第三方 0.33）[10][22]；但自写 Rust 中文 G2P 是最大成本（misaki.zh 词典约 200–300 MB 级）[11]。**只在 MOSS 的 Phase 0 盲听或低配 CPU 实测不过关时启用**。

**排除**：Qwen3-TTS 0.6B（Apache-2.0，GGUF Q8_0 talker 993 MB + tokenizer 291 MB，CPU/CUDA/Metal/Vulkan 均有路径、流式 TTFA 榜第 1，但体积/集成与首要原则冲突）[27]；MeloTTS（MIT、CPU 实时，但 2024-12 后未维护、Python/PyTorch、Windows 需 Docker、无官方 ONNX、中文前端同样重）[28]；Piper（GPL 继任仓 + espeak-ng，§2）[12]；CosyVoice 2（GPU 6–8 GB）[13]；云 TTS（违反「不出本机」）。

**交互与降级**：设置两档「标准（系统音色）/ 自然（本地模型）」，自然档旁标下载体积、内存与首声代价，未下载时置灰 +「下载模型」（复用 `voice` 现有模型下载/校验/懒加载，可删除）；模型只在选中自然档时加载；加载失败/OOM/合成出错 → 自动回退系统引擎并经 `vc-tts-state` 说明原因，不静默失败。阶段 1 仍不预埋引擎抽象（YAGNI）。

**自然档 Phase 0 验证清单**：
1. 中文盲听：真实回答文本（多音字、数字/日期、英文/URL、30 秒以上长段）是否重复尾句、漏读、跳句，机械感是否明显好于系统紧凑音色。
2. 目标机实测：macOS 本机 + 目标 Win10 4 核笔记本的 RTF、首声（含/不含加载）、内存峰值；极速模式禁用文本规范化后数字/日期读音是否可接受。
3. 权重与许可清单：HF 精确文件与大小（本轮网络取不到 HF API/页面）；`MOSS-TTS-Nano-100M-ONNX`、`MOSS-Audio-Tokenizer-Nano-ONNX` 与默认参考音色逐项核对。
4. Rust 集成可行性：仓内 `ort 2.0.0-rc.13` 能否加载其 ONNX 节点/opset/动态 shape，音频 tokenizer 解码、采样与流式分块需在 Rust 实现，先做单句 PoC 估工作量。

## 0.3 老办公机适配（样本：Win10 / i3-4170 / 8GB / 无独显，2026-12-31）

样本机：Intel Core i3-4170（2 核 4 线程 Haswell 3.7 GHz）、8GB DDR3（7.87GB 可用）、Intel HD Graphics 4400（无可用 GPU 加速）、112GB SSD + 298GB HDD。结论：**这台机器默认只用系统引擎（Win10 SAPI 中文 Huihui / Kangkang / Yaoyao）；自然音色档默认隐藏或禁用；用户硬要开，选 Kokoro-82M v1.1-zh fp32，不选 MOSS-TTS-Nano。**

| 候选 | 在这类老机上的判断 | 依据 |
|---|---|---|
| 系统 SAPI 5 中文（Huihui 等） | **唯一稳妥**：CPU/内存开销可忽略、几乎即时 | [5][18] |
| Kokoro-82M v1.1-zh ONNX（fp32） | **勉强可试**：同代低压双核 i5-4310U（4 线程 / 8GB / Win10）实测 RTF 1.43（短句 1.48，慢于实时）、峰值内存 806 MB、首声 3.05 s、加载 3.9 s [29]；i3-4170 主频更高，推算 RTF≈1 上下（非本机实测），仍属边缘 | C [29][31] |
| Kokoro int8 / int4 | 不选：老 CPU 上 int8 反而更慢（QDQ 开销），同机 int8 RTF 2.87、int4 1.59，均差于 fp32 [29]；另一台 8C/8T Core Ultra 7 也测得 int8 比 fp32 慢约 2 倍 [32] | C [29][32] |
| MOSS-TTS-Nano-100M-ONNX | **不适用**：100M 自回归每帧 18 步串行，现代 x86 4 线程才约 12 帧/秒（12.5 帧/秒为实时线）[23]；i3-4170 远慢于此，预计 RTF 2–4、会积压断续 | C [23] |
| Qwen3-TTS 0.6B / CosyVoice 2 / MeloTTS / Piper | 排除：权重与运行时内存过大 / 需 GPU / Python·PyTorch 栈；Piper 为 GPL 且中文音质不自然 | [12][13][27][28] |

要点：
- **架构决定 CPU 下限**：非自回归（Kokoro 这类 StyleTTS2，一遍前向出整段波形）对 CPU 友好；自回归（MOSS / Qwen3-TTS）靠逐帧串行，老双核最吃亏 [23][30]。
- **内存是第二道坎**：Kokoro fp32 峰值约 0.8 GB（同代机基准）[29]，8GB 机器还要加中文 G2P 词典与 Tauri/浏览器；必须只在选中自然档时加载、切回即释放，且不要与前台的模型请求并行。
- **降级策略**：设置页按 CPU 信息或 Phase 0 实测 RTF 判定——老机默认「仅系统音色」，自然档置灰并写明「当前设备性能不足」，允许用户手动试听；合成跟不上时自动回退系统引擎，不静默失败。
- **Win10 没有 Win11 自然/HD 系统语音**；若只在这台机器上追求更好听，现实路径是跳过自然档（继续系统引擎），而不是给老机加模型。

---

## 1. 大厂 / 主流做法

| 厂商 / 产品 | 本地朗读实现 | 第三方 App 能用什么 | 音质 / 中文 | 级 |
|---|---|---|---|---|
| Apple（macOS / iOS） | `AVSpeechSynthesizer` + `AVSpeechUtterance`；系统 voice 三档质量 `default / enhanced / premium`，后两档需用户下载 | `AVSpeechSynthesizer` 公开 API；**Siri / Gryphon 神经语音不对第三方开放**（系统按签名过滤），第三方实测只能看到公开 voice | 本机自带婷婷（zh_CN）/ 美佳（zh_TW）/ 善怡（zh_HK）紧凑版；可下载公开增强/高级中文音色；Personal Voice 是辅助功能，不是通用 TTS API | A [1][3] / C [2] |
| Microsoft（Windows 10/11） | 两套并存：**SAPI 5**（`SpVoice`，如 Zira/Huihui Desktop）与 **WinRT OneCore**（`Windows.Media.SpeechSynthesis.SpeechSynthesizer`） | 两套都能被桌面程序调用；WinRT 仅能使用**微软签名**的已装语音；Narrator 的自然/HD 语音无文档化第三方接口（嵌入式 Azure 语音，受限审批） | 中文随语言包安装；SAPI 经典语音机械感明显；Edge 朗读的大部分自然语音是云端；Narrator 自然/HD 语音仅 Narrator 自用 | B [5] / C [6][7] |
| Google（Android） | 系统 `TextToSpeech` → 默认引擎 Speech Services by Google / Speech Recognition & Synthesis；语言语音包可下载后离线 | App 调系统 TTS API，不自带模型 | 离线语音需先在引擎设置里下载语言数据；部分区域变体仅在线 | C [9] |
| OpenAI / Anthropic（模型厂商） | 无端侧 TTS；语音模式为云端实时接口 | 无本地朗读 API | — | D [17] |
| 阿里·通义（CosyVoice 2 / 3） | 开源权重 Apache-2.0，CosyVoice2-0.5B；LLM + Flow Matching + HiFi-GAN，原生流式 | 自行部署（PyTorch / vLLM / TensorRT 等） | 中文/方言/零样本克隆强；GPU 6–8 GB、流式首包约 150 ms；纯 CPU 很慢 | B [13] / C [13] |
| 讯飞 | 离线语音合成 SDK（Windows：`msc.dll` + `.jet` 发音人资源） | Windows SDK 可集成，但需注册应用，默认仅小燕/小峰，其他发音人按应用购买 | 不支持高品质离线；仅 xiaoyuan 一个发音人支持中英混读 | B [14] |
| 火山引擎（豆包语音） | 离在线语音合成 SDK；离线合成需要本地资源文件 + 证书 | 离线授权需联系售后；模型资源与证书需联网下载/续期（文档列出的接入指南为 Android / iOS） | 离线方案分 v4 / v5 代，v5 效果最好 | A [15] |
| 百度 | 离线 TTS SDK（旧资料：首次使用需联网获取授权文件，之后可离线） | 需 SDK 集成 | 离线音色弱于在线 | C [16] |

**对设计的含义**：本地朗读第一条可行路线是「借系统引擎」；想要「云端神经音色」的听感，只有装开源神经模型或接云 TTS 两条路。本仓以本地离线为基线，因此阶段 1 走系统引擎，阶段 2 再评估开源神经模型。

---

## 2. 候选本地引擎对比（按进仓成本）

| 方案 | 体积 / 依赖 | 中文与音色 | 许可 | 平台 / 工程约束 | 结论 |
|---|---|---|---|---|---|
| **macOS 系统 `AVSpeechSynthesizer`** | 0 下载、0 新运行时 | 公开音色 3 个（婷婷/美佳/善怡）+ 可下载 enhanced/premium | 随系统 | macOS 10.14+（本仓最低 10.15 满足）；`objc2-avf-audio` 已有 objc2 0.6 生态，或 `avspeechsynthesizer-rs` 0.4；**主线程 + run loop**；`writeUtterance(toBufferCallback:)` 可导音频（10.15+） | **阶段 1 采用** [1][3][4] |
| **Windows 系统 WinRT `SpeechSynthesizer`**（或 SAPI `SpVoice`） | 0 下载 | 随语言包：中文系统有 Huihui / Kangkang / Yaoyao 等；英文系统可能没有中文音色 | 随系统 | 复用 `windows` 0.61，新增 WinRT feature（或 `Win32_Media_Speech`）；**需 Phase 0 验证 `x86_64-pc-windows-gnu` 交叉编译** | **阶段 1 采用** [5] |
| `tauri-plugin-tts`（0.3.1） | 插件（MIT） | 同系统引擎 | MIT | Windows 用 WinRT、macOS 用 AVSpeechSynthesizer；支持语音枚举、flush/add 队列、`speech:finish` 事件；单次文本上限 10,000 UTF-8 字节；Win/Mac 不支持 pause/resume，`speak()` 在开始朗读时就 resolve | 可做 Phase 0 最快原型；长期建议收进 Rust 语音模块，避免前端直调权限面 [7][8] |
| **MOSS-TTS-Nano-100M-ONNX** | 权重约 400 MB 级（第三方线索，HF 文件清单待核）；官方 ONNX CPU 版推理不依赖 PyTorch | 中/英等约 20 语言，48 kHz 立体声；100M 自回归（每帧 18 步串行），第三方极速 RTF≈0.5 / 标准≈1.15；官方称 4 核 CPU 可实时、M4 单核流畅 | Apache-2.0（根 LICENSE 已在；权重卡另行声明，tokenizer/默认参考音色逐项核对） | 复用仓内 `ort`（兼容性待 PoC）；**无需外部拼音 G2P 词典**；需 Rust 实现音频 tokenizer 解码与流式分块；第三方内存 0.8–1.2 GB（Python 运行时） | **自然音色档首选**（可选下载）[21]–[26] |
| **Kokoro-82M v1.1-zh（ONNX）** | model.onnx 339 MB（fp32；另有 int8/fp16/q4 等 8 个变体）+ 音色文件；G2P 词典可裁剪到数十~数百 MB | 中英混读，100+ 中文音色；24 kHz；CPU RTF 更低（第三方 0.33），C# 约 2× 实时、Rust 服务器 5–10× 实时（未在本机验证） | Apache-2.0（权重与 ONNX 仓库） | 复用仓内 `ort`；**需自写 Rust 中文 G2P**（misaki.zh：jieba + pypinyin + cn2an + 短语表）与 StyleTTS2/iSTFTNet 前后处理；内存 300–500 MB | **自然音色档备选**（可选下载模型）[10][11][22] |
| Piper（`zh_CN-huayan-medium`） | 63 MB ONNX，22.05 kHz | 中文音色很少（第三方实测 1 个；另有资料称 zh_CN 4 个，待核对）；英文音色另算 | 旧仓 MIT 已归档；继任 `piper1-gpl` **GPL-3.0-or-later**，内嵌 espeak-ng（GPL）；**逐 voice 许可**（huayan 标 `other`，来自 HuaYan TTS 数据） | 上游是 C++ 二进制（与 MinGW 交叉构建冲突）；若只拿 ONNX + `ort` 自实现 VITS，还要解决 espeak-ng 音素化（GPL/C 库）或自写中文前端 | **不优先** [12] |
| CosyVoice 2-0.5B | 权重 + PyTorch 运行时（GB 级） | 中文/方言/克隆强，GPU 流式首包约 150 ms | Apache-2.0 | 需 NVIDIA GPU 6–8 GB 显存与 PyTorch/TensorRT 栈；CPU 慢；与 Windows gnu 打包冲突 | **不进客户端**；可作为外部服务另行评估 [13] |
| 讯飞 / 火山离线 SDK | 闭源 DLL/SO + 发音人资源 | 商业发音人，音质较系统好 | 商业授权（按应用/发音人/证书） | Windows DLL 为 MSVC 构建；授权与证书体系；无法随开源包分发 | **排除** [14][15] |

---

## 3. 阶段 1 落地方案：系统引擎 + 边流边读

### 3.1 模块与命令（Rust 侧）

- 新增 `src-tauri/src/voice/tts/`（`mod.rs` + `macos.rs` + `windows.rs` + `text.rs`），与现有 `voice/` 同级；`ReadAloudManager` 单例持状态机（`idle / speaking / paused / error`）与当前 `turnId`、`seq`。
- 建议命令（命名可按现有 `voice_*` 惯例调整）：
  - `tts_voices(lang)`：返回 `{ id, name, locale, quality }`；macOS 来自 `AVSpeechSynthesisVoice.speechVoices()` 按 `language` 前缀过滤、按 quality 排序；Windows 来自 `SpeechSynthesizer::AllVoices()`。
  - `tts_speak(turnId, seq, text, voiceId?, rate?)`：入队朗读（`queueMode=add`）；新一轮回答先 `tts_stop` 再入队。
  - `tts_stop()`；`tts_pause()/tts_resume()`：macOS 走 `pauseSpeakingAtBoundary / continueSpeaking`；Windows 原生不支持则按「剩余句子 + 当前句重新合成」实现，或先隐藏暂停按钮。
  - 事件 `vc-tts-state`（`phase / turnId / seq`）驱动前端朗读按钮与状态，迟到事件按 `turnId` 过滤（与 `vc-transcript-ready` 同一套路）。
- **macOS 实现要点**：
  - 优先用 `objc2-avf-audio`（新增 `AVSpeechSynthesis` feature + 已有 `block2`）或 `avspeechsynthesizer-rs` 0.4；两者都要求**主线程**创建/调用并在主线程 run loop 收事件，命令用 `app.run_on_main_thread` 下派，内部句柄不要跨线程持有。
  - 语速：`AVSpeechUtterance.rate` 是平台刻度，设置项用 0.5–2.0 的归一化倍率映射。
  - 可选能力：`writeUtterance(toBufferCallback:)` 可把合成音频写缓冲/文件，后续做「重听」「导出」时再启用，阶段 1 不需要。
- **Windows 实现要点**：
  - 在现有 `[target.'cfg(windows)'.dependencies] windows 0.61` 上增加 WinRT `Media_SpeechSynthesis` 相关 feature（或 SAPI `Win32_Media_Speech` 的 `SpVoice::Speak`）；统一封在 `windows.rs`，对外不露平台差异。
  - **Phase 0 必须跑** `cargo check --target x86_64-pc-windows-gnu`，确认 WinRT feature 在 gnu 交叉工具链下无 MSVC 依赖；若 WinRT 在 gnu 下有坑，退回 SAPI `SpVoice`（`windows` crate 的 `Win32_Media_Speech`）。
  - WinRT 只列微软签名的已装语音；中文语音随「语言文字 › 语言和区域 › 语言选项 › 语音（文本转语音）」安装，英文系统可能为空。
- **为何不直接只用 `tauri-plugin-tts`**：插件可用、上手最快，适合 Phase 0 试听；但本仓语音控制已有 `voice` 模块 + `vc-*` 事件体系，长期要接朗读状态、打断、录音互斥与配置（`BotConfig.voice`），放 Rust 内聚更顺，也少一条前端直调 TTS 的 capability 面。两方案底层是同一对系统 API，先做插件原型再收编也不亏。

### 3.2 回答文本 → 朗读（流式切句）

- **数据源**：现有 `bot-chat-delta { text }` 已按增量发到前端（`src-tauri/src/bot_model_loop/sse.rs:356`、`:780`）。
- **切句规则**：前端（或 Rust 侧流监听）维护 sentence buffer，遇 `。！？；\n` 且长度 ≥ 阈值（如 6 字）切一句；开头第一句尽早切出，降低首声延迟；不把整篇回答等完再合成。
- **Markdown 清洗（`text.rs` 可放共用纯函数）**：去掉代码围栏（代码块默认跳过，或只读「有一段代码」）、表格分隔符、`**`/`#`/反引号、URL 与链接目标（保留链接文字）、列表前缀；保留句内标点给系统 TTS 断句。
- **打断与回声**：
  - 新用户消息、停止按钮、开始新的按住说话 / 录音、切换会话 → `tts_stop()` 并递增 `turnId`。
  - **录音前必须先停播**：系统 TTS 走扬声器时会被麦克风拾回，现有 VAD 会把朗读声当人声；最稳的做法是「进入 recording 先停 TTS」，而不是靠 VAD 分辨。
- **边界**：单次系统文本上限（插件 10,000 UTF-8 字节 ≈ 3300 汉字）远大于单句；队列设上限（如 20 句）丢尾并提示；`speak` 失败/超时发错误事件，不静默。

### 3.3 设置与降级

- 配置放 `BotConfig.voice`（新块，加入 `preserve_non_ui_fields` 白名单只由窄命令改）：开关、音色、语速、朗读范围（仅语音会话 / 所有回答）；是否默认开、是否给每条回答加「朗读」按钮属于产品决定，本轮不定稿。
- macOS 无增强音色时：设置页给下载路径（系统设置 › 辅助功能 › 朗读内容 › 系统声音 › 中文（中国大陆），下载增强/高级音色；具体菜单名随系统版本，待实机确认）。**不打包系统语音，也不诱导装第三方语音包**。
- Windows 无中文语音时：提示到「设置 › 时间和语言 › 语言和区域 › 中文 › 语言选项 › 语音」下载文本转语音；检测不到中文 voice 时禁用朗读开关并写明原因。
- 无新增系统权限（系统 TTS 不涉及麦克风/屏幕/辅助功能授权），无模型文件。

### 3.4 Phase 0 验证清单（动手写代码前）

1. **macOS 探针**：Rust 命令枚举 zh 音色与 `say -v '?'` 对齐（含 quality 字段）；Tauri 主线程 speak 能出声；连续 3 句 `add` 队列不断播；`stop` 立即静音；记录首句出声延迟（预期百毫秒级，系统引擎无模型加载）。
2. **Windows 探针**：`x86_64-pc-windows-gnu` 交叉构建通过；中文 Windows 上枚举/播放/停/切音色正常；英文 Windows 验证「无中文 voice → 明确错误与指引」。
3. **最小闭环**：接 `bot-chat-delta`，回答流式输出时第一句即开始读；新消息与开始录音能立刻打断；刷新/切会话不残留队列。

---

## 4. 阶段 2 评估：自然音色可选档（本地神经 TTS）

- **定位**：用户显式选择的第二档，不改变 §0.1 的默认推荐（系统引擎）；玩法、模型对比与 Phase 0 清单见 §0.2。触发条件：阶段 1 上线后「系统紧凑音色机械」成为真实槽点，或用户主动选择自然档。
- **首选候选 MOSS-TTS-Nano-100M-ONNX**（复用 `voice` 模型下载/校验/懒加载模式，Apache-2.0）：
  - 模型：100M 参数，官方 ONNX CPU 版无需 PyTorch；48 kHz 立体声、约 20 语言、流式、保留音色克隆；LLM 自回归直接出音频 token，**不需要外部音素 G2P** [21][22]。
  - 体积与内存：权重约 400 MB 级、第三方 Python 运行时内存 0.8–1.2 GB [23][24][25]；Rust ONNX 路径实际峰值待测。
  - 速度风险：自回归每帧 18 步串行，4 线程 x86 约 12 帧/秒（实时线 12.5）[23]；第三方极速 RTF≈0.5、标准≈1.15 [22] → 低配 Win10 可能慢于实时，需实测后定可用机门槛或默认极速模式（极速模式禁用文本规范化，数字/日期读音需单独验）。
  - 质量风险：100M 表达力/长文稳定性弱于大模型，第三方固定种子样本出现情绪句尾部重复 [26]；多音字/数字/日期/长文重复与漏读必须盲听验收。
  - 许可：代码与权重 Apache-2.0（根 LICENSE 已存在，README 的「未获重新发布许可」句只适用于 LICENSE 出现前；权重卡另行声明、tokenizer 独立仓、默认参考音色需单独核对）[21][26]。
  - Rust 集成：官方推理为 Python + onnxruntime；仓内 `ort 2.0.0-rc.13` 是否支持其节点/opset/动态 shape 未验证，音频 tokenizer 解码、采样与流式分块需在 Rust 实现，先做单句 PoC。
- **备选 Kokoro-82M v1.1-zh ONNX + 仓内 `ort`**：
  - 模型：`model.onnx` 339 MB fp32，另有 int8 / fp16 / q4 等 8 个变体；100+ 中文音色、中英混读、CPU RTF 更低（第三方 0.33）；Apache-2.0 [10][22]。
  - 真实工作量在 **中文 G2P**：misaki.zh = jieba 分词 + pypinyin 注音（多音字按词表）+ cn2an 数字规范化 + 音素转换；第三方调研记录 pypinyin 短语表 411,957 条约 217 MB、jieba 词典约 110 MB（可裁剪，但裁剪后多音字/生僻词错误率上升）[11]。
  - 社区参考实现：C# TensorSharp 移植同一 zh 管线（CPU 约 2× 实时）[11]、Rust `kokoroi-rs`（ONNX + Rust G2P，服务器 CPU 5–10× 实时）[11]，均未在本机验证，移植代码与词典需逐项核对质量与许可证。
  - 只在 MOSS 的 Phase 0 盲听或低配 CPU 实测不过关时再启用。
- **不优先/排除**：Qwen3-TTS 0.6B（Apache-2.0，GGUF Q8_0 talker 993 MB + tokenizer 291 MB、Q4_K_M 629+255 MB，需 C++/GGML 或 GPU 路径；流式 TTFA 榜第 1 但体积/集成与首要原则冲突）[27]；MeloTTS（MIT、CPU 实时、中英混读，但 2024-12 后未维护、Python/PyTorch、Windows 走 Docker、无官方 ONNX，中文前端同样要 pypinyin/jieba/cn2an）[28]；Piper（GPL 继任仓 + espeak-ng + 音色少/许可逐项核对 + C++ 二进制与 MinGW 冲突）[12]；CosyVoice 2（GPU 6–8 GB 显存 + PyTorch 栈）[13]；商业离线 SDK（闭源 + 授权）[14][15]。
- **验收命门**：真实回答文本盲听（多音字/数字/日期/英文/长文重复与漏读）、RTF < 1（目标低配 CPU）、首声与内存峰值、模型总下载体积与断网可用、许可逐项清单。

---

## 5. 待核实 / 风险（D、C）

| 项 | 现状 | 怎么核 |
|---|---|---|
| `windows` crate WinRT SpeechSynthesis 在 `x86_64-pc-windows-gnu` 下能否零额外依赖编译 | 未验证（本仓已有 windows crate 在 gnu 下使用的先例，但 WinRT feature 未试过） | Phase 0 交叉 `cargo check`；不行就退回 SAPI `SpVoice` |
| 英文版 Windows 是否默认带任一 OneCore zh-CN 语音 | 未实测；按微软文档中文语音随语言包安装，默认应为空 | 跑 WinRT `AllVoices()` 过滤 `zh` |
| 目标 Win10 机上 SAPI 5 桌面版与 OneCore 各自实际装了哪些中文音色（Huihui Desktop / Huihui / Yaoyao / Kangkang） | 未在目标机实测；两套系统列表可能不一致 [20] | Phase 0 同时枚举 SAPI `SpVoice` 音色与 WinRT `AllVoices()`，据结果定 Windows 后端 |
| macOS 用户下载「增强/高级」中文音色后 `AVSpeechSynthesizer` 是否列出且可用 | 本机只有紧凑版；第三方实测称公开 `.enhanced/.premium` 可见可用 [C] | 在系统设置下载一个增强音色后跑 Phase 0 探针 |
| macOS 上 Siri / Gryphon 神经语音 | 第三方实测：第三方/自签名 App 被系统过滤，只能回退公开音色 [2] | 以本机探针为准；不围绕它设计 |
| Kokoro v1.1-zh 在目标低配 CPU 的实时率、内存峰值、G2P 移植工作量 | 只有社区第三方数字 [11] | 若进入阶段 2，先做单句 PoC |
| MOSS-TTS-Nano 精确权重文件与大小、tokenizer 与默认参考音色的许可 | 本轮 HF API/页面超时取不到；第三方线索约 400 MB 级；根 LICENSE 为 Apache-2.0，README 的「未获再发布许可」提示只适用于 LICENSE 出现前；权重卡另行声明、tokenizer 独立仓、参考音色需另核 [21][24][26] | 网络可达后列 HF 文件树 + 逐项核对 LICENSE/模型卡 |
| MOSS-TTS-Nano 在目标 Win10 4 核笔记本 / 本机 macOS 的 RTF、首声与内存峰值 | 官方称 4 核 CPU 可实时、M4 单核流畅；第三方极速 RTF≈0.5 / 标准≈1.15、Python 内存 0.8–1.2 GB、4 线程 x86≈12 帧/秒（实时线 12.5）[21][22][23][24] | Phase 0 单句 PoC 实测；不过关则降级 Kokoro 或只保留系统引擎 |
| MOSS-TTS-Nano 中文朗读质量（重复尾句、多音字、数字/日期） | 第三方固定种子样本出现情绪句尾部重复 [26]，其余未实测 | 真实回答文本盲听 |
| MOSS-TTS-Nano ONNX 能否被仓内 `ort 2.0.0-rc.13` 加载 | 未验证；官方推理走 Python onnxruntime | 先做单句 PoC |
| 老办公机（i3-4170 / 8GB / Win10）能否开自然档 | 无本机实测；同代低压 i5-4310U 基准：Kokoro fp32 RTF 1.43、峰值 806 MB、首声 3.05 s [29]；MOSS 自回归对老 CPU 不利 [23] | Phase 0 在这台机实测 Kokoro fp32 的 RTF / 首声 / 内存；RTF > 1 则自然档默认禁用 |
| 系统 TTS 播放是否会触发其他应用 ducking / 走通信通道（Windows） | 未核实 | 上报前实测（参考 Windows 通信流 ducking 机制） |
| 朗读与现有语音控制/免提聆听的回声互斥 | 设计上「录音即停播」，但免提常听若在播报时也开麦会自听 | 实现时明确状态机：speaking 时挂起聆听或停播 |

---

## 6. 参考来源

获取日期均为 2026-12-31。

1. [A] Apple Developer：`AVSpeechSynthesizer` https://developer.apple.com/documentation/avfaudio/avspeechsynthesizer ；`AVSpeechSynthesisVoiceQuality`（default / enhanced / premium，后两者需下载）https://developer.apple.com/cn/documentation/avfaudio/avspeechsynthesisvoicequality
2. [C] Speech Central《Why Siri Voices Aren't Available in Third-Party Apps on iPhone & Mac》https://speechcentral.net?p=6272/ ；Soar Lab《语音合成(TTS)实测对比与选型说明》（第三方签名 App 实测 Gryphon 神经语音仅 Apple 官方签名进程可见；公开音色回退 `.premium → .enhanced → Tingting`）https://www.soar-lab.org/oh-my-beni/docs/reference/voice-tts-benchmark.html
3. [A] 本机实测（macOS 26.7.3，2026-12-31）：`say -v '?'` 共 184 条，中文 19 条（婷婷 zh_CN、美佳 zh_TW、善怡 zh_HK；Eddy/Flo/Grandma/Grandpa/Reed/Rocko/Sandy/Shelley 各 zh_CN 与 zh_TW）；`say -v Tingting -o /tmp/tts_probe.aiff "你好，这是本地朗读测试。"` 耗时 0.63 s（real），输出 2.57 s、22050 Hz 单声道 16-bit。
4. [B] `objc2-avf-audio` 0.3.2（`AVSpeechSynthesizer`、`writeUtterance_toBufferCallback` 等）https://docs.rs/objc2-avf-audio/0.3.0/objc2_avf_audio/struct.AVSpeechSynthesizer.html ；`avspeechsynthesizer-rs` 0.4（MIT OR Apache-2.0；事件在主线程投递、需 pump run loop）https://docs.rs/avspeechsynthesizer-rs/latest/index.html
5. [B] NaturalVoiceSAPIAdapter wiki《About different Microsoft speech systems》（SAPI 5 与 OneCore 两套系统；WinRT 仅微软签名语音可用；桌面程序两者都要各自接）https://github.com/gexgd0419/NaturalVoiceSAPIAdapter/wiki/About-different-Microsoft-speech-systems
6. [C] Stack Overflow《Can I use the Narrator Natural Voices added in Windows 11 in System.Speech.Synthesis?》（Narrator 自然语音是嵌入式 Azure 语音；微软未文档化第三方使用方式；Embedded Speech 受限审批仅面向微软客户经理管理的客户）https://stackoverflow.com/questions/78184469/can-i-use-the-narrator-natural-voices-added-in-windows-11-in-system-speech-synth ；Wordcast《The best free text-to-speech voices on Windows》（SAPI5 离线但机械、Natural 多数来自云端）https://wordcast.app/blog/windows-text-to-speech-voices
7. [B] tauri-plugin-tts 0.3.1（MIT；Windows 用 WinRT、macOS 用 AVSpeechSynthesizer；flush/add 队列；单次文本 10,000 UTF-8 字节上限；Win/Mac 不支持 pause/resume；`speak()` 在开始时 resolve）https://lib.rs/crates/tauri-plugin-tts 、https://www.npmjs.com/package/tauri-plugin-tts-api
8. [C] OpenSound《028 - macOS / Windows 系统内置 TTS 与 Tauri 调用调研》（第三方；`tts` crate / tauri-plugin-tts 接入与限制）https://github.com/zuoguyoupan2023/OpenSound/blob/main/028-mac-win%E7%B3%BB%E7%BB%9FTTS%E4%B8%8ETauri%E8%B0%83%E7%94%A8%E8%B0%83%E7%A0%94.md
9. [C] Technobezz《How to Enable and Fix Google Text to Speech on Android (2026)》（系统引擎 Speech Recognition & Synthesis / Speech Services by Google；离线语音需在引擎设置下载语言数据）https://www.technobezz.com/how-to-enable-google-text-to-speech-on-andro-4hq
10. [B] Hugging Face `onnx-community/Kokoro-82M-v1.1-zh-ONNX`（license: apache-2.0；model.onnx 339 MB；en/zh；8 个 ONNX 变体、100+ voice 文件）https://huggingface.co/onnx-community/Kokoro-82M-v1.1-zh-ONNX ；[C] CoreHu 模型页（80M 参数、显存估算 2 GB）https://corehu.com/run/onnx-community--kokoro-82m-v1.1-zh-onnx?lang=zh
11. [C] paradee-zh《TTS 前端调研: 文字音素这一步放在哪里》（Kokoro-zh 为音素进模型，G2P 是 misaki.zh：pypinyin 短语表 411,957 条约 217 MB + jieba 约 110 MB；CosyVoice 外挂 G2P 339 MB）https://github.com/green-dalii/paradee-zh/blob/main/reference/research/tts-frontend-survey.md ；[C] 博客园《Rust 重构 TTS 引擎: kokoroi-rs 的高性能流水线架构揭秘》（ONNX + Rust G2P，服务器 CPU 5–10× 实时）https://www.cnblogs.com/doiito/p/21468523 ；[C] TensorSharp《Kokoro(语音合成)》（C# CPU 约 2× 实时；zh 管线 jieba + pypinyin + cn2an + 音素表）https://github.com/zhongkaifu/TensorSharp/blob/HEAD/docs/models/kokoro_zh-cn.md
12. [B] OHF-Voice/piper1-gpl（继任仓库 GPL-3.0-or-later，espeak-ng 音素化；原 rhasspy/piper 已归档）https://github.com/OHF-Voice/piper1-gpl ；[C] Tested Intelligence《Piper Review》（引擎与逐 voice 许可不同、热门音色 research-only、Home Assistant / NVDA 采用）https://testedintelligence.com/piper-free-review/ ；[C] Hugging Face `Trelis/piper-zh-cn-huayan-medium`（VITS ONNX 约 63 MB、22050 Hz、License: other、HuaYan TTS 数据）https://huggingface.co/Trelis/piper-zh-cn-huayan-medium ；[C] haoyida-broadcast《开源 TTS 选型与许可》（第三方实测 Piper zh huayan RTF≈0.14、首句含加载约 4.8 s；SAPI Huihui 兜底；Kokoro v1.0 不含中文）https://github.com/2451067095/haoyida-broadcast/blob/main/docs/tts-open-source.md
13. [B] FunAudioLLM/CosyVoice（Apache-2.0）https://github.com/FunAudioLLM/CosyVoice 、`FunAudioLLM/CosyVoice2-0.5B` https://huggingface.co/FunAudioLLM/CosyVoice2-0.5B ；[C] AIGCPanel 模型页（GPU 6 GB+ / 内存 16 GB+；PyTorch 原生路径，CPU 慢很多）https://aigcpanel.com/zh/asset/cosyvoice2-0.5b ；[C] OpenSpeech CosyVoice 2 页（Apache-2.0；流式首包约 150 ms）https://www.openspeech.dev/models/cosyvoice2
14. [B] 讯飞离线语音合成 Windows SDK 文档（MSC；`msc.dll` + `.jet` 发音人；默认小燕/小峰；其他发音人按应用购买；仅 xiaoyuan 支持中英文混读；不支持高品质离线合成）https://ai-sip.com/doc/tts/offline_tts/Windows-SDK.html
15. [A] 火山引擎《语音合成 SDK 概览》/《语音合成 SDK 使用 FAQ》（离线合成需本地资源文件与证书，授权需联系售后；模型与证书联网下载/续期）https://www.volcengine.com/docs/6561/1166825 、https://www.volcengine.cn/docs/6561/1124300
16. [C] CSDN《离线语音合成使用——科大讯飞or云知音or百度语音》（百度离线合成需首次联网获取授权文件，旧资料仅作线索）https://blog.csdn.net/qq_34855745/article/details/80292379
17. [A] 本仓既有调研：`docs/VOICE-CONTROL-RESEARCH-2026-12-23.md`（Skydive 回复仅屏上文字、未提语音播报；本机 `say -v '?'` 有 zh_CN 语音）；`docs/VOICE-INPUT-DESIGN-2026-12-17.md` §2（Windows gnu 交叉构建、`ort` 复用、sherpa-onnx 不支持 MinGW）
18. [A] Microsoft Support《Appendix A: Supported languages and voices》（Windows 10 中文（简体）语音：Kangkang、Huihui、Yaoyao；添加语音路径 Settings › Speech › Manage voices › Add voices）https://support.microsoft.com/en-us/accessibility/windows/narrator/appendix-a-supported-languages-and-voices
19. [A] Microsoft Learn《Windows.Media.SpeechSynthesis.SpeechSynthesizer》（WinRT 自 build 10240 起可用；仅微软签名语音可用；`SynthesizeTextToStreamAsync` 产出音频流、用 MediaElement 播放）https://learn.microsoft.com/en-us/uwp/api/windows.media.speechsynthesis.speechsynthesizer
20. [C] rathertech《One core, two cores...》（Win10 同时带 SAPI 5 桌面版与 OneCore 两套实现；设置页显示 OneCore、控制面板显示桌面 SAPI）https://rathertech.blogspot.com/2020/03/one-core-two-cores.html
21. [B] `OpenMOSS/MOSS-TTS-Nano`（Apache-2.0；100M 参数、48 kHz 2 声道、约 20 语言、4 核 CPU 流式生成；2026-04-10 发布、2026-04-17 官方 ONNX CPU 版 `MOSS-TTS-Nano-100M-ONNX` + `MOSS-Audio-Tokenizer-Nano-ONNX`，推理不依赖 PyTorch、保留音色克隆，MacBook Air M4 单核流畅）https://github.com/OpenMOSS/MOSS-TTS-Nano ；README 中文镜像 https://github.com/coodlrog/MOSS-TTS-Nano/blob/main/README_zh.md
22. [C] 掘金《OddTTS更新:集成MOSS-TTS-Nano 0.1B ONNX,纯CPU实时语音克隆与20种语言支持》（极速模式禁用文本规范化 RTF≈0.5、标准模式 RTF≈1.15；Kokoro v1.1 中文 RTF≈0.33；内置 Junhao 单音色）https://juejin.cn/post/7681561100272025650
23. [C] Hugging Face `AXERA-TECH/moss-tts-nano` 性能报告（x86 4 线程 LLM ≈12 帧/秒、12.5 帧/秒实时线、每帧 18 步串行；Python+torch 运行时约 0.8–1.2 GB 系统内存；报告中 ONNX 50.2 MB 仅指该 NPU 移植件，不是完整权重）https://huggingface.co/AXERA-TECH/moss-tts-nano/blame/583f3244ece841a1843fad6e5b92bd228a01ef7f/reports/performance_report.md
24. [C] Clore.ai Docs《MOSS-TTS (только CPU, 100M)》（Apache-2.0；4 核 CPU 实时；建议 4+ 物理核；首次推理加载权重约 400 MB；ONNX 路径无 PyTorch）https://docs.clore.ai/guides/guides_v2-ru/audio-i-golos/moss-tts
25. [C] Argusic《MOSS-TTS-Nano》（无 GPU 干净机 3/3 跑通；安装约 1.5 分钟；ONNX CPU / PyTorch CPU / CLI / Web API 均产出 48 kHz stereo）https://argusic.com/zh/subject/moss-tts-nano
26. [C] OpenSpeech《MOSS-TTS Nano》（许可证复核：README 警告只适用于根 LICENSE 出现前、Apache 许可现已存在；权重卡声明 Apache-2.0；tokenizer 与参考音色需另核；固定种子样本情绪句尾部重复；无第三方硬件基准；检查日期 2026-12-30）https://www.openspeech.dev/models/moss-tts-nano
27. [C] Hugging Face `Serveurperso/Qwen3-TTS-GGUF`（Apache-2.0；qwentts.cpp 的 GGUF 转换；Q8_0 0.6B talker 993 MB + tokenizer 291 MB、Q4_K_M 629 + 255 MB；CPU/CUDA/Metal/Vulkan；2026-09-09 HF Open TTS Leaderboard 流式 TTFA 第 1）https://huggingface.co/Serveurperso/Qwen3-TTS-GGUF
28. [C] `myshell-ai/MeloTTS`（MIT 代码与权重；CPU 实时；中文支持中英混读；最后推送 2024-12-24、Python、Windows 需 Docker、无官方 ONNX）https://github.com/myshell-ai/MeloTTS ；[C] RepoQuarry 跟踪页（同上要点）https://repoquarry.dev/projects/melotts
29. [C] Cadence `docs/BENCHMARKS.md`（Intel Core i5-4310U · 4 线程 · 8GB · Windows 10，onnxruntime-node：Kokoro-82M fp32 RTF 1.434/1.475、首声 3051 ms、加载 3.9 s、峰值 806 MB；int4 RTF 1.586/1.345；int8 RTF 2.873/2.789、峰值 479 MB；Piper medium RTF 0.126、首声 246 ms、峰值 429 MB）https://github.com/Saeed-Hussain/Cadence/blob/main/docs/BENCHMARKS.md
30. [C] Local AI Master《Best Local TTS Without a GPU: Real-Time on CPU》（非自回归模型一遍前向出整段波形 vs 自回归模型在 CPU 上不可行；Kokoro int8 ONNX 约 86–92 MB）https://localaimaster.com/blog/best-tts-without-gpu
31. [C] voxa.host《Text to speech on CPU: Piper, Kokoro and Pocket TTS speed and licences》（Kokoro 82M 在 4 个 Xeon 核上约 1.6× 实时、32 线程 Zen 4 约 6×；Kokoro FastAPI 报告老 Core i7 首声约 3.5 s、M3 Pro 内不足 1 s）https://voxa.host/blog/text-to-speech-on-cpu
32. [C] BAS-More/speakbox `bench/RESULTS.md`（Core Ultra 7 268V 8C/8T：Kokoro int8 RTF 1.37–1.74、fp32 0.59–0.87；int8 ONNX 因 QDQ 开销比 fp32 慢约 2 倍）https://github.com/BAS-More/speakbox/blob/main/bench/RESULTS.md

## 7. 实施记录（自然音色档落地）

- **模型清单已核**：完整推理 8 个文件合计 716,921,866 字节，落在 `{voice_models}/MOSS-TTS-Nano-100M-ONNX/`（清单、prefill、decode_step、local_fixed_sampled_frame、global/local shared 权重）与 `{voice_models}/MOSS-Audio-Tokenizer-Nano-ONNX/`（decode_full 与 decode shared 权重）；路径、大小与 sha256 唯一真相源是 `src-tauri/src/voice/tts/moss/model.rs` 的 `MODEL_FILES`。
- **下载源实测**：ModelScope 的 `browser_poc_manifest.json` 为旧版 470,720 字节（当前清单为 503,354 字节），因此清单只走 hf-mirror；其余 7 份文件 ModelScope 与 hf-mirror 的大小/sha256 一致，按序先 ModelScope 再回退 hf-mirror；每份先写 `.part` 并流式校验后改名，损坏/不完整删除重下。
- **Rust 推理链**：`voice/tts/moss/runtime.rs` 用仓内已有 `ort 2.0.0-rc.13` + `tokenizers 0.23` + `cpal 0.15`，无新增运行库；内置 `moss/tokenizer.json` 以官方 `tokenizer_webgpu.json`（505,710 字节，sha256 `6589916f2c3397dffd2f0b013ccd40657efdf36698a3001c95435b5d6c650d60`）为基底，在 normalizer 首部加入官方 SentencePiece `tokenizer.model` 的 `nmt_nfkc` `precompiled_charsmap`（`Precompiled` 归一化器）：原 JSON 缺 `nmt_nfkc` 归一化，全角标点（如「，」）被拆成 3 个 byte fallback token（`[254, 203, 155]`），模型收到错误 token 后在句中插入 0.65～2.33 s 静音，听感一卡一卡；修复后成品 759,194 字节、sha256 `884acd7fcd5b06fd501e23cdc969c019ff3e5f9d8e4d927f7d211ab02d652cfb`，BPE 词表 16,384，与官方 SentencePiece 对拍 11 条全角/半角标点、数字日期、中英混排、引号书名样本全部一致，manifest 中文/英文 text_samples token ids 仍一致。四个会话：prefill → local_fixed_sampled_frame 采样（16 码 + should_continue）→ decode_step（12 层 KV）→ decode_full（48kHz 立体声 f32，播放前限幅）。内置参考音色可选：模型清单 `builtin_voices` 共 18 个（中文 6、英文 5、日文 7，参考码已随清单下发，无需额外下载），设置 `naturalVoice` 默认 `Junhao`，`tts_natural_voices` 返回列表，设置页自然档下拉切换，合成线程在音色变化时重新加载模型；不做用户上传克隆与语速切换。
- **文本与长句**：仅做轻量清洗（去零宽/控制字符、压空白、必要时补句末标点；句末逗号/顿号/冒号等软标点统一改句号），**不引入** WeText/pynini 数字与日期规范化（数字/符号读音待实机听感评估，必要时再补）；按官方默认 75 token 分块（优先标点/空白断开），块间插 0.24s 静音。实测模型对逗号收尾极敏感（「你好，」会跑满 30s 上限并留下长静音），因此前端切出的朗读片段（首句短切：4–16 码点内首个分句标点；流式预切：未遇句末标点且 ≥48 码点时在分句处先切一段）与后端 `normalize_speak_text` 的每块规范化都会把软标点收尾改成句号。
- **性能与内存（本机 macOS M4 4 线程 debug 构建实测，ORT 为优化 C++ 库）**：模型加载约 1.0～1.9 s；「你好，这是自然音色朗读测试。」（分词器修复后约 2.6～3.9 s 音频，修复前因错误 token 停顿拉长到 4.5～6.7 s）合成约 0.75～1.5 s（RTF≈0.26～0.33）；单模型峰值常驻内存约 1.38 GB（含调试测试进程；测试切音色前先 drop 旧 Runtime，与应用内切换音色重载口径一致）。超时红线：生成耗时 > 已生成音频时长 × 1.15 + 0.5 s 判过慢并回退系统引擎；低配 CPU 的实时性、release 构建与 Windows 实机待复核。
- **降级与内存释放**：模型未下载/不完整、加载失败、合成失败/过慢、音频设备不可用都会自动回退系统引擎；回退前先停掉已排队/在播的自然音频避免双声重叠；系统播完后经 `vc-tts-state` 发 `code=natural_fallback` 的 error 说明原因，并记录降级原因让后续非试听请求直接走系统档；试听忽略降级强制重试，成功/保存/下载/删除清降级；切回标准档或关闭朗读时 `Unload` 释放 ONNX 会话。
- **许可提示**：官方模型仓根 LICENSE 为 Apache-2.0（见 §2/§4 调研记录）；权重卡与参考音色（Junhao）授权声明随官方仓，发布前按官方仓库现状复核一次。
- **待实机**：macOS 真实听感（自然档/系统档、数字与多音字、长句块间停顿、防回声）、自然档首次加载首声与切回后内存回落；Windows 实机 SAPI 与自然档（cpal 输出、`onnxruntime.dll` 预检与加载）。
