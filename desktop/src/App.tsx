import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
  type MouseEvent as ReactMouseEvent,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  ArrowIcon,
  ChannelsIcon,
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
import { ProvidersView } from "./ProvidersView";
import { StatusOrb } from "./StatusOrb";
import type {
  ChatgptLoginStatus,
  ConnectionResult,
  DeepSeekEffort,
  LogEntry,
  ProxyMode,
  ProviderProfile,
  ProviderProfileInput,
  RuntimeState,
  Settings,
  SettingsUpdate,
  Status,
} from "./types";

type View = "overview" | "providers" | "settings" | "logs";

const navItems: Array<{ id: View; label: string; icon: typeof MicIcon }> = [
  { id: "overview", label: "状态", icon: MicIcon },
  { id: "providers", label: "渠道", icon: ChannelsIcon },
  { id: "settings", label: "设置", icon: SettingsIcon },
  { id: "logs", label: "日志", icon: LogsIcon },
];

const proxyModes: Array<{ id: ProxyMode; label: string; detail: string }> = [
  { id: "system", label: "跟随系统", detail: "复用 Windows 代理设置" },
  { id: "direct", label: "直连", detail: "完全关闭网络代理" },
  { id: "custom", label: "自定义", detail: "指定一台 HTTP 代理" },
];

const deepSeekEfforts: Array<{
  id: DeepSeekEffort;
  label: string;
  detail: string;
}> = [
  { id: "none", label: "关闭", detail: "最快，适合大多数界面操作" },
  { id: "low", label: "低", detail: "少量思考，延迟略有增加" },
  { id: "high", label: "高", detail: "复杂任务更稳，响应更慢" },
  { id: "max", label: "最大", detail: "深度规划，耗时与费用更高" },
];

