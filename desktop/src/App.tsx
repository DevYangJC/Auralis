import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  ArrowIcon,
  CloseIcon,
  FolderIcon,
  Logo,
  LogsIcon,
  MaximizeIcon,
  MicIcon,
  MinimizeIcon,
  PowerIcon,
  RefreshIcon,
  SettingsIcon,
  ShieldIcon,
} from "./Icon";
import { StatusOrb } from "./StatusOrb";
import type {
  ConnectionResult,
  LogEntry,
  RuntimeState,
  Settings,
  SettingsUpdate,
  Status,
} from "./types";

type View = "overview" | "settings" | "logs";

const navItems: Array<{ id: View; label: string; icon: typeof MicIcon }> = [
  { id: "overview", label: "状态", icon: MicIcon },
  { id: "settings", label: "设置", icon: SettingsIcon },
  { id: "logs", label: "日志", icon: LogsIcon },
];

export default function App() {
  const [view, setView] = useState<View>("overview");
  const [status, setStatus] = useState<Status | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [toast, setToast] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(async () => {
    try {
      const [nextStatus, nextSettings, nextLogs] = await Promise.all([
        invoke<Status>("get_status"),
        invoke<Settings>("get_settings"),
        invoke<LogEntry[]>("get_logs", { source: "listener", max: 80 }),
      ]);
      setStatus(nextStatus);
      setSettings((current) =>
        JSON.stringify(current) === JSON.stringify(nextSettings) ? current : nextSettings,
      );
      setLogs((current) => (current.length === 0 ? nextLogs : current));
    } catch (reason) {
      setError(String(reason));
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlistenStatus: UnlistenFn | undefined;
    let unlistenLog: UnlistenFn | undefined;
    void refresh();
    void listen<Status>("auralis://status", (event) => {
      setStatus(event.payload);
      setError(null);
    }).then((stop) => {
      if (disposed) stop();
      else unlistenStatus = stop;
    }).catch((reason) => setError(String(reason)));
    void listen<LogEntry>("auralis://log", (event) => {
      setLogs((current) => [...current, event.payload].slice(-240));
    }).then((stop) => {
      if (disposed) stop();
      else unlistenLog = stop;
    }).catch((reason) => setError(String(reason)));
    const timer = window.setInterval(() => void refresh(), 2500);
    return () => {
      disposed = true;
      window.clearInterval(timer);
      unlistenStatus?.();
      unlistenLog?.();
    };
  }, [refresh]);

  useEffect(() => {
    if (!toast) return;
    const timer = window.setTimeout(() => setToast(null), 3200);
    return () => window.clearTimeout(timer);
  }, [toast]);

  async function run(action: "start" | "stop" | "restart") {
    setBusy(true);
    setError(null);
    try {
      const next = await invoke<Status>(`${action}_listener`);
      setStatus(next);
      if (action === "start") setToast("监听器已启动");
      if (action === "stop") setToast("监听器已停止");
      if (action === "restart") setToast("监听器已重新启动");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  }

  async function openRuntime() {
    try {
      await invoke("open_runtime_dir");
    } catch (reason) {
      setError(String(reason));
    }
  }

  async function openLogs() {
    try {
      await invoke("open_logs");
    } catch (reason) {
      setError(String(reason));
    }
  }

  async function openSettingsFile() {
    try {
      await invoke("open_settings_file");
    } catch (reason) {
      setError(String(reason));
    }
  }

  async function saveSettings(update: SettingsUpdate) {
    setBusy(true);
    setError(null);
    try {
      const next = await invoke<Settings>("save_settings", { update });
      setSettings(next);
      setToast("设置已保存");
    } catch (reason) {
      setError(String(reason));
      throw reason;
    } finally {
      setBusy(false);
    }
  }

  async function testConnection(): Promise<ConnectionResult> {
    const result = await invoke<ConnectionResult>("test_connection");
    setToast(result.message);
    return result;
  }

  async function quit() {
    try {
      await invoke("quit_app");
    } catch (reason) {
      setError(String(reason));
    }
  }

  async function windowAction(action: "minimize" | "maximize" | "close") {
    try {
      const current = getCurrentWindow();
      if (action === "minimize") await current.minimize();
      if (action === "maximize") await current.toggleMaximize();
      if (action === "close") await current.close();
    } catch (reason) {
      setError(String(reason));
    }
  }

  return (
    <div className="app-shell">
      <div className="ambient ambient-a" />
      <div className="ambient ambient-b" />
      <div className="grain" />

      <aside className="rail">
        <button className="rail-logo" onClick={() => setView("overview")} aria-label="返回状态页">
          <Logo size={42} />
        </button>
        <nav className="rail-nav" aria-label="主导航">
          {navItems.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              className={`rail-button ${view === id ? "is-active" : ""}`}
              onClick={() => setView(id)}
              aria-current={view === id ? "page" : undefined}
            >
              <Icon size={21} />
              <span>{label}</span>
            </button>
          ))}
        </nav>
        <div className="rail-foot">
          <div className={`admin-dot ${status?.elevated ? "is-on" : ""}`} title={status?.elevated ? "管理员权限" : "未获得管理员权限"} />
          <span className="rail-foot-label">{status?.elevated ? "管理员" : "权限"}</span>
        </div>
      </aside>

      <main className="main">
        <header className="topbar" data-tauri-drag-region>
          <div className="title-block" data-tauri-drag-region>
            <span className="title-kicker" data-tauri-drag-region>Auralis / 桌面控制台</span>
            <h1 data-tauri-drag-region>让声音直接落地。</h1>
          </div>
          <div className="top-actions">
            <span className={`mode-pill ${status?.state === "listening" ? "is-live" : ""}`}>
              <span className="mode-dot" />
              {status?.state === "listening" ? "持续监听中" : "待命"}
            </span>
            <button className="icon-button" onClick={() => void quit()} aria-label="退出 Auralis" title="退出">
              <PowerIcon size={18} />
            </button>
            <div className="window-controls">
              <button onClick={() => void windowAction("minimize")} aria-label="最小化" title="最小化">
                <MinimizeIcon size={15} />
              </button>
              <button onClick={() => void windowAction("maximize")} aria-label="最大化或还原" title="最大化 / 还原">
                <MaximizeIcon size={14} />
              </button>
              <button className="window-close" onClick={() => void windowAction("close")} aria-label="关闭窗口" title="关闭窗口">
                <CloseIcon size={17} />
              </button>
            </div>
          </div>
        </header>

        {view === "overview" && (
          <Overview
            status={status}
            settings={settings}
            logs={logs}
            busy={busy}
            onAction={(action) => void run(action)}
            onNavigate={setView}
            onOpenRuntime={() => void openRuntime()}
            onOpenLogs={() => void openLogs()}
          />
        )}

        {view === "settings" && (
          <SettingsView
            settings={settings}
            busy={busy}
            onSave={(update) => saveSettings(update)}
            onTest={() => testConnection()}
            onOpenRuntime={() => void openRuntime()}
            onOpenSettingsFile={() => void openSettingsFile()}
          />
        )}

        {view === "logs" && (
          <LogsView
            initial={logs}
            onOpenLogs={() => void openLogs()}
            onOpenRuntime={() => void openRuntime()}
          />
        )}
      </main>

      {toast && <div className="toast">{toast}</div>}
      {error && (
        <div className="error-toast" role="alert">
          <span>{error}</span>
          <button onClick={() => setError(null)} aria-label="关闭错误">
            <CloseIcon size={16} />
          </button>
        </div>
      )}
    </div>
  );
}

