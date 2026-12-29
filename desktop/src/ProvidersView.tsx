import { useEffect, useState, type FormEvent } from "react";
import {
  ArrowIcon,
  CheckIcon,
  CloseIcon,
  EditIcon,
  PlusIcon,
  SparkIcon,
  TrashIcon,
} from "./Icon";
import type {
  ChatgptLoginStatus,
  ConnectionResult,
  ProviderAuth,
  ProviderProfile,
  ProviderProfileInput,
  ProviderProtocol,
  Settings,
  Status,
} from "./types";

const OPENAI_URL = "https://api.openai.com/v1";
const DEEPSEEK_URL = "https://api.deepseek.com";

type ProvidersViewProps = {
  settings: Settings | null;
  status: Status | null;
  loginStatus: ChatgptLoginStatus | null;
  busy: boolean;
  onSave: (input: ProviderProfileInput) => Promise<Settings>;
  onDelete: (id: string) => Promise<void>;
  onActivate: (id: string) => Promise<void>;
  onTest: (id: string) => Promise<ConnectionResult>;
  onOpenLogin: (forceNew: boolean, activateProfileId?: string | null) => Promise<void>;
  onCancelLogin: () => Promise<void>;
  onOpenProviderConsole: (protocol: ProviderProtocol) => Promise<void>;
  onOpenTranscriptionSettings: () => void;
};

type DialogState =
  | { mode: "create" }
  | { mode: "edit"; id: string; activateAfterSave?: boolean };

type PendingAction = string | null;

