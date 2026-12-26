# 聊天输入框中文语音输入：大厂与模型调研（2026-12-17）

> 范围：**桌面端聊天输入框的「语音听写」（dictation）**——把说话转成可编辑文字、不自动发送；不覆盖语音对话（voice mode）、会议转写、手机输入法全量横评。
> 检索日期：2026-12-17（应用版本 v0.6.5）。证据分级：**A** 官方帮助/官方文档；**B** 官方开源仓库/模型卡/官方定价页；**C** 第三方实测或媒体转述；**D** 未能核实（只作线索）。
> 配套实施方案：[VOICE-INPUT-DESIGN-2026-12-17.md](./VOICE-INPUT-DESIGN-2026-12-17.md)

## 0. 一屏结论

1. **交互范式已收敛**：桌面聊天输入框的听写 = 输入框旁麦克风图标/按住说话热键 → 边说边出临时文字 → 停止后变成可编辑文本（**不自动发送**）；「语音对话」是另一个入口，不混用。飞书、微信、豆包输入法、ChatGPT、Claude、Wispr Flow、Superwhisper 均如此。中文产品的差异化在**热词/人名、去口头禅与重复、自动分段、标点/ITN、方言**。
2. **中文听写，端侧默认最合适的是 SenseVoice-Small ONNX int8**（约 228–239MB，中/英/日/韩/粤，CPU 快，第三方实测 10 秒级音频百毫秒级推理）。它在独立小样本评测中中文 CER 4.4%（1.7B/0.6B Qwen3-ASR 为 2.4%/2.8%，Whisper-large-v3 7.1%），不是精度第一，但**体积、速度、中文可用性、无需 GPU** 综合最平衡。Qwen3-ASR / FireRedASR2 精度更高，但 0.6B/1.7B 或 1.1B 级模型 + 官方推理依赖 Python/vLLM/GPU，不适合直接做桌面默认；Apple SpeechAnalyzer 是 macOS 26+ 的系统最优解，但本项目最低支持 macOS 10.15，且它需调用方先指定 locale、不做自动语种识别（第三方整理 [36]），中文 CER 第三方测得约 7.97% [14]。
3. **工程路线受现有仓库约束**：仓库已有 `ort`（`ort-sys` API v17 ＝最低 ONNX Runtime 1.17；Windows 实际铺装 1.28.0 的 `onnxruntime.dll`，`x86_64-pc-windows-gnu` 交叉构建 + `load-dynamic`）。因此优先**复用 `ort` 直接加载 SenseVoice ONNX + 自实现 Fbank/LFR/CMVN/CTC**，而不是引入 `sherpa-onnx`（官方 Windows 安装文档明确「MinGW is not supported and will not work with sherpa-onnx」，预编译库按 VS 2022/MSVC 构建 [35]，与本仓库 gnu 交叉构建冲突）。音频采集用 `cpal`（CoreAudio / WASAPI，纯 Rust FFI）。
4. **云端只做显式可选的增强档**：中文云 ASR 综合首选**火山引擎豆包流式语音识别 2.0**（普通+多方言+英语、热词/上下文/替换词、流式 `bigmodel_async`，标价约 ¥0.8–1.0/小时）；阿里百炼 `qwen3-asr-flash-realtime`（约 ¥1.19/小时）不支持热词，`fun-asr-realtime` 支持热词；OpenAI 现行推荐模型已换成 `gpt-transcribe`（文件 $0.0045/分钟）与 `gpt-live-transcribe`（实时 $0.017/分钟），旧 `whisper-1`/`gpt-4o-*` 据多方转述将于 2027-02-26 停用（官方页被拦截，**待官方复核**）。
5. **隐私红线必须延续**：`ocr.rs` 已写明「图片字节只在内存里，绝不上传外网」。语音输入应默认**本地处理、默认不落盘、审计只记元数据**；云 ASR 必须是用户显式开启（带上传披露与费用提示、密钥进 keyring）。ChatGPT 会随聊天保留听写音频（删聊天后 30 天内删），Claude 默认转写完即删音频且 12 种听写语言里**没有中文**——说明「中文 + 本地」在桌面主流产品里仍有空位。
6. **中文专项**：默认输出保留原文（可编辑），标点/ITN 依赖模型 `with_itn` 实测结果（两处来源对 SenseVoice 是否能出标点有冲突，必须 spike 验证）；热词本地用「替换词典」先做确定性兜底，云档用厂商热词；「自动整理」（去口头禅/重复/分段）默认关，开启时只发文本给当前对话模型、不发音频。

---

## 1. 大厂产品交互调研

### 1.1 对比总表

