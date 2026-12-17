// AppInputPanel 表单字段校验补充用例（M293 变异 V297）：
// 浏览器/WebKit 对 type=number 的非法串会清洗为空串，正常输入路径到不了
// `Number.isFinite` 兜底分支；这里把输入临时改回 text 直接构造“非有限值落入
// 受控状态”，钉住该防御性校验（空串由 required 拦截，非有限值必须当场拒）。
import { describe, it, expect, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { AppInputPanel } from "./AppInputPanel";
import type { App } from "../../lib/apps";

const survey: App = {
  id: "survey",
  name: "问卷统计",
  description: "",
  icon: "📝",
  inputSchema:
    '{"kind":"form","fields":[{"key":"rounds","label":"轮次","type":"number","required":true}]}',
  scriptPath: "app.py",
  manual: "",
  status: "enabled",
  enabledAt: 1,
  createdAt: 1,
  updatedAt: 1,
  timeoutSecs: null,
  runtime: "batch",
};

describe("AppInputPanel", () => {
  it("number 字段收到非有限值时当场拦下，不提交 NaN", () => {
    const onRun = vi.fn();
    render(<AppInputPanel app={survey} running={false} onRun={onRun} />);
    const input = screen.getByLabelText("轮次") as HTMLInputElement;
    input.type = "text";
    fireEvent.change(input, { target: { value: "abc" } });
    fireEvent.click(screen.getByRole("button", { name: "运行" }));
    expect(screen.getByRole("alert")).toHaveTextContent("「轮次」必须是数字");
    expect(onRun).not.toHaveBeenCalled();
  });
});