type OverviewProps = {
  status: Status | null;
  settings: Settings | null;
  logs: LogEntry[];
  busy: boolean;
  onAction: (action: "start" | "stop" | "restart") => void;
  onNavigate: (view: View) => void;
  onOpenRuntime: () => void;
  onOpenLogs: () => void;
};

function Overview({
  status,
  settings,
  logs,
  busy,
  onAction,
  onNavigate,
  onOpenRuntime,
  onOpenLogs,
}: OverviewProps) {
  const state: RuntimeState = status?.state ?? "stopped";
  const running = state === "listening" || state === "starting" || state === "stopping";
  const last = [...logs].slice(-7).reverse();
  const keyReady = settings?.apiKeySet ?? false;

  return (
    <div className="overview">
      <section className="hero">
        <div className="hero-copy">
          <div className={`status-line status-${state}`}>
            <span className="status-dot" />
            <span>{state === "listening" ? "正在聆听" : state === "starting" ? "正在启动" : state === "error" ? "需要处理" : "安静待命"}</span>
          </div>
          <h2>
            {state === "listening" ? "它正在听。" : "你的下一句，"}
            <br />
            <em>{state === "listening" ? "也在看。" : "让它来做。"}</em>
          </h2>
          <p className="hero-lede">
            开始监听后直接说话，停顿片刻即可发送。Auralis 会读取屏幕和界面元素来执行；你操作鼠标或键盘时，它会暂停动作。
          </p>

          <div className="hero-actions">
            {running ? (
              <button className="primary-button is-stop" onClick={() => onAction("stop")} disabled={busy || state === "stopping"}>
                <span className="primary-icon">
                  <CloseIcon size={18} />
                </span>
                {state === "stopping" ? "正在停止" : "停止监听"}
              </button>
            ) : (
              <button className="primary-button" onClick={() => onAction("start")} disabled={busy || !keyReady}>
                <span className="primary-icon">
                  <MicIcon size={19} />
                </span>
                开始监听
              </button>
            )}
            <button className="text-button" onClick={() => onAction("restart")} disabled={busy || !keyReady || state === "stopping"}>
              <RefreshIcon size={17} />
              重新启动
            </button>
          </div>

          {!keyReady && (
            <button className="inline-warning" onClick={() => onNavigate("settings")}>
              还没有配置 DeepSeek Key
              <ArrowIcon size={15} />
            </button>
          )}
          {status?.error && (
            <div className="runtime-error" role="alert">{status.error}</div>
          )}

          <div className="hero-meta">
            <span>
              <ShieldIcon size={15} />
              {status?.elevated ? "管理员权限已就绪" : "管理员权限未就绪"}
            </span>
            <span>{settings?.model ?? "deepseek-flash"}</span>
            <span>实操模式</span>
          </div>
        </div>

        <StatusOrb state={state} />
      </section>

      <section className="signal-grid">
        <div className="live-block">
          <div className="section-head">
            <div>
              <span className="section-kicker">此刻</span>
              <h3>刚才听见的</h3>
            </div>
            <span className={`live-tag ${state === "listening" ? "is-live" : "is-idle"}`}>
              <span />
              {state === "listening" ? "实时" : "待命"}
            </span>
          </div>
          <div className="last-words">
            <div className={`wave ${state === "listening" ? "" : "is-idle"}`} aria-hidden="true">
              {Array.from({ length: 24 }, (_, index) => (
                <span
                  key={index}
                  style={{ height: `${18 + ((index * 37) % 62)}%`, animationDelay: `${index * -70}ms` }}
                />
              ))}
            </div>
            <p>{status?.lastTranscription ?? "开始监听后，直接说你希望它做什么。"}</p>
            <span className="last-time">
              {status?.lastTranscriptionAt ? clock(status.lastTranscriptionAt) : "等待输入"}
            </span>
          </div>

          <div className="metric-row">
            <Metric label="转写" value={status?.asrMs} unit="ms" />
            <Metric label="端到端" value={status?.totalMs} unit="ms" />
            <Metric label="麦克风" value={status?.peakRms} unit="rms" />
            <Metric label="丢弃音频" value={status?.droppedAudioBlocks ?? 0} unit="块" />
          </div>
        </div>

        <aside className="signal-side">
          <div className="side-section">
            <div className="side-title">
              <span>连接</span>
              <button onClick={() => onNavigate("settings")}>配置</button>
            </div>
            <div className="provider-line">
              <span className="provider-mark">D</span>
              <div>
                <strong>DeepSeek</strong>
                <span>ASR · 实操执行</span>
              </div>
              <span className={`ready-dot ${keyReady ? "is-ready" : ""}`} />
            </div>
            <div className="side-facts">
              <div>
                <span>Key</span>
                <strong>{keyReady ? settings?.apiKeyMasked : "未配置"}</strong>
              </div>
              <div>
                <span>阈值</span>
                <strong>{Math.round(status?.threshold ?? settings?.threshold ?? 400)}</strong>
              </div>
            </div>
          </div>

          <div className="side-section">
            <div className="side-title">
              <span>本次会话</span>
              <button onClick={onOpenRuntime}>目录</button>
            </div>
            <div className="session-grid">
              <div>
                <span>运行</span>
                <strong>{uptime(status?.uptimeSeconds ?? 0)}</strong>
              </div>
              <div>
                <span>转写</span>
                <strong>{status?.sequence ?? 0}</strong>
              </div>
              <div>
                <span>PID</span>
                <strong>{status?.pid ?? "—"}</strong>
              </div>
              <div>
                <span>噪声底</span>
                <strong>{Math.round(status?.noiseFloor ?? 0)}</strong>
              </div>
            </div>
          </div>
        </aside>
      </section>

      <section className="activity">
        <div className="section-head">
          <div>
            <span className="section-kicker">轨迹</span>
            <h3>刚刚发生</h3>
          </div>
          <button className="text-button" onClick={onOpenLogs}>
            全部日志
            <ArrowIcon size={15} />
          </button>
        </div>
        <div className="activity-list">
          {last.length === 0 ? (
            <div className="empty-activity">
              <span />
              还没有活动记录。启动监听后，转写和动作会出现在这里。
            </div>
          ) : (
            last.map((entry, index) => (
              <div className={`activity-row level-${entry.level}`} key={`${entry.at}-${index}-${entry.message}`}>
                <span className="activity-time">{clock(entry.at)}</span>
                <span className="activity-bar" />
                <span className="activity-message">{entry.message}</span>
              </div>
            ))
          )}
        </div>
      </section>
    </div>
  );
}

