export type RuntimeState =
  | "stopped"
  | "starting"
  | "listening"
  | "stopping"
  | "error";

export type Status = {
  state: RuntimeState;
  elevated: boolean;
  execute: boolean;
  provider: string;
  model: string;
  runtimeDir: string;
  pid: number | null;
  startedAt: string | null;
  uptimeSeconds: number;
  lastEvent: string | null;
  lastEventAt: string | null;
  lastTranscription: string | null;
  lastTranscriptionAt: string | null;
  asrMs: number | null;
  totalMs: number | null;
  peakRms: number | null;
  threshold: number | null;
  noiseFloor: number | null;
  droppedAudioBlocks: number;
  sequence: number;
  error: string | null;
};

export type ProviderProtocol = "openai" | "deepseek";
export type ProviderAuth = "apiKey" | "chatgpt";
export type ProxyMode = "system" | "direct" | "custom";
export type DeepSeekEffort = "none" | "low" | "high" | "max";

export type ProviderProfile = {
  id: string;
  name: string;
  protocol: ProviderProtocol;
  auth: ProviderAuth;
  model: string;
  baseUrl: string;
  apiKeyEnv: string;
  builtIn: boolean;
  current: boolean;
  credentialReady: boolean;
  credentialLabel: string;
};

export type Settings = {
  activeProfileId: string;
  profiles: ProviderProfile[];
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
  hotkey: string;
  voiceKeySet: boolean;
  voiceKeyMasked: string;
  transcriptionProvider: "DeepSeek ASR";
  runtimeDir: string;
};

export type SettingsUpdate = {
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
  voiceApiKey?: string | null;
};

export type ProviderProfileInput = {
  id?: string | null;
  name: string;
  protocol: ProviderProtocol;
  auth: ProviderAuth;
  model: string;
  baseUrl: string;
  apiKey?: string | null;
  clearApiKey?: boolean;
};

export type LogEntry = {
  at: string;
  source: "listener" | "agent";
  level: "info" | "success" | "warning" | "error";
  message: string;
};

export type ConnectionResult = {
  ok: boolean;
  message: string;
  latencyMs: number | null;
};

export type ChatgptLoginStatus = {
  running: boolean;
  targetProfileId: string | null;
  activatedProfileId: string | null;
  error: string | null;
};
