/** 设置页「配置加载/保存」子域：config 表单态与 key 输入态、加载函数与
 *  保存状态。从 useSettingsActions 拆出（对外返回键集合不变），代码逐字搬移。
 */
import { useState } from "react";
import { getBotConfig } from "../../lib/botConfig";
import { handleCommandError } from "../../lib/errorHandler";
import { DEFAULT_ARCHIVE_DAYS } from "../../lib/archiveRule";
import type { ModelsByProvider, ActiveModelId } from "./types";
import { ApiProvider, UiFontSize, AutoExtractMode, isAutoExtractMode } from "./constants";

export function useSettingsConfig() {
  const [config, setConfig] = useState({
    // API 协议：openai=OpenAI 兼容（默认）/ anthropic=Anthropic 兼容
    apiProvider: "openai" as ApiProvider,
    // 每协议下的大模型列表：
    // 双协议各自独立一份 ModelEntry 列表，切换协议时整体切换显示；
    // 初始空 = 老板要求「不设置默认厂商」，用户点「添加大模型」自己加
    modelsByProvider: { openai: [], anthropic: [] } as ModelsByProvider,
    // 每协议当前选中的模型 id：null = 该协议还没选 active
    activeModelId: { openai: null, anthropic: null } as ActiveModelId,
    // 被禁用的厂商名列表：禁用后该厂商模型行变淡、开关禁用，聊天选模型入口过滤
    disabledVendors: [] as string[],
    // 免鉴权厂商名单（本地模型服务）：请求不带鉴权头、探活匿名 2xx 即转正
    noAuthVendors: [] as string[],
    // UI 自动化信任应用名单：名单内应用的窗口操作免确认（默认空 = 全部要确认）
    uiTrustedApps: [] as string[],
    // 连接测试通过的厂商名列表（可用性依据：左栏绿点 + 聊天下拉过滤；
    // key/URL/格式变更由后端置失效）
    verifiedVendors: [] as string[],
    // 界面字体大小：small/standard/large 三档
    // 默认 small（「目前字号为小」）；后端 None 也回退到 small
    uiFontSize: "small" as UiFontSize,
    hasApiKey: false,
    // 已存 API Key 的厂商名列表（后端按配置里的厂商名逐个探测 keyring）：
    // 厂商页按它显示「已存入 ✓」，key 按厂商名分条目存储
    vendorKeys: [] as string[],
    bypassLlmOnPreStepHit: true, // F-1 [P0] pre-step 路由外层是否跳过主 LLM；老配置默认 true
    // 本地文件工具白名单目录（textarea 一行一个；空 = 后端内置默认 桌面/下载/文档+绑定文件夹）
    allowedDirs: "",
    // 目的地白名单（textarea 一行一个 host 或 *.suffix；空 = 无白名单，白名单外按次授权）
    allowedDomains: "",
    // 幻觉守卫「执行类谎报」触发词表（textarea 一行一个；GuardKeywordsPanel 编辑）
    guardClaimKeywords: "",
    // 内置默认词表：只读参照 + 「恢复默认」取值来源（后端 view 带下来）
    guardClaimKeywordsDefault: [] as string[],
    // Tavily 搜索 key 是否已存系统凭据存储（key 本体不回填，
    // 与主 API key 同模式：view 只给 has 标志，输入框独立 state 不回填）
    hasTavilyKey: false,
    // 「Tavily 搜索」开关：开 = web_search 走 Tavily；关 = Bing+百度双引擎
    tavilyEnabled: false,
    // Brave 搜索 key 是否已存系统凭据存储（同 hasTavilyKey）
    hasBraveKey: false,
    // 「Brave 搜索」开关：开 = web_search 走 Brave；三选一互斥，toggle 时自动关余
    braveEnabled: false,
    // DeepSeek 搜索/抓取 key 是否已存系统凭据存储（同 hasTavilyKey；搜索与抓取共用一把）
    hasDeepseekKey: false,
    // 「DeepSeek 搜索」开关：开 = web_search 走 DeepSeek；三选一互斥，toggle 时自动关余
    deepseekEnabled: false,
    // 「DeepSeek 抓取」开关：开 = fetch_url 优先走 DeepSeek Fetch（手动，默认关）
    deepseekFetchEnabled: false,
    // run_python 默认超时秒数（空 = 120s 默认；模型 timeoutSecs 参数优先；硬钳上限见后端参数表）
    pythonTimeoutSecs: "",
    // 任务卡归档天数（数据管理卡）：完成满 N 天自动归档；后端 migration 兜底归档同源
    // 显示为字符串输入；"7" = 默认（后端 None 亦回 7）
    archiveAfterDays: String(DEFAULT_ARCHIVE_DAYS),
    // 授权模式：ask=白名单内静默放行、白名单外弹授权（默认）/ yolo=全放行
    permMode: "ask" as "ask" | "yolo",
    //  per-tool 权限规则表（deny/ask/allow 首中即停；空表 = 无规则）
    toolRules: [] as Array<{ tool: string; action: "allow" | "ask" | "deny" }>,
    // 推理强度后台默认已常量化为 medium（无设置页入口）；聊天输入栏 ⚡ 的按会话覆盖保留——
    // 发送时后端按模型族映射到 reasoning_effort / thinking.budget_tokens
    // 定时记忆整理：开关 + 频率（off/12h/daily/weekly）+ 上次整理时间
    // 后端 None/缺字段 → 默认 { enabled: true, interval: "daily", lastRunAt: null }
    memoryConsolidation: {
      enabled: true,
      interval: "daily",
      lastRunAt: null as number | null,
    },
    //  记忆可控开关：注入总闸 + 模型主动记忆门禁（后端缺字段 = 全开）；
    //  自动记忆抽取档位（后端缺字段/非法值 = off）
    memoryControl: {
      injectionEnabled: true,
      autoWriteEnabled: true,
      autoExtract: "off" as AutoExtractMode,
    },
    //  记忆参数（手改 bot-config.json 生效，本页无 UI）：
    // 原样回传保存，防止设置页整体替换写把手改值冲掉
    memoryTuning: null as Record<string, number> | null,
  });
  const [tavilyKeyInput, setTavilyKeyInput] = useState("");
  const [braveKeyInput, setBraveKeyInput] = useState("");
  const [deepseekKeyInput, setDeepseekKeyInput] = useState("");
  const [configBusy, setConfigBusy] = useState(false);
  const [configSaved, setConfigSaved] = useState(false);
  const [botError, setBotError] = useState("");
  const loadConfig = async () => {
    try {
      const c = await getBotConfig();
      setConfig({
        // 老配置缺字段/非法值 → openai（与后端 ApiProvider::from_cfg 回退一致）
        apiProvider: c.apiProvider === "anthropic" ? "anthropic" : "openai",
        // 老后端版本没返 modelsByProvider → 空列表（无默认厂商）
        modelsByProvider: {
          openai: c.modelsByProvider?.openai ?? [],
          anthropic: c.modelsByProvider?.anthropic ?? [],
        },
        activeModelId: {
          openai: c.activeModelId?.openai ?? null,
          anthropic: c.activeModelId?.anthropic ?? null,
        },
        disabledVendors: c.disabledVendors ?? [],
        // 免鉴权厂商名单（老后端没返 → 空）
        noAuthVendors: c.noAuthVendors ?? [],
        // UI 自动化信任应用名单（老后端没返 → 空）
        uiTrustedApps: c.uiTrustedApps ?? [],
        // 连接测试通过的厂商名单（老后端没返 → 空）
        verifiedVendors: c.verifiedVendors ?? [],
        // 界面字体大小：small/standard/large 三档
        // 默认 small（「目前字号为小」）；后端 None / 非法值（含历史遗留的
        // xlarge）都回退到 small
        uiFontSize:
          c.uiFontSize === "standard" || c.uiFontSize === "large"
            ? c.uiFontSize
            : "small",
        hasApiKey: !!c.hasApiKey,
        // 已存 key 的厂商名列表（老后端没返 → 空）
        vendorKeys: c.vendorKeys ?? [],
        // 老后端版本（没返 bypass 字段）默认 true，避免意外走 LEGACY 路径
        bypassLlmOnPreStepHit: c.bypassLlmOnPreStepHit ?? true,
        allowedDirs: (c.allowedDirs ?? []).join("\n"),
        allowedDomains: (c.allowedDomains ?? []).join("\n"),
        guardClaimKeywords: (c.guardClaimKeywords ?? []).join("\n"),
        guardClaimKeywordsDefault: c.guardClaimDefaultKeywords ?? [],
        // view 只给 has 标志；key 本体不回填（与 hasApiKey/keyInput 同模式）。
        // 开关自动态：老配置没显式开关字段（null/undefined）时按 has 标志显示
        hasTavilyKey: c.hasTavilyKey ?? false,
        tavilyEnabled: c.tavilyEnabled ?? c.hasTavilyKey ?? false,
        hasBraveKey: c.hasBraveKey ?? false,
        braveEnabled: c.braveEnabled ?? c.hasBraveKey ?? false,
        hasDeepseekKey: c.hasDeepseekKey ?? false,
        deepseekEnabled: c.deepseekEnabled ?? c.hasDeepseekKey ?? false,
        // 手动开关：无 key 自动态（None = 关）
        deepseekFetchEnabled: c.deepseekFetchEnabled ?? false,
        pythonTimeoutSecs:
          c.pythonTimeoutSecs != null ? String(c.pythonTimeoutSecs) : "",
        // 归档天数：后端 None / 老版本没返 → 显示默认 7
        archiveAfterDays:
          c.archiveAfterDays != null
            ? String(c.archiveAfterDays)
            : String(DEFAULT_ARCHIVE_DAYS),
        // 老配置缺字段/退役值/非法值 → ask（与后端 PermMode::from_cfg 回退一致）
        permMode: c.permMode === "yolo" ? "yolo" : "ask",
        // 记忆整理：缺字段/老后端 → 默认（启用 + daily）；非法 interval 回退 daily
        memoryConsolidation: {
          enabled: c.memoryConsolidation?.enabled ?? true,
          interval: ["off", "12h", "daily", "weekly"].includes(
            c.memoryConsolidation?.interval ?? "",
          )
            ? (c.memoryConsolidation?.interval as string)
            : "daily",
          lastRunAt: c.memoryConsolidation?.lastRunAt ?? null,
        },
        //  记忆可控开关：缺字段/老后端 → 全开； 抽取档位缺字段/非法 → off
        memoryControl: {
          injectionEnabled: c.memoryControl?.injectionEnabled ?? true,
          autoWriteEnabled: c.memoryControl?.autoWriteEnabled ?? true,
          autoExtract: isAutoExtractMode(c.memoryControl?.autoExtract)
            ? c.memoryControl.autoExtract
            : "off",
        },
        //  记忆参数原样回传
        memoryTuning: c.memoryTuning ?? null,
        // 规则表透传（老后端没返 → 空；非法 action 由后端清洗兜底）
        toolRules: Array.isArray(c.toolRules)
          ? c.toolRules.filter(
              (r): r is { tool: string; action: "allow" | "ask" | "deny" } =>
                typeof r?.tool === "string" &&
                (r.action === "allow" ||
                  r.action === "ask" ||
                  r.action === "deny"),
            )
          : [],
      });
    } catch (e) {
      handleCommandError(e, "bot_get_config", { silent: true });
    }
  };

  return {
    botError,
    braveKeyInput,
    config,
    configBusy,
    configSaved,
    deepseekKeyInput,
    loadConfig,
    setBotError,
    setBraveKeyInput,
    setConfig,
    setConfigBusy,
    setConfigSaved,
    setDeepseekKeyInput,
    setTavilyKeyInput,
    tavilyKeyInput,
  };
}