function Metric({ label, value, unit }: { label: string; value: number | null | undefined; unit: string }) {
  return (
    <div className="metric">
      <span>{label}</span>
      <strong>
        {value == null ? "—" : Math.round(value)}
        <small>{unit}</small>
      </strong>
    </div>
  );
}

type SettingsViewProps = {
  settings: Settings | null;
  busy: boolean;
  onSave: (update: SettingsUpdate) => Promise<void>;
  onTest: () => Promise<ConnectionResult>;
  onOpenRuntime: () => void;
  onOpenSettingsFile: () => void;
};

function SettingsView({ settings, busy, onSave, onTest, onOpenRuntime, onOpenSettingsFile }: SettingsViewProps) {
  const [draft, setDraft] = useState<SettingsUpdate | null>(null);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<ConnectionResult | null>(null);

  useEffect(() => {
    if (!settings) return;
    const { apiKeySet: _apiKeySet, apiKeyMasked: _apiKeyMasked, ...rest } = settings;
    setDraft({ ...rest, apiKey: "" });
  }, [settings]);

  if (!settings || !draft) {
    return <div className="loading">正在读取设置</div>;
  }

  function set<K extends keyof SettingsUpdate>(key: K, value: SettingsUpdate[K]) {
    setDraft((current) => (current ? { ...current, [key]: value } : current));
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!draft) return;
    try {
      await onSave({ ...draft, apiKey: draft.apiKey?.trim() || null });
    } catch {
      // The parent keeps the error visible and the user's draft intact.
    }
  }

  async function runTest() {
    setTesting(true);
    setTestResult(null);
    try {
      setTestResult(await onTest());
    } catch (reason) {
      setTestResult({ ok: false, message: String(reason), latencyMs: null });
    } finally {
      setTesting(false);
    }
  }

  return (
    <form className="settings" onSubmit={(event) => void submit(event)}>
      <div className="settings-head">
        <div>
          <span className="section-kicker">偏好</span>
          <h2>把 Auralis 调成你的节奏。</h2>
        </div>
        <button className="primary-button" type="submit" disabled={busy}>
          保存设置
        </button>
      </div>

      <div className="settings-grid">
        <div className="settings-column">
          <section className="form-section">
            <div className="form-heading">
              <span>01</span>
              <div>
                <h3>语音节奏</h3>
                <p>决定它多快把一句话交出去。</p>
              </div>
            </div>
            <div className="field-grid">
              <label className="field">
                <span>分句等待</span>
                <div className="input-unit">
                  <input
                    type="number"
                    min={100}
                    max={3000}
                    step={50}
                    value={draft.endpointMs}
                    onChange={(event) => set("endpointMs", Number(event.target.value))}
                  />
                  <em>ms</em>
                </div>
              </label>
              <label className="field">
                <span>前置缓冲</span>
                <div className="input-unit">
                  <input
                    type="number"
                    min={0}
                    max={2000}
                    step={50}
                    value={draft.preRollMs}
                    onChange={(event) => set("preRollMs", Number(event.target.value))}
                  />
                  <em>ms</em>
                </div>
              </label>
              <label className="field">
                <span>麦克风阈值</span>
                <div className="input-unit">
                  <input
                    type="number"
                    min={1}
                    max={20000}
                    step={25}
                    value={draft.threshold}
                    onChange={(event) => set("threshold", Number(event.target.value))}
                  />
                  <em>rms</em>
                </div>
              </label>
              <div className="field field-static">
                <span>输入方式</span>
                <strong className="static-value">持续监听 · 自然停顿发送</strong>
              </div>
            </div>
            <p className="field-hint">语音参数和 Key 保存后，重新启动监听即可生效。</p>
          </section>

          <section className="form-section">
            <div className="form-heading">
              <span>02</span>
              <div>
                <h3>桌面行为</h3>
                <p>让它在你需要的时候出现。</p>
              </div>
            </div>
            <div className="toggle-list">
              <Toggle
                label="打开 Auralis 时自动开始监听"
                detail="启动后约一秒进入聆听"
                checked={draft.autoStart}
                onChange={(value) => set("autoStart", value)}
              />
              <Toggle
                label="登录 Windows 后启动"
                detail="收进托盘，不打断当前工作"
                checked={draft.launchAtLogin}
                onChange={(value) => set("launchAtLogin", value)}
              />
              <Toggle
                label="关闭窗口时收进托盘"
                detail="监听继续，右键托盘可退出"
                checked={draft.minimizeToTray}
                onChange={(value) => set("minimizeToTray", value)}
              />
            </div>
          </section>
        </div>

        <aside className="settings-side">
          <section className="key-panel">
            <div className="side-title">
              <span>DeepSeek Key</span>
              <span className={`ready-dot ${settings.apiKeySet ? "is-ready" : ""}`} />
            </div>
            <p>Key 只保存在本机运行目录的 <code>.env</code> 里，不会显示在界面或日志中。</p>
            <label className="field">
              <span>{settings.apiKeySet ? "更换 Key" : "粘贴 Key"}</span>
              <input
                type="password"
                value={draft.apiKey ?? ""}
                placeholder={settings.apiKeySet ? `已保存 ${settings.apiKeyMasked}，留空不修改` : "sk-..."}
                onChange={(event) => set("apiKey", event.target.value)}
                autoComplete="off"
                spellCheck={false}
              />
            </label>
            <div className="key-actions">
              <button type="button" className="text-button" onClick={() => void runTest()} disabled={testing || !settings.apiKeySet}>
                {testing ? "正在连接" : "测试连接"}
              </button>
              <span className={settings.apiKeySet ? "key-state is-ready" : "key-state"}>
                {settings.apiKeySet ? "已配置" : "等待配置"}
              </span>
            </div>
            {testResult && (
              <div className={`test-result ${testResult.ok ? "is-ok" : "is-bad"}`}>
                {testResult.message}
              </div>
            )}
          </section>

          <section className="runtime-panel">
            <div className="side-title">
              <span>运行位置</span>
              <button type="button" onClick={onOpenRuntime}>打开</button>
            </div>
            <p>{settings.runtimeDir}</p>
            <button type="button" className="text-button" onClick={onOpenSettingsFile}>
              <FolderIcon size={15} />
              打开设置文件
            </button>
          </section>
        </aside>
      </div>
    </form>
  );
}

