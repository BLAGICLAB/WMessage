/** 设置页「模型库同步」子域：models.dev 同步状态/搜索、应用厂商预设与模型、
 *  厂商元数据查询与模型选择器。
 *
 *  从 useSettingsVendors 拆出（对外返回键集合不变），代码与注释逐字搬移。
 */
import { useEffect, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import {
  fetchProviders,
  fetchModelsByProvider,
  syncModelsDev,
  MetaProvider,
  MetaModel,
} from "../../lib/modelMeta";
import { ModelEntry, genModelId, metaModelToEntry } from "./types";
import type { SaveConfigFn, SettingsConfig } from "./types";
import { PROVIDER_PRESETS, CURATED_PROVIDER_KEYS } from "./constants";
import { normalizeVendorName } from "./providerLogoMap";

const curateProviders = (ps: MetaProvider[]) =>
  ps.filter((p) => CURATED_PROVIDER_KEYS.has(p.provider_key));

export type MetaLibrarySyncParams = {
  activeVendor: string | null;
  activeVendorProtocol: "openai" | "anthropic";
  config: SettingsConfig;
  configBusy: boolean;
  modelMounted: boolean;
  saveConfig: SaveConfigFn;
  setActiveVendor: Dispatch<SetStateAction<string | null>>;
  setConfig: Dispatch<SetStateAction<SettingsConfig>>;
  setShowProviderPicker: Dispatch<SetStateAction<boolean>>;
  vendorBaseUrl: string;
};

export function useMetaLibrarySync(params: MetaLibrarySyncParams) {
  const {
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
  } = params;

  const [metaProviders, setMetaProviders] = useState<MetaProvider[] | null>(
    null,
  );
  const [metaSearch, setMetaSearch] = useState("");
  const [metaSyncBusy, setMetaSyncBusy] = useState(false);
  const [metaSyncMsg, setMetaSyncMsg] = useState("");
  const [metaApplyBusy, setMetaApplyBusy] = useState(false);
  const applyVendorModels = async (
    name: string,
    protocol: "openai" | "anthropic",
    models: ModelEntry[],
  ) => {
    const list = config.modelsByProvider[protocol] ?? [];
    const norm = normalizeVendorName(name);
    // 厂商制语义：同协议下其他厂商条目保留，仅替换同名（归一化后）厂商旧条目（若有）。
    // 无 vendor 的老条目用 __legacy__ 哨兵而非 vendorNameOf 的「兼容」兜底名——
    // 保证永不会被归一化匹配进任何真实厂商（哨兵名不可能出现在条目里）
    const kept = list.filter(
      (m) => normalizeVendorName(m.vendor ?? `__legacy__${protocol}`) !== norm,
    );
    const existingName =
      list.find(
        (m) =>
          normalizeVendorName(m.vendor ?? `__legacy__${protocol}`) === norm,
      )?.vendor ?? name;
    const flagged = models.map((m, i) => ({
      ...m,
      vendor: existingName,
      enabled: i === 0,
    }));
    const curActiveId = config.activeModelId[protocol] ?? null;
    const activeIsMine =
      config.apiProvider === protocol &&
      curActiveId !== null &&
      list.some(
        (m) =>
          m.id === curActiveId &&
          normalizeVendorName(m.vendor ?? `__legacy__${protocol}`) === norm,
      );
    const nothingActive =
      !(config.activeModelId.openai ?? null) &&
      !(config.activeModelId.anthropic ?? null);
    const takeActive = activeIsMine || nothingActive;
    const next = {
      ...config,
      apiProvider: takeActive ? protocol : config.apiProvider,
      modelsByProvider: {
        ...config.modelsByProvider,
        [protocol]: [...kept, ...flagged],
      },
      activeModelId: takeActive
        ? { ...config.activeModelId, [protocol]: flagged[0]?.id ?? null }
        : config.activeModelId,
    };
    setConfig(next);
    // skipReload：本地 state 已是合并后最新（loadConfig 会拿旧 mock/磁盘值覆盖刚点字段）
    await saveConfig(next, { skipReload: true });
    setShowProviderPicker(false);
    setActiveVendor(existingName);
  };
  const applyProviderPreset = async (p: (typeof PROVIDER_PRESETS)[number]) => {
    const models = p.models.map((m) => ({
      id: genModelId(),
      label: m.id,
      model: m.id,
      baseUrl: p.baseUrl,
      vendor: p.name,
      ...(m.contextK != null ? { contextK: m.contextK } : {}),
    }));
    await applyVendorModels(p.name, p.protocol, models);
  };
  const applyMetaProvider = async (p: MetaProvider) => {
    if (metaApplyBusy) return;
    setMetaApplyBusy(true);
    setMetaSyncMsg("");
    try {
      const ms = await fetchModelsByProvider(p.provider_key);
      if (ms === null) {
        // meta 模块中途异常：网格整体降级回内置预设
        setMetaProviders(null);
        return;
      }
      if (ms.length === 0) {
        setMetaSyncMsg(`「${p.provider_name}」在模型库中暂无模型数据`);
        return;
      }
      const baseUrl = p.default_base_url ?? "";
      const protocol: "openai" | "anthropic" =
        p.provider_key === "anthropic" || baseUrl.includes("anthropic")
          ? "anthropic"
          : "openai";
      await applyVendorModels(
        p.provider_name,
        protocol,
        ms.map((m) => metaModelToEntry(m, p.provider_name, baseUrl)),
      );
    } finally {
      setMetaApplyBusy(false);
    }
  };
  const syncMetaLibrary = async () => {
    if (metaSyncBusy) return;
    setMetaSyncBusy(true);
    setMetaSyncMsg("");
    try {
      const r = await syncModelsDev();
      if (r?.ok) {
        setMetaSyncMsg(`已更新：${r.providers} 个厂商 / ${r.models} 个模型`);
        const ps = await fetchProviders();
        if (ps) setMetaProviders(curateProviders(ps));
      } else {
        setMetaSyncMsg(
          r
            ? `更新失败：${r.error ?? "未知错误"}`
            : "更新失败：模型库服务不可用",
        );
        // 失败分支也刷新：后端可能已落随包快照兜底（错误文案会注明），
        // 不刷新的话兜底数据要重开设置页才可见
        const ps = await fetchProviders();
        if (ps) setMetaProviders(curateProviders(ps));
      }
    } finally {
      setMetaSyncBusy(false);
    }
  };
  useEffect(() => {
    if (!modelMounted) return;
    let cancelled = false;
    fetchProviders().then((ps) => {
      if (!cancelled) setMetaProviders(ps ? curateProviders(ps) : ps);
    });
    return () => {
      cancelled = true;
    };
  }, [modelMounted]);
  const vendorMetaOf = (name: string): MetaProvider | null => {
    if (!metaProviders) return null;
    const norm = normalizeVendorName(name);
    return (
      metaProviders.find(
        (p) => p.provider_name === name || p.provider_key === name,
      ) ??
      metaProviders.find(
        (p) => normalizeVendorName(p.provider_name) === norm,
      ) ??
      null
    );
  };
  const activeVendorMeta =
    activeVendor !== null ? vendorMetaOf(activeVendor) : null;
  const [metaPickerOpen, setMetaPickerOpen] = useState(false);
  const [metaPickerModels, setMetaPickerModels] = useState<MetaModel[] | null>(
    null,
  );
  const toggleMetaPicker = async () => {
    if (metaPickerOpen) {
      setMetaPickerOpen(false);
      return;
    }
    setMetaPickerOpen(true);
    if (activeVendorMeta) {
      setMetaPickerModels(
        await fetchModelsByProvider(activeVendorMeta.provider_key),
      );
    }
  };
  const addMetaModel = async (m: MetaModel) => {
    if (!activeVendor || !activeVendorMeta || configBusy) return;
    const proto = activeVendorProtocol;
    const entry: ModelEntry = {
      ...metaModelToEntry(
        m,
        activeVendor,
        vendorBaseUrl || activeVendorMeta.default_base_url || "",
      ),
      enabled: false,
    };
    const list = config.modelsByProvider[proto] ?? [];
    const next = {
      ...config,
      modelsByProvider: {
        ...config.modelsByProvider,
        [proto]: [...list, entry],
      },
    };
    setConfig(next);
    setMetaPickerOpen(false);
    await saveConfig(next, { skipReload: true });
  };

  return {
    activeVendorMeta,
    addMetaModel,
    applyMetaProvider,
    applyProviderPreset,
    metaApplyBusy,
    metaPickerModels,
    metaPickerOpen,
    metaProviders,
    metaSearch,
    metaSyncBusy,
    metaSyncMsg,
    setMetaPickerOpen,
    setMetaSearch,
    syncMetaLibrary,
    toggleMetaPicker,
    vendorMetaOf,
  };
}
