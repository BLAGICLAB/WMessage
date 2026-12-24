import { Mic } from "lucide-react";

/** 设置页「语音操控」分区：功能开关（关掉胶囊即退出）+ 前置状态 + 口径说明。
 *  热键配置 / 遮蔽名单 / 操控模型 / 诊断随语音内核批次接入，先不渲染空壳。 */
export function VoiceControlSection({
  vcEnabled,
  vcBusy,
  uiEnabled,
  onToggle,
}: {
  vcEnabled: boolean;
  vcBusy: boolean;
  /** UI 自动化总开关（语音操控的执行前置；这里只展示状态与指引） */
  uiEnabled: boolean;
  onToggle: () => void;
}) {
  return (
    <div className="space-y-4">
      <h2 className="text-lg font-semibold text-[var(--t1)]">语音操控</h2>

      <div className="nm-card space-y-4 p-4">
        <div className="flex items-start justify-between gap-4">
          <div>
            <p className="text-sm font-medium text-[var(--t2)]">
              开启语音操控
            </p>
            <p className="mt-1 text-xs leading-5 text-[var(--t5)]">
              按住热键对前台应用说话，机器人读取该窗口的界面内容并替你点击、输入。
              发送、支付、删除类动作每次都会弹窗确认；右下角出现待命胶囊，
              关闭本开关胶囊即退出。默认关闭。
            </p>
          </div>
          <button
            className={`btn-sm-action shrink-0 ${
              vcEnabled ? "nm-inset" : "nm-outset"
            }`}
            onClick={onToggle}
            disabled={vcBusy}
          >
            {vcBusy ? "…" : vcEnabled ? "已开启" : "已关闭"}
          </button>
        </div>

        <div className="border-t border-[var(--edge)] pt-3">
          <div className="flex items-center gap-2 text-xs">
            <Mic size={14} aria-hidden className="text-[var(--t5)]" />
            <span className="text-[var(--t4)]">前置：允许机器人操作桌面界面</span>
            {uiEnabled ? (
              <span className="nm-tag">已开启</span>
            ) : (
              <span className="nm-tag" title="机器人分类里先开启它，语音操控才有可用的操作面">
                未开启——先到「机器人」分类开启
              </span>
            )}
          </div>
          <div className="mt-2 flex items-center gap-2 text-xs">
            <span className="text-[var(--t4)]">语音内核（按住说话）</span>
            <span className="nm-tag">未实施——就绪后热键入口在此显示</span>
          </div>
        </div>
      </div>

      <div className="nm-card p-4 text-xs leading-5 text-[var(--t5)]">
        <p className="font-medium text-[var(--t4)]">口径说明</p>
        <p className="mt-1">
          只看前台应用窗口；遮蔽名单、操控模型与诊断随语音内核批次提供。
          识别文本落在聊天会话里（与打字消息同等对待），发给模型的窗口截图只在内存；
          动作留痕截图可在批后续版本一键清除。审计只记动作元数据，不记识别文本。
        </p>
      </div>
    </div>
  );
}
