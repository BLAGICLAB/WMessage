/** 设置页的「vendors」逻辑块（从 SettingsPage 主组件搬出）。
 *
 *  模型库与厂商页：供应商元数据同步、厂商增删改、模型条目维护、
 *  配置保存。内部按子域拆为 useMetaLibrarySync（模型库同步/查询）与
 *  useVendorEditing（当前厂商编辑/增删与连接测试）；本文件保留编排、
 *  派生值、saveConfig 并组合返回值（对外键集合不变）。
 */
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { emit } from "@tauri-apps/api/event";
import { Check } from "lucide-react";
import { handleCommandError, formatCommandError } from "../../lib/errorHandler";
import { MAX_ARCHIVE_DAYS } from "../../lib/archiveRule";
import { PROVIDER_PRESETS } from "./constants";
import { ModelEntry, SectionKey } from "./types";
import type { ConfirmOptions } from "../../lib/useConfirm";
import type { Dispatch, SetStateAction } from "react";
import type { SettingsConfig } from "./types";
import { useMetaLibrarySync } from "./useMetaLibrarySync";
import { useVendorEditing } from "./useVendorEditing";

export type SettingsVendorsParams = {
  braveKeyInput: string;
  config: SettingsConfig;
  configBusy: boolean;
  configSaved: boolean;
  confirm: (messageOrOptions: string | ConfirmOptions) => Promise<boolean>;
  deepseekKeyInput: string;
  /** 首屏激活的分类（深链入口）；惰性挂载集合须把它算进「已挂载」 */
  initialSection?: SectionKey;
  loadConfig: () => Promise<void>;
  loadParamViews: () => Promise<void>;
  paramNumber: (key: string, raw: string) => number | null;
  setActiveSection: Dispatch<SetStateAction<SectionKey>>;
  setBotError: Dispatch<SetStateAction<string>>;
  setBraveKeyInput: Dispatch<SetStateAction<string>>;
  setConfig: Dispatch<SetStateAction<SettingsConfig>>;
  setConfigBusy: Dispatch<SetStateAction<boolean>>;
  setConfigSaved: Dispatch<SetStateAction<boolean>>;
  setDeepseekKeyInput: Dispatch<SetStateAction<string>>;
  setTavilyKeyInput: Dispatch<SetStateAction<string>>;
  tavilyKeyInput: string;
};

