/** 设置页「开关与校验」子域：机器人 / Python / 本地服务 / 界面开关、
 *  环境检查、开机自启动态、执行痕迹清理与非本人任务卡删除。
 *  从 useSettingsActions 拆出（对外返回键集合不变），代码与注释逐字搬移。
 */
import { useEffect, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { invoke } from "@tauri-apps/api/core";
import { emit } from "@tauri-apps/api/event";
import { handleCommandError, formatCommandError } from "../../lib/errorHandler";
import type { EnvCheck } from "./types";
import type { ConfirmOptions } from "../../lib/useConfirm";

export type SettingsTogglesParams = {
  confirm: (messageOrOptions: string | ConfirmOptions) => Promise<boolean>;
  pySandboxDesc: string;
  setBotError: Dispatch<SetStateAction<string>>;
};

export function useSettingsToggles(params: SettingsTogglesParams) {
  const { confirm, pySandboxDesc, setBotError } = params;

  const [botEnabled, setBotEnabled] = useState(false);
  const [botBusy, setBotBusy] = useState(false);
  const [autostartEnabled, setAutostartEnabled] = useState(false);
  const [autostartBusy, setAutostartBusy] = useState(false);
  const [autostartError, setAutostartError] = useState("");
  const [traceRetainDays, setTraceRetainDays] = useState("");
  const [traceClearBusy, setTraceClearBusy] = useState(false);
  const [traceClearMsg, setTraceClearMsg] = useState("");
  const clearTraces = async () => {
    if (traceClearBusy) return;
    setTraceClearBusy(true);
    setTraceClearMsg("");
    try {
      const days = parseInt(traceRetainDays, 10);
      const removed = await invoke<number>("trace_clear_before", {
        days: Number.isFinite(days) && days > 0 ? days : null,
      });
      setTraceClearMsg(
        removed > 0 ? `已清理 ${removed} 条执行痕迹` : "没有需要清理的痕迹",
      );
    } catch (e) {
      handleCommandError(e, "清理执行痕迹", { silent: true });
      setTraceClearMsg(formatCommandError(e));
    } finally {
      setTraceClearBusy(false);
    }
  };
  const [deleteNonSelfBusy, setDeleteNonSelfBusy] = useState(false);
  const [deleteNonSelfDone, setDeleteNonSelfDone] = useState<string | null>(
    null,
  );
  const deleteNonSelfTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(
    () => () => {
      if (deleteNonSelfTimer.current) clearTimeout(deleteNonSelfTimer.current);
    },
    [],
  );
  const runDeleteNonSelf = async () => {
    if (deleteNonSelfBusy) return;
    setDeleteNonSelfBusy(true);
    try {
      const n = await invoke<number>("tasks_delete_non_self");
      setDeleteNonSelfDone(n > 0 ? `已删 ${n} 张` : "无此类卡");
      if (deleteNonSelfTimer.current) clearTimeout(deleteNonSelfTimer.current);
      deleteNonSelfTimer.current = setTimeout(
        () => setDeleteNonSelfDone(null),
        2500,
      );
    } catch (e) {
      handleCommandError(e, "删除非本人任务卡");
      setDeleteNonSelfBusy(false);
      return;
    }
    setDeleteNonSelfBusy(false);
  };
  const [pyEnabled, setPyEnabled] = useState(false);
  const [pyBusy, setPyBusy] = useState(false);
  const [servicesEnabled, setServicesEnabled] = useState(false);
  const [servicesBusy, setServicesBusy] = useState(false);
  const [exposeNetAllowed, setExposeNetAllowed] = useState(false);
  const [exposeNetBusy, setExposeNetBusy] = useState(false);
  const [uiEnabled, setUiEnabled] = useState(false);
  const [vcEnabled, setVcEnabled] = useState(false);
  const [vcBusy, setVcBusy] = useState(false);
  const [uiBusy, setUiBusy] = useState(false);
  const [env, setEnv] = useState<EnvCheck | null>(null);
  const [envBusy, setEnvBusy] = useState(false);
  const [envErr, setEnvErr] = useState("");
  const refreshBot = async () => {
    try {
      const on = await invoke<boolean>("bot_get_enabled");
      setBotEnabled(on);
    } catch (e) {
      // 自动加载失败：只记 console，不打扰
      handleCommandError(e, "bot_get_enabled", { silent: true });
    }
  };
  const refreshPy = async () => {
    try {
      const on = await invoke<boolean>("py_get_enabled");
      setPyEnabled(on);
    } catch (e) {
      handleCommandError(e, "py_get_enabled", { silent: true });
    }
  };
  const refreshServices = async () => {
    try {
      const on = await invoke<boolean>("service_get_enabled");
      setServicesEnabled(on);
    } catch (e) {
      handleCommandError(e, "service_get_enabled", { silent: true });
    }
    try {
      const on = await invoke<boolean>("service_get_expose_net_allowed");
      setExposeNetAllowed(on);
    } catch (e) {
      handleCommandError(e, "service_get_expose_net_allowed", { silent: true });
    }
  };
  const checkEnv = async () => {
    if (envBusy) return;
    setEnvBusy(true);
    setEnvErr("");
    try {
      const result = await invoke<EnvCheck>("env_check");
      setEnv(result);
    } catch (e) {
      handleCommandError(e, "env_check", { silent: true });
      setEnvErr(formatCommandError(e));
    } finally {
      setEnvBusy(false);
    }
  };
  const togglePy = async () => {
    if (pyBusy) return;
    const enabling = !pyEnabled;
    if (
      enabling &&
      !(await confirm(
        `开启后机器人可执行 Python 代码（${pySandboxDesc}）。确认开启？`,
      ))
    )
      return;
    setPyBusy(true);
    setBotError("");
    try {
      const next = await invoke<boolean>("py_set_enabled", {
        enabled: enabling,
      });
      setPyEnabled(next);
      if (next) checkEnv();
    } catch (e) {
      handleCommandError(e, "py_set_enabled", { silent: true });
      setBotError(formatCommandError(e));
      await refreshPy();
    } finally {
      setPyBusy(false);
    }
  };
  const toggleExposeNet = async () => {
    if (exposeNetBusy) return;
    const enabling = !exposeNetAllowed;
    if (
      enabling &&
      !(await confirm(
        "开启后机器人起的本地服务可以监听 0.0.0.0 / :: 等非 loopback 地址，" +
          "也就是同局域网（乃至公网可达）的机器能连上它。" +
          "服务代码归机器人写、可能来自不可信来源，确认开启？",
      ))
    )
      return;
    setExposeNetBusy(true);
    setBotError("");
    try {
      const next = await invoke<boolean>("service_set_expose_net_allowed", {
        allowed: enabling,
      });
      setExposeNetAllowed(next);
    } catch (e) {
      handleCommandError(e, "service_set_expose_net_allowed", { silent: true });
      setBotError(formatCommandError(e));
      await refreshServices();
    } finally {
      setExposeNetBusy(false);
    }
  };
  const toggleServices = async () => {
    if (servicesBusy) return;
    const enabling = !servicesEnabled;
    if (
      enabling &&
      !(await confirm(
        "开启后机器人可在本机启动长驻进程（node MCP server、dev server 等）。" +
          "被启动的代码会继承宿主的环境变量，能读到其中的密钥；进程归机器人托管，" +
          "但用户自己写的代码也可能读到。确认开启？",
      ))
    )
      return;
    setServicesBusy(true);
    setBotError("");
    try {
      const next = await invoke<boolean>("service_set_enabled", {
        enabled: enabling,
      });
      setServicesEnabled(next);
    } catch (e) {
      handleCommandError(e, "service_set_enabled", { silent: true });
      setBotError(formatCommandError(e));
      await refreshServices();
    } finally {
      setServicesBusy(false);
    }
  };
  const refreshUi = async () => {
    try {
      const on = await invoke<boolean>("ui_get_enabled");
      setUiEnabled(on);
    } catch (e) {
      handleCommandError(e, "ui_get_enabled", { silent: true });
    }
  };
  const toggleUi = async () => {
    if (uiBusy) return;
    const enabling = !uiEnabled;
    if (
      enabling &&
      !(await confirm(
        "开启后机器人可以操作你电脑上的界面（读窗口控件、点击、输入文字）。涉及发送/提交/支付/删除的点击仍会弹窗请用户确认。确认开启？",
      ))
    )
      return;
    setUiBusy(true);
    setBotError("");
    try {
      const next = await invoke<boolean>("ui_set_enabled", {
        enabled: enabling,
      });
      setUiEnabled(next);
    } catch (e) {
      handleCommandError(e, "ui_set_enabled", { silent: true });
      setBotError(formatCommandError(e));
      await refreshUi();
    } finally {
      setUiBusy(false);
    }
  };
  const refreshVc = async () => {
    try {
      const on = await invoke<boolean>("vc_get_enabled");
      setVcEnabled(on);
    } catch (e) {
      handleCommandError(e, "vc_get_enabled", { silent: true });
    }
  };
  const toggleVc = async () => {
    if (vcBusy) return;
    const enabling = !vcEnabled;
    if (
      enabling &&
      !(await confirm(
        "开启后（语音内核就绪后）你可以按住热键对前台应用说话，机器人会读取该窗口的界面内容并替你点击、输入。发送、支付、删除这类动作每次都会请你确认；桌面右下角会出现语音胶囊浮窗，关闭开关胶囊即退出。确认开启？",
      ))
    )
      return;
    setVcBusy(true);
    setBotError("");
    try {
      const next = await invoke<boolean>("vc_set_enabled", {
        enabled: enabling,
      });
      setVcEnabled(next);
    } catch (e) {
      handleCommandError(e, "vc_set_enabled", { silent: true });
      setBotError(formatCommandError(e));
      await refreshVc();
    } finally {
      setVcBusy(false);
    }
  };
  const toggleBot = async () => {
    if (botBusy) return;
    setBotBusy(true);
    setBotError("");
    try {
      const next = await invoke<boolean>("bot_set_enabled", {
        enabled: !botEnabled,
      });
      setBotEnabled(next);
      // 广播 bot-changed：各页（聊天区高度随开关调整）同步刷新
      emit("bot-changed", next).catch(() => {});
    } catch (e) {
      handleCommandError(e, "bot_set_enabled", { silent: true });
      setBotError(formatCommandError(e));
      await refreshBot();
    } finally {
      setBotBusy(false);
    }
  };

  return {
    autostartBusy,
    autostartEnabled,
    autostartError,
    botBusy,
    botEnabled,
    checkEnv,
    clearTraces,
    deleteNonSelfBusy,
    deleteNonSelfDone,
    env,
    envBusy,
    envErr,
    exposeNetAllowed,
    exposeNetBusy,
    pyBusy,
    pyEnabled,
    refreshBot,
    refreshPy,
    refreshServices,
    refreshUi,
    runDeleteNonSelf,
    servicesBusy,
    servicesEnabled,
    setAutostartBusy,
    setAutostartEnabled,
    setAutostartError,
    setTraceRetainDays,
    toggleBot,
    toggleExposeNet,
    togglePy,
    toggleServices,
    refreshVc,
    toggleUi,
    toggleVc,
    traceClearBusy,
    traceClearMsg,
    traceRetainDays,
    uiBusy,
    uiEnabled,
    vcBusy,
    vcEnabled,
  };
}
