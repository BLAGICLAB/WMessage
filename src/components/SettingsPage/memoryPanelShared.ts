// 记忆库面板共享类型与中文标签（面板 / 待确认队列 / 记忆行共用）。

export type MemItemView = {
  id: string;
  kind: string;
  content: string;
  tags: string[];
  importance: number;
  source: string;
  createdAt: number;
  updatedAt: number;
  accessCount: number;
  lastAccessedAt: number | null;
  hasEmbedding: boolean;
};

export type MemStats = {
  total: number;
  byKind: [string, number][];
  bySource: [string, number][];
  withEmbedding: number;
  capacity: number;
  embedOk: boolean;
  embedError: string | null;
};

/**  待确认条目（confirm 档自动抽取的产物） */
export type MemPendingView = {
  id: number;
  content: string;
  kind: string;
  importance: number;
  sessionId: string;
  createdAt: number;
};

/** kind → 中文徽标（与注入块的 kind 英文原样契约对齐） */
export const KIND_LABELS: Record<string, string> = {
  profile: "画像",
  preference: "偏好",
  fact: "事实",
  event: "事件",
  summary: "摘要",
  reflection: "反思",
  lesson: "教训",
};
export const KIND_FILTERS = [
  "all",
  "profile",
  "preference",
  "fact",
  "lesson",
  "summary",
  "reflection",
  "event",
] as const;

/** source → 中文（后端读取侧已把历史脏值 'user' 归一为 user_stated） */
export const SOURCE_LABELS: Record<string, string> = {
  user_stated: "用户",
  model_inferred: "推断",
  system: "系统",
};