export function useSettingsVendors(params: SettingsVendorsParams) {
  const {
    braveKeyInput,
    config,
    configBusy,
    configSaved,
    confirm,
    deepseekKeyInput,
    initialSection,
    loadConfig,
    loadParamViews,
    paramNumber,
    setActiveSection,
    setBotError,
    setBraveKeyInput,
    setConfig,
    setConfigBusy,
    setConfigSaved,
    setDeepseekKeyInput,
    setTavilyKeyInput,
    tavilyKeyInput,
  } = params;

  const [mountedSections, setMountedSections] = useState<
    ReadonlySet<SectionKey>
  >(() => new Set<SectionKey>([initialSection ?? "general"]));
  const openSection = (key: SectionKey) => {
    setActiveSection(key);
    setMountedSections((prev) =>
      prev.has(key) ? prev : new Set(prev).add(key),
    );
  };
  const [showProviderPicker, setShowProviderPicker] = useState(false);
  const [keyInput, setKeyInput] = useState("");
  const [activeVendor, setActiveVendor] = useState<string | null>(null);
  const [showKey, setShowKey] = useState(false);
  const [vendorTestBusy, setVendorTestBusy] = useState(false);
  const [vendorTestOk, setVendorTestOk] = useState<boolean | null>(null);
  const [vendorTestMsg, setVendorTestMsg] = useState("");
  useEffect(() => {
    // oxlint-disable-next-line react/set-state-in-effect
    setKeyInput("");
    // oxlint-disable-next-line react/set-state-in-effect
    setShowKey(false);
    // oxlint-disable-next-line react/set-state-in-effect
    setVendorTestOk(null);
    // oxlint-disable-next-line react/set-state-in-effect
    setVendorTestMsg("");
  }, [activeVendor]);
  const renderSaveButton = (cls: string) => (
    <div className={cls}>
      <button
        aria-label="保存配置"
        className={`btn-sm-action ${
          configBusy ? "nm-inset" : "nm-outset"
        }`}
        onClick={() => saveConfig()}
        disabled={configBusy}
      >
        {configSaved ? (
          <>
            <Check size={12} aria-hidden /> 已保存
          </>
        ) : configBusy ? (
          "保存中…"
        ) : (
          "保存配置"
        )}
      </button>
    </div>
  );
  const saveConfig = async (
    override?: typeof config | ((c: typeof config) => typeof config),
    opts?: {
      skipReload?: boolean;
      /** 显式指定本次要写入的厂商 key（addCustomVendor 用）：saveConfig 的
       *  默认 keyInput/activeVendor 闭包读到的是调用瞬间的旧 state，
       *  同一事件里先 setActiveVendor 再 saveConfig 拿不到新值。
       *  null = 本次明确不写 key（跳过 keyInput 兜底） */
      vendorKey?: { vendor: string; key: string } | null;
    },
  ): Promise<boolean> => {
    if (configBusy) return false;
    const c =
      typeof override === "function" ? override(config) : (override ?? config);
    setConfigBusy(true);
    setBotError("");
    try {
      await invoke("bot_set_config", {
        config: {
          // 新结构——每协议下的大模型列表 + active 模型 id
          // 后端落盘前会从 active 模型派生 base_url/model 回填老字段
          // （bot_model_loop 不感知新结构，沿用 base_url/model/api_provider 三个老字段）
          modelsByProvider: c.modelsByProvider,
          activeModelId: c.activeModelId,
          disabledVendors: c.disabledVendors,
          // 免鉴权厂商名单（本地模型服务）透传
          noAuthVendors: c.noAuthVendors,
          // 已验证厂商名单透传（后端按 key/URL 变化 prune；前端整体替换写必须带上，
          // 否则每次保存配置都把验证状态清成空）
          verifiedVendors: c.verifiedVendors,
          // 字体大小直接透传，后端原样存（None = small 默认）
          uiFontSize: c.uiFontSize,
          bypassLlmOnPreStepHit: c.bypassLlmOnPreStepHit,
          // textarea 一行一个路径；空行/空白剔除；全空 = 后端内置默认白名单
          allowedDirs: c.allowedDirs
            .split("\n")
            .map((s) => s.trim())
            .filter((s) => s.length > 0),
          // 目的地白名单一行一个 host / *.suffix；空数组 = 无白名单（按次授权兜底）
          allowedDomains: c.allowedDomains
            .split("\n")
            .map((s) => s.trim())
            .filter((s) => s.length > 0),
          // 触发词表全量落盘（删词即失效，所以不能省字段——空数组是
          // 「显式关掉这道触发器」的合法取值，必须能写上去）
          guardClaimKeywords: c.guardClaimKeywords
            .split("\n")
            .map((s) => s.trim())
            .filter((s) => s.length > 0),
          // 空串视为未配置（后端 Option 语义）——key 存系统凭据存储，
          // config 对象里的 key 字段固定传 null（后端强制置 None 双保险，不落明文）；
          // 新 key 走顶层 tavilyKey/braveKey 参数（见下方 invoke 调用）
          tavilyKey: null,
          // 开关显式落盘：开 = Tavily，关 = Bing+百度双引擎
          tavilyEnabled: c.tavilyEnabled,
          braveKey: null,
          // 开关显式落盘：开 = Brave，关 = 不走 Brave（与 Tavily 互斥，双开后端报错）
          braveEnabled: c.braveEnabled,
          deepseekKey: null,
          // 开关显式落盘：开 = DeepSeek，关 = 不走 DeepSeek（与 Tavily/Brave 互斥，多开后端报错）
          deepseekEnabled: c.deepseekEnabled,
          // 「DeepSeek 抓取」手动开关：显式落盘（开 = fetch_url 优先走 DeepSeek Fetch）
          deepseekFetchEnabled: c.deepseekFetchEnabled,
          // 空 = 用内置默认；非法输入按未配置处理（后端 resolve_timeout 硬钳到上限）
          pythonTimeoutSecs: paramNumber(
            "tools.python_timeout_secs",
            c.pythonTimeoutSecs,
          ),
          // 任务卡归档天数：空/非法 = null（后端回默认 7）；钳 1..=MAX 与后端一致
          archiveAfterDays: (() => {
            const n = parseInt(c.archiveAfterDays.trim(), 10);
            return Number.isFinite(n) && n > 0
              ? Math.min(MAX_ARCHIVE_DAYS, n)
              : null;
          })(),
          // 授权模式（ask/yolo）
          permMode: c.permMode,
          // API 协议（openai/anthropic）
          apiProvider: c.apiProvider,
          // 规则表透传（空 tool 名/非法 action 由后端 sanitize 清洗）
          toolRules: c.toolRules.length > 0 ? c.toolRules : null,
          // UI 自动化信任应用名单透传（空数组 = 全部应用要确认；后端 sanitize 清洗）
          uiTrustedApps: c.uiTrustedApps,
          // 定时记忆整理：原样透传（后端 serde default 兜底缺字段）
          memoryConsolidation: c.memoryConsolidation,
          //  记忆可控开关：原样透传
          memoryControl: c.memoryControl,
          //  记忆参数：原样透传（手改 bot-config.json 的值不被整体替换写冲掉）
          memoryTuning: c.memoryTuning,
        },
        // 厂商页 key 输入框非空且当前在厂商页 → 按厂商名写入凭据存储；
        // 留空保持该厂商已存 key 不变。apiKey 是旧全局槽位参数，前端已弃用（固定 null）。
        // opts.vendorKey 显式传参优先（addCustomVendor：调用瞬间 state 还没更新）
        apiKey: null,
        vendorKey: opts?.vendorKey ??
          (keyInput.trim() && activeVendor
            ? { vendor: activeVendor, key: keyInput.trim() }
            : null),
        // Tavily/Brave/DeepSeek key 同主 key 模式——非空才覆盖写入系统凭据存储，
        // null = 不动已存 key（开关切换走 toggleTavily/toggleBrave/toggleDeepseek →
        // saveConfig，此时输入框为空 → keyring 不受任何影响）
        tavilyKey: tavilyKeyInput.trim() ? tavilyKeyInput.trim() : null,
        braveKey: braveKeyInput.trim() ? braveKeyInput.trim() : null,
        deepseekKey: deepseekKeyInput.trim() ? deepseekKeyInput.trim() : null,
      });
      setKeyInput("");
      setTavilyKeyInput("");
      setBraveKeyInput("");
      setDeepseekKeyInput("");
      // skipReload=true 用于点档即时落盘场景：末尾 loadConfig 会拿 mock/磁盘上的旧值覆盖刚点的字段
      if (!opts?.skipReload) {
        await loadConfig();
        // 生效值跟着变（写侧钳过的值、刚改的默认值来源）——不重拉的话页面
        // 还会显示保存前的「当前生效」
        await loadParamViews();
      }
      // 广播 bot-config-changed：聊天头部 🧠 模型标签同步刷新
      emit("bot-config-changed", null).catch(() => {});
      setConfigSaved(true);
      setTimeout(() => setConfigSaved(false), 1500);
      return true;
    } catch (e) {
      handleCommandError(e, "bot_set_config", { silent: true });
      setBotError(formatCommandError(e));
      return false;
    } finally {
      setConfigBusy(false);
    }
  };

  const vendorNameOf = (m: ModelEntry, prov: "openai" | "anthropic") =>
    m.vendor ?? (prov === "anthropic" ? "Anthropic 兼容" : "OpenAI 兼容");
  const vendorGroups = (() => {
    const map = new Map<string, { name: string; isActiveVendor: boolean }>();
    (["openai", "anthropic"] as const).forEach((prov) => {
      const list = config.modelsByProvider[prov] ?? [];
      const activeId = config.activeModelId[prov] ?? null;
      list.forEach((m) => {
        const name = vendorNameOf(m, prov);
        const g = map.get(name) ?? { name, isActiveVendor: false };
        if (m.id === activeId && config.apiProvider === prov)
          g.isActiveVendor = true;
        map.set(name, g);
      });
    });
    return [...map.values()].sort((a, b) => a.name.localeCompare(b.name));
  })();
  const needVendorReVerify =
    ((config.modelsByProvider.openai ?? []).some((m) => m.vendor) ||
      (config.modelsByProvider.anthropic ?? []).some((m) => m.vendor)) &&
    config.verifiedVendors.length === 0;
  const vendorOf = (name: string) =>
    vendorGroups.find((v) => v.name === name) ?? null;
  const protocolOfVendorIn = (
    cfg: typeof config,
    name: string,
  ): "openai" | "anthropic" | null => {
    if (
      (cfg.modelsByProvider.openai ?? []).some(
        (m) => vendorNameOf(m, "openai") === name,
      )
    )
      return "openai";
    if (
      (cfg.modelsByProvider.anthropic ?? []).some(
        (m) => vendorNameOf(m, "anthropic") === name,
      )
    )
      return "anthropic";
    return null;
  };
  const activeVendorProtocol: "openai" | "anthropic" =
    activeVendor !== null &&
    protocolOfVendorIn(config, activeVendor) === "anthropic"
      ? "anthropic"
      : "openai";
  const activeVendorEntries =
    activeVendor === null
      ? []
      : (config.modelsByProvider[activeVendorProtocol] ?? []).filter(
          (m) => vendorNameOf(m, activeVendorProtocol) === activeVendor,
        );
  const vendorBaseUrl = activeVendorEntries[0]?.baseUrl ?? "";
  /** 当前查看的厂商是否免鉴权（本地模型服务） */
  const activeVendorNoAuth =
    activeVendor !== null && config.noAuthVendors.includes(activeVendor);
  const vendorEnabled =
    activeVendor !== null && !config.disabledVendors.includes(activeVendor);
  const activeVendorKeyUrl =
    PROVIDER_PRESETS.find((p) => p.name === activeVendor)?.keyUrl ?? null;
  const activeVendorHasKey =
    activeVendor !== null && config.vendorKeys.includes(activeVendor);
  const modelMounted = mountedSections.has("model");

  const meta = useMetaLibrarySync({
    activeVendor,
    activeVendorProtocol,
    config,
    configBusy,
    modelMounted,
    saveConfig,
    setActiveVendor,
    setConfig,
    setShowProviderPicker,
    vendorBaseUrl,
  });
  const editing = useVendorEditing({
    activeVendor,
    activeVendorEntries,
    activeVendorProtocol,
    config,
    configBusy,
    confirm,
    loadConfig,
    metaProviders: meta.metaProviders,
    protocolOfVendorIn,
    saveConfig,
    setActiveVendor,
    setBotError,
    setConfig,
    setShowProviderPicker,
    setVendorTestBusy,
    setVendorTestMsg,
    setVendorTestOk,
    vendorBaseUrl,
    vendorNameOf,
  });

  return {
    activeVendor,
    activeVendorEntries,
    activeVendorHasKey,
    activeVendorKeyUrl,
    activeVendorMeta: meta.activeVendorMeta,
    activeVendorNoAuth,
    activeVendorProtocol,
    addCustomVendor: editing.addCustomVendor,
    addMetaModel: meta.addMetaModel,
    addModelToVendor: editing.addModelToVendor,
    applyMetaProvider: meta.applyMetaProvider,
    applyProviderPreset: meta.applyProviderPreset,
    customVendorBusy: editing.customVendorBusy,
    deleteModel: editing.deleteModel,
    deleteVendor: editing.deleteVendor,
    keyInput,
    makeVendorActive: editing.makeVendorActive,
    metaApplyBusy: meta.metaApplyBusy,
    metaPickerModels: meta.metaPickerModels,
    metaPickerOpen: meta.metaPickerOpen,
    metaProviders: meta.metaProviders,
    metaSearch: meta.metaSearch,
    metaSyncBusy: meta.metaSyncBusy,
    metaSyncMsg: meta.metaSyncMsg,
    mountedSections,
    needVendorReVerify,
    openSection,
    renderSaveButton,
    saveConfig,
    saveVendorPage: editing.saveVendorPage,
    setActiveVendor,
    setKeyInput,
    setMetaPickerOpen: meta.setMetaPickerOpen,
    setMetaSearch: meta.setMetaSearch,
    setShowKey,
    setShowProviderPicker,
    setVendorBaseUrl: editing.setVendorBaseUrl,
    setVendorProtocol: editing.setVendorProtocol,
    showKey,
    showProviderPicker,
    syncMetaLibrary: meta.syncMetaLibrary,
    toggleMetaPicker: meta.toggleMetaPicker,
    toggleVendorEnabled: editing.toggleVendorEnabled,
    toggleVendorNoAuth: editing.toggleVendorNoAuth,
    updateModel: editing.updateModel,
    vendorBaseUrl,
    vendorEnabled,
    vendorGroups,
    vendorMetaOf: meta.vendorMetaOf,
    vendorOf,
    vendorTestBusy,
    vendorTestMsg,
    vendorTestOk,
  };
}
