/** 设置页「厂商编辑」子域：当前厂商的模型/协议/Base URL 编辑、厂商增删与
 *  激活、免鉴权/启用开关、自定义厂商与保存后连接测试。
 *
 *  从 useSettingsVendors 拆出（对外返回键集合不变），代码与注释逐字搬移。
 */
import { useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { invoke } from "@tauri-apps/api/core";
import { emit } from "@tauri-apps/api/event";
import { handleCommandError, formatCommandError } from "../../lib/errorHandler";
import type { MetaProvider } from "../../lib/modelMeta";
import { ModelEntry, genModelId } from "./types";
import type {
  CustomVendorDraft,
  SaveConfigFn,
  SettingsConfig,
} from "./types";
import { PROVIDER_PRESETS, KNOWN_PROTOCOL_URLS } from "./constants";
import { normalizeVendorName } from "./providerLogoMap";
import type { ConfirmOptions } from "../../lib/useConfirm";

export type VendorEditingParams = {
  activeVendor: string | null;
  activeVendorEntries: ModelEntry[];
  activeVendorProtocol: "openai" | "anthropic";
  config: SettingsConfig;
  configBusy: boolean;
  confirm: (messageOrOptions: string | ConfirmOptions) => Promise<boolean>;
  loadConfig: () => Promise<void>;
  metaProviders: MetaProvider[] | null;
  protocolOfVendorIn: (
    cfg: SettingsConfig,
    name: string,
  ) => "openai" | "anthropic" | null;
  saveConfig: SaveConfigFn;
  setActiveVendor: Dispatch<SetStateAction<string | null>>;
  setBotError: Dispatch<SetStateAction<string>>;
  setConfig: Dispatch<SetStateAction<SettingsConfig>>;
  setShowProviderPicker: Dispatch<SetStateAction<boolean>>;
  setVendorTestBusy: Dispatch<SetStateAction<boolean>>;
  setVendorTestMsg: Dispatch<SetStateAction<string>>;
  setVendorTestOk: Dispatch<SetStateAction<boolean | null>>;
  vendorBaseUrl: string;
  vendorNameOf: (m: ModelEntry, prov: "openai" | "anthropic") => string;
};

export function useVendorEditing(params: VendorEditingParams) {
  const {
    activeVendor,
    activeVendorEntries,
    activeVendorProtocol,
    config,
    configBusy,
    confirm,
    loadConfig,
    metaProviders,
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
  } = params;

  const saveVendorPage = async () => {
    if (!(await saveConfig())) return;
    if (!activeVendor || !activeVendorEntries.some((m) => m.enabled !== false))
      return;
    setVendorTestBusy(true);
    setVendorTestOk(null);
    setVendorTestMsg("");
    try {
      const r = await invoke<{ ok: boolean; status?: number; error?: string }>(
        "bot_test_connection",
        {
          baseUrl: vendorBaseUrl,
          apiFormat: activeVendorProtocol,
          vendor: activeVendor,
        },
      );
      const ok = r?.ok === true;
      setVendorTestOk(ok);
      setVendorTestMsg(
        ok
          ? "连接测试通过 ✓"
          : `连接测试失败：${r?.error ?? (r?.status ? `HTTP ${r.status}` : "未知错误")}`,
      );
    } catch (e) {
      setVendorTestOk(false);
      setVendorTestMsg(`连接测试失败：${formatCommandError(e)}`);
    } finally {
      setVendorTestBusy(false);
    }
    await loadConfig();
    emit("bot-config-changed", null).catch(() => {});
  };
  const updateModel = (id: string, patch: Partial<ModelEntry>) => {
    setConfig((c) => {
      const prov = (["openai", "anthropic"] as const).find((p) =>
        (c.modelsByProvider[p] ?? []).some((m) => m.id === id),
      );
      if (!prov) return c;
      const list = (c.modelsByProvider[prov] ?? []).map((m) =>
        m.id === id ? { ...m, ...patch } : m,
      );
      return {
        ...c,
        modelsByProvider: {
          ...c.modelsByProvider,
          [prov]: list,
        },
      };
    });
  };
  const deleteModel = async (id: string) => {
    const prov = (["openai", "anthropic"] as const).find((p) =>
      (config.modelsByProvider[p] ?? []).some((m) => m.id === id),
    );
    if (!prov) return;
    if (!(await confirm("删除该模型？删除后立即生效。"))) return;
    const list = (config.modelsByProvider[prov] ?? []).filter(
      (m) => m.id !== id,
    );
    let nextActive = config.activeModelId[prov] ?? null;
    if (nextActive === id) {
      nextActive = list[0]?.id ?? null;
    }
    const next = {
      ...config,
      modelsByProvider: { ...config.modelsByProvider, [prov]: list },
      activeModelId: { ...config.activeModelId, [prov]: nextActive },
    };
    setConfig(next);
    // skipReload：本地 state 已是删除后最新（loadConfig 会拿盘上旧值把模型复活）
    await saveConfig(next, { skipReload: true });
  };
  const setVendorBaseUrl = (url: string) => {
    setConfig((c) => {
      const rewrite = (list: ModelEntry[], prov: "openai" | "anthropic") =>
        list.map((m) =>
          vendorNameOf(m, prov) === activeVendor ? { ...m, baseUrl: url } : m,
        );
      return {
        ...c,
        modelsByProvider: {
          openai: rewrite(c.modelsByProvider.openai ?? [], "openai"),
          anthropic: rewrite(c.modelsByProvider.anthropic ?? [], "anthropic"),
        },
      };
    });
  };
  const [vendorUrlMem, setVendorUrlMem] = useState<
    Record<string, Partial<Record<"openai" | "anthropic", string>>>
  >({});
  const seedVendorUrl = (
    vendor: string,
    prov: "openai" | "anthropic",
  ): string | null => {
    const norm = normalizeVendorName(vendor);
    const known = KNOWN_PROTOCOL_URLS[norm]?.[prov];
    if (known) return known;
    const preset = PROVIDER_PRESETS.find(
      (p) => normalizeVendorName(p.name) === norm,
    );
    if (preset?.protocol === prov) return preset.baseUrl;
    const meta = metaProviders?.find(
      (p) =>
        p.provider_key === norm ||
        normalizeVendorName(p.provider_name) === norm,
    );
    if (meta?.default_base_url) {
      const metaIsAnthropic =
        meta.provider_key === "anthropic" ||
        meta.default_base_url.includes("anthropic");
      if (metaIsAnthropic === (prov === "anthropic"))
        return meta.default_base_url;
    }
    return null;
  };
  const setVendorProtocol = (prov: "openai" | "anthropic") => {
    if (!activeVendor) return;
    const from = protocolOfVendorIn(config, activeVendor);
    if (from === null || from === prov) return;
    const vendor = activeVendor;
    const curUrl = vendorBaseUrl;
    if (curUrl) {
      setVendorUrlMem((m) => ({
        ...m,
        [vendor]: { ...m[vendor], [from]: curUrl },
      }));
    }
    const targetUrl =
      vendorUrlMem[vendor]?.[prov] || seedVendorUrl(vendor, prov);
    setConfig((c) => {
      const fromList = c.modelsByProvider[from] ?? [];
      const toList = c.modelsByProvider[prov] ?? [];
      const moving = fromList
        .filter((m) => vendorNameOf(m, from) === vendor)
        // 有目标协议的 URL 数据才改写；没有则保持用户现值
        .map((m) => (targetUrl ? { ...m, baseUrl: targetUrl } : m));
      const stay = fromList.filter((m) => vendorNameOf(m, from) !== vendor);
      const curActive = c.activeModelId[from];
      return {
        ...c,
        modelsByProvider: {
          openai: prov === "openai" ? [...toList, ...moving] : stay,
          anthropic: prov === "anthropic" ? [...toList, ...moving] : stay,
        },
        activeModelId: {
          openai: prov === "openai" ? curActive : null,
          anthropic: prov === "anthropic" ? curActive : null,
        },
      };
    });
  };
  const addModelToVendor = () => {
    setConfig((c) => {
      if (!activeVendor) return c;
      const from = protocolOfVendorIn(c, activeVendor) ?? "openai";
      const list = c.modelsByProvider[from] ?? [];
      const hadModels = list.some(
        (m) => vendorNameOf(m, from) === activeVendor,
      );
      const baseUrl =
        (list.find((m) => vendorNameOf(m, from) === activeVendor) ?? {})
          .baseUrl ?? "";
      const entry: ModelEntry = {
        id: genModelId(),
        label: "",
        baseUrl,
        model: "",
        vendor: activeVendor,
      };
      return {
        ...c,
        modelsByProvider: { ...c.modelsByProvider, [from]: [...list, entry] },
        activeModelId:
          hadModels || c.activeModelId[from]
            ? c.activeModelId
            : { ...c.activeModelId, [from]: entry.id },
      };
    });
  };
  const deleteVendor = async (name: string) => {
    const drop = (list: ModelEntry[], prov: "openai" | "anthropic") =>
      list.filter((m) => vendorNameOf(m, prov) !== name);
    const openai = drop(config.modelsByProvider.openai ?? [], "openai");
    const anthropic = drop(
      config.modelsByProvider.anthropic ?? [],
      "anthropic",
    );
    const fix = (prov: "openai" | "anthropic", list: ModelEntry[]) => {
      const cur = config.activeModelId[prov] ?? null;
      if (cur === null) return null;
      return list.some((m) => m.id === cur) ? cur : (list[0]?.id ?? null);
    };
    const next = {
      ...config,
      modelsByProvider: { openai, anthropic },
      disabledVendors: config.disabledVendors.filter((v) => v !== name),
      // 免鉴权名单同步清理：厂商删了名单条目留着是死数据
      noAuthVendors: config.noAuthVendors.filter((v) => v !== name),
      activeModelId: {
        openai: fix("openai", openai),
        anthropic: fix("anthropic", anthropic),
      },
    };
    setConfig(next);
    // skipReload：本地 state 已是删除后最新（loadConfig 会拿盘上旧值把厂商复活）
    await saveConfig(next, { skipReload: true });
    setActiveVendor((cur) => (cur === name ? null : cur));
  };
  const makeVendorActive = () => {
    if (!activeVendor) return;
    if (!config.verifiedVendors.includes(activeVendor)) return;
    setConfig((c) => {
      if (!activeVendor) return c;
      const from = protocolOfVendorIn(c, activeVendor);
      if (from === null) return c;
      const mine = (c.modelsByProvider[from] ?? []).filter(
        (m) => vendorNameOf(m, from) === activeVendor,
      );
      if (!mine.length) return c;
      const cur = c.activeModelId[from] ?? null;
      const target = mine.some((m) => m.id === cur) ? cur : mine[0].id;
      return {
        ...c,
        apiProvider: from,
        activeModelId: { ...c.activeModelId, [from]: target },
      };
    });
  };
  /** 免鉴权开关（厂商详情页）：开 = 进名单（请求不带鉴权头、探活匿名转正）；
   *  关 = 出名单（恢复 key 输入框与「匿名 2xx 不转正」的严格探活） */
  const toggleVendorNoAuth = async (next: boolean) => {
    if (!activeVendor || configBusy) return;
    const noAuthVendors = next
      ? config.noAuthVendors.includes(activeVendor)
        ? config.noAuthVendors
        : [...config.noAuthVendors, activeVendor]
      : config.noAuthVendors.filter((v) => v !== activeVendor);
    const nextCfg = { ...config, noAuthVendors };
    setConfig(nextCfg);
    await saveConfig(nextCfg, { skipReload: true });
    await loadConfig();
    emit("bot-config-changed", null).catch(() => {});
  };
  /** 「自定义厂商」表单提交：自拟名称 + Base URL + 首个模型名，key 可空。
   *  落位与 applyVendorModels 同语义（同协议替换同名厂商旧条目），落盘后
   *  直接对该厂商跑一次连接测试——免鉴权厂商匿名 2xx 即转正，一次到位。 */
  const [customVendorBusy, setCustomVendorBusy] = useState(false);
  const addCustomVendor = async (draft: CustomVendorDraft) => {
    if (customVendorBusy) return;
    const name = draft.name.trim();
    const baseUrl = draft.baseUrl.trim();
    const model = draft.model.trim();
    if (!name || !baseUrl || !model) return;
    setCustomVendorBusy(true);
    setBotError("");
    try {
      const norm = normalizeVendorName(name);
      const proto = draft.protocol;
      const list = config.modelsByProvider[proto] ?? [];
      // 与 applyVendorModels 同口径：同协议下同名（归一化）厂商旧条目整体替换
      const kept = list.filter(
        (m) => normalizeVendorName(m.vendor ?? `__legacy__${proto}`) !== norm,
      );
      const existingName =
        list.find(
          (m) =>
            normalizeVendorName(m.vendor ?? `__legacy__${proto}`) === norm,
        )?.vendor ?? name;
      const entry: ModelEntry = {
        id: genModelId(),
        label: model,
        baseUrl,
        model,
        vendor: existingName,
        enabled: true,
      };
      const curActiveId = config.activeModelId[proto] ?? null;
      const activeIsMine =
        config.apiProvider === proto &&
        curActiveId !== null &&
        list.some(
          (m) =>
            m.id === curActiveId &&
            normalizeVendorName(m.vendor ?? `__legacy__${proto}`) === norm,
        );
      const nothingActive =
        !(config.activeModelId.openai ?? null) &&
        !(config.activeModelId.anthropic ?? null);
      const takeActive = activeIsMine || nothingActive;
      const noAuthVendors = draft.noAuth
        ? config.noAuthVendors.includes(existingName)
          ? config.noAuthVendors
          : [...config.noAuthVendors, existingName]
        : config.noAuthVendors.filter((v) => v !== existingName);
      const next = {
        ...config,
        apiProvider: takeActive ? proto : config.apiProvider,
        noAuthVendors,
        modelsByProvider: {
          ...config.modelsByProvider,
          [proto]: [...kept, entry],
        },
        activeModelId: takeActive
          ? { ...config.activeModelId, [proto]: entry.id }
          : config.activeModelId,
      };
      setConfig(next);
      // key 与名单同一次落盘（显式 vendorKey，不依赖 state 时序）；免鉴权时
      // 后端会把写入 key 的厂商移出名单（互斥），这里名单已经不带它
      const saved = await saveConfig(next, {
        skipReload: true,
        vendorKey:
          draft.key.trim() && !draft.noAuth
            ? { vendor: existingName, key: draft.key.trim() }
            : null,
      });
      if (!saved) return;
      setShowProviderPicker(false);
      setActiveVendor(existingName);
      // 保存成功即探活：通过 → 绿点 + 进聊天下拉；失败如实显示在厂商页
      try {
        await invoke("bot_test_connection", {
          baseUrl,
          apiFormat: proto,
          vendor: existingName,
        });
      } catch (e) {
        handleCommandError(e, "bot_test_connection", { silent: true });
      }
      await loadConfig();
      emit("bot-config-changed", null).catch(() => {});
    } finally {
      setCustomVendorBusy(false);
    }
  };
  const toggleVendorEnabled = async (next: boolean) => {
    if (!activeVendor || configBusy) return;
    const cur = config.disabledVendors;
    const disabledVendors = next
      ? cur.filter((v) => v !== activeVendor)
      : [...cur.filter((v) => v !== activeVendor), activeVendor];
    const nextCfg = { ...config, disabledVendors };
    setConfig(nextCfg);
    await saveConfig(nextCfg, { skipReload: true });
  };

  return {
    addCustomVendor,
    addModelToVendor,
    customVendorBusy,
    deleteModel,
    deleteVendor,
    makeVendorActive,
    saveVendorPage,
    setVendorBaseUrl,
    setVendorProtocol,
    toggleVendorEnabled,
    toggleVendorNoAuth,
    updateModel,
  };
}
