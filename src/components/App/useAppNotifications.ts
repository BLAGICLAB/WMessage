import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  NOTIFICATIONS_CHANGED_EVENT,
  pendingNotificationCount,
} from "../../lib/notifications";
import { unlistenSafe } from "../../lib/useTauriListen";

/** 导航栏通知角标：启动拉一次待处理数，监听广播刷新。 */
export function useAppNotifications(): number {
  const [notifCount, setNotifCount] = useState(0);
  useEffect(() => {
    const refresh = () =>
      pendingNotificationCount()
        .then(setNotifCount)
        .catch((e) => console.error("[notifications] 角标刷新失败:", e));
    void refresh();
    const un = listen(NOTIFICATIONS_CHANGED_EVENT, refresh);
    return () => {
      unlistenSafe(un);
    };
  }, []);
  return notifCount;
}