function Toggle({
  label,
  detail,
  checked,
  onChange,
}: {
  label: string;
  detail: string;
  checked: boolean;
  onChange: (value: boolean) => void;
}) {
  return (
    <label className="toggle-row">
      <span className="toggle-copy">
        <strong>{label}</strong>
        <em>{detail}</em>
      </span>
      <input type="checkbox" checked={checked} onChange={(event) => onChange(event.target.checked)} />
      <span className="toggle-track" aria-hidden="true">
        <span />
      </span>
    </label>
  );
}

type LogsViewProps = {
  initial: LogEntry[];
  onOpenLogs: () => void;
  onOpenRuntime: () => void;
};

function LogsView({ initial, onOpenLogs, onOpenRuntime }: LogsViewProps) {
  const [source, setSource] = useState<"listener" | "agent">("listener");
  const [entries, setEntries] = useState<LogEntry[]>(initial);
  const [filter, setFilter] = useState("");
  const endRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    let disposed = false;
    setEntries([]);
    void invoke<LogEntry[]>("get_logs", { source, max: 500 })
      .then((next) => { if (!disposed) setEntries(next); })
      .catch(() => { if (!disposed) setEntries([]); });
    return () => { disposed = true; };
  }, [source]);

  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | undefined;
    void listen<LogEntry>("auralis://log", (event) => {
      if (event.payload.source === source) {
        setEntries((current) => [...current, event.payload].slice(-500));
      }
    }).then((stop) => {
      if (disposed) stop();
      else unlisten = stop;
    }).catch(() => {});
    return () => { disposed = true; unlisten?.(); };
  }, [source]);

  useEffect(() => {
    endRef.current?.scrollIntoView({ block: "nearest" });
  }, [entries]);

  const visible = useMemo(() => {
    const needle = filter.trim().toLowerCase();
    if (!needle) return entries;
    return entries.filter((entry) => entry.message.toLowerCase().includes(needle));
  }, [entries, filter]);

  return (
    <div className="logs">
      <div className="settings-head">
        <div>
          <span className="section-kicker">诊断</span>
          <h2>它刚才做了什么。</h2>
        </div>
        <div className="log-actions">
          <div className="segmented">
            <button className={source === "listener" ? "is-active" : ""} onClick={() => setSource("listener")}>
              监听器
            </button>
            <button className={source === "agent" ? "is-active" : ""} onClick={() => setSource("agent")}>
              Agent
            </button>
          </div>
          <button className="text-button" onClick={onOpenLogs}>
            <FolderIcon size={15} />
            打开日志
          </button>
        </div>
      </div>
      <div className="log-toolbar">
        <input
          value={filter}
          onChange={(event) => setFilter(event.target.value)}
          placeholder="筛选关键词，例如 delivered、stale、错误"
        />
        <span>{visible.length} 行</span>
        <button className="text-button" onClick={onOpenRuntime}>
          运行目录
        </button>
      </div>
      <div className="log-surface">
        {visible.length === 0 ? (
          <div className="log-empty">这个来源还没有日志。启动监听后，新的记录会自动出现。</div>
        ) : (
          visible.map((entry, index) => (
            <div className={`log-row level-${entry.level}`} key={`${entry.at}-${index}-${entry.message}`}>
              <span className="log-time">{entry.at || "—"}</span>
              <span className="log-source">{entry.source === "agent" ? "agent" : "listen"}</span>
              <span className="log-message">{entry.message}</span>
            </div>
          ))
        )}
        <div ref={endRef} />
      </div>
    </div>
  );
}

function uptime(seconds: number) {
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const secs = seconds % 60;
  if (hours > 0) return `${hours}h ${String(minutes).padStart(2, "0")}m`;
  if (minutes > 0) return `${minutes}m ${String(secs).padStart(2, "0")}s`;
  return `${secs}s`;
}

function clock(value: string) {
  if (!value) return "—";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value.slice(0, 8);
  return date.toLocaleTimeString("zh-CN", { hour12: false });
}