export function ProvidersView({
  settings,
  status,
  loginStatus,
  busy,
  onSave,
  onDelete,
  onActivate,
  onTest,
  onOpenLogin,
  onCancelLogin,
  onOpenProviderConsole,
  onOpenTranscriptionSettings,
}: ProvidersViewProps) {
  const [dialog, setDialog] = useState<DialogState | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<ProviderProfile | null>(null);
  const [pending, setPending] = useState<PendingAction>(null);
  const [testResults, setTestResults] = useState<Record<string, ConnectionResult>>({});

  if (!settings) {
    return <div className="loading">正在读取渠道配置</div>;
  }

  const active = settings.profiles.find((profile) => profile.current) ?? settings.profiles[0];
  const editing =
    dialog?.mode === "edit"
      ? settings.profiles.find((profile) => profile.id === dialog.id) ?? null
      : null;
  const chatgptReady = settings.profiles.some(
    (profile) => profile.auth === "chatgpt" && profile.credentialReady,
  );
  const listening = status?.state === "listening" || status?.state === "starting";
  const authorizationTarget = loginStatus?.targetProfileId
    ? settings.profiles.find((profile) => profile.id === loginStatus.targetProfileId) ?? null
    : null;
  const authorizationRunning = Boolean(loginStatus?.running);

  async function runTest(profile: ProviderProfile) {
    setPending(`test:${profile.id}`);
    try {
      const result = await onTest(profile.id);
      setTestResults((current) => ({ ...current, [profile.id]: result }));
    } catch (reason) {
      setTestResults((current) => ({
        ...current,
        [profile.id]: {
          ok: false,
          message: String(reason),
          latencyMs: null,
        },
      }));
    } finally {
      setPending(null);
    }
  }

  async function switchProfile(profile: ProviderProfile) {
    if (profile.current || pending || authorizationRunning) return;
    if (profile.auth === "chatgpt" && !profile.credentialReady) {
      setPending(`authorize:${profile.id}`);
      try {
        await onOpenLogin(false, profile.id);
      } catch {
        // App keeps the actionable backend error visible.
      } finally {
        setPending(null);
      }
      return;
    }
    if (!profile.credentialReady) {
      setDialog({ mode: "edit", id: profile.id, activateAfterSave: true });
      return;
    }
    setPending(`activate:${profile.id}`);
    try {
      await onActivate(profile.id);
      setTestResults((current) => {
        const next = { ...current };
        delete next[profile.id];
        return next;
      });
    } finally {
      setPending(null);
    }
  }

  async function confirmDelete() {
    if (!deleteTarget || pending) return;
    setPending(`delete:${deleteTarget.id}`);
    try {
      await onDelete(deleteTarget.id);
      setDeleteTarget(null);
    } finally {
      setPending(null);
    }
  }

  return (
    <div className="providers">
      <div className="settings-head provider-head">
        <div>
          <span className="section-kicker">模型渠道</span>
          <h2>让每个模型各司其职。</h2>
          <p className="provider-head-copy">
            保存多个操作模型渠道，一键切换。监听运行时，切换会自动应用并安全重启。
          </p>
        </div>
        <button className="primary-button add-channel-button" onClick={() => setDialog({ mode: "create" })}>
          <span className="primary-icon">
            <PlusIcon size={18} />
          </span>
          添加渠道
        </button>
      </div>

      {(authorizationRunning || loginStatus?.error) && (
        <div
          className={`provider-login-banner ${loginStatus?.error ? "is-error" : ""}`}
          role={loginStatus?.error ? "alert" : "status"}
        >
          {authorizationRunning ? (
            <>
              <span className="button-spinner" />
              <div>
                <strong>
                  正在等待{authorizationTarget ? `「${authorizationTarget.name}」` : " ChatGPT"} 浏览器授权
                </strong>
                <p>请在弹出的 OpenAI 页面完成登录并同意授权。完成后软件会自动保存凭据并切换渠道。</p>
              </div>
              <button
                type="button"
                className="ghost-button login-banner-cancel"
                onClick={() => void onCancelLogin()}
              >
                取消等待
              </button>
            </>
          ) : (
            <div>
              <strong>授权未完成</strong>
              <p>{loginStatus?.error}</p>
            </div>
          )}
        </div>
      )}

      <section className="provider-summary" aria-label="当前渠道与语音转写">
        {active ? (
          <div className={`current-provider-card tone-${providerTone(active)}`}>
            <div className="summary-eyebrow">
              <span className="summary-live-dot" />
              当前操作渠道
            </div>
            <div className="current-provider-main">
              <span className={`provider-mark provider-mark-large ${toneClass(active)}`}>
                {providerGlyph(active)}
              </span>
              <div>
                <h3>{active.name}</h3>
                <p>
                  {authLabel(active.auth)} · {protocolLabel(active.protocol)}
                </p>
              </div>
              <span className={`provider-ready-badge ${active.credentialReady ? "is-ready" : ""}`}>
                <span />
                {active.credentialReady ? "凭据已就绪" : "等待配置"}
              </span>
            </div>
            <div className="current-provider-facts">
              <div>
                <span>模型</span>
                <strong>{active.model}</strong>
              </div>
              <div>
                <span>凭据</span>
                <strong>{active.credentialLabel}</strong>
              </div>
              <div>
                <span>接口</span>
                <strong>{shortHost(active.baseUrl)}</strong>
              </div>
            </div>
          </div>
        ) : (
          <div className="current-provider-card is-empty">
            <SparkIcon size={24} />
            <div>
              <h3>还没有模型渠道</h3>
              <p>添加一个 API Key 渠道或 ChatGPT 订阅渠道即可开始。</p>
            </div>
          </div>
        )}

        <div className={`voice-channel-card ${settings.voiceKeySet ? "is-ready" : ""}`}>
          <div className="summary-eyebrow">
            <span className="summary-live-dot" />
            语音转写通道
          </div>
          <div className="voice-card-title">
            <strong>{settings.transcriptionProvider}</strong>
            <span className={`provider-ready-badge ${settings.voiceKeySet ? "is-ready" : ""}`}>
              <span />
              {settings.voiceKeySet ? "已就绪" : "待配置"}
            </span>
          </div>
          <p>
            持续免按键监听使用 DeepSeek ASR 将语音转成文字。ChatGPT 订阅与模型 API 不包含语音转写。
          </p>
          <button className="text-button voice-settings-link" onClick={onOpenTranscriptionSettings}>
            {settings.voiceKeySet ? `管理转写 Key · ${settings.voiceKeyMasked}` : "配置 DeepSeek ASR Key"}
            <ArrowIcon size={15} />
          </button>
        </div>
      </section>

      <div className="providers-section-head">
        <div>
          <span className="section-kicker">渠道列表</span>
          <h3>{settings.profiles.length} 个可用配置</h3>
        </div>
        <p>
          {listening
            ? "监听器正在运行，切换渠道后会自动重启以加载新配置。"
            : "选择任意渠道一键设为当前，下一次监听立即使用。"}
        </p>
      </div>

      <section className="providers-grid" aria-label="模型渠道列表">
        {settings.profiles.map((profile) => {
          const testing = pending === `test:${profile.id}`;
          const authorizing =
            authorizationRunning && loginStatus?.targetProfileId === profile.id;
          const activating = pending === `activate:${profile.id}` || authorizing;
          const result = testResults[profile.id];
          return (
            <article
              className={`provider-card ${profile.current ? "is-current" : ""} tone-${providerTone(profile)}`}
              key={profile.id}
            >
              <div className="provider-card-glow" aria-hidden="true" />
              <header className="provider-card-head">
                <span className={`provider-mark ${toneClass(profile)}`}>{providerGlyph(profile)}</span>
                <div className="provider-card-title">
                  <div>
                    <h4>{profile.name}</h4>
                    {profile.current && (
                      <span className="current-chip">
                        <CheckIcon size={12} />
                        当前使用
                      </span>
                    )}
                  </div>
                  <p>{profile.builtIn ? "内置模板" : "自定义渠道"}</p>
                </div>
                <span className={`ready-dot card-ready-dot ${profile.credentialReady ? "is-ready" : ""}`} />
              </header>

              <div className="provider-model">
                <span>MODEL</span>
                <code>{profile.model}</code>
              </div>

              <div className="provider-tags">
                <span>{authLabel(profile.auth)}</span>
                <span>{protocolLabel(profile.protocol)}</span>
              </div>

              <dl className="provider-card-facts">
                <div>
                  <dt>凭据</dt>
                  <dd className={profile.credentialReady ? "is-ready" : ""}>
                    {profile.credentialLabel}
                  </dd>
                </div>
                <div>
                  <dt>接口</dt>
                  <dd title={profile.baseUrl}>{shortHost(profile.baseUrl)}</dd>
                </div>
              </dl>

              {result && (
                <div className={`provider-test-result ${result.ok ? "is-ok" : "is-bad"}`} role="status">
                  <span />
                  {result.message}
                </div>
              )}

              <footer className="provider-card-actions">
                {profile.current ? (
                  <button className="switch-button is-current" disabled>
                    <CheckIcon size={15} />
                    正在使用
                  </button>
                ) : (
                  <button
                    className="switch-button"
                    onClick={() => void switchProfile(profile)}
                    disabled={busy || pending !== null || authorizationRunning}
                  >
                    {activating ? <span className="button-spinner" /> : <SparkIcon size={15} />}
                    {authorizing
                      ? "等待授权"
                      : profile.auth === "chatgpt" && !profile.credentialReady
                        ? "授权并切换"
                        : profile.auth === "apiKey" && !profile.credentialReady
                          ? "配置并切换"
                          : activating
                            ? "正在切换"
                            : "一键切换"}
                  </button>
                )}
                <div className="provider-card-tools">
                  <button
                    className="provider-tool-button"
                    onClick={() => void runTest(profile)}
                    disabled={busy || pending !== null || !profile.credentialReady}
                    title={profile.credentialReady ? "测试当前渠道连接" : "请先配置该渠道凭据"}
                  >
                    {testing ? <span className="button-spinner" /> : "测试"}
                  </button>
                  <button
                    className="provider-tool-button icon-only"
                    onClick={() => setDialog({ mode: "edit", id: profile.id })}
                    disabled={busy || pending !== null || authorizationRunning}
                    aria-label={`编辑 ${profile.name}`}
                    title="编辑渠道"
                  >
                    <EditIcon size={15} />
                  </button>
                  <button
                    className="provider-tool-button icon-only danger"
                    onClick={() => setDeleteTarget(profile)}
                    disabled={busy || pending !== null || authorizationRunning || profile.current}
                    aria-label={`删除 ${profile.name}`}
                    title={profile.current ? "当前渠道不能删除，请先切换" : "删除渠道"}
                  >
                    <TrashIcon size={15} />
                  </button>
                </div>
              </footer>
            </article>
          );
        })}
      </section>

      {dialog && (
        <ProviderDialog
          key={dialog.mode === "edit" ? `edit-${dialog.id}` : "create"}
          profile={editing}
          busy={busy}
          chatgptReady={chatgptReady}
          loginStatus={loginStatus}
          activateAfterSave={
            dialog.mode === "edit" ? Boolean(dialog.activateAfterSave) : false
          }
          onClose={() => setDialog(null)}
          onOpenLogin={onOpenLogin}
          onCancelLogin={onCancelLogin}
          onOpenProviderConsole={onOpenProviderConsole}
          onSave={async (input) => {
            const next = await onSave(input);
            if (dialog.mode === "edit" && dialog.activateAfterSave) {
              const target = next.profiles.find((profile) => profile.id === dialog.id);
              if (!target?.credentialReady) {
                throw new Error("凭据尚未保存成功，暂时无法切换渠道。");
              }
              setPending(`activate:${dialog.id}`);
              try {
                await onActivate(dialog.id);
              } finally {
                setPending(null);
              }
            }
            setDialog(null);
          }}
        />
      )}

      {deleteTarget && (
        <DeleteDialog
          profile={deleteTarget}
          busy={pending === `delete:${deleteTarget.id}`}
          onCancel={() => setDeleteTarget(null)}
          onConfirm={() => void confirmDelete()}
        />
      )}
    </div>
  );
}

