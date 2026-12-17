/** 聊天历史行（bot_history_load / bot_history_load_page 的返回行，
 *  与 bot-msg-upserted 事件载荷同形）——前端读回与事件投影共用同一形状。 */
export type BotHistoryRow = {
  msgId?: string | null;
  role: string;
  content: string;
  refsJson?: string | null;
  thinking?: string | null;
  toolsJson?: string | null;
  turnStatus?: string | null;
  fileChangesJson?: string | null;
  traceId?: number | null;
};