| 产品/平台 | 入口与手势 | 中文与语种 | 标点/ITN/整理 | 热词/上下文 | 离线/隐私 | 定价/成本 | 来源 |
|---|---|---|---|---|---|---|---|
| **飞书桌面端**（V7.72+，文档更新 2026-10-26） | 点会话输入框 → **按住右 Alt（Win）/ Fn（Mac）** →「请说话」→ 松开结束 | 自动中英，或固定普通话/英语/日语/粤语 | 自动识别关键词、热词、人名；去无效语气词与重复；提炼要点、划分段落（可关「自动整理文字」） | 转写时自动识别关键词/热词/人名（未公开配置方式） | 未明示；企业产品，云端为主 | 未公开 | A [1] |
| **微信 PC 4.1.8**（2026-03 全量，媒体转述「微信派」） | 全局语音输入：Win **Ctrl+Win** / Mac **Fn**；持续输入模式 Ctrl+Win+Shift / Ctrl+fn；输入框左侧小话筒；可自定义快捷键 | 普通话 + 中英混合 | 智能标点断句（转述腾讯数据 98.7% 准确率，**未核实**） | — | 未明示 | 免费 | C [2] |
| **微信输入法 3.0**（2025-12） | 输入法入口 | 中英文 + 多种方言自由切换，不限时长，可设语音待机时长 | 第三方实测：标点有时用空格代替 | — | 未明示 | 免费 | C [3] |
| **豆包输入法**（2025-11 上线；macOS 2026-05；Windows 0.9.0 2026-09-08） | Windows **长按右 Alt 或右 Alt+空格**；边说边出字；免提模式 | 豆包同款语音模型，15+ 方言、英语、中英混输 | 自动标点、过滤口头禅、标点/空格风格设置 | 未公开 | **离线模型**可用（安装包约 300MB） | 免费 | C [4] |
| **ChatGPT** 桌面/网页 | 输入框右侧**麦克风** = 听写；声波按钮 = 语音对话（两入口分离） | 官方 FAQ 未列语种清单；中文可用但无中文专项说明 | 转写回文本、可编辑后再发 | — | **云端**：音频发给模型转写；随聊天保留，删聊天后 30 天内删；个人用户勾选共享才用于训练，企业默认不训练 | 含在订阅/免费额度 | A [5] |
| **Claude** 移动端（桌面另有听写，语种清单以官方页为准） | 输入框右侧麦克风；首次选语言；语音模式单列 | 移动端听写 12 种语言：英/法/德/印/意/日/韩/葡/俄/西/土/乌，**无中文**；非英语为 beta | — | — | **云端**：默认转写后删除音频；可选共享录音（Free/Pro/Max/Ultra） | 含在订阅 | A [6] |
| **Claude Code** `/voice` | push-to-talk（默认按住 Space；`/voice hold\|tap\|off`） | 默认英语，需在 `/config` 改语言（第三方核对 v2.1.69+，2026-11） | — | — | 音频流到 Anthropic 服务器，非本地；仅 claude.ai 账号可用 | 含在订阅 | C [7] |
| **Wispr Flow** | **Fn 长按**（桌面全局） | 100+ 语言，含 code-switching；有自动清理填充词/上下文/Command Mode | 自动清理（filler/重复/格式） | 上下文感知（第三方称可读屏幕，未核实） | **纯云端**；SOC2 Type II / ISO 27001（厂商宣称） | 免费 2000 词/周；Pro $15/月或年付 $12/月（$144/年） | C [8] |
| **Superwhisper**（macOS/Win/iOS） | 按住热键或切换模式 | 依赖所选模型；云 S1 / 本地 Whisper、Parakeet、Cohere | AI 模式（Super/Mail/Note）、自定义词表、文本替换、上下文感知、实时转写、会议 | 自定义词表 + 上下文 | 免费档 = 不限量**本地 Whisper**（Fast 75MB/Nano 150MB/Standard 500MB）；本地模式离线；第三方面板称默认是云模型需手动切本地 | 免费；Pro $8.49/月、$84.99/年、$249.99 买断 | A（功能/定价）[9]；C（默认云）[10] |
| **FreeFlow**（macOS 14+ Apple Silicon） | 热键；本地 484MB 模型；Clean Up 模式 | 未详 | 清理模式 | — | 本地、Neural Engine | $99 买断 | C [11] |
| **Windows 11 语音键入** | **Win+H**（光标在文本框） | 简中（中国）、繁中（香港/台湾）等 | 听写命令仅美式英语 | — | **在线语音识别（Azure Speech）**，需联网；需在设置开启 | 系统自带 | A [12] |
| **macOS 26 SpeechAnalyzer** | 系统/App 调起（`SpeechTranscriber`/`DictationTranscriber`） | 运行期查询约 30 locales / 10 语言，含普通话（zh-CN/HK/TW）、粤语、英语；**调用方需先指定 locale，无自动语种检测**（第三方运行期查询 [36]） | 模型自带标点；可用 `AnalysisContext` 提供上下文 | AssetInventory 管模型资产（可能需要下载/预留） | **端侧处理**（Apple 文档口径为运行在设备上）；首次可能需联网从 Apple 下载语音资产 | 系统自带（macOS 26+） | A [13]（API/端侧）；C 整理 [36]；C 基准 [14] |
| **钉钉**（PC/移动） | 聊天「+」→语音转文字 / 输入框右侧麦克风按住；文档内麦克风边说边写 | 中文 | 文档模式第三方称停顿 1.5 秒自动断句；可编辑 | AI 听记插件支持跨应用监听（系统声音/麦克风） | 云端为主 | 含在钉钉 | C/D [15] |