function ProviderDialog({
  profile,
  busy,
  chatgptReady,
  loginStatus,
  activateAfterSave,
  onClose,
  onOpenLogin,
  onCancelLogin,
  onOpenProviderConsole,
  onSave,
}: {
  profile: ProviderProfile | null;
  busy: boolean;
  chatgptReady: boolean;
  loginStatus: ChatgptLoginStatus | null;
  activateAfterSave: boolean;
  onClose: () => void;
  onOpenLogin: (forceNew: boolean, activateProfileId?: string | null) => Promise<void>;
  onCancelLogin: () => Promise<void>;
  onOpenProviderConsole: (protocol: ProviderProtocol) => Promise<void>;
  onSave: (input: ProviderProfileInput) => Promise<void>;
}) {
  const editing = Boolean(profile);
  const [draft, setDraft] = useState<ProviderDraft>(() => initialDraft(profile));
  const [saving, setSaving] = useState(false);
  const [openingLogin, setOpeningLogin] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [loginMessage, setLoginMessage] = useState<string | null>(null);
  const loginRunning = Boolean(loginStatus?.running);

  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape" && !saving) onClose();
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose, saving]);

  function chooseProtocol(protocol: ProviderProtocol) {
    setDraft((current) => {
      const nextAuth = protocol === "deepseek" ? "apiKey" : current.auth;
      const oldDefaultModel = defaultModel(current.protocol);
      const oldDefaultUrl = defaultUrl(current.protocol);
      return {
        ...current,
        protocol,
        auth: nextAuth,
        model:
          !current.model || current.model === oldDefaultModel
            ? defaultModel(protocol)
            : current.model,
        baseUrl:
          !current.baseUrl ||
          current.baseUrl === oldDefaultUrl ||
          nextAuth === "chatgpt"
            ? nextAuth === "chatgpt"
              ? OPENAI_URL
              : defaultUrl(protocol)
            : current.baseUrl,
      };
    });
  }

  function chooseAuth(auth: ProviderAuth) {
    setDraft((current) => {
      if (auth === "chatgpt") {
        return {
          ...current,
          auth,
          protocol: "openai",
          baseUrl: OPENAI_URL,
          model:
            current.protocol === "deepseek" && current.model === defaultModel("deepseek")
              ? defaultModel("openai")
              : current.model,
        };
      }
      return {
        ...current,
        auth,
        baseUrl:
          current.auth === "chatgpt" && current.baseUrl === OPENAI_URL
            ? defaultUrl(current.protocol)
            : current.baseUrl,
      };
    });
  }

  async function openLogin() {
    setOpeningLogin(true);
    setLoginMessage(null);
    setError(null);
    try {
      const forceNew = chatgptReady;
      await onOpenLogin(forceNew);
      setLoginMessage("浏览器授权已打开，请完成登录并同意授权。软件会自动保存凭据。");
    } catch (reason) {
      setError(String(reason));
    } finally {
      setOpeningLogin(false);
    }
  }

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (saving || busy) return;
    const validation = validateDraft(draft);
    if (validation) {
      setError(validation);
      return;
    }
    setSaving(true);
    setError(null);
    try {
      const useKey =
        draft.auth === "apiKey" && !draft.clearApiKey && draft.apiKey.trim().length > 0;
      await onSave({
        id: profile?.id ?? null,
        name: draft.name.trim(),
        protocol: draft.protocol,
        auth: draft.auth,
        model: draft.model.trim(),
        baseUrl: draft.auth === "chatgpt" ? OPENAI_URL : draft.baseUrl.trim(),
        apiKey: useKey ? draft.apiKey.trim() : null,
        clearApiKey: draft.auth === "apiKey" && draft.clearApiKey,
      });
    } catch (reason) {
      setError(String(reason));
    } finally {
      setSaving(false);
    }
  }

  const savedKeyLabel =
    profile?.auth === "apiKey" && profile.credentialReady ? profile.credentialLabel : null;

  return (
    <div
      className="modal-backdrop"
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget && !saving) onClose();
      }}
    >
      <section
        className="provider-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="provider-dialog-title"
      >
        <header className="dialog-head">
          <div>
            <span className="section-kicker">{editing ? "编辑渠道" : "新增渠道"}</span>
            <h3 id="provider-dialog-title">
              {activateAfterSave
                ? `连接 ${profile?.name}`
                : editing
                  ? `调整 ${profile?.name}`
                  : "接入一个新的模型渠道"}
            </h3>
          </div>
          <button
            type="button"
            className="dialog-close"
            onClick={onClose}
            disabled={saving}
            aria-label="关闭对话框"
          >
            <CloseIcon size={18} />
          </button>
        </header>

        <form onSubmit={(event) => void submit(event)}>
          {activateAfterSave && (
            <div className="provider-activation-hint" role="status">
              <SparkIcon size={16} />
              <div>
                <strong>先补齐凭据，再自动切换</strong>
                <p>保存成功后会立即切换到该渠道；如果监听器正在运行，也会自动安全重启。</p>
              </div>
            </div>
          )}

          <label className="dialog-field">
            <span>渠道名称</span>
            <input
              value={draft.name}
              onChange={(event) => setDraft((current) => ({ ...current, name: event.target.value }))}
              placeholder="例如：团队视觉网关"
              maxLength={64}
              autoFocus={!activateAfterSave}
            />
          </label>

          <fieldset className="dialog-fieldset">
            <legend>接口协议</legend>
            <div className="choice-grid two">
              <button
                type="button"
                className={`choice-card ${draft.protocol === "openai" ? "is-selected" : ""}`}
                onClick={() => chooseProtocol("openai")}
              >
                <span className="choice-mark">O</span>
                <span>
                  <strong>OpenAI 兼容</strong>
                  <em>官方 API、ChatGPT 订阅或兼容网关</em>
                </span>
              </button>
              <button
                type="button"
                className={`choice-card ${draft.protocol === "deepseek" ? "is-selected" : ""}`}
                onClick={() => chooseProtocol("deepseek")}
              >
                <span className="choice-mark">D</span>
                <span>
                  <strong>DeepSeek</strong>
                  <em>DeepSeek Responses 协议</em>
                </span>
              </button>
            </div>
          </fieldset>

          {draft.protocol === "openai" && (
            <fieldset className="dialog-fieldset">
              <legend>认证方式</legend>
              <div className="auth-options">
                <button
                  type="button"
                  className={draft.auth === "apiKey" ? "is-selected" : ""}
                  onClick={() => chooseAuth("apiKey")}
                >
                  API Key
                </button>
                <button
                  type="button"
                  className={draft.auth === "chatgpt" ? "is-selected" : ""}
                  onClick={() => chooseAuth("chatgpt")}
                >
                  ChatGPT 订阅
                </button>
              </div>
            </fieldset>
          )}

          <div className="dialog-field-row">
            <label className="dialog-field">
              <span>模型 ID</span>
              <input
                value={draft.model}
                onChange={(event) => setDraft((current) => ({ ...current, model: event.target.value }))}
                placeholder={defaultModel(draft.protocol)}
                list={`auralis-models-${draft.protocol}`}
                maxLength={160}
                spellCheck={false}
              />
              <datalist id={`auralis-models-${draft.protocol}`}>
                <option value="gpt-6.1-terra" />
                <option value="gpt-6-luna" />
                <option value="deepseek-flash" />
              </datalist>
            </label>
            <label className="dialog-field">
              <span>接口地址</span>
              <input
                value={draft.auth === "chatgpt" ? OPENAI_URL : draft.baseUrl}
                onChange={(event) => setDraft((current) => ({ ...current, baseUrl: event.target.value }))}
                placeholder={defaultUrl(draft.protocol)}
                disabled={draft.auth === "chatgpt"}
                spellCheck={false}
              />
            </label>
          </div>

          {draft.auth === "apiKey" && (
            <div className="dialog-key-section">
              <label className="dialog-field">
                <span>{savedKeyLabel ? "更换 API Key" : "API Key（可稍后填写）"}</span>
                <input
                  type="password"
                  value={draft.apiKey}
                  onChange={(event) =>
                    setDraft((current) => ({
                      ...current,
                      apiKey: event.target.value,
                      clearApiKey: false,
                    }))
                  }
                  disabled={draft.clearApiKey}
                  placeholder={savedKeyLabel ? `已保存 ${savedKeyLabel}，留空不变` : "粘贴渠道 API Key"}
                  autoComplete="off"
                  spellCheck={false}
                  autoFocus={activateAfterSave}
                />
              </label>
              {savedKeyLabel && (
                <label className="clear-key-option">
                  <input
                    type="checkbox"
                    checked={draft.clearApiKey}
                    onChange={(event) =>
                      setDraft((current) => ({
                        ...current,
                        clearApiKey: event.target.checked,
                        apiKey: event.target.checked ? "" : current.apiKey,
                      }))
                    }
                  />
                  <span>
                    <strong>移除已保存的 Key</strong>
                    <em>移除后需要重新填写才能启动该渠道</em>
                  </span>
                </label>
              )}
              <div className="dialog-hint-row">
                <p className="dialog-hint">
                  Key 保存在本机运行目录的 <code>.env</code> 中，每个渠道使用独立变量，不会回显或写入日志。
                  {draft.auth === "apiKey" &&
                    draft.protocol === "openai" &&
                    draft.baseUrl === OPENAI_URL &&
                    " OpenAI API 使用独立的 API Key，不复用 ChatGPT 订阅授权。"}
                </p>
                {canOpenKeyConsole(draft.protocol, draft.baseUrl) && (
                  <button
                    type="button"
                    className="text-button dialog-console-link"
                    onClick={() => void onOpenProviderConsole(draft.protocol)}
                  >
                    获取官方 API Key
                    <ArrowIcon size={14} />
                  </button>
                )}
              </div>
            </div>
          )}

          {draft.auth === "chatgpt" && (
            <div
              className={`chatgpt-login-panel ${
                loginRunning
                  ? "is-running"
                  : loginStatus?.error
                    ? "is-error"
                    : chatgptReady
                      ? "is-ready"
                      : ""
              }`}
            >
              <span className="login-panel-icon">C</span>
              <div>
                <strong>
                  {loginRunning
                    ? "正在等待浏览器授权"
                    : chatgptReady
                      ? "已检测到本机 ChatGPT 登录"
                      : "尚未登录 ChatGPT 订阅"}
                </strong>
                <p>订阅用于操作模型请求，不包含语音转写；语音仍需 DeepSeek ASR Key。</p>
                {loginRunning ? (
                  <button
                    type="button"
                    className="text-button"
                    onClick={() => void onCancelLogin()}
                  >
                    取消等待
                    <ArrowIcon size={15} />
                  </button>
                ) : (
                  <button
                    type="button"
                    className="text-button"
                    onClick={() => void openLogin()}
                    disabled={openingLogin}
                  >
                    {openingLogin
                      ? "正在打开登录窗口"
                      : chatgptReady
                        ? "重新登录 ChatGPT"
                        : "打开 ChatGPT 登录"}
                    <ArrowIcon size={15} />
                  </button>
                )}
                {loginStatus?.error && <small className="is-error">{loginStatus.error}</small>}
                {!loginStatus?.error &&
                  (loginRunning || !chatgptReady ? (
                    loginMessage && <small>{loginMessage}</small>
                  ) : (
                    <small>本机已保存有效的 ChatGPT 订阅授权。</small>
                  ))}
              </div>
            </div>
          )}

          {error && <div className="dialog-error" role="alert">{error}</div>}

          <footer className="dialog-actions">
            <button type="button" className="ghost-button" onClick={onClose} disabled={saving}>
              取消
            </button>
            <button type="submit" className="primary-button dialog-submit" disabled={saving || busy}>
              {saving ? <span className="button-spinner is-dark" /> : <CheckIcon size={17} />}
              {saving
                ? activateAfterSave
                  ? "正在连接"
                  : "正在保存"
                : activateAfterSave
                  ? "保存并切换"
                  : "保存渠道"}
            </button>
          </footer>
        </form>
      </section>
    </div>
  );
}

