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

export type Settings = {
  provider: string;
  model: string;
  endpointMs: number;
  threshold: number;
  preRollMs: number;
  autoStart: boolean;
  launchAtLogin: boolean;
  minimizeToTray: boolean;
  hotkey: string;
  apiKeySet: boolean;
  apiKeyMasked: string;
  runtimeDir: string;
};

export type SettingsUpdate = Omit<Settings, "apiKeySet" | "apiKeyMasked" | "runtimeDir"> & {
  apiKey?: string | null;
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
