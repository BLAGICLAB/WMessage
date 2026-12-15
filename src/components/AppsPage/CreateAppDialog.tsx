import { useState } from "react";
import { X } from "lucide-react";
import { AppInputField, createApp } from "../../lib/apps";
import { Modal } from "../../ui/Modal";
import { formatCommandError } from "../../lib/errorHandler";
import { tileColor } from "./appShared";

/** 手工上架弹窗：脚本须已落在 data/apps/<id>/ 下，命令只登记元数据并检查脚本可读 */
export function CreateAppDialog({
  onClose,
  onCreated,
}: {
  onClose: () => void;
  onCreated: () => void;
}) {
  const [id, setId] = useState("");
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [icon, setIcon] = useState("📦");
  const [inputKind, setInputKind] = useState<"folder" | "form">("folder");
  const [fields, setFields] = useState<AppInputField[]>([]);
  /** 声明的单次运行时长（秒）：留空 = 不声明（运行时用内置默认） */
  const [timeoutSecs, setTimeoutSecs] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const submit = () => {
    setErr(null);
    if (!id.trim() || !name.trim()) {
      setErr("id 与名称不能为空");
      return;
    }
    // 非数字的时长当场拒（不静默忽略：填了「十分钟」而实际按默认跑，
    // 用户看到的和生效的不是一回事）
    const timeoutNum = timeoutSecs.trim() ? Number(timeoutSecs.trim()) : null;
    if (timeoutNum !== null && (!Number.isInteger(timeoutNum) || timeoutNum < 0)) {
      setErr("单次运行时长填非负整数秒，或留空用内置默认");
      return;
    }
    setBusy(true);
    const inputSchema = JSON.stringify(
      inputKind === "folder"
        ? { kind: "folder" }
        : { kind: "form", fields },
    );
    createApp({
      id: id.trim(),
      name: name.trim(),
      description,
      icon,
      inputSchema,
      scriptPath: "app.py",
      manual: "",
      status: "enabled",
      timeoutSecs: timeoutNum,
    })
      .then(onCreated)
      .catch((e) => {
        setErr(formatCommandError(e));
        setBusy(false);
      });
  };

  return (
    <Modal
      closeOnEsc
      onClose={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-6"
    >
      <div
        className="nm-card flex w-full max-w-md flex-col gap-3 p-5"
        role="dialog"
        aria-modal="true"
        aria-label="上架程序"
      >
        <div className="flex items-center">
          <p className="text-sm font-semibold text-[var(--t1)]">上架程序</p>
          <span className="flex-1" />
          <button
            type="button"
            className="nm-icon-btn h-6 w-6"
            aria-label="关闭"
            onClick={onClose}
          >
            <X size={14} aria-hidden />
          </button>
        </div>
        <p className="-mt-1.5 text-[11px] leading-relaxed text-[var(--t5)]">
          脚本须已放在 data/apps/&lt;id&gt;/ 下；上架只登记元数据并检查脚本可读
        </p>
        <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
          <Field label={"ID（路径分量，不能含 / 或 ..）"}>
            <input
              value={id}
              onChange={(e) => setId(e.target.value)}
              placeholder="wage-match"
              className="nm-input w-full px-2 py-1.5 font-mono text-xs"
            />
          </Field>
          <Field label="名称">
            <input
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="工资单匹配"
              className="nm-input w-full px-2 py-1.5 text-xs"
            />
          </Field>
          <Field label="图标（emoji，1–4 字符）">
            <div className="flex items-center gap-2">
              <span
                aria-hidden
                className="app-tile flex h-8 w-8 shrink-0 items-center justify-center rounded-[var(--r-sm)] text-base"
                style={
                  { "--c": tileColor(id.trim() || "preview") } as React.CSSProperties
                }
              >
                {icon || "📦"}
              </span>
              <input
                value={icon}
                onChange={(e) => setIcon(e.target.value)}
                maxLength={4}
                className="nm-input w-16 px-2 py-1.5 text-sm"
              />
            </div>
          </Field>
          <Field label="输入模式">
            <div className="flex gap-1">
              <button
                type="button"
                className={`flex-1 rounded-[var(--r-sm)] px-2 py-1.5 text-xs ${
                  inputKind === "folder"
                    ? "nm-inset font-medium text-[var(--t1)]"
                    : "nm-outset text-[var(--t3)]"
                }`}
                onClick={() => setInputKind("folder")}
              >
                文件夹
              </button>
              <button
                type="button"
                className={`flex-1 rounded-[var(--r-sm)] px-2 py-1.5 text-xs ${
                  inputKind === "form"
                    ? "nm-inset font-medium text-[var(--t1)]"
                    : "nm-outset text-[var(--t3)]"
                }`}
                onClick={() => {
                  setInputKind("form");
                  if (fields.length === 0) {
                    setFields([{ key: "k1", label: "字段1", type: "text" }]);
                  }
                }}
              >
                表单
              </button>
            </div>
          </Field>
        </div>
        <p className="-mt-1 text-[11px] text-[var(--t5)]">
          {inputKind === "folder"
            ? "约定 data/ input/ output/ 子目录，运行不带参数"
            : "运行时在工作台左侧填写字段（必填项与数字会当场校验）"}
        </p>
        <Field label="说明">
          <textarea
            value={description}
            onChange={(e) => setDescription(e.target.value)}
            rows={2}
            className="nm-input w-full px-2 py-1.5 text-xs"
          />
        </Field>
        <Field label="单次运行时长（秒）">
          <input
            aria-label="单次运行时长（秒）"
            value={timeoutSecs}
            onChange={(e) => setTimeoutSecs(e.target.value)}
            inputMode="numeric"
            placeholder="留空 = 用内置默认"
            className="nm-input w-full px-2 py-1.5 text-xs"
          />
        </Field>
        {inputKind === "form" && (
          <div className="flex flex-col gap-1">
            {fields.map((f) => (
              <div
                key={f.key}
                className="flex items-center gap-1.5 text-[11px] text-[var(--t4)]"
              >
                <code>{f.key}</code> · {f.label} · {f.type}
              </div>
            ))}
          </div>
        )}
        {err && <p className="text-xs text-[var(--danger)]">{err}</p>}
        <div className="flex justify-end gap-2 pt-1">
          <button
            type="button"
            className="nm-btn px-3 py-1.5 text-xs text-[var(--t4)]"
            onClick={onClose}
            disabled={busy}
          >
            取消
          </button>
          <button
            type="button"
            className="nm-btn-brand px-4 py-1.5 text-xs font-medium"
            onClick={submit}
            disabled={busy}
          >
            {busy ? "上架中…" : "确认上架"}
          </button>
        </div>
      </div>
    </Modal>
  );
}

function Field({
  label,
  children,
}: {
  label: string;
  children: React.ReactNode;
}) {
  return (
    <label className="flex flex-col gap-1">
      <span className="text-[11px] text-[var(--t5)]">{label}</span>
      {children}
    </label>
  );
}