function DeleteDialog({
  profile,
  busy,
  onCancel,
  onConfirm,
}: {
  profile: ProviderProfile;
  busy: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape" && !busy) onCancel();
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [busy, onCancel]);

  return (
    <div
      className="modal-backdrop"
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget && !busy) onCancel();
      }}
    >
      <section className="confirm-dialog" role="alertdialog" aria-modal="true" aria-labelledby="delete-title">
        <span className="confirm-icon">
          <TrashIcon size={20} />
        </span>
        <h3 id="delete-title">删除“{profile.name}”？</h3>
        <p>
          将同时移除该渠道独占的本机 API Key。已生成的会话日志不会受影响，此操作无法撤销。
        </p>
        <div className="dialog-actions">
          <button type="button" className="ghost-button" onClick={onCancel} disabled={busy}>
            保留渠道
          </button>
          <button type="button" className="danger-button" onClick={onConfirm} disabled={busy}>
            {busy ? <span className="button-spinner" /> : <TrashIcon size={15} />}
            {busy ? "正在删除" : "确认删除"}
          </button>
        </div>
      </section>
    </div>
  );
}

type ProviderDraft = {
  name: string;
  protocol: ProviderProtocol;
  auth: ProviderAuth;
  model: string;
  baseUrl: string;
  apiKey: string;
  clearApiKey: boolean;
};

