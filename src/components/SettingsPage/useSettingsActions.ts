/** 设置页的「actions」逻辑块（从 SettingsPage 主组件搬出）。
 *
 *  机器人 / Python / 本地服务 / 界面开关这一摊：状态、派生值与
 *  读配置的调用。内部按子域拆为 useSettingsConfig（配置加载/保存态）、
 *  useSettingsParamViews（参数视图）、useSettingsToggles（开关与校验）；
 *  本文件保留编排、挂载期初始刷新与对外返回键集合（键名不变）。
 */
import { useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { handleCommandError, formatCommandError } from "../../lib/errorHandler";
import type { ConfirmOptions } from "../../lib/useConfirm";
import { useSettingsConfig } from "./useSettingsConfig";
import { useSettingsParamViews } from "./useSettingsParamViews";
import { useSettingsToggles } from "./useSettingsToggles";

export type SettingsActionsParams = {
  confirm: (messageOrOptions: string | ConfirmOptions) => Promise<boolean>;
};

export function useSettingsActions(params: SettingsActionsParams) {
  const { confirm } = params;

  const configState = useSettingsConfig();
  const paramViews = useSettingsParamViews();
  const toggles = useSettingsToggles({
    confirm,
    pySandboxDesc: paramViews.pySandboxDesc,
    setBotError: configState.setBotError,
  });
  const {
    loadConfig,
  } = configState;
  const {
    loadParamViews,
  } = paramViews;
  const {
    refreshBot,
    refreshPy,
    refreshServices,
    refreshUi,
    refreshVc,
    setAutostartEnabled,
    setAutostartError,
  } = toggles;
  // 挂载期一次性初始化：子 hook 的 refresh/load 函数每次 render 重建，
  // 纳入 deps 会让本 effect 每次渲染重跑（行为变更），故有意保持空依赖。
  useEffect(() => {
    // 挂载期多面板初始刷新（外部数据同步既有模式）：被调函数内部链路含 setState，
    // lint 对 effect 内调用一律按同步路径处理，保既有直写
    // oxlint-disable-next-line react/set-state-in-effect
    refreshBot();
    // oxlint-disable-next-line react/set-state-in-effect
    loadConfig();
    // 参数表（三行只读）的元数据（生效值/默认值/范围）——与 loadConfig 同步拉，
    // 两者都来自后端同一份参数表
    // oxlint-disable-next-line react/set-state-in-effect
    loadParamViews();
    // oxlint-disable-next-line react/set-state-in-effect
    refreshPy();
    // oxlint-disable-next-line react/set-state-in-effect
    refreshServices();
    // oxlint-disable-next-line react/set-state-in-effect
    refreshUi();
    // oxlint-disable-next-line react/set-state-in-effect
    refreshVc();
    // 拉取开机自启动状态
    invoke<boolean>("plugin:autostart|is_enabled")
      .then(setAutostartEnabled)
      .catch((e) => {
        handleCommandError(e, "plugin:autostart|is_enabled", { silent: true });
        setAutostartError(formatCommandError(e));
      });
  }, []);

  return {
    autostartBusy: toggles.autostartBusy,
    autostartEnabled: toggles.autostartEnabled,
    autostartError: toggles.autostartError,
    botBusy: toggles.botBusy,
    botEnabled: toggles.botEnabled,
    botError: configState.botError,
    braveKeyInput: configState.braveKeyInput,
    checkEnv: toggles.checkEnv,
    clearTraces: toggles.clearTraces,
    config: configState.config,
    configBusy: configState.configBusy,
    configSaved: configState.configSaved,
    deepseekKeyInput: configState.deepseekKeyInput,
    deleteNonSelfBusy: toggles.deleteNonSelfBusy,
    deleteNonSelfDone: toggles.deleteNonSelfDone,
    exposeNetAllowed: toggles.exposeNetAllowed,
    exposeNetBusy: toggles.exposeNetBusy,
    extractIntervalText: paramViews.extractIntervalText,
    loadConfig: configState.loadConfig,
    loadParamViews: paramViews.loadParamViews,
    paramNumber: paramViews.paramNumber,
    pyBusy: toggles.pyBusy,
    pyEnabled: toggles.pyEnabled,
    env: toggles.env,
    envBusy: toggles.envBusy,
    envErr: toggles.envErr,
    pyTimeoutView: paramViews.pyTimeoutView,
    runDeleteNonSelf: toggles.runDeleteNonSelf,
    servicesBusy: toggles.servicesBusy,
    servicesEnabled: toggles.servicesEnabled,
    setAutostartBusy: toggles.setAutostartBusy,
    setAutostartEnabled: toggles.setAutostartEnabled,
    setAutostartError: toggles.setAutostartError,
    setBotError: configState.setBotError,
    setBraveKeyInput: configState.setBraveKeyInput,
    setConfig: configState.setConfig,
    setConfigBusy: configState.setConfigBusy,
    setConfigSaved: configState.setConfigSaved,
    setDeepseekKeyInput: configState.setDeepseekKeyInput,
    setTavilyKeyInput: configState.setTavilyKeyInput,
    setTraceRetainDays: toggles.setTraceRetainDays,
    tavilyKeyInput: configState.tavilyKeyInput,
    toggleBot: toggles.toggleBot,
    toggleExposeNet: toggles.toggleExposeNet,
    togglePy: toggles.togglePy,
    toggleServices: toggles.toggleServices,
    toggleUi: toggles.toggleUi,
    toggleVc: toggles.toggleVc,
    traceClearBusy: toggles.traceClearBusy,
    traceClearMsg: toggles.traceClearMsg,
    traceRetainDays: toggles.traceRetainDays,
    traceRetentionDays: paramViews.traceRetentionDays,
    traceRetentionTitle: paramViews.traceRetentionTitle,
    uiBusy: toggles.uiBusy,
    uiEnabled: toggles.uiEnabled,
    vcBusy: toggles.vcBusy,
    vcEnabled: toggles.vcEnabled,
  };
}