> 样本边界：覆盖桌面聊天/输入框听写、操作系统听写与两款桌面听写工具；不包含 Gemini/Gboard、腾讯元宝、讯飞输入法等未取证的移动侧产品，也不把「语音消息转文字」当作输入框听写。

### 1.2 从对比里提炼的四条共识

1. **听写与语音对话分离**：ChatGPT 的麦克风（听写）与声波（Voice）是两枚按钮；Claude 也明确区分 dictation 与 voice mode。我们的需求是**听写**——输出进输入框草稿，用户可改、可撤销，**默认不自动发送**。
2. **快捷键是桌面主力入口，输入框按钮是可见入口**：飞书/微信/豆包/Wispr 都把「按住说话」做成全局或应用级快捷键；输入框内放麦克风图标兜底。按住说话适合热键（松手即停），输入框按钮建议**点击切换**（避免长按疲劳——微信 PC 语音输入已有用户吐槽，第三方转述）。
3. **设置项集中且固定**：快捷键（多为组合键）、麦克风选择、输入电平、语种（自动中英 / 固定语种）、自动整理开关。这五项是桌面听写的「标配设置面」。
4. **中文差异点不在「能不能转」而在「转完能不能直接用」**：飞书明确做关键词/热词/人名、去语气词与重复、提炼要点分段；豆包做方言/混输/过滤口头禅；Superwhisper 用自定义词表 + 文本替换。仅输出裸文本在中文场景会明显不够用。

### 1.3 中文专项拆解

**中英混说与语种**：飞书默认「自动识别中英」，也可固定普通话/英语/日语/粤语；微信称中英混合；豆包称中英混输 + 15+ 方言。我们的默认档应支持**自动（中英混合）**，并把「普通话 / 英语 / 粤语」作为可选项（SenseVoice 覆盖 zh/en/yue/ja/ko；方言扩展走云端档）。

**标点与 ITN（数字、日期、单位、百分比）**：豆包/微信/飞书均把自动标点作为基础能力；`SenseVoice ONNX` 模型卡给出 `text_norm = 14 (with_itn) / 15 (without_itn)` 输入开关，第三方实测写「一亿两千三百万元 → 1亿2300万元」「百分之十五 → 15%」。但另有来源称 SenseVoice 本身不出标点（需外接 punc 模型）——两说冲突，**必须用固定样句在 Phase 0 实测定论**（见设计文档 T3）。

**热词与专有名词**：火山引擎文档明确分两级——请求级 `keywords` vs 热词表（low 档 100 tokens、非 low 档 5000 词），另有 800 tokens/20 轮上下文与替换词；2.0 还支持图片上下文 [16]。阿里 `qwen3-asr-flash-realtime` **不支持热词** [33]，`fun-asr-realtime` 支持（第三方适配文档 [17]）。本地 SenseVoice 没有热词偏置接口，本期用**确定性替换词典**（用户维护 from→to，如 `wmessage → WMessage`）兜底，声学偏置留待评估（见方案 §7）。

**口语冗余与自我纠正**：飞书「自动整理文字」勾选后优化标点、合理分段、精简表述、去无效语气词和重复。建议默认**保留原文**（用户可控、避免模型篡改原意），提供显式开关：先用保守规则（去句首语气词、合并紧邻重复片段），再可选「用当前对话模型整理」（只发文本、明确提示、可随时关）。

**延迟与反馈**：听写的关键体验是「开口后多久看到字」。第三方端侧 spike（M4/24GB，sherpa-onnx + SenseVoice int8 + Silero VAD，0.5s 周期重识别整句模拟流式）测得：模型加载 0.55s，开口后约 1.5s 出第一段临时文字，之后约每 0.6s 刷新，说完约 0.5s 定稿；10.8s 长句最慢单次识别 179ms；CPU 约占一核 30%，识别进程内存 720–990MB，11.4 分钟/1167 次循环无泄漏 [18]。云流式（火山 `bigmodel_async`）官方未给端到端延迟，只说明中间结果会更新；`bigmodel_nostream` 文档称平均 5s 音频 300–400ms 返回 [19]。**验收目标应以本机实测为准**，不直接把第三方数字当承诺。

### 1.4 隐私与平台权限

| 产品 | 音频去向 | 留存 | 训练 | 依据 |
|---|---|---|---|---|
| ChatGPT 听写 | 上传到 OpenAI 模型转写 | 随聊天保留；删聊天后 30 天内删除相关音频（安全/法律例外） | 个人默认需勾选共享才用于训练；企业默认不训练 | A [5] |
| Claude 移动听写 | 上传云端转写 | **默认转写完即删除音频**；可选共享 | 共享录音才用于改进 | A [6] |
| Windows 语音键入 | 在线语音识别（Azure Speech） | 未在引用页说明 | — | A [12] |
| macOS SpeechAnalyzer | 端侧模型 | 运行在设备上（Apple 文档口径）；模型首次需联网下载 | — | A [13]（第三方整理 [36]） |
| 本地桌面听写（Superwhisper 免费档等） | 本地模型 | 本地 | — | A [9] |

