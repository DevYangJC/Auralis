import type { RuntimeState } from "./types";

const copy: Record<RuntimeState, { label: string; detail: string }> = {
  listening: { label: "正在聆听", detail: "直接说话，自然停顿发送" },
  stopped: { label: "安静待命", detail: "等待你开始" },
  starting: { label: "正在点亮", detail: "连接麦克风与引擎" },
  stopping: { label: "正在收束", detail: "关闭麦克风与引擎" },
  error: { label: "需要处理", detail: "查看日志里的原因" },
};

export function StatusOrb({ state }: { state: RuntimeState }) {
  const text = copy[state];
  const active = state === "listening";
  return (
    <div className={`orb-stage orb-${state}`} aria-label={`${text.label}，${text.detail}`}>
      <div className="orb-aura" />
      <div className="orb-orbit orb-orbit-a" />
      <div className="orb-orbit orb-orbit-b" />
      <div className="orb-body">
        <div className="orb-grid" />
        <div className="orb-bars" aria-hidden="true">
          <span />
          <span />
          <span />
          <span />
          <span />
        </div>
      </div>
      <div className="orb-caption">
        <span className="orb-state">{text.label}</span>
        <span className="orb-detail">{active ? "麦克风已打开 · 实操模式" : text.detail}</span>
      </div>
    </div>
  );
}
