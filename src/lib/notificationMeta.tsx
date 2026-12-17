import type { ReactNode } from "react";
import {
  AlertTriangle,
  BellRing,
  BrainCircuit,
  FolderInput,
  HelpCircle,
} from "lucide-react";
import type { NotificationItem } from "./notifications";

/** 通知 kind 的图标与中文标签（通知中心与首页通知面板共用单一来源）；
 *  Record 穷举 NotificationItem["kind"]，新增 kind 漏项编译期报错。 */
export const KIND_META: Record<
  NotificationItem["kind"],
  { icon: ReactNode; label: string }
> = {
  memory_proposal: {
    icon: <BrainCircuit size={15} aria-hidden />,
    label: "记忆提案",
  },
  artifact_bind: {
    icon: <FolderInput size={15} aria-hidden />,
    label: "产物绑定",
  },
  task_question: {
    icon: <HelpCircle size={15} aria-hidden />,
    label: "任务提问",
  },
  service_alert: {
    icon: <AlertTriangle size={15} aria-hidden />,
    label: "服务告警",
  },
  reminder: {
    icon: <BellRing size={15} aria-hidden />,
    label: "提醒",
  },
};