平台权限要点（与项目现状直接相关）：
- **macOS**：`NSMicrophoneUsageDescription` 必须写入 Info.plist（非空文案），否则首次访问麦克风会被 TCC 终止；开启 Hardened Runtime 时还需 `com.apple.security.device.audio-input`  entitlement；即使用 ad-hoc 签名也会弹 TCC 授权，重签后授权状态可能需重测。当前仓库 `tauri.conf.json` 里 `signingIdentity:"-"`、`hardenedRuntime:false`、无 Info.plist、`minimumSystemVersion:"10.15"`。
- **Windows**：Win32 桌面程序不需要清单权限，但系统「隐私 → 麦克风 → 允许桌面应用访问麦克风」关闭时采集会失败/静音，需要可读的错误提示与设置入口。
- **Tauri 现状**：`capabilities/default.json` 没有也不需要一个「麦克风」权限项——只要采集在 Rust 侧用 `cpal` 完成，就不需要 WebView `getUserMedia`、也不动现有严格 CSP；这也是选择 Rust 采集而非浏览器 API 的理由。

---

## 2. 语音识别模型与厂商对比

### 2.1 三条技术路线

| 路线 | 代表 | 优点 | 缺点 | 对本项目的定位 |
|---|---|---|---|---|
| 端侧离线（ONNX/CPU） | SenseVoice-Small、Paraformer、Fun-ASR-Nano | 隐私好、零边际成本、离线可用 | 安装/模型体积、内存、方言有限、热词弱 | **默认档** |
| 端侧系统引擎 | macOS 26 SpeechAnalyzer、Windows 语音键入 | 零模型下载、系统优化 | 平台割裂（macOS 26+ / Windows 在线）、不可控、无自动 LID | 不做默认；macOS 26 观察项 |
| 云端流式 ASR | 火山 2.0、阿里百炼、OpenAI | 中文方言/热词/上下文强、延迟稳、模型不占内存 | 隐私、按量计费、网络依赖、ToS 约束 | **可选增强档，显式开启** |

### 2.2 开源/端侧模型横向对比

> 准确率不可直接横比：下表混用了小样本 TTS 评测、厂商自报与第三方 FLEURS，语料、归一化、是否含标点/ITN 都不同；只用于方向判断，最终以项目自建验收集（见 §3）为准。

| 模型（发布方） | 规模/体积 | 语种/方言 | 中文精度线索 | 端侧 CPU 可行性 | 流式 | 许可 | 结论 |
|---|---|---|---|---|---|---|---|
| **SenseVoice-Small**（阿里 FunAudioLLM/FunASR） | 234M；ONNX int8 约 228–239MB | 中、英、日、韩、粤 | 独立小样本 CER 4.4% [20]；另一 TTS 小样本 1.77% [21]；测试：10s 音频约 70ms [22]、10.8s 最长 179ms [18] | **好**：无 GPU，CPU 快；第三方实测内存约 720–990MB [18]（sherpa-onnx issue 称 239MB int8 约 570–730MB RAM [23]） | 无原生流式；VAD+周期重识别模拟 [18] | 代码 MIT；**权重 FunASR Model License v1.1**（允许商用但要求署名，原文需 Phase 0 复核）[24] | **本地默认首选** |
| **Paraformer-zh / zh-streaming**（FunASR） | 220M | 中、英 | 独立小样本 4.4% [20]；噪声下较稳，但不输出阿拉伯数字 [21] | 好 | **原生分块流式**（chunk_size [0,10,5]，约 600ms） | FunASR 模型许可（同系） | 备选：若模拟流式体验不达标可换，但标点/ITN 更弱 |
| **Fun-ASR-Nano**（FunASR） | 800M；有 GGUF | 中/英/日 + 中文方言口音 | 独立小样本 3.0% [20] | 中大模型，CPU 速度/内存待测 | 未确认 | FunASR 模型许可 | 观察：本地高精度档候选 |
| **Qwen3-ASR-0.6B / 1.7B**（阿里 Qwen，2026-01-29） | 0.6B / 1.7B（第三方列 1.7B 总参 2.3B） | 30 语言 + 22 种中文方言，带语种识别 | 官方 Fleurs-zh WER：1.7B 离线 2.41/流式 2.84；0.6B 离线 2.88/流式 3.40 [25]；独立 TTS CER 2.4%/2.8% [20] | **CPU 不现实**：官方推理基于 PyTorch/vLLM/CUDA；第三方称 1.7B FP16 需约 6.3GB 显存、无 GPU 不实用；有 MLX/GGUF 社区件 [25][26] | 官方 README 称流式仅 vLLM 后端 [25] | **Apache-2.0**（权重与代码） | 观察：未来 Apple Silicon 高精度本地档；不进本期默认 |
| **FireRedASR2-AED / LLM**（小红书，2026-02/03） | AED 权重约 4.73GB（PyTorch）；LLM 为 Qwen2-7B 系 | 普通话 + 20 多方言/口音、英语、中英混说、歌声 | 厂商自报 4 个普通话集平均 CER 3.05/2.89%，19 个方言集 11.67/11.55%（自报，引用需谨慎）[27] | 差：需 GPU/Python；AED 限 60s、LLM 限 40s；仅 Linux 测试 | 有流式 VAD，但非桌面形态 | Apache-2.0 | 服务器/云端参考，不做桌面默认 |
| **Whisper large-v3 / turbo**（OpenAI，开源权重） | 1.55B / 809M；turbo q8 约 874MB | 99 语言，中文较弱 | 独立小样本 CER 7.1% / 7.3% [20]；TTS 小样本 turbo 2.36% [21]；噪声下易把提示词当输出、幻觉 | 慢、内存 1.9GB 级 [21]；30s 分块 | 否（需切块） | MIT（权重） | 不做默认；有现成生态但中文不占优 |
| **Apple SpeechAnalyzer / DictationTranscriber** | 系统内置（资产可能需下载） | 约 30 locales / 10 语言含普通话、粤语；调用方需先指定 locale，无自动语种检测（第三方运行期查询 [36]） | 第三方 FLEURS：中文 CER Apple Dictation 10.28 → Apple Speech 7.97；粤语 10.18→8.69；英语 WER 13.83→8.80 [14] | 好（端侧推理，模型在系统存储、不占应用内存；具体耗时未独立实测） | 原生流式/async sequence | 系统 API（macOS 26+；Rust 需 Swift 桥，`speech-rs` 需 macOS 26 SDK、部署目标 ≥13 [29]） | 观察项：抬高最低系统到 26 不划算；不为它引入 Swift 工具链（第三方本地听写工程记录见 [28]） |
| **Moonshine** | 27M 级 | 英文为主 | 中文 CER 约 36%（第三方） | 好 | — | MIT | 不适合中文 |

