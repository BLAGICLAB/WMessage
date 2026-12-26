import React from "react";
import ReactDOM from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import App from "./App";
import { VcCursorWindow } from "./components/VoiceControl/VcCursorWindow";
import { VcPillWindow } from "./components/VoiceControl/VcPillWindow";
import { applySetting, getSetting, subscribeSystem } from "./theme";
import { installGlobalErrorReport } from "./lib/globalErrorReport";
import "./ui/main.css";

// 全局 JS 错误上报：脚本崩溃 / 未处理 rejection → Rust 审计（frontend.js_error
// / frontend.js_unhandled_rejection，签名去重 + error.log 镜像）
installGlobalErrorReport();

// CSP 违规上报（安全加固配套，docs/CSP-TIGHTEN-VERIFY-2026-10-07.md §8）：
// securitypolicyviolation → Rust 审计日志（frontend.csp_violation），让运行时
// 违规可感知。风暴双闸：前端每会话上限 20 条，Rust 侧另有签名去重（32 签名）。
// 上报失败静默（审计通道自身不得产生用户可见副作用）。模块顶层只执行一次，
// StrictMode 双挂载不会重复安装监听。
let cspReports = 0;
document.addEventListener("securitypolicyviolation", (e) => {
  if (cspReports >= 20) return;
  cspReports += 1;
  invoke("frontend_event_report", {
    event: "csp_violation",
    detail: `${e.violatedDirective} @ ${e.sourceFile || ""}:${e.lineNumber ?? ""} sample=${(e.sample || "").slice(0, 100)}`,
  }).catch(() => {});
});

// root 缺失（模板错误/宿主页异常）时 fail-fast 带诊断信息，不让 ReactDOM 裸抛
const rootEl = document.getElementById("root");
if (!rootEl) {
  throw new Error("Root element #root not found in document");
}

// 语音操控桌面浮窗（独立透明窗口）：同一份前端包按入口参数分流渲染胶囊，
// 背景透明、只显示胶囊本体；开启/关闭由后端 voice/pill.rs 管窗口生命周期
const windowKind = new URLSearchParams(window.location.search).get("window");
const isPillWindow = windowKind === "vc-pill";
const isCursorWindow = windowKind === "vc-cursor";
if (isPillWindow) {
  document.documentElement.classList.add("vc-pill-window");
  applySetting(getSetting());
  subscribeSystem(() => {});
  ReactDOM.createRoot(rootEl).render(
    <React.StrictMode>
      <VcPillWindow />
    </React.StrictMode>,
  );
} else if (isCursorWindow) {
  document.documentElement.classList.add("vc-cursor-window");
  applySetting(getSetting());
  subscribeSystem(() => {});
  ReactDOM.createRoot(rootEl).render(
    <React.StrictMode>
      <VcCursorWindow />
    </React.StrictMode>,
  );
} else {
  ReactDOM.createRoot(rootEl).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>,
  );
}