function initialDraft(profile: ProviderProfile | null): ProviderDraft {
  if (profile) {
    return {
      name: profile.name,
      protocol: profile.protocol,
      auth: profile.auth,
      model: profile.model,
      baseUrl: profile.baseUrl,
      apiKey: "",
      clearApiKey: false,
    };
  }
  return {
    name: "",
    protocol: "openai",
    auth: "apiKey",
    model: defaultModel("openai"),
    baseUrl: OPENAI_URL,
    apiKey: "",
    clearApiKey: false,
  };
}

function validateDraft(draft: ProviderDraft): string | null {
  if (!draft.name.trim()) return "请填写渠道名称。";
  if (!draft.model.trim()) return "请填写模型 ID。";
  if (draft.auth !== "chatgpt") {
    const url = draft.baseUrl.trim();
    if (!/^https?:\/\//i.test(url)) return "接口地址需要以 http:// 或 https:// 开头。";
    if (/\s/.test(url)) return "接口地址中不能包含空格。";
  }
  return null;
}

function protocolLabel(protocol: ProviderProtocol) {
  return protocol === "openai" ? "OpenAI 协议" : "DeepSeek 协议";
}

function authLabel(auth: ProviderAuth) {
  return auth === "chatgpt" ? "ChatGPT 订阅" : "API Key";
}

function providerTone(profile: ProviderProfile) {
  if (profile.auth === "chatgpt") return "chatgpt";
  return profile.protocol === "deepseek" ? "deepseek" : "openai";
}

function toneClass(profile: ProviderProfile) {
  return `mark-${providerTone(profile)}`;
}

function providerGlyph(profile: ProviderProfile) {
  if (profile.auth === "chatgpt") return "C";
  if (profile.protocol === "deepseek") return "D";
  if (profile.builtIn) return "O";
  const letter = profile.name.trim().match(/[A-Za-z0-9\u4e00-\u9fff]/)?.[0];
  return letter ? letter.toUpperCase() : "A";
}

function defaultModel(protocol: ProviderProtocol) {
  return protocol === "deepseek" ? "deepseek-flash" : "gpt-6.1-terra";
}

function defaultUrl(protocol: ProviderProtocol) {
  return protocol === "deepseek" ? DEEPSEEK_URL : OPENAI_URL;
}

function canOpenKeyConsole(protocol: ProviderProtocol, baseUrl: string) {
  const normalized = baseUrl.trim().replace(/\/+$/, "");
  return (
    (protocol === "openai" && normalized === OPENAI_URL) ||
    (protocol === "deepseek" && normalized === DEEPSEEK_URL)
  );
}

function shortHost(value: string) {
  try {
    const url = new URL(value);
    return `${url.host}${url.pathname === "/" ? "" : url.pathname}`;
  } catch {
    return value;
  }
}