**Runtime 选择（为什么不是 sherpa-onnx）**：第三方桌面听写实证（ClaudeMom、Sotto、iml-markdown-editor）多用 `sherpa-onnx` + SenseVoice，但它是 C++ 库的 Rust 绑定；官方 Windows 安装文档明确写 `MinGW is not supported and will not work with sherpa-onnx`，Windows x64 预编译库按 VS 2022 构建 [35]。本仓库 Windows 出包链路是 macOS 上 `cargo build --target x86_64-pc-windows-gnu`（`scripts/stage-windows-bundle.sh`），现有 `ort` 已通过 `load-dynamic` 绕开 gnu 链接问题——再引一套 C++ 预编译库会重新引入 MSVC 工具链/运行库依赖。**直接用 `ort` 自实现 SenseVoice 前后处理**，模型体积与推理量不变，只多出约数百行纯 Rust（Fbank/LFR/CMVN/CTC 解码），且能复用 `ort_env` 预检与 `embed.rs`/`ocr.rs` 的懒加载、降级、启动自检模式。代价是前后处理正确性风险，必须由 Phase 0 的黄金向量对拍（与 sherpa-onnx 参考输出）兜住。

**SenseVoice ONNX 要点**（来自 sherpa-onnx 导出模型卡与社区模型仓库 [30]）：
- 文件：`model.int8.onnx`（239,233,841 字节，第三方给出的 SHA-256 `c71f0ce0…2cd51`，**需对照上游 release 复核**）+ `tokens.txt`（315,894 字节，25,055 tokens，第三方 SHA-256 `f449eb28…a1dc`）。
- 输入：`x [1,T,560]`、`x_length`、`language`（zh=3/en=4/yue=7/ja=11/ko=12，auto 值待验）、`text_norm`（14 with_itn / 15 without_itn）；输出 logits `[1,T,25055]`。
- 预处理在模型外：16kHz 单声道 → 80-bin Kaldi Fbank（25ms 窗/10ms 移、Hamming、0.97 预加重）→ LFR（叠 7 帧、步长 6）→ `[T,560]` → CMVN；`neg_mean` / `inv_stddev`（各 560 个 float）存放在 ONNX metadata 中 [30]。
- VAD：Silero VAD 可走 ONNX（约 1.25MB，MIT，16k 输入 `[1,1,512]` + `state_in [1,320]` → `probability` + `state_out`）[31]；仓内 `ort` 足以加载。
- 许可提醒：FunASR 工具包 MIT，但 **SenseVoice 权重是 FunASR Model License v1.1**，非 Apache/MIT；第三方解读称允许商用但要求保留 Alibaba / FunAudioLLM 署名与许可证副本 [24]，正式打包前需读原文并随包附上 LICENSE。

### 2.3 云 ASR 厂商对比

