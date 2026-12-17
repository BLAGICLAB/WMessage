import type { Task } from "../../types";

/** 任务编辑浮窗的打开态：id + 焦点模式 + 退场标记（单原子，防退场定时器
 *  与「切换任务重开」竞态——dismiss 只清 closing 态）+ 是否新建卡。
 *  null = 关闭。 */
export type EditorState = {
  id: string;
  autoFocus: boolean;
  closing: boolean;
  /** 新建卡：不保存关闭 = 取消新建（这张卡不该留下），与编辑已有卡的回滚不同路 */
  isNew: boolean;
};

/** tasks-updated 事件载荷（后端 db 层写库后广播，source = Bot/Api/Migration） */
export type TasksUpdatedPayload = {
  upserts?: Task[];
  deletes?: string[];
  source?: string;
};