export default function App() {
  const [view, setView] = useState<View>("overview");
  const [status, setStatus] = useState<Status | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [toast, setToast] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [loginStatus, setLoginStatus] = useState<ChatgptLoginStatus | null>(null);
  const loginWasRunning = useRef(false);

  const refresh = useCallback(async () => {
    try {
      const [nextStatus, nextSettings, nextLoginStatus, nextLogs] = await Promise.all([
        invoke<Status>("get_status"),
        invoke<Settings>("get_settings"),
        invoke<ChatgptLoginStatus>("get_chatgpt_login_status"),
        invoke<LogEntry[]>("get_logs", { source: "listener", max: 80 }),
      ]);
      setStatus(nextStatus);
      setLoginStatus((current) =>
        JSON.stringify(current) === JSON.stringify(nextLoginStatus) ? current : nextLoginStatus,
      );
      setSettings((current) =>
        JSON.stringify(current) === JSON.stringify(nextSettings) ? current : nextSettings,
      );
      setLogs((current) => (current.length === 0 ? nextLogs : current));
      if (loginWasRunning.current && !nextLoginStatus.running) {
        if (nextLoginStatus.error) {
          setError(nextLoginStatus.error);
        } else if (nextLoginStatus.activatedProfileId) {
          const activated = nextSettings.profiles.find(
            (profile) => profile.id === nextLoginStatus.activatedProfileId,
          );
          setToast(`已完成 ChatGPT 授权并切换到 ${activated?.name ?? nextLoginStatus.activatedProfileId}`);
        } else {
          setToast("ChatGPT 授权已完成并保存到本机");
        }
      }
      loginWasRunning.current = nextLoginStatus.running;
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

  useEffect(() => {
    if (!loginStatus?.running) return;
    const timer = window.setInterval(() => void refresh(), 750);
    return () => window.clearInterval(timer);
  }, [loginStatus?.running, refresh]);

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
    const needsRestart = settings
      ? runtimeSettingsChanged(settings, update)
      : false;
    const wasRunning =
      status?.state === "listening" || status?.state === "starting";
    setBusy(true);
    setError(null);
    try {
      const next = await invoke<Settings>("save_settings", { update });
      setSettings(next);
      await refresh();
      setToast(
        needsRestart && wasRunning
          ? "设置已保存，监听器已自动安全重启"
          : "设置已保存",
      );
    } catch (reason) {
      setError(String(reason));
      throw reason;
    } finally {
      setBusy(false);
    }
  }

  async function saveProviderProfile(input: ProviderProfileInput) {
    const wasRunning =
      status?.state === "listening" || status?.state === "starting";
    const previousActive = settings?.profiles.find((profile) => profile.current);
    setBusy(true);
    setError(null);
    try {
      const next = await invoke<Settings>("save_provider_profile", { input });
      setSettings(next);
      await refresh();
      if (wasRunning && previousActive && input.id === previousActive.id) {
        setToast("渠道配置已保存，正在运行的监听器已应用新配置");
      } else {
        setToast("渠道已保存");
      }
      return next;
    } catch (reason) {
      setError(String(reason));
      throw reason;
    } finally {
      setBusy(false);
    }
  }

  async function deleteProviderProfile(id: string) {
    setBusy(true);
    setError(null);
    try {
      const next = await invoke<Settings>("delete_provider_profile", { id });
      setSettings(next);
      await refresh();
      setToast("渠道已删除");
    } catch (reason) {
      setError(String(reason));
      throw reason;
    } finally {
      setBusy(false);
    }
  }

  async function activateProviderProfile(id: string) {
    const wasRunning =
      status?.state === "listening" || status?.state === "starting";
    const target = settings?.profiles.find((profile) => profile.id === id);
    setBusy(true);
    setError(null);
    try {
      const next = await invoke<Settings>("activate_provider_profile", { id });
      setSettings(next);
      await refresh();
      setToast(
        wasRunning
          ? `已切换到 ${target?.name ?? next.activeProfileId}，监听器已自动重启`
          : `已切换到 ${target?.name ?? next.activeProfileId}`,
      );
    } catch (reason) {
      setError(String(reason));
      await refresh();
      throw reason;
    } finally {
      setBusy(false);
    }
  }

  async function testProviderProfile(id: string): Promise<ConnectionResult> {
    setError(null);
    try {
      const result = await invoke<ConnectionResult>("test_provider_profile", { id });
      setToast(result.message);
      return result;
    } catch (reason) {
      setError(String(reason));
      throw reason;
    }
  }

  async function openChatgptLogin(forceNew: boolean, activateProfileId: string | null = null) {
    setError(null);
    try {
      const next = await invoke<ChatgptLoginStatus>("open_chatgpt_login", {
        forceNew,
        activateProfileId,
      });
      setLoginStatus(next);
      loginWasRunning.current = next.running;
      setToast(
        activateProfileId
          ? "已打开浏览器授权，完成后将自动切换渠道"
          : "已打开浏览器授权，完成后会自动保存登录",
      );
      window.setTimeout(() => void refresh(), 1000);
    } catch (reason) {
      setError(String(reason));
      throw reason;
    }
  }

  async function openProviderConsole(protocol: ProviderProfile["protocol"]) {
    setError(null);
    try {
      await invoke("open_provider_console", { protocol });
    } catch (reason) {
      setError(String(reason));
      throw reason;
    }
  }

  async function cancelChatgptLogin() {
    setError(null);
    try {
      const next = await invoke<ChatgptLoginStatus>("cancel_chatgpt_login");
      setLoginStatus(next);
      loginWasRunning.current = false;
      setToast("已取消等待 ChatGPT 授权");
    } catch (reason) {
      setError(String(reason));
      throw reason;
    }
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

  async function beginWindowDrag(event: ReactMouseEvent<HTMLElement>) {
    if (event.button !== 0) return;
    const target = event.target;
    if (target instanceof Element && target.closest("button, input, a, [data-no-drag]")) return;
    try {
      await getCurrentWindow().startDragging();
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
        <header className="topbar" onMouseDown={(event) => void beginWindowDrag(event)}>
          <div className="title-block">
            <span className="title-kicker">Auralis / 桌面控制台</span>
            <h1>让声音直接落地。</h1>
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

        <div className="content-scroll">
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

          {view === "providers" && (
            <ProvidersView
              settings={settings}
              status={status}
              loginStatus={loginStatus}
              busy={busy}
              onSave={(input) => saveProviderProfile(input)}
              onDelete={(id) => deleteProviderProfile(id)}
              onActivate={(id) => activateProviderProfile(id)}
              onTest={(id) => testProviderProfile(id)}
              onOpenLogin={(forceNew, activateProfileId) =>
                openChatgptLogin(forceNew, activateProfileId ?? null)
              }
              onCancelLogin={() => cancelChatgptLogin()}
              onOpenProviderConsole={(protocol) => openProviderConsole(protocol)}
              onOpenTranscriptionSettings={() => setView("settings")}
            />
          )}

          {view === "settings" && (
            <SettingsView
              settings={settings}
              busy={busy}
              onSave={(update) => saveSettings(update)}
              onOpenRuntime={() => void openRuntime()}
              onOpenSettingsFile={() => void openSettingsFile()}
              onManageProviders={() => setView("providers")}
            />
          )}

          {view === "logs" && (
            <LogsView
              initial={logs}
              onOpenLogs={() => void openLogs()}
              onOpenRuntime={() => void openRuntime()}
            />
          )}
        </div>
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
  const activeProfile =
    settings?.profiles.find((profile) => profile.current) ??
    settings?.profiles[0] ??
    null;
  const channelReady = activeProfile?.credentialReady ?? false;
  const voiceReady = settings?.voiceKeySet ?? false;
  const ready = channelReady && voiceReady;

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
              <button className="primary-button" onClick={() => onAction("start")} disabled={busy || !ready}>
                <span className="primary-icon">
                  <MicIcon size={19} />
                </span>
                开始监听
              </button>
            )}
            <button className="text-button" onClick={() => onAction("restart")} disabled={busy || !ready || state === "stopping"}>
              <RefreshIcon size={17} />
              重新启动
            </button>
          </div>

          <div className="hero-warnings">
            {!channelReady && (
              <button className="inline-warning" onClick={() => onNavigate("providers")}>
                {activeProfile
                  ? `当前渠道「${activeProfile.name}」尚未就绪`
                  : "还没有可用的模型渠道"}
                <ArrowIcon size={15} />
              </button>
            )}
            {!voiceReady && (
              <button className="inline-warning" onClick={() => onNavigate("settings")}>
                语音转写尚未配置 DeepSeek ASR Key
                <ArrowIcon size={15} />
              </button>
            )}
          </div>
          {status?.error && (
            <div className="runtime-error" role="alert">{status.error}</div>
          )}

          <div className="hero-meta">
            <span>
              <ShieldIcon size={15} />
              {status?.elevated ? "管理员权限已就绪" : "管理员权限未就绪"}
            </span>
            <span>{activeProfile?.name ?? status?.provider ?? "模型渠道"}</span>
            <span>{activeProfile?.model ?? status?.model ?? "未配置模型"}</span>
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
              <span>操作渠道</span>
              <button onClick={() => onNavigate("providers")}>切换</button>
            </div>
            <div className="provider-line">
              <span className={`provider-mark ${providerToneClass(activeProfile)}`}>
                {providerGlyph(activeProfile)}
              </span>
              <div>
                <strong>{activeProfile?.name ?? "尚未配置"}</strong>
                <span>
                  {activeProfile
                    ? `${authLabel(activeProfile.auth)} · ${protocolLabel(activeProfile.protocol)}`
                    : "请添加模型渠道"}
                </span>
              </div>
              <span className={`ready-dot ${channelReady ? "is-ready" : ""}`} />
            </div>
            <div className="side-facts">
              <div>
                <span>渠道凭据</span>
                <strong>{activeProfile?.credentialLabel ?? "未配置"}</strong>
              </div>
              <div>
                <span>语音 ASR</span>
                <strong>{voiceReady ? settings?.voiceKeyMasked : "未配置"}</strong>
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
  onOpenRuntime: () => void;
  onOpenSettingsFile: () => void;
  onManageProviders: () => void;
};

type SettingsDraft = {
  endpointMs: number;
  threshold: number;
  preRollMs: number;
  autoStart: boolean;
  launchAtLogin: boolean;
  minimizeToTray: boolean;
  proxyMode: ProxyMode;
  proxyUrl: string;
  goOnS: number;
  film: boolean;
  deepseekEffort: DeepSeekEffort;
  deepseekTwice: boolean;
  plainAfterMs: number;
  voiceApiKey: string;
};

function SettingsView({
  settings,
  busy,
  onSave,
  onOpenRuntime,
  onOpenSettingsFile,
  onManageProviders,
}: SettingsViewProps) {
  const [draft, setDraft] = useState<SettingsDraft | null>(null);

  useEffect(() => {
    if (!settings) return;
    setDraft({
      endpointMs: settings.endpointMs,
      threshold: settings.threshold,
      preRollMs: settings.preRollMs,
      autoStart: settings.autoStart,
      launchAtLogin: settings.launchAtLogin,
      minimizeToTray: settings.minimizeToTray,
      proxyMode: settings.proxyMode,
      proxyUrl: settings.proxyUrl,
      goOnS: settings.goOnS,
      film: settings.film,
      deepseekEffort: settings.deepseekEffort,
      deepseekTwice: settings.deepseekTwice,
      plainAfterMs: settings.plainAfterMs,
      voiceApiKey: "",
    });
  }, [settings]);

  if (!settings || !draft) {
    return <div className="loading">正在读取设置</div>;
  }

  function set<K extends keyof SettingsDraft>(key: K, value: SettingsDraft[K]) {
    setDraft((current) => (current ? { ...current, [key]: value } : current));
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!draft) return;
    try {
      const { voiceApiKey, ...launcher } = draft;
      await onSave({
        ...launcher,
        voiceApiKey: voiceApiKey.trim() || null,
      });
    } catch {
      // The parent keeps the error visible and the user's draft intact.
    }
  }

  async function removeVoiceKey() {
    if (!draft || !settings?.voiceKeySet) return;
    if (!window.confirm("确认移除本机保存的 DeepSeek ASR Key？移除后持续监听将无法启动。")) {
      return;
    }
    try {
      const { voiceApiKey: _voiceApiKey, ...launcher } = draft;
      await onSave({ ...launcher, voiceApiKey: "" });
    } catch {
      // The parent exposes the error.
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
            <p className="field-hint">运行中修改语音节奏会自动安全重启；更换 ASR Key 后请重新启动监听。</p>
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

          <section className="form-section form-section-optimization">
            <div className="form-heading">
              <span>03</span>
              <div>
                <h3>执行策略与网络</h3>
                <p>在响应速度、稳定性和费用之间调到适合你的平衡。</p>
              </div>
            </div>

            <div className="settings-subgroup">
              <div className="subgroup-title">
                <strong>网络代理</strong>
                <span>操作模型、ChatGPT 授权回连与实时对话使用此路由；浏览器页面与 DeepSeek ASR 转写继续使用各自连接设置。</span>
              </div>
              <div className="proxy-choice" role="group" aria-label="网络代理模式">
                {proxyModes.map(({ id, label, detail }) => (
                  <button
                    key={id}
                    type="button"
                    className={`proxy-option ${draft.proxyMode === id ? "is-active" : ""}`}
                    onClick={() => set("proxyMode", id)}
                    aria-pressed={draft.proxyMode === id}
                  >
                    <span className="proxy-radio" aria-hidden="true" />
                    <strong>{label}</strong>
                    <em>{detail}</em>
                  </button>
                ))}
              </div>
              {draft.proxyMode === "custom" && (
                <label className="field proxy-address">
                  <span>HTTP 代理地址</span>
                  <input
                    value={draft.proxyUrl}
                    placeholder="http://127.0.0.1:7890"
                    onChange={(event) => set("proxyUrl", event.target.value)}
                    autoComplete="off"
                    spellCheck={false}
                  />
                </label>
              )}
              <p className="field-hint">自定义模式只接受不含用户名、密码与路径的 HTTP 代理。</p>
            </div>

            <div className="settings-subgroup">
              <div className="subgroup-title">
                <strong>执行节奏与成本</strong>
                <span>保存后立即应用到新会话，并持久保留这些偏好。</span>
              </div>
              <div className="execution-field">
                <div className="execution-label">
                  <strong>DeepSeek 推理强度</strong>
                  <span>只影响 DeepSeek 协议渠道的常规请求；无推理回退始终关闭推理。</span>
                </div>
                <div
                  className="proxy-choice effort-choice"
                  role="group"
                  aria-label="DeepSeek 推理强度"
                >
                  {deepSeekEfforts.map(({ id, label, detail }) => (
                    <button
                      key={id}
                      type="button"
                      className={`proxy-option ${draft.deepseekEffort === id ? "is-active" : ""}`}
                      onClick={() => set("deepseekEffort", id)}
                      aria-pressed={draft.deepseekEffort === id}
                    >
                      <span className="proxy-radio" aria-hidden="true" />
                      <strong>{label}</strong>
                      <em>{detail}</em>
                    </button>
                  ))}
                </div>
              </div>
              <div className="field-grid">
                <label className="field">
                  <span>接管后自动恢复</span>
                  <div className="input-unit">
                    <input
                      type="number"
                      min={0}
                      max={3600}
                      step={0.5}
                      value={draft.goOnS}
                      onChange={(event) => set("goOnS", Number(event.target.value))}
                    />
                    <em>s</em>
                  </div>
                </label>
                <label className="field">
                  <span>无推理回退延迟</span>
                  <div className="input-unit">
                    <input
                      type="number"
                      min={0}
                      max={60000}
                      step={500}
                      value={draft.plainAfterMs}
                      onChange={(event) => set("plainAfterMs", Number(event.target.value))}
                    />
                    <em>ms</em>
                  </div>
                </label>
              </div>
              <p className="field-hint">
                恢复间隔填 0 表示等待下一次语音；回退延迟填 500–60000，填 0 可关闭。
              </p>
              <div className="toggle-list optimization-toggles">
                <Toggle
                  label="内存画面回放"
                  detail="保留约 20 秒画面变化供 watch 回看，只存内存、不写入磁盘"
                  checked={draft.film}
                  onChange={(value) => set("film", value)}
                />
                <Toggle
                  label="DeepSeek 极速竞速"
                  detail="同时发出两份截图请求，首个安全动作生效；费用约增至两倍"
                  checked={draft.deepseekTwice}
                  onChange={(value) => set("deepseekTwice", value)}
                />
              </div>
            </div>
            <p className="field-hint optimization-restart-note">
              保存后，如果监听器正在运行且这些参数发生变化，会自动安全重启一次。
            </p>
          </section>
        </div>

        <aside className="settings-side">
          <section className="key-panel">
            <div className="side-title">
              <span>语音转写 · DeepSeek ASR</span>
              <span className={`ready-dot ${settings.voiceKeySet ? "is-ready" : ""}`} />
            </div>
            <p>
              持续免按键监听会先用 DeepSeek ASR 把语音转成文字。它与“模型渠道”分别配置；
              ChatGPT 订阅不包含语音转写。Key 只保存在本机 <code>.env</code> 中，不会显示在日志里。
            </p>
            <label className="field">
              <span>{settings.voiceKeySet ? "更换 DeepSeek ASR Key" : "粘贴 DeepSeek ASR Key"}</span>
              <input
                type="password"
                value={draft.voiceApiKey}
                placeholder={settings.voiceKeySet ? `已保存 ${settings.voiceKeyMasked}，留空不修改` : "sk-..."}
                onChange={(event) => set("voiceApiKey", event.target.value)}
                autoComplete="off"
                spellCheck={false}
              />
            </label>
            <div className="key-actions">
              <button type="button" className="text-button" onClick={onManageProviders}>
                管理模型渠道
                <ArrowIcon size={15} />
              </button>
              <span className={settings.voiceKeySet ? "key-state is-ready" : "key-state"}>
                {settings.voiceKeySet ? "转写已就绪" : "等待配置"}
              </span>
            </div>
            {settings.voiceKeySet && (
              <button type="button" className="text-button remove-key-button" onClick={() => void removeVoiceKey()} disabled={busy}>
                移除已保存的转写 Key
              </button>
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

function providerToneClass(profile: ProviderProfile | null) {
  if (profile?.auth === "chatgpt") return "mark-chatgpt";
  return profile?.protocol === "deepseek" ? "mark-deepseek" : "mark-openai";
}

function providerGlyph(profile: ProviderProfile | null) {
  if (!profile) return "A";
  if (profile.auth === "chatgpt") return "C";
  if (profile.protocol === "deepseek") return "D";
  if (profile.builtIn) return "O";
  const letter = profile.name.trim().match(/[A-Za-z0-9\u4e00-\u9fff]/)?.[0];
  return letter ? letter.toUpperCase() : "A";
}

function authLabel(auth: ProviderProfile["auth"]) {
  return auth === "chatgpt" ? "ChatGPT 订阅" : "API Key";
}

function protocolLabel(protocol: ProviderProfile["protocol"]) {
  return protocol === "openai" ? "OpenAI 协议" : "DeepSeek 协议";
}

function runtimeSettingsChanged(settings: Settings, update: SettingsUpdate) {
  return (
    settings.endpointMs !== update.endpointMs ||
    settings.threshold !== update.threshold ||
    settings.preRollMs !== update.preRollMs ||
    settings.proxyMode !== update.proxyMode ||
    settings.proxyUrl !== update.proxyUrl.trim() ||
    settings.goOnS !== update.goOnS ||
    settings.film !== update.film ||
    settings.deepseekEffort !== update.deepseekEffort ||
    settings.deepseekTwice !== update.deepseekTwice ||
    settings.plainAfterMs !== update.plainAfterMs
  );
}