| 厂商/模型 | 协议与关键参数 | 中文/方言 | 热词/上下文 | 价格（官方页，2026-12-17 检索） | 备注/结论 |
|---|---|---|---|---|---|
| **火山引擎 豆包流式语音识别 2.0** | WS `wss://openspeech.bytedance.com/api/v3/sauc/bigmodel`；`bigmodel_nostream`（流式输入、收尾或 >15s 出结果，平均 5s 音频 300–400ms）、`bigmodel_async`（双向、增量结果，**官方推荐**）；建议 100–200ms/包；`enable_itn/enable_punc/enable_ddc/show_utterances`；`definite` 区分草稿/定稿；新版 `X-Api-Key`，旧版 AppKey+AccessKey；2.0 小时版 resource `volc.seedasr.sauc.duration` [19] | 普通话 + 粤/闽南/四川/陕西/山西/上海/客家/冀鲁/兰银/江淮等方言 + 英语 + 多语种 | **请求级 keywords / 热词表**（low 档 100 tokens、非 low 5000 词）、上下文 800 tokens/20 轮、替换词、2.0 图片上下文 [16] | 流式 2.0 标价 ¥1.0/小时，录音文件识别 ¥0.8/小时；资源包：30h ¥28（0.93/h）、1000h ¥900（0.9/h）、10000h ¥8800（0.88/h）、300000h ¥24 万（0.8/h）[32] | **云档首选**：中文方言、热词、流式一次到位；协议帧多、接入成本高于 REST |
| **阿里云百炼 qwen3-asr-flash-realtime** | WebSocket；多语种+中文方言；支持情感识别；**不支持热词与说话人分离** [17] | 多语种 + 中文方言 | 无热词 | 北京 ¥0.00033/秒 ≈ **¥1.188/小时**；新加坡 ¥0.00066/秒；限时免费 36,000 秒（10 小时）；RPM 1200 [33] | 协议较标准；无热词是中文听写硬伤 |
| **阿里云百炼 fun-asr-realtime** | run-task / task-started / finish-task；`output.sentence` 含中间/最终文本；稳定别名与快照版并存 [17] | 中文多方言/口音 + 英语 + 日语 | **支持热词**；不支持说话人分离与情感 | 北京 ¥0.00033/秒（第三方适配文档 [17]） | 云档备选；若火山接入受阻再上 |
| **OpenAI 转录 API** | `/v1/audio/transcriptions`（文件，25MB 上限）；Realtime 流式另有端点 | 多语种；中文专项机制未见 | 文件模型支持 prompt 上下文（第三方转述 [34]） | `gpt-transcribe` $0.0045/分钟（$0.27/h，推荐文件模型）；`gpt-live-transcribe` $0.017/分钟（$1.02/h）；`gpt-4o-mini-transcribe` $0.003、`gpt-4o-transcribe` $0.006（**均已弃用，2027-02-26 停用**）[34] | 官方页 2026-12-17 直连被 Cloudflare/403 拦截，以上为多家第三方对官方价目表的同步转引，**标 C/待复核**；只做通用 OpenAI 兼容薄适配，不做中文主推 |
| **腾讯云 / 讯飞** | — | — | — | — | **本轮未调研**，不写无来源结论 |

### 2.4 成本测算

按每天使用 10 分钟（月 5 小时）与每天 1 小时（月 30 小时）粗算云档边际成本（不含模型训练、代理或汇率波动）：

| 档位 | 月 5 小时 | 月 30 小时 | 说明 |
|---|---|---|---|
| 本地 SenseVoice | ¥0 | ¥0 | 成本在磁盘（约 230MB）、内存峰值与首次加载 |
| 火山 2.0 流式 | ¥4.4–5 | ¥24–30（买 30h 资源包 ¥28） | 最便宜档需买 30 万小时资源包，个人按量/30h 包即可 |
| 阿里 qwen3 realtime | ¥5.9 | ¥35.6 | 按 ¥0.00033/秒折算 |
| OpenAI gpt-transcribe（文件） | $1.35（约 5 小时×$0.27） | $8.1 | 仅停止后上传整段，不是边说边出 |
| OpenAI gpt-live-transcribe（实时） | $5.1 | $30.6 | 第三方转引价，待复核 |

结论：个人日常使用云档月成本约 ¥5–36，不是决策瓶颈；**决策点是隐私与体验**（云档能否换方言/热词/更低内存），不是钱。

---

## 3. 中文能力验收口径（供 Phase 0 与上线验收共用）

- **测试集**：200–300 条短句（每条 2–15 秒），优先用系统 TTS 生成合成音频（可控、无隐私问题）＋少量自录并获同意的样本；**禁止把个人录音提交进仓库**。分类：
  1. 日常中文口语（含「嗯/啊/就是/那个」重复与自我纠正）；
  2. 中英混说（如「把 wmessage 的 PR review 一下，顺便 check 下 CI」）；
  3. ITN：年份/日期/时刻/金额/百分比/小数/手机号/单位（km、GB、℃）；
  4. 专有名词与人名（公司名、产品名、英文缩写）；
  5. 方言口音（四川/粤语/上海话等；仅云档或特定语言档参考）；
  6. 噪声/远场（清、10/5dB 白噪、键盘声）；
  7. 长句与连续说话（15–60 秒、无停顿）；
  8. 负例：静音、纯噪声、极短语气词。
- **指标**：中文 CER（归一化：繁转简、去标点空白、数字统一写法）、中英混说英文词召回、ITN 准确率、标点位置 F1、热词替换召回率、首字延迟 P50/P95、定稿延迟（松手→最终文本）P50/P95、峰值内存、单核 CPU 占用、是否发生任何外联（本地档）。
- **建议验收阈值**（spike 后按实测收紧/放宽，写进方案）：本地 P50 首字 ≤1.5s、定稿 ≤700ms（≤5s 语音）；本地档零出站连接；CER 不劣于同模型参考实现（sherpa-onnx 官方示例）1 个百分点；热词替换 100% 命中；取消/空语音零改动输入框。

---

## 4. 结论与推荐

| 维度 | 推荐 | 理由 |
|---|---|---|
| 默认引擎 | **本地 SenseVoice-Small ONNX int8，复用 `ort`** | 隐私与 OCR 红线一致、零月费、CPU 可跑、中英粤覆盖 |
| 备选引擎 | 云端可选档首选**火山 2.0 流式**；其次阿里 `fun-asr-realtime` | 中文方言/热词/上下文能力最全，按量成本低 |
| 交互 | 输入框底栏麦克风按钮（点击开始/停止、Esc 取消）＋ Phase 3 可配置全局按住说话热键；**不自动发送** | 对齐飞书/微信/豆包/ChatGPT 共识，避免长按疲劳 |
| 中文处理 | 默认原文可编辑；`with_itn` 实测决定标点/ITN；替换词典兜底热词；自动整理默认关（规则或当前 LLM 仅处理文本） | 可预测、可控、不静默上传音频 |
| 隐私 | 默认本地、音频不落盘、审计只记元数据；云档须显式确认 + keyring 密钥 + 无自动跨厂商回退 | 延续 `ocr.rs` 红线，吸取 ChatGPT 音频留存与 Claude 无中文的教训 |
| 平台 | 维持 macOS 10.15 最低版本；不引入 Swift/`sherpa-onnx` 预编译链（官方明确不支持 MinGW [35]） | 不为系统引擎抬门槛，不破坏 Windows 交叉构建 |

完整落地方案、接口契约、分期与风险见 [VOICE-INPUT-DESIGN-2026-12-17.md](./VOICE-INPUT-DESIGN-2026-12-17.md)。

---

## 5. 参考来源

获取日期均为 2026-12-17；标注「转引」表示原始官方页未能直接访问。

1. [A] 飞书帮助中心《在即时消息中使用语音输入》（更新 2026-10-26）：https://www.feishu.cn/hc/zh-CN/articles/360039394633
2. [C] 微信 PC 4.1.8 语音输入（转述「微信派」）：https://www.callmysoft.com/support/7841.html 、https://m.toutiao.com/article/7618899189312832009
3. [C] 微信输入法 3.0 语音输入实测（腾讯新闻 2025-12-16）：https://news.qq.com/rain/a/20251216A07HNA00
4. [C] 豆包输入法（百度百科词条 / 产品资讯，含 Windows 0.9.0 2026-09-08）：https://baike.baidu.com/item/豆包输入法/67023444 、https://aiproducthub.cn/launch/p/41338.html
5. [A] OpenAI 帮助中心《语音听写 - 常见问题》：https://help.openai.com/zh-hans-cn/articles/12168547-voice-dictation-faq
6. [A] Claude 帮助中心《在 Claude 移动应用中使用听写功能》：https://support.claude.com/zh-CN/articles/10065434 ；《使用语音模式》：https://support.anthropic.com/zh-CN/articles/11101966-claude
7. [C] Claude Code `/voice` 第三方核对（claude-wiki / agensi 检索摘要，2026-11-21；原站 changelog 未直接核实）：v2.1.69+，按住 Space 说话，音频流到 Anthropic 服务器
8. [C] Wispr Flow 对比与定价（第三方）：https://freeflow.audio/vs/wispr-flow 、https://www.opensoftware.co/blog/superwhisper-vs-wispr-flow
9. [A] Superwhisper 官方文档与定价：https://superwhisper.com/docs 、https://superwhisper.com/docs/get-started/sw-pro
10. [C] Superwhisper 默认云模型/本地切换第三方说明：https://justscribe.quassum.com/articles/wispr-flow-vs-superwhisper
11. [C] FreeFlow 对比页（2026-12-06 核对）：https://freeflow.audio/vs/wispr-flow
12. [A] Microsoft Support《Use voice typing to talk instead of type on your PC》：https://support.microsoft.com/zh-cn/accessibility/windows/use-voice-typing-to-talk-instead-of-type-on-your-pc
13. [A] Apple Developer《SpeechAnalyzer》《SpeechTranscriber》《AssetInventory》：https://developer.apple.com/documentation/Speech/SpeechAnalyzer
14. [C] whispernotes.app《Apple Speech vs Whisper》FLEURS 第三方基准：https://whispernotes.app/zh/blog/apple-speech-vs-whisper
15. [C] 钉钉语音转文字第三方教程：https://m.17golang.com/article/542669.html 、https://jiuaidu.com/cd/3668516.html
16. [A] 火山引擎《热词与上下文》：https://docs.volcengine.com/docs/doubao-voice/hotwords-and-context
17. [B/C] 火山引擎/豆包流式语音识别 2.0 接入必读与 API：https://docs.volcengine.com/docs/doubao-voice/access-must-read-1-1 、https://docs.volcengine.com/docs/6561/1354869 ；阿里百炼 `qwen3-asr-flash-realtime`：https://docs.bailian.console.aliyun.com/en/model-studio/qwen3-asr-flash-realtime ；`fun-asr-realtime` 适配说明为第三方 SDK 文档（2026-08/09 核对，标 C）
18. [C] iml-markdown-editor 转录 spike（2026-09-20，M4/24GB）：https://github.com/imoling/iml-markdown-editor/blob/main/docs/transcription-spike.md
19. [A] 火山引擎流式语音识别 API 文档（`bigmodel_async` / `bigmodel_nostream`、参数与鉴权）：https://docs.volcengine.com/docs/6561/1354869
20. [C] 独立中文 ASR 评测（williamliu.ai，2026-10，136 段 TTS 片段）：https://www.williamliu.ai/zh/blog/mandarin-asr-eleven-models/
21. [C] SenseVoice vs Whisper 小样本实测：https://fluxbbs.com/sensevoice-vs-whisper-chinese-asr-benchmark-2026
22. [C] SenseVoice ONNX 实测（第三方，10s 音频约 70ms）：https://openrokid.csdn.net/6a96ad3fcfaaf25b1f4b71c1.html
23. [B/C] sherpa-onnx issue #4056（int8 239MB 约 570–730MB RAM）：https://github.com/k2-fsa/sherpa-onnx/issues/4056
24. [B/C] FunASR 仓库与模型许可说明：https://github.com/modelscope/FunASR ；SenseVoiceSmall 权重许可 `funasr-model-license-1.1` 与署名要求（第三方镜像 README 引上游 LICENSE）：https://huggingface.co/DictionLabs/sensevoice-small-coreml
25. [B] Qwen3-ASR 模型卡（Apache-2.0、52 语言与方言、Fleurs 指标、流式 vLLM）：https://huggingface.co/Qwen/Qwen3-ASR-1.7B 、https://github.com/QwenLM/Qwen3-ASR （GitHub 直连超时，经镜像/检索快照核对）
26. [C] Qwen3-ASR 硬件与部署条件第三方页：https://doesitrun.ai/models/qwen3-asr-1.7b 、https://cyberax.com/ai-playbook/models/qwen3-asr
27. [B] FireRedASR2S 模型页与 README（Apache-2.0，指标为厂商自报）：https://www.modelscope.cn/models/FireRedTeam/FireRedASR2-AED 、https://huggingface.co/vllm/FireRedASR2-LLM-vllm/raw/main/README.md
28. [C] Klinote 本地临床听写工程记录（Rust 引擎，含 macOS SpeechTranscriber / whisper.cpp 对照与踩坑）：https://github.com/amitashwinibhagat/Klinote/blob/main/docs/engineering/ASR.md
29. [B] `speech-rs`（Rust 绑定 Apple Speech/SpeechAnalyzer，macOS 26 API 需 macOS 26 SDK）：https://github.com/doom-fish/speech-rs
30. [B/C] SenseVoice ONNX 模型卡/导出说明与候选文件指纹：https://huggingface.co/adolon-ai/sensevoice-asr 、https://huggingface.co/praxis-app/praxis-models （另见 QuickerHub 的 pinned hash 清单；SHA 需 Phase 0 对照 k2-fsa 上游 release 复核）
31. [B] Silero VAD ONNX 模型卡（MIT，16k/512 样本，SHA-256 给出）：https://huggingface.co/anira-project/silero-vad
32. [B] 火山引擎语音识别资源包与模型页：https://docs.volcengine.com/docs/6561/1359370 、https://www.volcengine.com/
33. [B] 阿里云百炼 `qwen3-asr-flash-realtime` 文档与价格：https://docs.bailian.console.aliyun.com/en/model-studio/qwen3-asr-flash-realtime
34. [C] OpenAI 转录定价第三方转引（均称核对官方价目表，2026-12-07/10）：https://transcribe.so/blog/whisper-api-pricing-2026 、https://perkstack.co/blog/cheapest-gpt-transcribe-api 、https://aiwiki.ai/wiki/gpt_transcribe/edit?section=pricing （官方 `platform.openai.com`/`developers.openai.com` 2026-12-17 直连返回 Cloudflare 拦截/403）
35. [A] sherpa-onnx 官方 Windows 安装文档（「MinGW is not supported and will not work with sherpa-onnx」，要求 VS 2022+）：https://k2-fsa.github.io/sherpa/onnx/install/windows.html ；Windows x64 预编译库列表：https://k2-fsa.github.io/sherpa/onnx/install/windows/generated/download/windows_x64.html
36. [C] Apple SpeechTranscriber 语种/端侧行为第三方整理与运行期查询：https://noteymeet.com/guides/apple-speechanalyzer-macos-26 、https://noteymeet.com/guides/transcription-languages-mac 、https://github.com/bitwize-ai/Logue/issues/41 （在 macOS 26.5.2 查询 `SpeechTranscriber.supportedLocales` 得 30 locales / 10 语言；调用方需先指定 locale）
